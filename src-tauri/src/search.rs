use crate::classifier::is_ignored_file;
use crate::models::{AppConfig, FastSearchHit, FastSearchResponse, OrganizedFileHit};
use chrono::{DateTime, Local};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "$recycle.bin",
    "system volume information",
    "winsxs",
    "msocache",
];

const WATCH_DIR_MAX_DEPTH: usize = 4;
const CUSTOM_DIR_MAX_DEPTH: usize = 1;
const CACHE_TTL_SECS: u64 = 120;
const MAX_ENTRIES_PER_ROOT: usize = 200_000;
const FAST_SEARCH_MAX_DEPTH: usize = 16;

pub fn normalize_for_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        for lc in ch.to_lowercase() {
            match lc {
                'á' | 'à' | 'ä' | 'â' | 'ã' => out.push('a'),
                'é' | 'è' | 'ë' | 'ê' => out.push('e'),
                'í' | 'ì' | 'ï' | 'î' => out.push('i'),
                'ó' | 'ò' | 'ö' | 'ô' | 'õ' => out.push('o'),
                'ú' | 'ù' | 'ü' | 'û' => out.push('u'),
                'ñ' => out.push('n'),
                'ç' => out.push('c'),
                other => out.push(other),
            }
        }
    }
    out
}

fn should_skip_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return true;
    };
    if name.starts_with('.') || SKIP_DIR_NAMES.contains(&name.as_str()) {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = fs::metadata(path) {
            let attrs = meta.file_attributes();
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
                return true;
            }
        }
    }

    false
}

fn resolve_color_token(ext: &str, config: &AppConfig) -> String {
    if !ext.is_empty() {
        for rule in &config.rules {
            let matched = rule.extensions.iter().any(|candidate| {
                candidate
                    .trim()
                    .trim_start_matches('.')
                    .eq_ignore_ascii_case(ext)
            });
            if matched {
                return rule.color_token.clone();
            }
        }
    }
    "other".to_string()
}

fn relative_folder_label(file_path: &Path, root: &Path, is_custom_root: bool) -> String {
    let parent = match file_path.parent() {
        Some(p) => p,
        None => return "Descargas".to_string(),
    };

    if is_custom_root {
        let root_name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| root.to_string_lossy().to_string());
        if let Ok(rel) = parent.strip_prefix(root) {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
            if parts.is_empty() {
                return root_name;
            }
            return format!("{} / {}", root_name, parts.join(" / "));
        }
        return root_name;
    }

    match parent.strip_prefix(root) {
        Ok(rel) => {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
            if parts.is_empty() {
                "Descargas (raíz)".to_string()
            } else {
                parts.join(" / ")
            }
        }
        Err(_) => "Descargas".to_string(),
    }
}

fn format_modified(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.to_rfc3339()
}

fn norm_dedup_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
}

struct RankedHit {
    rank: u8,
    modified_epoch: i64,
    hit: OrganizedFileHit,
}

fn match_and_score(
    norm_name: &str,
    norm_folder: &str,
    norm_ext: &str,
    norm_query: &str,
    tokens: &[String],
) -> Option<u8> {
    if tokens.is_empty() {
        return Some(0);
    }

    let all_match = tokens.iter().all(|tok| {
        norm_name.contains(tok.as_str())
            || norm_folder.contains(tok.as_str())
            || norm_ext == tok.as_str()
            || norm_ext.contains(tok.as_str())
    });
    if !all_match {
        return None;
    }

    let rank = if norm_name.starts_with(norm_query) {
        3
    } else if norm_name.contains(norm_query) {
        2
    } else if tokens.iter().all(|tok| norm_name.contains(tok.as_str())) {
        1
    } else {
        0
    };

    Some(rank)
}

