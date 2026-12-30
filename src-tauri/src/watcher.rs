use crate::classifier::{classify_file_with_origin, is_ignored_file};
use crate::models::PendingDownload;
use crate::organizer::{build_history_entry, move_file_safely};
use crate::smart::{find_duplicate_in_dir, generate_thumbnail_data_url, read_origin_domain};
use crate::{emit_state_updated, show_and_position_popup, AppState};
use chrono::Local;
use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

const IGNORE_TTL: Duration = Duration::from_secs(12);
const STABILITY_POLL_INTERVAL: Duration = Duration::from_millis(400);
const MAX_WAIT_DURATION: Duration = Duration::from_secs(180);

pub struct WatcherService {
    watcher: Option<RecommendedWatcher>,
    current_dir: Option<PathBuf>,
    in_flight: Arc<Mutex<HashSet<PathBuf>>>,
    ignored_paths: Arc<Mutex<HashMap<PathBuf, Instant>>>,
}

impl WatcherService {
    pub fn new() -> Self {
        Self {
            watcher: None,
            current_dir: None,
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            ignored_paths: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn ignore_temporarily(&self, path: &Path) {
        if let Ok(mut map) = self.ignored_paths.lock() {
            let now = Instant::now();
            map.retain(|_, until| *until > now);
            map.insert(normalize_path(path), now + IGNORE_TTL);
        }
    }

    pub fn start_watching(&mut self, app: AppHandle, watch_dir: PathBuf) -> anyhow::Result<()> {
        if self.current_dir.as_ref() == Some(&watch_dir) && self.watcher.is_some() {
            return Ok(());
        }

        // Drop previous watcher before creating a new one
        self.watcher = None;
        self.current_dir = None;

        if !watch_dir.exists() {
            return Ok(());
        }

        let in_flight = Arc::clone(&self.in_flight);
        let ignored_paths = Arc::clone(&self.ignored_paths);
        let watch_dir_for_cb = watch_dir.clone();
        let app_for_cb = app.clone();

        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };

            let relevant = matches!(
                event.kind,
                EventKind::Create(CreateKind::File)
                    | EventKind::Create(CreateKind::Any)
                    | EventKind::Modify(ModifyKind::Name(RenameMode::To))
                    | EventKind::Modify(ModifyKind::Name(RenameMode::Any))
                    | EventKind::Modify(ModifyKind::Name(RenameMode::Both))
                    | EventKind::Modify(ModifyKind::Data(_))
                    | EventKind::Modify(ModifyKind::Any)
            );
            if !relevant {
                return;
            }

            for raw_path in event.paths {
                let candidate = normalize_path(&raw_path);
                if candidate.parent() != Some(watch_dir_for_cb.as_path()) {
                    continue;
                }
                if !candidate.exists() || is_ignored_file(&candidate) {
                    continue;
                }

                // Check temporary ignore list (prevents loops after undo/dismiss/self-moves)
                if let Ok(mut map) = ignored_paths.lock() {
                    let now = Instant::now();
                    map.retain(|_, until| *until > now);
                    if map.contains_key(&candidate) {
                        continue;
                    }
                }

                // Check if watcher is paused
                {
                    let state = app_for_cb.state::<AppState>();
                    let enabled = state
                        .config
                        .lock()
                        .map(|c| c.watch_enabled)
                        .unwrap_or(false);
                    if !enabled {
                        continue;
                    }
                    // Already queued?
                    let already_pending = state
                        .pending
                        .lock()
                        .map(|list| {
                            list.iter().any(|p| {
                                !p.is_preview && normalize_path(Path::new(&p.source_path)) == candidate
                            })
                        })
                        .unwrap_or(false);
                    if already_pending {
                        continue;
                    }
                }

                // Deduplicate stability checks for the same path
                {
                    let Ok(mut set) = in_flight.lock() else {
                        continue;
                    };
                    if !set.insert(candidate.clone()) {
                        continue;
                    }
                }

                let app_task = app_for_cb.clone();
                let in_flight_task = Arc::clone(&in_flight);
                let ignored_task = Arc::clone(&ignored_paths);
                let watch_root = watch_dir_for_cb.clone();

                tauri::async_runtime::spawn(async move {
                    wait_and_enqueue(app_task, watch_root, candidate.clone(), ignored_task).await;
                    if let Ok(mut set) = in_flight_task.lock() {
                        set.remove(&candidate);
                    }
                });
            }
        })?;

