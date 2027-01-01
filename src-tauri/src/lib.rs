mod bridge;
mod classifier;
mod config;
mod downloader;
mod models;
mod native_host;
mod organizer;
mod preview;
mod search;
mod smart;
mod watcher;

use chrono::Local;
use config::{
    compute_stats, load_config, load_history, record_recent_custom_dir, save_config, save_history,
};
use downloader::{CompletedDownload, DownloadManager, OnCompleteCallback, OnUpdateCallback};
use models::{
    AppConfig, AppSnapshot, BrowserIntegrationStatus, DownloadTaskSnapshot, FastSearchResponse,
    HistoryEntry, MoveResult, OrganizePreview, OrganizeReport, OrganizedFileHit, PendingDownload,
};
use organizer::{
    build_history_entry, move_file_safely_named, organize_all_in_watch_dir,
    preview_organize_watch_dir, undo_move,
};
use smart::extract_zip_safely;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as AutostartExt;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use uuid::Uuid;
use watcher::WatcherService;

pub const STATE_UPDATED_EVENT: &str = "archiva:state-updated";
pub const DOWNLOADS_UPDATED_EVENT: &str = "archiva:downloads-updated";
pub const OPEN_SPOTLIGHT_EVENT: &str = "archiva:open-spotlight";
pub const THEME_CHANGED_EVENT: &str = "archiva:theme-changed";
pub const FOCUS_RULES_EVENT: &str = "archiva:focus-rules";
pub const SEARCH_INDEX_PROGRESS_EVENT: &str = "archiva:search-index-progress";
pub const POPUP_WIDTH_LOGICAL: f64 = 440.0;
pub const POPUP_HEIGHT_LOGICAL: f64 = 332.0;
pub const POPUP_MARGIN_LOGICAL: f64 = 16.0;
pub const SPOTLIGHT_WIDTH_LOGICAL: f64 = 740.0;
pub const SPOTLIGHT_HEIGHT_LOGICAL: f64 = 560.0;

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub pending: Mutex<Vec<PendingDownload>>,
    pub pending_remote_requests: Mutex<HashMap<String, bridge::PendingRemoteDownload>>,
    pub history: Mutex<Vec<HistoryEntry>>,
    pub watcher: Mutex<WatcherService>,
    pub downloader: Arc<DownloadManager>,
    pub search_index: Arc<search::SearchIndexCache>,
    pub preview_server: Option<Arc<preview::PreviewMediaServer>>,
    pub spotlight_dialog_open: AtomicBool,
}

fn build_snapshot(state: &AppState) -> AppSnapshot {
    let config = state
        .config
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| config::default_config());
    let pending_downloads = state
        .pending
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let history = state
        .history
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let stats = compute_stats(&history);
    let downloads = state.downloader.list_snapshots();

    AppSnapshot {
        config,
        pending_downloads,
        history,
        stats,
        downloads,
    }
}

pub fn make_downloader_callbacks(app: AppHandle) -> (OnUpdateCallback, OnCompleteCallback) {
    let app_upd = app.clone();
    let on_update: OnUpdateCallback = Arc::new(move |snaps| {
        let _ = app_upd.emit(DOWNLOADS_UPDATED_EVENT, snaps);
    });

    let app_done = app;
    let on_complete: OnCompleteCallback = Arc::new(move |done: CompletedDownload| {
        let state = app_done.state::<AppState>();
        if let Ok(watcher) = state.watcher.lock() {
            watcher.ignore_temporarily(&done.final_path);
        }
        let entry = build_history_entry(
            Path::new(&done.url),
            &done.final_path,
            &done.extension,
            done.size_bytes,
            &done.folder_name,
            false,
            done.created_folder,
            &done.color_token,
        );
        if let Ok(mut history) = state.history.lock() {
            history.insert(0, entry);
            history.truncate(config::MAX_HISTORY_ENTRIES);
            let _ = save_history(&history);
        }
        state.search_index.upsert_path(&done.final_path);
        emit_state_updated(&app_done);
    });

    (on_update, on_complete)
}