fn walk_dir(
    current: &Path,
    root: &Path,
    is_custom_root: bool,
    depth: usize,
    max_depth: usize,
    config: &AppConfig,
    norm_query: &str,
    tokens: &[String],
    seen_files: &mut HashSet<String>,
    out: &mut Vec<RankedHit>,
) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            if depth < max_depth && !should_skip_dir(&path) {
                walk_dir(
                    &path,
                    root,
                    is_custom_root,
                    depth + 1,
                    max_depth,
                    config,
                    norm_query,
                    tokens,
                    seen_files,
                    out,
                );
            }
            continue;
        }

        if !file_type.is_file() || is_ignored_file(&path) {
            continue;
        }

        let key = norm_dedup_key(&path);
        if !seen_files.insert(key) {
            continue;
        }

        let file_name = match path.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => continue,
        };
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
            .unwrap_or_default();
        let rel_folder = relative_folder_label(&path, root, is_custom_root);

        let norm_name = normalize_for_search(&file_name);
        let norm_folder = normalize_for_search(&rel_folder);
        let norm_ext = normalize_for_search(&ext);

        let Some(rank) = match_and_score(&norm_name, &norm_folder, &norm_ext, norm_query, tokens)
        else {
            continue;
        };

        let meta = fs::metadata(&path).ok();
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified = meta
            .and_then(|m| m.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let modified_epoch = DateTime::<Local>::from(modified).timestamp();

        let color_token = resolve_color_token(&ext, config);

        out.push(RankedHit {
            rank,
            modified_epoch,
            hit: OrganizedFileHit {
                file_name,
                extension: ext,
                full_path: path.to_string_lossy().to_string(),
                relative_folder: rel_folder,
                size_bytes,
                modified_at: format_modified(modified),
                color_token,
            },
        });
    }
}

pub fn search_organized_files(
    config: &AppConfig,
    query: &str,
    limit: usize,
) -> Vec<OrganizedFileHit> {
    let clamped_limit = limit.clamp(1, 100);
    let norm_query = normalize_for_search(query.trim());
    let tokens: Vec<String> = norm_query
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();

    let mut seen_roots: HashSet<String> = HashSet::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut results: Vec<RankedHit> = Vec::new();

    let watch_root = PathBuf::from(&config.watch_dir);
    if watch_root.exists() && seen_roots.insert(norm_dedup_key(&watch_root)) {
        walk_dir(
            &watch_root,
            &watch_root,
            false,
            0,
            WATCH_DIR_MAX_DEPTH,
            config,
            &norm_query,
            &tokens,
            &mut seen_files,
            &mut results,
        );
    }

    for custom_dir in &config.recent_custom_dirs {
        let custom_root = PathBuf::from(custom_dir);
        if custom_root.exists() && seen_roots.insert(norm_dedup_key(&custom_root)) {
            walk_dir(
                &custom_root,
                &custom_root,
                true,
                0,
                CUSTOM_DIR_MAX_DEPTH,
                config,
                &norm_query,
                &tokens,
                &mut seen_files,
                &mut results,
            );
        }
    }

    results.sort_by(|a, b| {
        b.rank
            .cmp(&a.rank)
            .then_with(|| b.modified_epoch.cmp(&a.modified_epoch))
            .then_with(|| {
                a.hit
                    .file_name
                    .to_lowercase()
                    .cmp(&b.hit.file_name.to_lowercase())
            })
    });

    results
        .into_iter()
        .take(clamped_limit)
        .map(|item| item.hit)
        .collect()
}

// ============================================================
// Multi-threaded RAM-indexed fast folder search engine
// ============================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKindGroup {
    Documents,
    Images,
    Videos,
    Audio,
    Archives,
    Installers,
    Folders,
    Other,
}

impl FileKindGroup {
    fn from_extension(ext: &str) -> Self {
        match ext {
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "csv" | "ods" | "tsv"
            | "ppt" | "pptx" | "odp" | "key" | "txt" | "md" | "json" | "xml" | "yaml" | "yml"
            | "epub" | "mobi" => Self::Documents,
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" | "heic" | "avif" | "ico"
            | "tif" | "tiff" | "psd" | "ai" | "fig" | "dwg" | "dxf" | "stl" | "step" | "obj"
            | "blend" => Self::Images,
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => Self::Videos,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" | "wma" | "mpeg" => {
                Self::Audio
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "iso" | "img" => {
                Self::Archives
            }
            "exe" | "msi" | "msix" | "appx" | "bat" | "cmd" | "ps1" => Self::Installers,
            _ => Self::Other,
        }
    }