        watcher.watch(&watch_dir, RecursiveMode::NonRecursive)?;
        self.watcher = Some(watcher);
        self.current_dir = Some(watch_dir);
        Ok(())
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
        PathBuf::from(trimmed)
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

async fn wait_and_enqueue(
    app: AppHandle,
    watch_root: PathBuf,
    path: PathBuf,
    ignored_paths: Arc<Mutex<HashMap<PathBuf, Instant>>>,
) {
    let started = Instant::now();
    let mut last_size: Option<u64> = None;
    let mut stable_ticks: u8 = 0;

    // Give the browser a brief moment to complete rename/flush metadata
    tokio::time::sleep(Duration::from_millis(350)).await;

    while started.elapsed() < MAX_WAIT_DURATION {
        if !path.exists() || path.parent() != Some(watch_root.as_path()) || is_ignored_file(&path) {
            return;
        }

        if let Ok(map) = ignored_paths.lock() {
            if map.get(&path).is_some_and(|until| *until > Instant::now()) {
                return;
            }
        }

        let current_len = match fs::metadata(&path) {
            Ok(meta) => meta.len(),
            Err(_) => return,
        };

        let unlocked = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .is_ok();

        if unlocked && last_size == Some(current_len) {
            stable_ticks += 1;
            if stable_ticks >= 2 {
                break;
            }
        } else {
            stable_ticks = 0;
        }

        last_size = Some(current_len);
        tokio::time::sleep(STABILITY_POLL_INTERVAL).await;
    }

    if !path.exists() || is_ignored_file(&path) {
        return;
    }

    let state = app.state::<AppState>();
    let config = {
        let Ok(guard) = state.config.lock() else {
            return;
        };
        if !guard.watch_enabled {
            return;
        }
        guard.clone()
    };

    let origin_domain = read_origin_domain(&path);
    let Some(classification) =
        classify_file_with_origin(&path, origin_domain.as_deref(), &config)
    else {
        return;
    };

    let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archivo".to_string());

    // Silent / Do-Not-Disturb mode: route immediately without surfacing popup
    if config.silent_mode {
        if let Ok(watcher) = state.watcher.lock() {
            watcher.ignore_temporarily(&path);
        }
        if let Ok((final_dest, created_folder)) = move_file_safely(&path, &classification.dest_dir)
        {
            let entry = build_history_entry(
                &path,
                &final_dest,
                &classification.extension,
                size_bytes,
                &classification.folder_name,
                false,
                created_folder,
                &classification.color_token,
            );
            if let Ok(mut history) = state.history.lock() {
                history.insert(0, entry);
                history.truncate(crate::config::MAX_HISTORY_ENTRIES);
                let _ = crate::config::save_history(&history);
            }
            emit_state_updated(&app);
        }
        return;
    }

    let duplicate_of = if config.detect_duplicates {
        find_duplicate_in_dir(&path, &classification.dest_dir)
            .map(|p| p.to_string_lossy().to_string())
    } else {
        None
    };

    let thumbnail_data_url = generate_thumbnail_data_url(&path);
    let can_extract_zip = classification.extension.eq_ignore_ascii_case("zip");

    let pending_item = PendingDownload {
        id: Uuid::new_v4().to_string(),
        file_name,
        source_path: path.to_string_lossy().to_string(),
        extension: classification.extension,
        size_bytes,
        suggested_folder_name: classification.folder_name,
        suggested_dest_dir: classification.dest_dir.to_string_lossy().to_string(),
        will_create_folder: classification.will_create_folder,
        detected_at: Local::now().to_rfc3339(),
        is_preview: false,
        color_token: classification.color_token,
        origin_domain,
        duplicate_of,
        thumbnail_data_url,
        can_extract_zip,
        is_remote_download: false,
        download_url: None,
    };

    {
        let Ok(mut pending) = state.pending.lock() else {
            return;
        };
        let norm_src = normalize_path(&path);
        if pending
            .iter()
            .any(|p| !p.is_preview && normalize_path(Path::new(&p.source_path)) == norm_src)
        {
            return;
        }
        pending.push(pending_item);
    }

    emit_state_updated(&app);
    show_and_position_popup(&app);
}