pub fn emit_state_updated(app: &AppHandle) {
    let state = app.state::<AppState>();
    let snapshot = build_snapshot(&state);
    let _ = app.emit(STATE_UPDATED_EVENT, snapshot);
}

pub fn show_and_position_popup(app: &AppHandle) {
    let Some(popup) = app.get_webview_window("popup") else {
        return;
    };

    if let Ok(Some(monitor)) = popup.primary_monitor() {
        let scale = monitor.scale_factor();
        let work = monitor.work_area();
        let w = (POPUP_WIDTH_LOGICAL * scale).round() as i32;
        let h = (POPUP_HEIGHT_LOGICAL * scale).round() as i32;
        let margin = (POPUP_MARGIN_LOGICAL * scale).round() as i32;

        let x = work.position.x + work.size.width as i32 - w - margin;
        let y = work.position.y + work.size.height as i32 - h - margin;

        let _ = popup.set_position(PhysicalPosition::new(x, y));
    }

    let _ = popup.show();
    let _ = popup.set_always_on_top(true);
}

pub fn show_and_position_spotlight(app: &AppHandle) {
    let Some(win) = app.get_webview_window("spotlight") else {
        return;
    };

    if let Ok(Some(monitor)) = win.primary_monitor() {
        let scale = monitor.scale_factor();
        let work = monitor.work_area();
        let w = (SPOTLIGHT_WIDTH_LOGICAL * scale).round() as i32;
        let h = (SPOTLIGHT_HEIGHT_LOGICAL * scale).round() as i32;
        let x = (work.position.x + (work.size.width as i32 - w) / 2).max(work.position.x);
        let y = (work.position.y + (work.size.height as i32 - h) / 4).max(work.position.y);
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }

    app.state::<AppState>()
        .spotlight_dialog_open
        .store(false, Ordering::Relaxed);
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.set_always_on_top(true);
    let _ = win.set_focus();
    let _ = win.emit(OPEN_SPOTLIGHT_EVENT, ());
}

pub fn toggle_spotlight_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("spotlight") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
            return;
        }
    }
    show_and_position_spotlight(app);
}

pub fn reveal_main_window(app: &AppHandle) {
    if let Some(spot) = app.get_webview_window("spotlight") {
        let _ = spot.hide();
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.show();
        let _ = main.set_focus();
    }
}

fn update_tray_toggle_label(app: &AppHandle, enabled: bool) {
    if let Some(tray) = app.tray_by_id("archiva-tray") {
        let tooltip = if enabled {
            "Archiva — Vigilando Descargas"
        } else {
            "Archiva — En pausa"
        };
        let _ = tray.set_tooltip(Some(tooltip));
    }
}

#[tauri::command]
fn get_snapshot(state: State<AppState>) -> AppSnapshot {
    build_snapshot(&state)
}