    fn matches_filter(self, filter: &str) -> bool {
        match filter {
            "" | "all" => true,
            "documents" => self == Self::Documents,
            "images" => self == Self::Images,
            "videos" => self == Self::Videos,
            "audio" => self == Self::Audio,
            "archives" => self == Self::Archives,
            "installers" => self == Self::Installers,
            "folders" => self == Self::Folders,
            _ => true,
        }
    }
}

struct IndexedEntry {
    file_name: String,
    norm_name: String,
    extension: String,
    full_path: String,
    relative_folder: String,
    norm_folder: String,
    root_label: String,
    root_path: String,
    size_bytes: u64,
    modified_epoch: i64,
    is_dir: bool,
    kind_group: FileKindGroup,
}

struct CachedRootIndex {
    entries: Vec<IndexedEntry>,
    indexed_at: Instant,
    include_hidden: bool,
    truncated: bool,
}

struct WorkState {
    queue: VecDeque<(PathBuf, String, usize)>,
    active_workers: usize,
}

pub struct SearchIndexCache {
    roots: Mutex<HashMap<String, CachedRootIndex>>,
}

impl Default for SearchIndexCache {
    fn default() -> Self {
        Self::new()
    }
}

fn system_time_to_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => dur.as_secs() as i64,
        Err(err) => -(err.duration().as_secs() as i64),
    }
}

fn epoch_to_rfc3339(epoch: i64) -> String {
    let time = if epoch >= 0 {
        UNIX_EPOCH + Duration::from_secs(epoch as u64)
    } else {
        UNIX_EPOCH
            .checked_sub(Duration::from_secs(epoch.unsigned_abs()))
            .unwrap_or(UNIX_EPOCH)
    };
    let dt: DateTime<Local> = time.into();
    dt.to_rfc3339()
}

fn build_ext_color_map(config: &AppConfig) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for rule in &config.rules {
        for ext in &rule.extensions {
            let cleaned = ext.trim().trim_start_matches('.').to_lowercase();
            if !cleaned.is_empty() {
                map.entry(cleaned)
                    .or_insert_with(|| rule.color_token.clone());
            }
        }
    }
    map
}

fn root_display_label(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| root.to_string_lossy().to_string())
}