#[tauri::command]
fn confirm_pending_move(
    app: AppHandle,
    state: State<AppState>,
    id: String,
    custom_dest_dir: Option<String>,
    custom_file_name: Option<String>,
    extract_zip: Option<bool>,
) -> Result<MoveResult, String> {
    let item = {
        let mut pending = state
            .pending
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        let Some(pos) = pending.iter().position(|p| p.id == id) else {
            return Err("La descarga ya fue procesada o descartada.".to_string());
        };
        pending.remove(pos)
    };

    let display_name = custom_file_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&item.file_name);

    if item.is_preview {
        let folder_name = custom_dest_dir
            .as_deref()
            .and_then(|d| Path::new(d).file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| item.suggested_folder_name.clone());
        let dest_path = custom_dest_dir
            .as_deref()
            .map(|d| Path::new(d).join(display_name).to_string_lossy().to_string())
            .unwrap_or_else(|| {
                Path::new(&item.suggested_dest_dir)
                    .join(display_name)
                    .to_string_lossy()
                    .to_string()
            });

        emit_state_updated(&app);
        return Ok(MoveResult {
            entry: None,
            is_preview: true,
            folder_name,
            dest_path,
            extracted_dir: None,
            started_download: false,
        });
    }

    if item.is_remote_download {
        let remote = state
            .pending_remote_requests
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?
            .remove(&item.id)
            .ok_or_else(|| "La solicitud de descarga ya expiró.".to_string())?;

        let cfg = state
            .config
            .lock()
            .map(|g| g.clone())
            .map_err(|_| "Estado ocupado".to_string())?;

        let was_custom = custom_dest_dir.is_some();
        let dest_dir = custom_dest_dir
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&item.suggested_dest_dir));
        let folder_name = dest_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| item.suggested_folder_name.clone());

        if was_custom {
            if let Ok(mut cfg_guard) = state.config.lock() {
                record_recent_custom_dir(&mut cfg_guard, &dest_dir.to_string_lossy());
                let _ = save_config(&cfg_guard);
            }
        }

        let user_renamed = custom_file_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != item.file_name);

        let opts = downloader::DownloadRequestOptions {
            custom_dest_dir: Some(dest_dir.to_string_lossy().to_string()),
            suggested_file_name: user_renamed
                .map(|s| s.to_string())
                .or(remote.suggested_file_name)
                .or_else(|| Some(item.file_name.clone())),
            force_file_name: user_renamed.is_some(),
            cookies: remote.cookies,
            referer: remote.referer,
            user_agent: remote.user_agent,
        };

        let (on_update, on_complete) = make_downloader_callbacks(app.clone());
        let segments = cfg.download_segments;
        if let Err(err) = state.downloader.start_download_with_options(
            remote.url,
            segments,
            opts,
            cfg,
            on_update,
            on_complete,
        ) {
            emit_state_updated(&app);
            return Err(err.to_string());
        }

        emit_state_updated(&app);
        return Ok(MoveResult {
            entry: None,
            is_preview: false,
            folder_name,
            dest_path: dest_dir.join(display_name).to_string_lossy().to_string(),
            extracted_dir: None,
            started_download: true,
        });
    }

    let source_path = PathBuf::from(&item.source_path);
    let was_custom = custom_dest_dir.is_some();
    let dest_dir = custom_dest_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&item.suggested_dest_dir));

    let folder_name = dest_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| item.suggested_folder_name.clone());

    if let Ok(watcher) = state.watcher.lock() {
        watcher.ignore_temporarily(&source_path);
    }

    let (final_dest, created_folder) =
        match move_file_safely_named(&source_path, &dest_dir, custom_file_name.as_deref()) {
            Ok(res) => res,
            Err(err) => {
                emit_state_updated(&app);
                return Err(err.to_string());
            }
        };

    let extracted_dir = if extract_zip.unwrap_or(false)
        && item.extension.eq_ignore_ascii_case("zip")
    {
        match extract_zip_safely(&final_dest, &dest_dir) {
            Ok(dir) => Some(dir.to_string_lossy().to_string()),
            Err(_) => None,
        }
    } else {
        None
    };

    if was_custom {
        if let Ok(mut cfg) = state.config.lock() {
            record_recent_custom_dir(&mut cfg, &dest_dir.to_string_lossy());
            let _ = save_config(&cfg);
        }
    }

    let entry = build_history_entry(
        &source_path,
        &final_dest,
        &item.extension,
        item.size_bytes,
        &folder_name,
        was_custom,
        created_folder,
        &item.color_token,
    );

    if let Ok(mut history) = state.history.lock() {
        history.insert(0, entry.clone());
        history.truncate(config::MAX_HISTORY_ENTRIES);
        let _ = save_history(&history);
    }

    state
        .search_index
        .on_file_moved(Some(&source_path), &final_dest);

    emit_state_updated(&app);

    Ok(MoveResult {
        entry: Some(entry),
        is_preview: false,
        folder_name,
        dest_path: final_dest.to_string_lossy().to_string(),
        extracted_dir,
        started_download: false,
    })
}

#[tauri::command]
fn dismiss_pending(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    let removed = {
        let mut pending = state
            .pending
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        pending
            .iter()
            .position(|p| p.id == id)
            .map(|pos| pending.remove(pos))
    };

    if let Some(item) = removed {
        if item.is_remote_download {
            if let Ok(mut remotes) = state.pending_remote_requests.lock() {
                remotes.remove(&item.id);
            }
        } else if !item.is_preview {
            if let Ok(watcher) = state.watcher.lock() {
                watcher.ignore_temporarily(Path::new(&item.source_path));
            }
        }
    }

    let is_empty = state
        .pending
        .lock()
        .map(|p| p.is_empty())
        .unwrap_or(true);
    if is_empty {
        if let Some(popup) = app.get_webview_window("popup") {
            let _ = popup.hide();
        }
    }

    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn undo_history_entry(
    app: AppHandle,
    state: State<AppState>,
    history_id: String,
) -> Result<String, String> {
    let entry = {
        let history = state
            .history
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        history
            .iter()
            .find(|e| e.id == history_id)
            .cloned()
            .ok_or_else(|| "Registro no encontrado".to_string())?
    };

    if entry.undone {
        return Err("Este movimiento ya fue deshecho.".to_string());
    }

    // Prevent the watcher from re-triggering when the file returns to Downloads
    if let Ok(watcher) = state.watcher.lock() {
        watcher.ignore_temporarily(Path::new(&entry.source_path));
        if let Some(parent) = Path::new(&entry.source_path).parent() {
            watcher.ignore_temporarily(&parent.join(&entry.file_name));
        }
    }

    let restored = undo_move(&entry).map_err(|e| e.to_string())?;

    if let Ok(mut history) = state.history.lock() {
        if let Some(target) = history.iter_mut().find(|e| e.id == history_id) {
            target.undone = true;
        }
        let _ = save_history(&history);
    }

    state
        .search_index
        .on_file_moved(Some(Path::new(&entry.dest_path)), &restored);

    emit_state_updated(&app);
    Ok(restored.to_string_lossy().to_string())
}

#[tauri::command]
fn update_config(
    app: AppHandle,
    state: State<AppState>,
    config: AppConfig,
) -> Result<AppConfig, String> {
    let mut sanitized = config;
    sanitized.countdown_seconds = sanitized.countdown_seconds.clamp(2, 60);
    sanitized.theme = if sanitized.theme.trim().eq_ignore_ascii_case("dark") {
        "dark".to_string()
    } else {
        "light".to_string()
    };

    // Sync autostart with OS
    let autostart_mgr = app.autolaunch();
    if sanitized.autostart_enabled {
        let _ = autostart_mgr.enable();
    } else {
        let _ = autostart_mgr.disable();
    }

    save_config(&sanitized).map_err(|e| e.to_string())?;
    let _ = app.emit(THEME_CHANGED_EVENT, sanitized.theme.clone());

    let new_watch_dir = PathBuf::from(&sanitized.watch_dir);
    let enabled = sanitized.watch_enabled;

    {
        let mut cfg_guard = state
            .config
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        *cfg_guard = sanitized.clone();
    }

    if let Ok(mut watcher) = state.watcher.lock() {
        let _ = watcher.start_watching(app.clone(), new_watch_dir);
    }

    update_tray_toggle_label(&app, enabled);
    emit_state_updated(&app);
    Ok(sanitized)
}

#[tauri::command]
fn toggle_watcher(
    app: AppHandle,
    state: State<AppState>,
    enabled: bool,
) -> Result<bool, String> {
    {
        let mut cfg = state
            .config
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        cfg.watch_enabled = enabled;
        save_config(&cfg).map_err(|e| e.to_string())?;
    }
    update_tray_toggle_label(&app, enabled);
    emit_state_updated(&app);
    Ok(enabled)
}

#[tauri::command]
fn toggle_silent_mode(
    app: AppHandle,
    state: State<AppState>,
    enabled: bool,
) -> Result<bool, String> {
    {
        let mut cfg = state
            .config
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        cfg.silent_mode = enabled;
        save_config(&cfg).map_err(|e| e.to_string())?;
    }
    emit_state_updated(&app);
    Ok(enabled)
}

#[tauri::command]
fn set_theme(app: AppHandle, state: State<AppState>, theme: String) -> Result<String, String> {
    let normalized = if theme.trim().eq_ignore_ascii_case("dark") {
        "dark".to_string()
    } else {
        "light".to_string()
    };
    {
        let mut cfg = state
            .config
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        cfg.theme = normalized.clone();
        save_config(&cfg).map_err(|e| e.to_string())?;
    }
    let _ = app.emit(THEME_CHANGED_EVENT, normalized.clone());
    emit_state_updated(&app);
    Ok(normalized)
}

#[tauri::command]
fn start_download(
    app: AppHandle,
    state: State<AppState>,
    url: String,
    segments: u32,
    custom_dest_dir: Option<String>,
) -> Result<DownloadTaskSnapshot, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let (on_update, on_complete) = make_downloader_callbacks(app.clone());
    let snap = state
        .downloader
        .start_download(url, segments, custom_dest_dir, cfg, on_update, on_complete)
        .map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(snap)
}