fn should_skip_fast_dir(name_lower: &str, meta: Option<&fs::Metadata>, include_hidden: bool) -> bool {
    if !include_hidden {
        if name_lower.starts_with('.') || SKIP_DIR_NAMES.contains(&name_lower) {
            return true;
        }
        #[cfg(windows)]
        if let Some(m) = meta {
            use std::os::windows::fs::MetadataExt;
            let attrs = m.file_attributes();
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
                return true;
            }
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    false
}

fn is_hidden_or_system_file(name_lower: &str, meta: Option<&fs::Metadata>) -> bool {
    if name_lower.starts_with('.') {
        return true;
    }
    #[cfg(windows)]
    if let Some(m) = meta {
        use std::os::windows::fs::MetadataExt;
        let attrs = m.file_attributes();
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
        if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    false
}

fn is_reparse_point(meta: Option<&fs::Metadata>) -> bool {
    #[cfg(windows)]
    if let Some(m) = meta {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        return (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
    }
    #[cfg(not(windows))]
    let _ = meta;
    false
}

fn index_root_parallel(root: &Path, include_hidden: bool) -> (Vec<IndexedEntry>, bool) {
    let root_path_str = root.to_string_lossy().to_string();
    let root_label = root_display_label(root);
    let norm_root_label = normalize_for_search(&root_label);

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8);

    let mut initial_queue = VecDeque::new();
    initial_queue.push_back((root.to_path_buf(), String::new(), 0usize));

    let work = Mutex::new(WorkState {
        queue: initial_queue,
        active_workers: 0,
    });
    let condvar = Condvar::new();
    let count = AtomicUsize::new(0);
    let truncated = AtomicBool::new(false);
    let results_mutex = Mutex::new(Vec::<IndexedEntry>::new());

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let work_ref = &work;
            let cv_ref = &condvar;
            let count_ref = &count;
            let truncated_ref = &truncated;
            let results_ref = &results_mutex;
            let root_path_ref = &root_path_str;
            let root_label_ref = &root_label;
            let norm_root_label_ref = &norm_root_label;

            scope.spawn(move || {
                let mut local_entries: Vec<IndexedEntry> = Vec::with_capacity(512);
                let mut local_dirs: Vec<(PathBuf, String, usize)> = Vec::new();

                loop {
                    let next_item = {
                        let mut state = match work_ref.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        loop {
                            if truncated_ref.load(Ordering::Relaxed) {
                                cv_ref.notify_all();
                                break None;
                            }
                            if let Some(dir_task) = state.queue.pop_front() {
                                state.active_workers += 1;
                                break Some(dir_task);
                            }
                            if state.active_workers == 0 {
                                cv_ref.notify_all();
                                break None;
                            }
                            state = match cv_ref.wait(state) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                    };

                    let Some((dir_path, rel_dir, depth)) = next_item else {
                        break;
                    };

                    local_dirs.clear();
                    let rel_folder_display = if rel_dir.is_empty() {
                        root_label_ref.clone()
                    } else {
                        rel_dir.clone()
                    };
                    let norm_rel_folder = if rel_dir.is_empty() {
                        norm_root_label_ref.clone()
                    } else {
                        normalize_for_search(&rel_dir)
                    };

                    if let Ok(entries) = fs::read_dir(&dir_path) {
                        for entry in entries.flatten() {
                            if truncated_ref.load(Ordering::Relaxed) {
                                break;
                            }

                            let Ok(file_type) = entry.file_type() else {
                                continue;
                            };
                            if file_type.is_symlink() {
                                continue;
                            }

                            // On Windows, entry.metadata() reuses WIN32_FIND_DATA with zero extra syscalls
                            let meta = entry.metadata().ok();
                            if is_reparse_point(meta.as_ref()) {
                                continue;
                            }

                            let raw_name = entry.file_name();
                            let file_name = raw_name.to_string_lossy().to_string();
                            let name_lower = file_name.to_lowercase();
                            let path = entry.path();

                            if file_type.is_dir() {
                                if should_skip_fast_dir(&name_lower, meta.as_ref(), include_hidden) {
                                    continue;
                                }

                                let prev = count_ref.fetch_add(1, Ordering::Relaxed);
                                if prev >= MAX_ENTRIES_PER_ROOT {
                                    truncated_ref.store(true, Ordering::Relaxed);
                                    break;
                                }

                                let modified_epoch = meta
                                    .as_ref()
                                    .and_then(|m| m.modified().ok())
                                    .map(system_time_to_epoch)
                                    .unwrap_or(0);
                                let norm_name = normalize_for_search(&file_name);

                                local_entries.push(IndexedEntry {
                                    file_name: file_name.clone(),
                                    norm_name,
                                    extension: String::new(),
                                    full_path: path.to_string_lossy().to_string(),
                                    relative_folder: rel_folder_display.clone(),
                                    norm_folder: norm_rel_folder.clone(),
                                    root_label: root_label_ref.clone(),
                                    root_path: root_path_ref.clone(),
                                    size_bytes: 0,
                                    modified_epoch,
                                    is_dir: true,
                                    kind_group: FileKindGroup::Folders,
                                });

                                if depth < FAST_SEARCH_MAX_DEPTH {
                                    let child_rel = if rel_dir.is_empty() {
                                        file_name
                                    } else {
                                        format!("{} / {}", rel_dir, file_name)
                                    };
                                    local_dirs.push((path, child_rel, depth + 1));
                                }
                                continue;
                            }

                            if !file_type.is_file() {
                                continue;
                            }
                            if !include_hidden && is_hidden_or_system_file(&name_lower, meta.as_ref())
                            {
                                continue;
                            }
                            if is_ignored_file(&path) {
                                continue;
                            }

                            let prev = count_ref.fetch_add(1, Ordering::Relaxed);
                            if prev >= MAX_ENTRIES_PER_ROOT {
                                truncated_ref.store(true, Ordering::Relaxed);
                                break;
                            }

                            let ext = path
                                .extension()
                                .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
                                .unwrap_or_default();
                            let kind_group = FileKindGroup::from_extension(&ext);
                            let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                            let modified_epoch = meta
                                .as_ref()
                                .and_then(|m| m.modified().ok())
                                .map(system_time_to_epoch)
                                .unwrap_or(0);
                            let norm_name = normalize_for_search(&file_name);

                            local_entries.push(IndexedEntry {
                                file_name,
                                norm_name,
                                extension: ext,
                                full_path: path.to_string_lossy().to_string(),
                                relative_folder: rel_folder_display.clone(),
                                norm_folder: norm_rel_folder.clone(),
                                root_label: root_label_ref.clone(),
                                root_path: root_path_ref.clone(),
                                size_bytes,
                                modified_epoch,
                                is_dir: false,
                                kind_group,
                            });
                        }
                    }

                    if let Ok(mut state) = work_ref.lock() {
                        for dir_task in local_dirs.drain(..) {
                            state.queue.push_back(dir_task);
                        }
                        state.active_workers = state.active_workers.saturating_sub(1);
                        if !state.queue.is_empty() || state.active_workers == 0 {
                            cv_ref.notify_all();
                        }
                    }
                }

                if !local_entries.is_empty() {
                    if let Ok(mut guard) = results_ref.lock() {
                        guard.append(&mut local_entries);
                    }
                }
            });
        }
    });

    let entries = results_mutex.into_inner().unwrap_or_default();
    (entries, truncated.load(Ordering::Relaxed))
}