#[tauri::command]
fn pause_download(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    state.downloader.pause(&id).map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn resume_download(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let (on_update, on_complete) = make_downloader_callbacks(app.clone());
    state
        .downloader
        .resume(&id, cfg, on_update, on_complete)
        .map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn cancel_download(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    state.downloader.cancel(&id).map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn retry_download(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let (on_update, on_complete) = make_downloader_callbacks(app.clone());
    state
        .downloader
        .retry(&id, cfg, on_update, on_complete)
        .map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn remove_download_record(
    app: AppHandle,
    state: State<AppState>,
    id: String,
) -> Result<(), String> {
    state
        .downloader
        .remove_record(&id)
        .map_err(|e| e.to_string())?;
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn preview_initial_organization(state: State<AppState>) -> Result<OrganizePreview, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    preview_organize_watch_dir(&cfg).map_err(|e| e.to_string())
}

#[tauri::command]
fn complete_onboarding(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    {
        let mut cfg = state
            .config
            .lock()
            .map_err(|_| "Estado ocupado".to_string())?;
        cfg.onboarding_completed = true;
        save_config(&cfg).map_err(|e| e.to_string())?;
    }
    emit_state_updated(&app);
    Ok(())
}

#[tauri::command]
fn organize_all_now(
    app: AppHandle,
    state: State<AppState>,
) -> Result<OrganizeReport, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;

    let entries = organize_all_in_watch_dir(&cfg).map_err(|e| e.to_string())?;
    let moved_count = entries.len();
    let created_folders = entries.iter().filter(|e| e.created_folder).count();

    if !entries.is_empty() {
        if let Ok(mut history) = state.history.lock() {
            for e in entries.iter().rev() {
                history.insert(0, e.clone());
            }
            history.truncate(config::MAX_HISTORY_ENTRIES);
            let _ = save_history(&history);
        }
        for e in &entries {
            state
                .search_index
                .on_file_moved(Some(Path::new(&e.source_path)), Path::new(&e.dest_path));
        }
    }

    emit_state_updated(&app);

    Ok(OrganizeReport {
        moved_count,
        created_folders,
        entries,
    })
}

#[tauri::command]
fn trigger_test_popup(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let watch_dir = state
        .config
        .lock()
        .map(|c| c.watch_dir.clone())
        .unwrap_or_else(|_| config::default_watch_dir());

    let folder_name = "Documentos PDF".to_string();
    let suggested_dest_dir = Path::new(&watch_dir).join(&folder_name);
    let preview = PendingDownload {
        id: format!("preview-{}", Uuid::new_v4()),
        file_name: "Propuesta_Proyecto_2026.pdf".to_string(),
        source_path: Path::new(&watch_dir)
            .join("Propuesta_Proyecto_2026.pdf")
            .to_string_lossy()
            .to_string(),
        extension: "pdf".to_string(),
        size_bytes: 2_480_000,
        suggested_folder_name: folder_name,
        suggested_dest_dir: suggested_dest_dir.to_string_lossy().to_string(),
        will_create_folder: !suggested_dest_dir.exists(),
        detected_at: Local::now().to_rfc3339(),
        is_preview: true,
        color_token: "pdf".to_string(),
        origin_domain: Some("figma.com".to_string()),
        duplicate_of: None,
        thumbnail_data_url: None,
        can_extract_zip: false,
        is_remote_download: false,
        download_url: None,
    };

    if let Ok(mut pending) = state.pending.lock() {
        pending.push(preview);
    }

    emit_state_updated(&app);
    show_and_position_popup(&app);
    Ok(())
}

#[tauri::command]
async fn search_organized_files(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<OrganizedFileHit>, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let max_items = limit.unwrap_or(25).clamp(1, 100);
    tokio::task::spawn_blocking(move || search::search_organized_files(&cfg, &query, max_items))
        .await
        .map_err(|e| format!("Error al buscar archivos: {}", e))
}

#[tauri::command]
fn list_system_drives() -> Vec<models::SystemDriveInfo> {
    search::list_system_drives()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn fast_search_files(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Vec<String>,
    query: String,
    kind_filter: Option<String>,
    sort_by: Option<String>,
    include_hidden: Option<bool>,
    force_reindex: Option<bool>,
    limit: Option<usize>,
) -> Result<FastSearchResponse, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let cache = Arc::clone(&state.search_index);
    let root_paths: Vec<PathBuf> = roots
        .into_iter()
        .filter_map(|r| search::normalize_root_path(&r))
        .collect();
    let max_items = limit.unwrap_or(100).clamp(1, 300);
    let inc_hidden = include_hidden.unwrap_or(false);
    let reindex = force_reindex.unwrap_or(false);

    tokio::task::spawn_blocking(move || {
        let on_progress = |progress: models::SearchIndexProgress| {
            let _ = app.emit(SEARCH_INDEX_PROGRESS_EVENT, progress);
        };
        cache.search_with_progress(
            &root_paths,
            &cfg,
            &query,
            kind_filter.as_deref(),
            sort_by.as_deref(),
            inc_hidden,
            reindex,
            max_items,
            Some(&on_progress),
        )
    })
    .await
    .map_err(|e| format!("Error en el buscador rápido: {}", e))
}

#[tauri::command]
fn clear_search_cache(state: State<AppState>, root: Option<String>) {
    if let Some(target) = root.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        state.search_index.invalidate_root(Path::new(target));
    } else {
        state.search_index.clear_all();
    }
}

#[tauri::command]
async fn get_file_preview(
    state: State<'_, AppState>,
    path: String,
) -> Result<models::FilePreviewData, String> {
    let cfg = state
        .config
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "Estado ocupado".to_string())?;
    let server = state.preview_server.clone();
    let target = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        preview::build_file_preview(&target, &cfg, server.as_deref())
    })
    .await
    .map_err(|e| format!("Error al previsualizar archivo: {}", e))?
}

#[tauri::command]
fn get_browser_integration_status(app: AppHandle) -> BrowserIntegrationStatus {
    native_host::get_status(&app)
}

#[tauri::command]
fn register_browser_integration(app: AppHandle) -> Result<BrowserIntegrationStatus, String> {
    native_host::register_native_messaging_host().map_err(|e| e.to_string())?;
    Ok(native_host::get_status(&app))
}

#[tauri::command]
fn open_extension_folder(app: AppHandle) -> Result<(), String> {
    let dir = native_host::resolve_extension_dir(&app);
    if !dir.exists() {
        return Err("No se encontró la carpeta de la extensión.".to_string());
    }
    open_folder(dir.to_string_lossy().to_string())
}

#[tauri::command]
fn open_file_default(path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    if !target.exists() {
        return Err("El archivo ya no existe en esa ubicación.".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el archivo: {}", e))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        Err("Función disponible solo en Windows.".to_string())
    }
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    let folder = if target.is_file() {
        target.parent().map(|p| p.to_path_buf()).unwrap_or(target)
    } else {
        target
    };
    if !folder.exists() {
        return Err("La carpeta no existe.".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&folder)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el Explorador: {}", e))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        Err("Función disponible solo en Windows.".to_string())
    }
}

#[tauri::command]
fn reveal_file(path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    if !target.exists() {
        return open_folder(
            target
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(path),
        );
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg("/select,")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el Explorador: {}", e))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        Err("Función disponible solo en Windows.".to_string())
    }
}

#[tauri::command]
fn hide_popup(app: AppHandle) {
    if let Some(popup) = app.get_webview_window("popup") {
        let _ = popup.hide();
    }
}

#[tauri::command]
fn hide_spotlight(app: AppHandle) {
    if let Some(win) = app.get_webview_window("spotlight") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn set_spotlight_dialog_open(state: State<AppState>, open: bool) {
    state.spotlight_dialog_open.store(open, Ordering::Relaxed);
}

#[tauri::command]
fn open_main_rules(app: AppHandle) {
    if let Some(win) = app.get_webview_window("spotlight") {
        let _ = win.hide();
    }
    reveal_main_window(&app);
    let _ = app.emit(FOCUS_RULES_EVENT, ());
}

#[tauri::command]
fn show_main_window(app: AppHandle) {
    reveal_main_window(&app);
}

#[tauri::command]
fn open_downloads_view(app: AppHandle) {
    reveal_main_window(&app);
    let _ = app.emit(bridge::FOCUS_DOWNLOADS_EVENT, ());
}

pub fn run() {
    let loaded_config = load_config();
    let loaded_history = load_history();

    let app_state = AppState {
        config: Mutex::new(loaded_config.clone()),
        pending: Mutex::new(Vec::new()),
        pending_remote_requests: Mutex::new(HashMap::new()),
        history: Mutex::new(loaded_history),
        watcher: Mutex::new(WatcherService::new()),
        downloader: Arc::new(DownloadManager::new()),
        search_index: Arc::new(search::SearchIndexCache::new()),
        preview_server: preview::start_preview_server(),
        spotlight_dialog_open: AtomicBool::new(false),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            reveal_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_spotlight_window(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(app_state)
        .setup(move |app| {
            let handle = app.handle().clone();

            // Sync autostart toggle state from OS on launch
            let autostart_real = handle.autolaunch().is_enabled().unwrap_or(false);
            if let Ok(mut cfg) = handle.state::<AppState>().config.lock() {
                cfg.autostart_enabled = autostart_real;
            }

            // Build system tray menu
            let open_item =
                MenuItem::with_id(&handle, "open", "Abrir Archiva", true, None::<&str>)?;
            let spotlight_item = MenuItem::with_id(
                &handle,
                "spotlight",
                "Buscar en el PC (Ctrl+Shift+A)",
                true,
                None::<&str>,
            )?;
            let toggle_item = MenuItem::with_id(
                &handle,
                "toggle",
                "Pausar / Reanudar vigilancia",
                true,
                None::<&str>,
            )?;
            let organize_item = MenuItem::with_id(
                &handle,
                "organize",
                "Organizar Descargas ahora",
                true,
                None::<&str>,
            )?;
            let silent_item = MenuItem::with_id(
                &handle,
                "silent",
                "Modo silencioso (No molestar)",
                true,
                None::<&str>,
            )?;
            let sep = PredefinedMenuItem::separator(&handle)?;
            let quit_item = MenuItem::with_id(&handle, "quit", "Salir", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                &handle,
                &[
                    &open_item,
                    &spotlight_item,
                    &toggle_item,
                    &silent_item,
                    &organize_item,
                    &sep,
                    &quit_item,
                ],
            )?;

            let mut tray_builder = TrayIconBuilder::with_id("archiva-tray")
                .menu(&tray_menu)
                .tooltip(if loaded_config.watch_enabled {
                    "Archiva — Vigilando Descargas"
                } else {
                    "Archiva — En pausa"
                })
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => reveal_main_window(app),
                    "spotlight" => show_and_position_spotlight(app),
                    "toggle" => {
                        let state = app.state::<AppState>();
                        let next = state
                            .config
                            .lock()
                            .map(|c| !c.watch_enabled)
                            .unwrap_or(true);
                        if let Ok(mut cfg) = state.config.lock() {
                            cfg.watch_enabled = next;
                            let _ = save_config(&cfg);
                        }
                        update_tray_toggle_label(app, next);
                        emit_state_updated(app);
                    }
                    "silent" => {
                        let state = app.state::<AppState>();
                        if let Ok(mut cfg) = state.config.lock() {
                            cfg.silent_mode = !cfg.silent_mode;
                            let _ = save_config(&cfg);
                        }
                        emit_state_updated(app);
                    }
                    "organize" => {
                        let state = app.state::<AppState>();
                        if let Ok(cfg) = state.config.lock().map(|g| g.clone()) {
                            if let Ok(entries) = organize_all_in_watch_dir(&cfg) {
                                if !entries.is_empty() {
                                    if let Ok(mut history) = state.history.lock() {
                                        for e in entries.iter().rev() {
                                            history.insert(0, e.clone());
                                        }
                                        history.truncate(config::MAX_HISTORY_ENTRIES);
                                        let _ = save_history(&history);
                                    }
                                    for e in &entries {
                                        state.search_index.on_file_moved(
                                            Some(Path::new(&e.source_path)),
                                            Path::new(&e.dest_path),
                                        );
                                    }
                                }
                            }
                        }
                        emit_state_updated(app);
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        reveal_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            // Start watching Downloads directory
            let watch_dir = PathBuf::from(&loaded_config.watch_dir);
            if let Ok(mut watcher) = handle.state::<AppState>().watcher.lock() {
                let _ = watcher.start_watching(handle.clone(), watch_dir);
            }

            // Register global quick-search shortcut (Ctrl+Shift+A); ignore if occupied
            let quick_shortcut =
                Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyA);
            let _ = handle.global_shortcut().register(quick_shortcut);

            // Register Windows Native Messaging host & start local browser bridge
            let _ = native_host::register_native_messaging_host();
            bridge::start_bridge_server(handle.clone());

            // Hydrate persisted search index and warm up drives in the background
            {
                let state = handle.state::<AppState>();
                state.search_index.load_from_disk_background();
                state
                    .search_index
                    .warmup_drives_background(std::time::Duration::from_secs(3));
            }

            // Hide main window if launched with --minimized (autostart)
            let launched_minimized = std::env::args().any(|a| a == "--minimized");
            if launched_minimized {
                if let Some(main) = handle.get_webview_window("main") {
                    let _ = main.hide();
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| match window.label() {
            "main" => {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let minimize = window
                        .app_handle()
                        .state::<AppState>()
                        .config
                        .lock()
                        .map(|c| c.minimize_to_tray)
                        .unwrap_or(true);
                    if minimize {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
            "spotlight" => match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                WindowEvent::Focused(false) => {
                    let dialog_open = window
                        .app_handle()
                        .state::<AppState>()
                        .spotlight_dialog_open
                        .load(Ordering::Relaxed);
                    if !dialog_open {
                        let _ = window.hide();
                    }
                }
                _ => {}
            },
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            confirm_pending_move,
            dismiss_pending,
            undo_history_entry,
            update_config,
            toggle_watcher,
            toggle_silent_mode,
            set_theme,
            preview_initial_organization,
            complete_onboarding,
            organize_all_now,
            trigger_test_popup,
            start_download,
            pause_download,
            resume_download,
            cancel_download,
            retry_download,
            remove_download_record,
            get_browser_integration_status,
            register_browser_integration,
            open_extension_folder,
            search_organized_files,
            list_system_drives,
            fast_search_files,
            clear_search_cache,
            get_file_preview,
            open_file_default,
            open_folder,
            reveal_file,
            hide_popup,
            hide_spotlight,
            set_spotlight_dialog_open,
            open_main_rules,
            show_main_window,
            open_downloads_view,
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar Archiva");
}