fn score_indexed_entry(
    entry: &IndexedEntry,
    norm_query: &str,
    tokens: &[&str],
) -> Option<u8> {
    if tokens.is_empty() {
        return Some(0);
    }

    let all_match = tokens.iter().all(|tok| {
        let bare_ext = tok.trim_start_matches('.');
        entry.norm_name.contains(tok)
            || entry.norm_folder.contains(tok)
            || (!bare_ext.is_empty()
                && !entry.extension.is_empty()
                && (entry.extension == bare_ext || entry.extension.contains(bare_ext)))
    });
    if !all_match {
        return None;
    }

    let stem = if !entry.is_dir && !entry.extension.is_empty() {
        entry
            .norm_name
            .strip_suffix(&format!(".{}", entry.extension))
            .unwrap_or(&entry.norm_name)
    } else {
        entry.norm_name.as_str()
    };

    let rank = if entry.norm_name == norm_query || stem == norm_query {
        4
    } else if entry.norm_name.starts_with(norm_query) {
        3
    } else if entry.norm_name.contains(norm_query) {
        2
    } else if tokens.iter().all(|tok| entry.norm_name.contains(tok)) {
        1
    } else {
        0
    };

    Some(rank)
}

impl SearchIndexCache {
    pub fn new() -> Self {
        Self {
            roots: Mutex::new(HashMap::new()),
        }
    }

    pub fn invalidate_root(&self, root: &Path) {
        let key = norm_dedup_key(root);
        if let Ok(mut guard) = self.roots.lock() {
            guard.remove(&key);
        }
    }

    pub fn clear_all(&self) {
        if let Ok(mut guard) = self.roots.lock() {
            guard.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search(
        &self,
        roots: &[PathBuf],
        config: &AppConfig,
        query: &str,
        kind_filter: Option<&str>,
        sort_by: Option<&str>,
        include_hidden: bool,
        force_reindex: bool,
        limit: usize,
    ) -> FastSearchResponse {
        let started = Instant::now();
        let clamped_limit = limit.clamp(1, 300);
        let norm_query = normalize_for_search(query.trim());
        let tokens: Vec<&str> = norm_query.split_whitespace().collect();
        let filter_key = kind_filter.unwrap_or("all").trim().to_lowercase();
        let sort_key = sort_by.unwrap_or("relevance").trim().to_lowercase();

        let mut seen_root_keys = HashSet::new();
        let mut valid_roots: Vec<(String, PathBuf)> = Vec::new();
        for root in roots {
            if !root.exists() || !root.is_dir() {
                continue;
            }
            let key = norm_dedup_key(root);
            if seen_root_keys.insert(key.clone()) {
                valid_roots.push((key, root.clone()));
            }
        }

        let searched_roots: Vec<String> = valid_roots
            .iter()
            .map(|(_, p)| p.to_string_lossy().to_string())
            .collect();

        if valid_roots.is_empty() {
            return FastSearchResponse {
                hits: Vec::new(),
                total_matches: 0,
                total_indexed: 0,
                elapsed_ms: started.elapsed().as_millis() as u64,
                from_cache: true,
                truncated_index: false,
                searched_roots,
            };
        }

        let ttl = Duration::from_secs(CACHE_TTL_SECS);
        let mut all_from_cache = true;
        let mut any_truncated = false;
        let mut total_indexed = 0usize;

        // Ensure every requested root has a fresh cached index without holding the lock during IO
        let mut roots_to_build: Vec<(String, PathBuf)> = Vec::new();
        {
            if let Ok(guard) = self.roots.lock() {
                for (key, path) in &valid_roots {
                    let usable = !force_reindex
                        && guard
                            .get(key)
                            .map(|c| c.include_hidden == include_hidden && c.indexed_at.elapsed() < ttl)
                            .unwrap_or(false);
                    if !usable {
                        roots_to_build.push((key.clone(), path.clone()));
                    }
                }
            }
        }

        if !roots_to_build.is_empty() {
            all_from_cache = false;
            let mut freshly_built = Vec::with_capacity(roots_to_build.len());
            for (key, path) in roots_to_build {
                let (entries, truncated) = index_root_parallel(&path, include_hidden);
                freshly_built.push((
                    key,
                    CachedRootIndex {
                        entries,
                        indexed_at: Instant::now(),
                        include_hidden,
                        truncated,
                    },
                ));
            }
            if let Ok(mut guard) = self.roots.lock() {
                for (key, cached) in freshly_built {
                    guard.insert(key, cached);
                }
            }
        }

        let ext_color_map = build_ext_color_map(config);
        struct MatchRef {
            root_key: String,
            entry_idx: usize,
            rank: u8,
            modified_epoch: i64,
            size_bytes: u64,
            is_dir: bool,
            norm_name: String,
        }

        let mut matches: Vec<MatchRef> = Vec::new();
        let mut seen_paths: HashSet<String> = HashSet::new();
        let dedup_across_roots = valid_roots.len() > 1;

        let guard = match self.roots.lock() {
            Ok(g) => g,
            Err(_) => {
                return FastSearchResponse {
                    hits: Vec::new(),
                    total_matches: 0,
                    total_indexed: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    from_cache: all_from_cache,
                    truncated_index: false,
                    searched_roots,
                };
            }
        };

        for (key, _) in &valid_roots {
            let Some(cached) = guard.get(key) else {
                continue;
            };
            if cached.truncated {
                any_truncated = true;
            }
            total_indexed += cached.entries.len();

            for (idx, entry) in cached.entries.iter().enumerate() {
                if !entry.kind_group.matches_filter(&filter_key) {
                    continue;
                }
                let Some(rank) = score_indexed_entry(entry, &norm_query, &tokens) else {
                    continue;
                };
                if dedup_across_roots && !seen_paths.insert(entry.full_path.to_lowercase()) {
                    continue;
                }
                matches.push(MatchRef {
                    root_key: key.clone(),
                    entry_idx: idx,
                    rank,
                    modified_epoch: entry.modified_epoch,
                    size_bytes: entry.size_bytes,
                    is_dir: entry.is_dir,
                    norm_name: entry.norm_name.clone(),
                });
            }
        }

        let total_matches = matches.len();

        matches.sort_by(|a, b| match sort_key.as_str() {
            "newest" => b
                .modified_epoch
                .cmp(&a.modified_epoch)
                .then_with(|| a.norm_name.cmp(&b.norm_name)),
            "largest" => b
                .size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.is_dir.cmp(&b.is_dir))
                .then_with(|| a.norm_name.cmp(&b.norm_name)),
            "name" => a.norm_name.cmp(&b.norm_name),
            _ => b
                .rank
                .cmp(&a.rank)
                .then_with(|| b.modified_epoch.cmp(&a.modified_epoch))
                .then_with(|| a.norm_name.cmp(&b.norm_name)),
        });

        let hits: Vec<FastSearchHit> = matches
            .into_iter()
            .take(clamped_limit)
            .filter_map(|m| {
                let entry = guard.get(&m.root_key)?.entries.get(m.entry_idx)?;
                let color_token = if entry.is_dir {
                    "folder".to_string()
                } else {
                    ext_color_map
                        .get(&entry.extension)
                        .cloned()
                        .unwrap_or_else(|| "other".to_string())
                };
                Some(FastSearchHit {
                    file_name: entry.file_name.clone(),
                    extension: entry.extension.clone(),
                    full_path: entry.full_path.clone(),
                    relative_folder: entry.relative_folder.clone(),
                    root_label: entry.root_label.clone(),
                    root_path: entry.root_path.clone(),
                    size_bytes: entry.size_bytes,
                    modified_at: epoch_to_rfc3339(entry.modified_epoch),
                    color_token,
                    is_dir: entry.is_dir,
                })
            })
            .collect();

        FastSearchResponse {
            hits,
            total_matches,
            total_indexed,
            elapsed_ms: started.elapsed().as_millis() as u64,
            from_cache: all_from_cache,
            truncated_index: any_truncated,
            searched_roots,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_config;
    use tempfile::tempdir;

    #[test]
    fn finds_files_across_organized_subfolders_and_monthly_nested_dirs() {
        let root = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = root.path().to_string_lossy().to_string();

        let pdf_month = root.path().join("Documentos PDF").join("2026-12");
        fs::create_dir_all(&pdf_month).unwrap();
        fs::write(pdf_month.join("Contrato_Anual.pdf"), b"pdf").unwrap();

        let img_dir = root.path().join("Imágenes");
        fs::create_dir_all(&img_dir).unwrap();
        fs::write(img_dir.join("Banner_Logo.png"), b"png").unwrap();

        let hits = search_organized_files(&cfg, "contrato", 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_name, "Contrato_Anual.pdf");
        assert_eq!(hits[0].relative_folder, "Documentos PDF / 2026-12");
        assert_eq!(hits[0].color_token, "pdf");

        let all_hits = search_organized_files(&cfg, "", 20);
        assert_eq!(all_hits.len(), 2);
    }

    #[test]
    fn matches_spanish_accents_and_multi_token_queries() {
        let root = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = root.path().to_string_lossy().to_string();

        let dir = root.path().join("Diseño y CAD");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Coveñas_Plano.dxf"), b"dxf").unwrap();

        let hits = search_organized_files(&cfg, "diseno covenas", 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_name, "Coveñas_Plano.dxf");
    }

    #[test]
    fn ignores_temp_files_and_skips_heavy_dirs() {
        let root = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = root.path().to_string_lossy().to_string();

        let nm = root.path().join("node_modules").join("pkg");
        fs::create_dir_all(&nm).unwrap();
        fs::write(nm.join("reporte.js"), b"js").unwrap();

        fs::write(root.path().join("reporte.pdf.crdownload"), b"tmp").unwrap();

        let real_dir = root.path().join("Documentos PDF");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("reporte.pdf"), b"pdf").unwrap();

        let hits = search_organized_files(&cfg, "reporte", 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_name, "reporte.pdf");
    }

    #[test]
    fn ranks_filename_prefix_above_folder_only_match() {
        let root = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = root.path().to_string_lossy().to_string();

        let folder = root.path().join("Facturas");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("otro_documento.pdf"), b"a").unwrap();
        fs::write(folder.join("factura_enero.pdf"), b"b").unwrap();

        let hits = search_organized_files(&cfg, "factura", 20);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].file_name, "factura_enero.pdf");
    }

    #[test]
    fn fast_search_indexes_custom_root_and_hits_ram_cache() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new();

        let sub = root.path().join("Proyectos").join("2026");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("Presupuesto_Final.xlsx"), b"xlsx-bytes").unwrap();
        fs::write(sub.join("Plano_Planta.pdf"), b"pdf-bytes").unwrap();

        let roots = vec![root.path().to_path_buf()];
        let first = cache.search(&roots, &cfg, "presupuesto", None, None, false, false, 50);
        assert!(!first.from_cache);
        assert_eq!(first.total_matches, 1);
        assert_eq!(first.hits[0].file_name, "Presupuesto_Final.xlsx");
        assert_eq!(first.hits[0].color_token, "sheet");

        let second = cache.search(&roots, &cfg, "plano", None, None, false, false, 50);
        assert!(second.from_cache);
        assert_eq!(second.total_matches, 1);
        assert_eq!(second.hits[0].file_name, "Plano_Planta.pdf");
        assert_eq!(second.hits[0].color_token, "pdf");
    }

    #[test]
    fn fast_search_force_reindex_picks_up_new_files() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new();

        fs::write(root.path().join("uno.txt"), b"1").unwrap();
        let roots = vec![root.path().to_path_buf()];
        let first = cache.search(&roots, &cfg, "dos", None, None, false, false, 50);
        assert_eq!(first.total_matches, 0);

        fs::write(root.path().join("dos.txt"), b"2").unwrap();
        let cached = cache.search(&roots, &cfg, "dos", None, None, false, false, 50);
        assert!(cached.from_cache);
        assert_eq!(cached.total_matches, 0);

        let refreshed = cache.search(&roots, &cfg, "dos", None, None, false, true, 50);
        assert!(!refreshed.from_cache);
        assert_eq!(refreshed.total_matches, 1);
        assert_eq!(refreshed.hits[0].file_name, "dos.txt");
    }

    #[test]
    fn fast_search_filters_by_kind_and_sorts_results() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new();

        fs::create_dir_all(root.path().join("CarpetaAlpha")).unwrap();
        fs::write(root.path().join("pequeno.pdf"), b"a").unwrap();
        fs::write(root.path().join("grande.pdf"), vec![b'x'; 2048]).unwrap();
        fs::write(root.path().join("foto.png"), b"img").unwrap();

        let roots = vec![root.path().to_path_buf()];

        let docs = cache.search(
            &roots,
            &cfg,
            "",
            Some("documents"),
            Some("largest"),
            false,
            false,
            50,
        );
        assert_eq!(docs.total_matches, 2);
        assert_eq!(docs.hits[0].file_name, "grande.pdf");
        assert_eq!(docs.hits[1].file_name, "pequeno.pdf");

        let images = cache.search(&roots, &cfg, "", Some("images"), None, false, false, 50);
        assert_eq!(images.total_matches, 1);
        assert_eq!(images.hits[0].file_name, "foto.png");

        let folders = cache.search(&roots, &cfg, "", Some("folders"), None, false, false, 50);
        assert_eq!(folders.total_matches, 1);
        assert!(folders.hits[0].is_dir);
        assert_eq!(folders.hits[0].file_name, "CarpetaAlpha");
        assert_eq!(folders.hits[0].color_token, "folder");

        let by_name = cache.search(&roots, &cfg, "", Some("all"), Some("name"), false, false, 50);
        assert_eq!(by_name.hits[0].file_name, "CarpetaAlpha");
        assert_eq!(by_name.hits[1].file_name, "foto.png");
    }

    #[test]
    fn fast_search_multi_root_dotted_ext_and_spanish_accents() {
        let root_a = tempdir().unwrap();
        let root_b = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new();

        let nested_a = root_a.path().join("Diseño");
        fs::create_dir_all(&nested_a).unwrap();
        fs::write(nested_a.join("Coveñas_Informe.pdf"), b"a").unwrap();

        let nested_b = root_b.path().join("Facturación");
        fs::create_dir_all(&nested_b).unwrap();
        fs::write(nested_b.join("Factura_Marzo.pdf"), b"b").unwrap();

        let roots = vec![root_a.path().to_path_buf(), root_b.path().to_path_buf()];
        let res = cache.search(&roots, &cfg, "diseno .pdf", None, None, false, false, 50);
        assert_eq!(res.total_matches, 1);
        assert_eq!(res.hits[0].file_name, "Coveñas_Informe.pdf");

        let all_pdfs = cache.search(&roots, &cfg, ".pdf", None, None, false, false, 50);
        assert_eq!(all_pdfs.total_matches, 2);
    }
}
