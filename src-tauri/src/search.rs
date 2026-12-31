use crate::classifier::is_ignored_file;
use crate::models::{
    AppConfig, FastSearchHit, FastSearchResponse, OrganizedFileHit, SearchIndexProgress,
    SystemDriveInfo,
};
use chrono::{DateTime, Local};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ALWAYS_SKIP_DIR_NAMES: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "$windows.~bt",
    "$windows.~ws",
    "config.msi",
    "winsxs",
];

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "__pycache__",
    "$recycle.bin",
    "system volume information",
    "winsxs",
    "msocache",
    "$windows.~bt",
    "$windows.~ws",
    "config.msi",
    "perflogs",
];

const FAST_TEMP_EXTENSIONS: &[&str] = &[
    "crdownload",
    "part",
    "tmp",
    "opdownload",
    "download",
    "filepart",
    "!qb",
    "partial",
];

const DRIVE_ROOT_OS_SKIP_DIRS: &[&str] = &[
    "windows",
    "windows.old",
    "programdata",
    "perflogs",
    "recovery",
    "msocache",
    "config.msi",
    "documents and settings",
    "$recycle.bin",
    "system volume information",
    "$windows.~bt",
    "$windows.~ws",
];

const WATCH_DIR_MAX_DEPTH: usize = 4;
const CUSTOM_DIR_MAX_DEPTH: usize = 1;
const CACHE_SOFT_TTL_SECS: u64 = 1800;
const MAX_ENTRIES_PER_ROOT: usize = 1_500_000;
const FAST_SEARCH_MAX_DEPTH: usize = 32;
const MAX_CACHED_ROOTS: usize = 6;
const MAX_TOTAL_CACHED_ENTRIES: usize = 2_500_000;
const PARALLEL_QUERY_THRESHOLD: usize = 25_000;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 180;

const SNAPSHOT_FILE_NAME: &str = "search_index_v1.bin";
const SNAPSHOT_MAGIC: &[u8; 8] = b"ARCHIDX1";
const SNAPSHOT_VERSION: u32 = 1;
const MAX_SNAPSHOT_STR_LEN: usize = 64 * 1024;
const MAX_SNAPSHOT_ROOTS: usize = 64;
const MAX_SNAPSHOT_ITEMS_PER_ROOT: usize = MAX_ENTRIES_PER_ROOT * 2;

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

fn parse_windows_drive_letter(raw: &str) -> Option<char> {
    let bytes = raw.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Some((bytes[0] as char).to_ascii_uppercase());
    }
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &raw[2..];
        if rest.chars().all(|c| c == '\\' || c == '/') {
            return Some((bytes[0] as char).to_ascii_uppercase());
        }
    }
    None
}

pub fn normalize_root_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed).trim();
    if stripped.is_empty() {
        return None;
    }
    if let Some(letter) = parse_windows_drive_letter(stripped) {
        return Some(PathBuf::from(format!("{}:\\", letter)));
    }
    let cleaned = stripped.trim_end_matches(['\\', '/']);
    if cleaned.is_empty() {
        return Some(PathBuf::from(stripped));
    }
    Some(PathBuf::from(cleaned))
}

fn is_same_or_descendant(candidate_key: &str, root_key: &str) -> bool {
    if candidate_key == root_key {
        return true;
    }
    if root_key.ends_with('\\') || root_key.ends_with('/') {
        candidate_key.starts_with(root_key)
    } else {
        candidate_key
            .strip_prefix(root_key)
            .map(|rest| rest.starts_with('\\') || rest.starts_with('/'))
            .unwrap_or(false)
    }
}

fn join_dir_and_name(dir_path: &str, file_name: &str) -> String {
    if dir_path.ends_with('\\') || dir_path.ends_with('/') {
        format!("{}{}", dir_path, file_name)
    } else {
        #[cfg(windows)]
        {
            format!("{}\\{}", dir_path, file_name)
        }
        #[cfg(not(windows))]
        {
            format!("{}/{}", dir_path, file_name)
        }
    }
}

fn extract_ext_lower(name_lower: &str) -> &str {
    match name_lower.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name_lower.len() => &name_lower[idx + 1..],
        _ => "",
    }
}

fn is_ignored_fast_file(name_lower: &str, ext_lower: &str) -> bool {
    if matches!(name_lower, "desktop.ini" | "thumbs.db")
        || name_lower.starts_with("~$")
        || name_lower.starts_with("unconfirmed ")
    {
        return true;
    }
    !ext_lower.is_empty() && FAST_TEMP_EXTENSIONS.contains(&ext_lower)
}

fn is_symlink_or_junction(file_type: &fs::FileType) -> bool {
    if file_type.is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        return file_type.is_symlink_dir() || file_type.is_symlink_file();
    }
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
pub fn list_system_drives() -> Vec<SystemDriveInfo> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
        fn GetVolumeInformationW(
            lpRootPathName: *const u16,
            lpVolumeNameBuffer: *mut u16,
            nVolumeNameSize: u32,
            lpVolumeSerialNumber: *mut u32,
            lpMaximumComponentLength: *mut u32,
            lpFileSystemFlags: *mut u32,
            lpFileSystemNameBuffer: *mut u16,
            nFileSystemNameSize: u32,
        ) -> i32;
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }

    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for idx in 0..26u32 {
        if (mask & (1 << idx)) == 0 {
            continue;
        }
        let letter_char = (b'A' + idx as u8) as char;
        let path_str = format!("{}:\\", letter_char);
        let wide_root: Vec<u16> = OsString::from(&path_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let dtype = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        let (drive_type, sort_order) = match dtype {
            DRIVE_FIXED => ("fixed", 0u8),
            DRIVE_REMOVABLE => ("removable", 1u8),
            DRIVE_REMOTE => ("network", 2u8),
            _ => continue,
        };

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        } != 0;

        if !space_ok {
            if drive_type == "removable" {
                continue;
            }
            total_bytes = 0;
            total_free = 0;
        } else if drive_type == "removable" && total_bytes == 0 {
            continue;
        }

        let mut label_buf = [0u16; 260];
        let mut serial: u32 = 0;
        let mut max_comp: u32 = 0;
        let mut fs_flags: u32 = 0;
        let vol_ok = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                label_buf.as_mut_ptr(),
                label_buf.len() as u32,
                &mut serial,
                &mut max_comp,
                &mut fs_flags,
                std::ptr::null_mut(),
                0,
            )
        } != 0;

        let label = if vol_ok {
            let len = label_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(label_buf.len());
            OsString::from_wide(&label_buf[..len])
                .to_string_lossy()
                .trim()
                .to_string()
        } else {
            String::new()
        };

        let display_name = if label.is_empty() {
            format!("Disco {}:", letter_char)
        } else {
            format!("Disco {}: ({})", letter_char, label)
        };

        drives.push((
            sort_order,
            SystemDriveInfo {
                path: path_str,
                letter: letter_char.to_string(),
                label,
                display_name,
                drive_type: drive_type.to_string(),
                total_bytes,
                free_bytes: total_free,
            },
        ));
    }

    drives.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.letter.cmp(&b.1.letter)));
    drives.into_iter().map(|(_, info)| info).collect()
}

#[cfg(not(windows))]
pub fn list_system_drives() -> Vec<SystemDriveInfo> {
    Vec::new()
}

fn should_skip_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return true;
    };
    if ALWAYS_SKIP_DIR_NAMES.contains(&name.as_str())
        || name.starts_with('.')
        || SKIP_DIR_NAMES.contains(&name.as_str())
    {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = fs::metadata(path) {
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            if (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0 {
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
        let root_name = root_display_label(root);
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
    let raw = path.to_string_lossy();
    let stripped = raw.trim().strip_prefix(r"\\?\").unwrap_or(raw.trim());
    if let Some(letter) = parse_windows_drive_letter(stripped) {
        return format!("{}:\\", letter.to_ascii_lowercase());
    }
    stripped.trim_end_matches(['\\', '/']).to_lowercase()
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

        if is_symlink_or_junction(&file_type) {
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

    if let Some(watch_root) = normalize_root_path(&config.watch_dir) {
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
    }

    for custom_dir in &config.recent_custom_dirs {
        let Some(custom_root) = normalize_root_path(custom_dir) else {
            continue;
        };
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
// Multi-threaded RAM-indexed full-drive & folder search engine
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

    fn to_u8(self) -> u8 {
        match self {
            Self::Documents => 0,
            Self::Images => 1,
            Self::Videos => 2,
            Self::Audio => 3,
            Self::Archives => 4,
            Self::Installers => 5,
            Self::Folders => 6,
            Self::Other => 7,
        }
    }

    fn from_u8(val: u8) -> Self {
        match val {
            0 => Self::Documents,
            1 => Self::Images,
            2 => Self::Videos,
            3 => Self::Audio,
            4 => Self::Archives,
            5 => Self::Installers,
            6 => Self::Folders,
            _ => Self::Other,
        }
    }
}

struct IndexedDir {
    full_dir_path: Box<str>,
    relative_folder: Box<str>,
    norm_folder: Box<str>,
}

struct IndexedEntry {
    file_name: Box<str>,
    norm_name: Box<str>,
    extension: Box<str>,
    dir_id: u32,
    size_bytes: u64,
    modified_epoch: i64,
    is_dir: bool,
    kind_group: FileKindGroup,
}

struct CachedRootIndex {
    root_path: String,
    root_label: String,
    dirs: Vec<IndexedDir>,
    entries: Vec<IndexedEntry>,
    folders_indexed: usize,
    indexed_at: Instant,
    last_used: Instant,
    include_hidden: bool,
    truncated: bool,
}

struct MergedIndexBuffers {
    dirs: Vec<IndexedDir>,
    entries: Vec<IndexedEntry>,
}

struct WorkState {
    queue: VecDeque<(PathBuf, String, usize)>,
    active_workers: usize,
}

struct CacheInner {
    roots: Mutex<HashMap<String, CachedRootIndex>>,
    in_flight: Mutex<HashMap<String, Arc<(Mutex<bool>, Condvar)>>>,
    disk_path: Option<PathBuf>,
    save_lock: Mutex<()>,
}

struct FlightGuard {
    inner: Arc<CacheInner>,
    key: String,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inner.in_flight.lock() {
            guard.remove(&self.key);
        }
        let (lock, cv) = &*self.gate;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cv.notify_all();
        }
    }
}

enum FlightAction {
    Wait(Arc<(Mutex<bool>, Condvar)>),
    Run(FlightGuard),
}

fn acquire_flight(inner: &Arc<CacheInner>, flight_key: &str) -> Option<FlightAction> {
    let mut flights = inner.in_flight.lock().ok()?;
    if let Some(existing) = flights.get(flight_key) {
        Some(FlightAction::Wait(Arc::clone(existing)))
    } else {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        flights.insert(flight_key.to_string(), Arc::clone(&gate));
        Some(FlightAction::Run(FlightGuard {
            inner: Arc::clone(inner),
            key: flight_key.to_string(),
            gate,
        }))
    }
}

fn is_in_flight(inner: &CacheInner, flight_key: &str) -> bool {
    inner
        .in_flight
        .lock()
        .map(|flights| flights.contains_key(flight_key))
        .unwrap_or(false)
}

pub struct SearchIndexCache {
    inner: Arc<CacheInner>,
}

impl Default for SearchIndexCache {
    fn default() -> Self {
        Self::new()
    }
}

fn write_u8<W: Write>(w: &mut W, val: u8) -> io::Result<()> {
    w.write_all(&[val])
}

fn write_u32<W: Write>(w: &mut W, val: u32) -> io::Result<()> {
    w.write_all(&val.to_le_bytes())
}

fn write_u64<W: Write>(w: &mut W, val: u64) -> io::Result<()> {
    w.write_all(&val.to_le_bytes())
}

fn write_i64<W: Write>(w: &mut W, val: i64) -> io::Result<()> {
    w.write_all(&val.to_le_bytes())
}

fn write_str<W: Write>(w: &mut W, s: &str) -> io::Result<()> {
    let bytes = s.as_bytes();
    if bytes.len() > MAX_SNAPSHOT_STR_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Snapshot string exceeds maximum allowed length",
        ));
    }
    write_u32(w, bytes.len() as u32)?;
    w.write_all(bytes)
}

fn read_u8<R: Read>(r: &mut R) -> io::Result<u8> {
    let mut buf = [0u8; 1];
    r.read_exact(&mut buf)?;
    Ok(buf[0])
}

fn read_u32<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_u64<R: Read>(r: &mut R) -> io::Result<u64> {
    let mut buf = [0u8; 8];
    r.read_exact(&mut buf)?;
    Ok(u64::from_le_bytes(buf))
}

fn read_i64<R: Read>(r: &mut R) -> io::Result<i64> {
    let mut buf = [0u8; 8];
    r.read_exact(&mut buf)?;
    Ok(i64::from_le_bytes(buf))
}

fn read_str<R: Read>(r: &mut R) -> io::Result<String> {
    let len = read_u32(r)? as usize;
    if len > MAX_SNAPSHOT_STR_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Snapshot string exceeds sanity cap",
        ));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn temp_snapshot_path(disk_path: &Path) -> PathBuf {
    let mut os = disk_path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

fn save_snapshot_to_disk(inner: &CacheInner) -> io::Result<()> {
    let Some(disk_path) = inner.disk_path.as_deref() else {
        return Ok(());
    };

    let _save_guard = inner
        .save_lock
        .lock()
        .map_err(|_| io::Error::other("snapshot save lock poisoned"))?;

    if let Some(parent) = disk_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_snapshot_path(disk_path);
    let write_res: io::Result<()> = (|| {
        let file = fs::File::create(&tmp_path)?;
        let mut w = BufWriter::with_capacity(64 * 1024, file);
        let now_unix = system_time_to_epoch(SystemTime::now()).max(0) as u64;

        let roots_guard = inner
            .roots
            .lock()
            .map_err(|_| io::Error::other("search roots lock poisoned"))?;

        w.write_all(SNAPSHOT_MAGIC)?;
        write_u32(&mut w, SNAPSHOT_VERSION)?;
        write_u32(&mut w, roots_guard.len() as u32)?;

        for (root_key, cached) in roots_guard.iter() {
            let saved_unix_secs = now_unix.saturating_sub(cached.indexed_at.elapsed().as_secs());
            write_str(&mut w, root_key)?;
            write_str(&mut w, &cached.root_path)?;
            write_str(&mut w, &cached.root_label)?;
            write_u8(&mut w, u8::from(cached.include_hidden))?;
            write_u8(&mut w, u8::from(cached.truncated))?;
            write_u64(&mut w, cached.folders_indexed as u64)?;
            write_u64(&mut w, saved_unix_secs)?;

            write_u32(&mut w, cached.dirs.len() as u32)?;
            for dir in &cached.dirs {
                write_str(&mut w, &dir.full_dir_path)?;
                write_str(&mut w, &dir.relative_folder)?;
                write_str(&mut w, &dir.norm_folder)?;
            }

            write_u32(&mut w, cached.entries.len() as u32)?;
            for entry in &cached.entries {
                write_str(&mut w, &entry.file_name)?;
                write_str(&mut w, &entry.norm_name)?;
                write_str(&mut w, &entry.extension)?;
                write_u32(&mut w, entry.dir_id)?;
                write_u64(&mut w, entry.size_bytes)?;
                write_i64(&mut w, entry.modified_epoch)?;
                write_u8(&mut w, u8::from(entry.is_dir))?;
                write_u8(&mut w, entry.kind_group.to_u8())?;
            }
        }

        drop(roots_guard);
        w.flush()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(rename_err) = fs::rename(&tmp_path, disk_path) {
        #[cfg(windows)]
        if disk_path.exists() {
            let _ = fs::remove_file(disk_path);
            fs::rename(&tmp_path, disk_path)?;
            return Ok(());
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(rename_err);
    }

    Ok(())
}

fn save_snapshot_background(inner: Arc<CacheInner>) {
    if inner.disk_path.is_none() {
        return;
    }
    std::thread::spawn(move || {
        let _ = save_snapshot_to_disk(&inner);
    });
}

fn load_snapshot_from_disk(inner: &CacheInner) -> io::Result<usize> {
    let Some(disk_path) = inner.disk_path.as_deref() else {
        return Ok(0);
    };
    if !disk_path.exists() {
        return Ok(0);
    }

    let file = fs::File::open(disk_path)?;
    let mut r = BufReader::with_capacity(64 * 1024, file);

    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)?;
    if &magic != SNAPSHOT_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid search index snapshot magic",
        ));
    }
    let version = read_u32(&mut r)?;
    if version != SNAPSHOT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported search index snapshot version",
        ));
    }

    let root_count = read_u32(&mut r)? as usize;
    if root_count > MAX_SNAPSHOT_ROOTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Snapshot root count exceeds sanity cap",
        ));
    }

    let now_unix = system_time_to_epoch(SystemTime::now()).max(0) as u64;
    let now_instant = Instant::now();
    let mut loaded_roots: Vec<(String, CachedRootIndex)> = Vec::with_capacity(root_count);

    for _ in 0..root_count {
        let root_key = read_str(&mut r)?;
        let root_path = read_str(&mut r)?;
        let root_label = read_str(&mut r)?;
        let include_hidden = read_u8(&mut r)? != 0;
        let truncated = read_u8(&mut r)? != 0;
        let folders_indexed = read_u64(&mut r)? as usize;
        let saved_unix_secs = read_u64(&mut r)?;

        let dirs_len = read_u32(&mut r)? as usize;
        if dirs_len > MAX_SNAPSHOT_ITEMS_PER_ROOT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Snapshot dir count exceeds sanity cap",
            ));
        }
        let mut dirs = Vec::with_capacity(dirs_len);
        for _ in 0..dirs_len {
            dirs.push(IndexedDir {
                full_dir_path: read_str(&mut r)?.into_boxed_str(),
                relative_folder: read_str(&mut r)?.into_boxed_str(),
                norm_folder: read_str(&mut r)?.into_boxed_str(),
            });
        }

        let entries_len = read_u32(&mut r)? as usize;
        if entries_len > MAX_SNAPSHOT_ITEMS_PER_ROOT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Snapshot entry count exceeds sanity cap",
            ));
        }
        let mut entries = Vec::with_capacity(entries_len);
        for _ in 0..entries_len {
            let file_name = read_str(&mut r)?.into_boxed_str();
            let norm_name = read_str(&mut r)?.into_boxed_str();
            let extension = read_str(&mut r)?.into_boxed_str();
            let dir_id = read_u32(&mut r)?;
            let size_bytes = read_u64(&mut r)?;
            let modified_epoch = read_i64(&mut r)?;
            let is_dir = read_u8(&mut r)? != 0;
            let kind_group = FileKindGroup::from_u8(read_u8(&mut r)?);
            entries.push(IndexedEntry {
                file_name,
                norm_name,
                extension,
                dir_id,
                size_bytes,
                modified_epoch,
                is_dir,
                kind_group,
            });
        }

        let age = Duration::from_secs(now_unix.saturating_sub(saved_unix_secs));
        let indexed_at = now_instant.checked_sub(age).unwrap_or(now_instant);

        loaded_roots.push((
            root_key,
            CachedRootIndex {
                root_path,
                root_label,
                dirs,
                entries,
                folders_indexed,
                indexed_at,
                last_used: now_instant,
                include_hidden,
                truncated,
            },
        ));
    }

    let mut inserted = 0usize;
    if let Ok(mut guard) = inner.roots.lock() {
        for (key, cached) in loaded_roots {
            if !guard.contains_key(&key) {
                guard.insert(key, cached);
                inserted += 1;
            }
        }
        let empty = HashSet::new();
        evict_lru_roots(&mut guard, &empty);
    }

    Ok(inserted)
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
    let raw = root.to_string_lossy();
    let stripped = raw.trim().strip_prefix(r"\\?\").unwrap_or(raw.trim());
    if let Some(letter) = parse_windows_drive_letter(stripped) {
        return format!("Disco {}:", letter);
    }
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| stripped.to_string())
}

fn should_skip_fast_dir(
    name_lower: &str,
    meta: Option<&fs::Metadata>,
    include_hidden: bool,
) -> bool {
    if ALWAYS_SKIP_DIR_NAMES.contains(&name_lower) {
        return true;
    }
    if !include_hidden {
        if name_lower.starts_with('.') || SKIP_DIR_NAMES.contains(&name_lower) {
            return true;
        }
        #[cfg(windows)]
        if let Some(m) = meta {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            if (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0 {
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
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    false
}

fn index_root_parallel(
    root: &Path,
    include_hidden: bool,
    workers_per_root: usize,
    on_progress: Option<&(dyn Fn(SearchIndexProgress) + Sync)>,
) -> (Vec<IndexedDir>, Vec<IndexedEntry>, usize, bool) {
    let started = Instant::now();
    let root_path_str = root.to_string_lossy().to_string();
    let root_label = root_display_label(root);
    let norm_root_label = normalize_for_search(&root_label);
    let is_drive_root = parse_windows_drive_letter(&root_path_str).is_some();

    let worker_count = workers_per_root.clamp(2, 8);

    let mut initial_queue = VecDeque::new();
    initial_queue.push_back((root.to_path_buf(), String::new(), 0usize));

    let work = Mutex::new(WorkState {
        queue: initial_queue,
        active_workers: 0,
    });
    let condvar = Condvar::new();
    let count = AtomicUsize::new(0);
    let dirs_scanned = AtomicUsize::new(0);
    let last_progress_ms = AtomicU64::new(0);
    let truncated = AtomicBool::new(false);
    let merged_mutex = Mutex::new(MergedIndexBuffers {
        dirs: Vec::new(),
        entries: Vec::new(),
    });

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let work_ref = &work;
            let cv_ref = &condvar;
            let count_ref = &count;
            let dirs_scanned_ref = &dirs_scanned;
            let last_progress_ref = &last_progress_ms;
            let truncated_ref = &truncated;
            let merged_ref = &merged_mutex;
            let root_path_ref = &root_path_str;
            let root_label_ref = &root_label;
            let norm_root_label_ref = &norm_root_label;

            scope.spawn(move || {
                let mut local_dirs_meta: Vec<IndexedDir> = Vec::with_capacity(64);
                let mut local_entries: Vec<IndexedEntry> = Vec::with_capacity(512);
                let mut local_dirs_queue: Vec<(PathBuf, String, usize)> = Vec::new();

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

                    local_dirs_queue.clear();
                    let scanned_now = dirs_scanned_ref.fetch_add(1, Ordering::Relaxed) + 1;

                    if let Some(cb) = on_progress {
                        let now_ms = started.elapsed().as_millis() as u64;
                        let prev_ms = last_progress_ref.load(Ordering::Relaxed);
                        if now_ms.saturating_sub(prev_ms) >= PROGRESS_EMIT_INTERVAL_MS
                            && last_progress_ref
                                .compare_exchange(
                                    prev_ms,
                                    now_ms,
                                    Ordering::Relaxed,
                                    Ordering::Relaxed,
                                )
                                .is_ok()
                        {
                            let current_folder = if rel_dir.is_empty() {
                                root_label_ref.clone()
                            } else {
                                rel_dir.clone()
                            };
                            cb(SearchIndexProgress {
                                root: root_path_ref.clone(),
                                root_label: root_label_ref.clone(),
                                dirs_scanned: scanned_now,
                                entries_indexed: count_ref
                                    .load(Ordering::Relaxed)
                                    .min(MAX_ENTRIES_PER_ROOT),
                                current_folder,
                                done: false,
                            });
                        }
                    }

                    if let Ok(entries) = fs::read_dir(&dir_path) {
                        let full_dir_path = dir_path.to_string_lossy().to_string();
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

                        let local_dir_id = local_dirs_meta.len() as u32;
                        let mut pushed_dir_meta = false;

                        for entry in entries.flatten() {
                            if truncated_ref.load(Ordering::Relaxed) {
                                break;
                            }

                            let Ok(file_type) = entry.file_type() else {
                                continue;
                            };
                            if is_symlink_or_junction(&file_type) {
                                continue;
                            }

                            // On Windows, entry.metadata() reuses WIN32_FIND_DATA with zero extra syscalls
                            let meta = entry.metadata().ok();

                            let raw_name = entry.file_name();
                            let file_name = raw_name.to_string_lossy().to_string();
                            let name_lower = file_name.to_lowercase();

                            if file_type.is_dir() {
                                if depth == 0
                                    && is_drive_root
                                    && !include_hidden
                                    && DRIVE_ROOT_OS_SKIP_DIRS.contains(&name_lower.as_str())
                                {
                                    continue;
                                }
                                if should_skip_fast_dir(
                                    &name_lower,
                                    meta.as_ref(),
                                    include_hidden,
                                ) {
                                    continue;
                                }

                                let prev = count_ref.fetch_add(1, Ordering::Relaxed);
                                if prev >= MAX_ENTRIES_PER_ROOT {
                                    truncated_ref.store(true, Ordering::Relaxed);
                                    break;
                                }

                                if !pushed_dir_meta {
                                    local_dirs_meta.push(IndexedDir {
                                        full_dir_path: full_dir_path.clone().into_boxed_str(),
                                        relative_folder: rel_folder_display.clone().into_boxed_str(),
                                        norm_folder: norm_rel_folder.clone().into_boxed_str(),
                                    });
                                    pushed_dir_meta = true;
                                }

                                let modified_epoch = meta
                                    .as_ref()
                                    .and_then(|m| m.modified().ok())
                                    .map(system_time_to_epoch)
                                    .unwrap_or(0);
                                let norm_name = normalize_for_search(&file_name);

                                local_entries.push(IndexedEntry {
                                    file_name: file_name.clone().into_boxed_str(),
                                    norm_name: norm_name.into_boxed_str(),
                                    extension: Box::from(""),
                                    dir_id: local_dir_id,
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
                                    local_dirs_queue.push((entry.path(), child_rel, depth + 1));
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

                            let ext_lower = extract_ext_lower(&name_lower);
                            if is_ignored_fast_file(&name_lower, ext_lower) {
                                continue;
                            }

                            let prev = count_ref.fetch_add(1, Ordering::Relaxed);
                            if prev >= MAX_ENTRIES_PER_ROOT {
                                truncated_ref.store(true, Ordering::Relaxed);
                                break;
                            }

                            if !pushed_dir_meta {
                                local_dirs_meta.push(IndexedDir {
                                    full_dir_path: full_dir_path.clone().into_boxed_str(),
                                    relative_folder: rel_folder_display.clone().into_boxed_str(),
                                    norm_folder: norm_rel_folder.clone().into_boxed_str(),
                                });
                                pushed_dir_meta = true;
                            }

                            let kind_group = FileKindGroup::from_extension(ext_lower);
                            let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                            let modified_epoch = meta
                                .as_ref()
                                .and_then(|m| m.modified().ok())
                                .map(system_time_to_epoch)
                                .unwrap_or(0);
                            let norm_name = normalize_for_search(&file_name);

                            local_entries.push(IndexedEntry {
                                file_name: file_name.into_boxed_str(),
                                norm_name: norm_name.into_boxed_str(),
                                extension: Box::from(ext_lower),
                                dir_id: local_dir_id,
                                size_bytes,
                                modified_epoch,
                                is_dir: false,
                                kind_group,
                            });
                        }
                    }

                    if let Ok(mut state) = work_ref.lock() {
                        for dir_task in local_dirs_queue.drain(..) {
                            state.queue.push_back(dir_task);
                        }
                        state.active_workers = state.active_workers.saturating_sub(1);
                        if !state.queue.is_empty() || state.active_workers == 0 {
                            cv_ref.notify_all();
                        }
                    }
                }

                if !local_entries.is_empty() || !local_dirs_meta.is_empty() {
                    if let Ok(mut merged) = merged_ref.lock() {
                        let dir_offset = merged.dirs.len() as u32;
                        merged.dirs.append(&mut local_dirs_meta);
                        for entry in &mut local_entries {
                            entry.dir_id += dir_offset;
                        }
                        merged.entries.append(&mut local_entries);
                    }
                }
            });
        }
    });

    let buffers = merged_mutex.into_inner().unwrap_or(MergedIndexBuffers {
        dirs: Vec::new(),
        entries: Vec::new(),
    });
    let total_dirs = dirs_scanned.load(Ordering::Relaxed);
    let was_truncated = truncated.load(Ordering::Relaxed);

    if let Some(cb) = on_progress {
        cb(SearchIndexProgress {
            root: root_path_str,
            root_label: root_label.clone(),
            dirs_scanned: total_dirs,
            entries_indexed: buffers.entries.len(),
            current_folder: root_label,
            done: true,
        });
    }

    (buffers.dirs, buffers.entries, total_dirs, was_truncated)
}

fn score_indexed_entry(
    entry: &IndexedEntry,
    norm_folder: &str,
    norm_query: &str,
    tokens: &[&str],
) -> Option<u8> {
    if tokens.is_empty() {
        return Some(0);
    }

    let name = entry.norm_name.as_ref();
    let ext = entry.extension.as_ref();

    let all_match = tokens.iter().all(|tok| {
        let bare_ext = tok.trim_start_matches('.');
        name.contains(tok)
            || norm_folder.contains(tok)
            || (!bare_ext.is_empty()
                && !ext.is_empty()
                && (ext == bare_ext || ext.contains(bare_ext)))
    });
    if !all_match {
        return None;
    }

    let stem = if !entry.is_dir && !ext.is_empty() {
        name.strip_suffix(ext)
            .and_then(|s| s.strip_suffix('.'))
            .unwrap_or(name)
    } else {
        name
    };

    let rank = if name == norm_query || stem == norm_query {
        5
    } else if name.starts_with(norm_query) {
        4
    } else if name.contains(norm_query) {
        3
    } else if tokens.iter().all(|tok| {
        let bare_ext = tok.trim_start_matches('.');
        name.contains(tok)
            || (!bare_ext.is_empty()
                && !ext.is_empty()
                && (ext == bare_ext || ext.contains(bare_ext)))
    }) {
        2
    } else if tokens.iter().any(|tok| name.contains(tok)) {
        1
    } else {
        0
    };

    Some(rank)
}

#[derive(Clone, Copy)]
struct MatchRef {
    root_idx: usize,
    entry_idx: usize,
    rank: u8,
    modified_epoch: i64,
    size_bytes: u64,
    is_dir: bool,
}

fn scan_cached_root_matches(
    root_idx: usize,
    cached: &CachedRootIndex,
    filter_key: &str,
    norm_query: &str,
    tokens: &[&str],
) -> Vec<MatchRef> {
    let entries = &cached.entries;
    let dirs = &cached.dirs;

    if entries.len() <= PARALLEL_QUERY_THRESHOLD {
        let mut out = Vec::new();
        for (idx, entry) in entries.iter().enumerate() {
            if !entry.kind_group.matches_filter(filter_key) {
                continue;
            }
            let norm_folder = dirs
                .get(entry.dir_id as usize)
                .map(|d| d.norm_folder.as_ref())
                .unwrap_or("");
            let Some(rank) = score_indexed_entry(entry, norm_folder, norm_query, tokens) else {
                continue;
            };
            out.push(MatchRef {
                root_idx,
                entry_idx: idx,
                rank,
                modified_epoch: entry.modified_epoch,
                size_bytes: entry.size_bytes,
                is_dir: entry.is_dir,
            });
        }
        return out;
    }

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let chunk_size = entries.len().div_ceil(worker_count);
    let out_mutex = Mutex::new(Vec::<MatchRef>::new());

    std::thread::scope(|scope| {
        for (chunk_idx, slice) in entries.chunks(chunk_size).enumerate() {
            let base = chunk_idx * chunk_size;
            let out_ref = &out_mutex;
            scope.spawn(move || {
                let mut local = Vec::new();
                for (offset, entry) in slice.iter().enumerate() {
                    if !entry.kind_group.matches_filter(filter_key) {
                        continue;
                    }
                    let norm_folder = dirs
                        .get(entry.dir_id as usize)
                        .map(|d| d.norm_folder.as_ref())
                        .unwrap_or("");
                    let Some(rank) = score_indexed_entry(entry, norm_folder, norm_query, tokens)
                    else {
                        continue;
                    };
                    local.push(MatchRef {
                        root_idx,
                        entry_idx: base + offset,
                        rank,
                        modified_epoch: entry.modified_epoch,
                        size_bytes: entry.size_bytes,
                        is_dir: entry.is_dir,
                    });
                }
                if !local.is_empty() {
                    if let Ok(mut guard) = out_ref.lock() {
                        guard.append(&mut local);
                    }
                }
            });
        }
    });

    out_mutex.into_inner().unwrap_or_default()
}

fn evict_lru_roots(map: &mut HashMap<String, CachedRootIndex>, protected: &HashSet<String>) {
    loop {
        let total_entries: usize = map.values().map(|c| c.entries.len()).sum();
        if map.len() <= MAX_CACHED_ROOTS && total_entries <= MAX_TOTAL_CACHED_ENTRIES {
            break;
        }
        let victim = map
            .iter()
            .filter(|(k, _)| !protected.contains(*k))
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone());
        let Some(key_to_remove) = victim else {
            break;
        };
        map.remove(&key_to_remove);
    }
}

fn compute_relative_folder_for_root(parent: &Path, root_path: &str, root_label: &str) -> String {
    if let Ok(rel) = parent.strip_prefix(Path::new(root_path)) {
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        return if parts.is_empty() {
            root_label.to_string()
        } else {
            parts.join(" / ")
        };
    }

    let parent_str = parent.to_string_lossy();
    let root_trimmed = root_path.trim_end_matches(['\\', '/']);
    let parent_lower = parent_str.to_lowercase();
    let root_lower = root_trimmed.to_lowercase();
    if parent_lower == root_lower {
        return root_label.to_string();
    }
    if let Some(rest) = parent_lower.strip_prefix(&root_lower) {
        if rest.starts_with('\\') || rest.starts_with('/') {
            let offset = parent_str.len().saturating_sub(rest.len());
            let suffix = parent_str
                .get(offset..)
                .unwrap_or("")
                .trim_start_matches(['\\', '/']);
            if suffix.is_empty() {
                return root_label.to_string();
            }
            let parts: Vec<&str> = suffix
                .split(['\\', '/'])
                .filter(|s| !s.is_empty())
                .collect();
            if !parts.is_empty() {
                return parts.join(" / ");
            }
        }
    }

    root_label.to_string()
}

fn spawn_background_refresh(
    inner: Arc<CacheInner>,
    root_key: String,
    root_path: PathBuf,
    include_hidden: bool,
) {
    let flight_key = format!("{}|{}", root_key, include_hidden);
    let Some(FlightAction::Run(guard)) = acquire_flight(&inner, &flight_key) else {
        return;
    };

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 6);

    std::thread::spawn(move || {
        let (dirs, entries, folders_indexed, truncated) =
            index_root_parallel(&root_path, include_hidden, workers, None);
        let now = Instant::now();
        let cached = CachedRootIndex {
            root_path: root_path.to_string_lossy().to_string(),
            root_label: root_display_label(&root_path),
            dirs,
            entries,
            folders_indexed,
            indexed_at: now,
            last_used: now,
            include_hidden,
            truncated,
        };
        if let Ok(mut roots_guard) = inner.roots.lock() {
            roots_guard.insert(root_key, cached);
            let empty = HashSet::new();
            evict_lru_roots(&mut roots_guard, &empty);
        }
        drop(guard);
        let _ = save_snapshot_to_disk(&inner);
    });
}

fn index_cold_root(
    inner: &Arc<CacheInner>,
    root_key: &str,
    root_path: &Path,
    include_hidden: bool,
    force_reindex: bool,
    workers_per_root: usize,
    on_progress: Option<&(dyn Fn(SearchIndexProgress) + Sync)>,
) -> bool {
    let flight_key = format!("{}|{}", root_key, include_hidden);
    let mut inserted = false;

    for _attempt in 0..2 {
        if !force_reindex {
            if let Ok(mut guard) = inner.roots.lock() {
                if let Some(cached) = guard.get_mut(root_key) {
                    if cached.include_hidden == include_hidden {
                        cached.last_used = Instant::now();
                        break;
                    }
                }
            }
        }

        let Some(action) = acquire_flight(inner, &flight_key) else {
            break;
        };

        match action {
            FlightAction::Wait(gate) => {
                let (lock, cv) = &*gate;
                if let Ok(mut done) = lock.lock() {
                    while !*done {
                        done = match cv.wait(done) {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                    }
                }
                continue;
            }
            FlightAction::Run(_guard) => {
                let (dirs, entries, folders_indexed, truncated) =
                    index_root_parallel(root_path, include_hidden, workers_per_root, on_progress);
                let now = Instant::now();
                let cached = CachedRootIndex {
                    root_path: root_path.to_string_lossy().to_string(),
                    root_label: root_display_label(root_path),
                    dirs,
                    entries,
                    folders_indexed,
                    indexed_at: now,
                    last_used: now,
                    include_hidden,
                    truncated,
                };
                if let Ok(mut roots_guard) = inner.roots.lock() {
                    roots_guard.insert(root_key.to_string(), cached);
                    inserted = true;
                }
                break;
            }
        }
    }

    inserted
}

impl SearchIndexCache {
    pub fn new() -> Self {
        Self::with_disk_path(crate::config::app_config_dir().join(SNAPSHOT_FILE_NAME))
    }

    pub fn new_ephemeral() -> Self {
        Self {
            inner: Arc::new(CacheInner {
                roots: Mutex::new(HashMap::new()),
                in_flight: Mutex::new(HashMap::new()),
                disk_path: None,
                save_lock: Mutex::new(()),
            }),
        }
    }

    pub fn with_disk_path(path: PathBuf) -> Self {
        Self {
            inner: Arc::new(CacheInner {
                roots: Mutex::new(HashMap::new()),
                in_flight: Mutex::new(HashMap::new()),
                disk_path: Some(path),
                save_lock: Mutex::new(()),
            }),
        }
    }

    pub fn save_snapshot_sync(&self) -> io::Result<()> {
        save_snapshot_to_disk(&self.inner)
    }

    pub fn load_from_disk_sync(&self) -> io::Result<usize> {
        load_snapshot_from_disk(&self.inner)
    }

    pub fn load_from_disk_background(&self) {
        if self.inner.disk_path.is_none() {
            return;
        }
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let _ = load_snapshot_from_disk(&inner);
        });
    }

    pub fn warmup_drives_background(&self, delay: Duration) {
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }

            let fixed_drives: Vec<(String, PathBuf)> = list_system_drives()
                .into_iter()
                .filter(|d| d.drive_type == "fixed")
                .filter_map(|d| {
                    let path = normalize_root_path(&d.path)?;
                    if !path.exists() || !path.is_dir() {
                        return None;
                    }
                    let key = norm_dedup_key(&path);
                    Some((key, path))
                })
                .collect();

            if fixed_drives.is_empty() {
                return;
            }

            let missing: Vec<(String, PathBuf)> = {
                let Ok(guard) = inner.roots.lock() else {
                    return;
                };
                fixed_drives
                    .into_iter()
                    .filter(|(key, _)| {
                        !guard.get(key).map(|c| !c.include_hidden).unwrap_or(false)
                            && !is_in_flight(&inner, &format!("{}|false", key))
                    })
                    .collect()
            };

            if missing.is_empty() {
                return;
            }

            let avail = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            let workers_per_root = (avail / missing.len().max(1)).clamp(2, 6);
            let protected: HashSet<String> = missing.iter().map(|(k, _)| k.clone()).collect();
            let any_inserted = AtomicBool::new(false);

            std::thread::scope(|scope| {
                for (root_key, root_path) in &missing {
                    let inner_ref = &inner;
                    let inserted_ref = &any_inserted;
                    scope.spawn(move || {
                        let flight_key = format!("{}|false", root_key);
                        let Some(FlightAction::Run(_guard)) = acquire_flight(inner_ref, &flight_key)
                        else {
                            return;
                        };
                        let (dirs, entries, folders_indexed, truncated) =
                            index_root_parallel(root_path, false, workers_per_root, None);
                        let now = Instant::now();
                        let cached = CachedRootIndex {
                            root_path: root_path.to_string_lossy().to_string(),
                            root_label: root_display_label(root_path),
                            dirs,
                            entries,
                            folders_indexed,
                            indexed_at: now,
                            last_used: now,
                            include_hidden: false,
                            truncated,
                        };
                        if let Ok(mut roots_guard) = inner_ref.roots.lock() {
                            roots_guard.insert(root_key.clone(), cached);
                            inserted_ref.store(true, Ordering::Relaxed);
                        }
                    });
                }
            });

            if any_inserted.load(Ordering::Relaxed) {
                if let Ok(mut roots_guard) = inner.roots.lock() {
                    evict_lru_roots(&mut roots_guard, &protected);
                }
                let _ = save_snapshot_to_disk(&inner);
            }
        });
    }

    pub fn remove_path(&self, path: &Path) {
        let normalized =
            normalize_root_path(&path.to_string_lossy()).unwrap_or_else(|| path.to_path_buf());
        let target_key = norm_dedup_key(&normalized);
        let parent_dir_key = normalized.parent().map(norm_dedup_key);
        let file_name_lower = normalized
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase());

        let Ok(mut guard) = self.inner.roots.lock() else {
            return;
        };

        for (root_key, cached) in guard.iter_mut() {
            if !is_same_or_descendant(&target_key, root_key) {
                continue;
            }
            let matching_dirs: HashSet<u32> = match parent_dir_key.as_deref() {
                Some(pk) => cached
                    .dirs
                    .iter()
                    .enumerate()
                    .filter_map(|(i, d)| {
                        (norm_dedup_key(Path::new(d.full_dir_path.as_ref())) == pk)
                            .then_some(i as u32)
                    })
                    .collect(),
                None => HashSet::new(),
            };
            if matching_dirs.is_empty() {
                continue;
            }
            let dirs = &cached.dirs;
            cached.entries.retain(|entry| {
                if !matching_dirs.contains(&entry.dir_id) {
                    return true;
                }
                if let Some(ref fn_lower) = file_name_lower {
                    if entry.file_name.to_lowercase() == *fn_lower {
                        return false;
                    }
                }
                if let Some(dir) = dirs.get(entry.dir_id as usize) {
                    let full =
                        join_dir_and_name(dir.full_dir_path.as_ref(), entry.file_name.as_ref());
                    if norm_dedup_key(Path::new(&full)) == target_key {
                        return false;
                    }
                }
                true
            });
        }
    }

    pub fn upsert_path(&self, path: &Path) {
        let normalized =
            normalize_root_path(&path.to_string_lossy()).unwrap_or_else(|| path.to_path_buf());
        if !normalized.exists() || !normalized.is_file() {
            return;
        }
        let Ok(meta) = fs::metadata(&normalized) else {
            return;
        };
        let Some(file_name) = normalized
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
        else {
            return;
        };
        let name_lower = file_name.to_lowercase();
        let ext_lower = extract_ext_lower(&name_lower).to_string();
        if is_ignored_fast_file(&name_lower, &ext_lower) {
            return;
        }
        let Some(parent) = normalized.parent() else {
            return;
        };

        let target_key = norm_dedup_key(&normalized);
        let parent_key = norm_dedup_key(parent);
        let is_hidden = is_hidden_or_system_file(&name_lower, Some(&meta));
        let size_bytes = meta.len();
        let modified_epoch = meta
            .modified()
            .ok()
            .map(system_time_to_epoch)
            .unwrap_or(0);
        let kind_group = FileKindGroup::from_extension(&ext_lower);
        let norm_name = normalize_for_search(&file_name);

        let Ok(mut guard) = self.inner.roots.lock() else {
            return;
        };

        for (root_key, cached) in guard.iter_mut() {
            if !is_same_or_descendant(&target_key, root_key) {
                continue;
            }
            if !cached.include_hidden && is_hidden {
                continue;
            }

            let dir_id = if let Some(idx) = cached
                .dirs
                .iter()
                .position(|d| norm_dedup_key(Path::new(d.full_dir_path.as_ref())) == parent_key)
            {
                idx as u32
            } else {
                let rel_folder =
                    compute_relative_folder_for_root(parent, &cached.root_path, &cached.root_label);
                let norm_folder = normalize_for_search(&rel_folder);
                let new_id = cached.dirs.len() as u32;
                cached.dirs.push(IndexedDir {
                    full_dir_path: parent.to_string_lossy().to_string().into_boxed_str(),
                    relative_folder: rel_folder.into_boxed_str(),
                    norm_folder: norm_folder.into_boxed_str(),
                });
                new_id
            };

            if let Some(existing) = cached
                .entries
                .iter_mut()
                .find(|e| e.dir_id == dir_id && e.file_name.to_lowercase() == name_lower)
            {
                existing.file_name = file_name.clone().into_boxed_str();
                existing.norm_name = norm_name.clone().into_boxed_str();
                existing.extension = ext_lower.clone().into_boxed_str();
                existing.size_bytes = size_bytes;
                existing.modified_epoch = modified_epoch;
                existing.is_dir = false;
                existing.kind_group = kind_group;
            } else {
                cached.entries.push(IndexedEntry {
                    file_name: file_name.clone().into_boxed_str(),
                    norm_name: norm_name.clone().into_boxed_str(),
                    extension: ext_lower.clone().into_boxed_str(),
                    dir_id,
                    size_bytes,
                    modified_epoch,
                    is_dir: false,
                    kind_group,
                });
            }
        }
    }

    pub fn on_file_moved(&self, src: Option<&Path>, dest: &Path) {
        if let Some(src_path) = src {
            self.remove_path(src_path);
        }
        self.upsert_path(dest);
    }

    pub fn invalidate_root(&self, root: &Path) {
        let key = norm_dedup_key(root);
        if let Ok(mut guard) = self.inner.roots.lock() {
            guard.remove(&key);
        }
    }

    pub fn invalidate_containing_roots(&self, path: &Path) {
        let target_key = norm_dedup_key(path);
        if let Ok(mut guard) = self.inner.roots.lock() {
            guard.retain(|root_key, _| !is_same_or_descendant(&target_key, root_key));
        }
    }

    pub fn clear_all(&self) {
        if let Ok(mut guard) = self.inner.roots.lock() {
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
        self.search_with_progress(
            roots,
            config,
            query,
            kind_filter,
            sort_by,
            include_hidden,
            force_reindex,
            limit,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_with_progress(
        &self,
        roots: &[PathBuf],
        config: &AppConfig,
        query: &str,
        kind_filter: Option<&str>,
        sort_by: Option<&str>,
        include_hidden: bool,
        force_reindex: bool,
        limit: usize,
        on_progress: Option<&(dyn Fn(SearchIndexProgress) + Sync)>,
    ) -> FastSearchResponse {
        let started = Instant::now();
        let clamped_limit = limit.clamp(1, 300);
        let norm_query = normalize_for_search(query.trim());
        let tokens: Vec<&str> = norm_query
            .split(|c: char| c.is_whitespace() || c == '/' || c == '\\')
            .filter(|s| !s.is_empty())
            .collect();
        let filter_key = kind_filter.unwrap_or("all").trim().to_lowercase();
        let sort_key = sort_by.unwrap_or("relevance").trim().to_lowercase();

        let mut seen_root_keys = HashSet::new();
        let mut valid_roots: Vec<(String, PathBuf)> = Vec::new();
        for root in roots {
            let normalized =
                normalize_root_path(&root.to_string_lossy()).unwrap_or_else(|| root.clone());
            if !normalized.exists() || !normalized.is_dir() {
                continue;
            }
            let key = norm_dedup_key(&normalized);
            if seen_root_keys.insert(key.clone()) {
                valid_roots.push((key, normalized));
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
                folders_indexed: 0,
                max_entries_limit: MAX_ENTRIES_PER_ROOT,
                elapsed_ms: started.elapsed().as_millis() as u64,
                from_cache: true,
                refreshing_in_background: false,
                truncated_index: false,
                searched_roots,
            };
        }

        let soft_ttl = Duration::from_secs(CACHE_SOFT_TTL_SECS);
        let mut all_from_cache = true;
        let mut refreshing_in_background = false;
        let mut cold_roots: Vec<(String, PathBuf)> = Vec::new();

        for (root_key, root_path) in &valid_roots {
            if force_reindex {
                cold_roots.push((root_key.clone(), root_path.clone()));
                continue;
            }

            let cache_state = if let Ok(mut guard) = self.inner.roots.lock() {
                if let Some(cached) = guard.get_mut(root_key) {
                    if cached.include_hidden == include_hidden {
                        cached.last_used = Instant::now();
                        Some(cached.indexed_at.elapsed() >= soft_ttl)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            match cache_state {
                Some(is_stale) => {
                    let flight_key = format!("{}|{}", root_key, include_hidden);
                    if is_in_flight(&self.inner, &flight_key) {
                        refreshing_in_background = true;
                    } else if is_stale {
                        refreshing_in_background = true;
                        spawn_background_refresh(
                            Arc::clone(&self.inner),
                            root_key.clone(),
                            root_path.clone(),
                            include_hidden,
                        );
                    }
                }
                None => {
                    cold_roots.push((root_key.clone(), root_path.clone()));
                }
            }
        }

        if !cold_roots.is_empty() {
            all_from_cache = false;
            let missing_count = cold_roots.len();
            let avail = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            let workers_per_root = if missing_count >= 2 {
                (avail / missing_count).clamp(2, 6)
            } else {
                avail.clamp(2, 8)
            };

            let any_inserted = if missing_count == 1 {
                let (root_key, root_path) = &cold_roots[0];
                index_cold_root(
                    &self.inner,
                    root_key,
                    root_path,
                    include_hidden,
                    force_reindex,
                    workers_per_root,
                    on_progress,
                )
            } else {
                let inserted_flag = AtomicBool::new(false);
                std::thread::scope(|scope| {
                    for (root_key, root_path) in &cold_roots {
                        let inner_ref = &self.inner;
                        let inserted_ref = &inserted_flag;
                        scope.spawn(move || {
                            if index_cold_root(
                                inner_ref,
                                root_key,
                                root_path,
                                include_hidden,
                                force_reindex,
                                workers_per_root,
                                on_progress,
                            ) {
                                inserted_ref.store(true, Ordering::Relaxed);
                            }
                        });
                    }
                });
                inserted_flag.load(Ordering::Relaxed)
            };

            if any_inserted {
                if let Ok(mut roots_guard) = self.inner.roots.lock() {
                    evict_lru_roots(&mut roots_guard, &seen_root_keys);
                }
                save_snapshot_background(Arc::clone(&self.inner));
            }
        }

        let ext_color_map = build_ext_color_map(config);
        let dedup_across_roots = valid_roots.len() > 1;
        let mut any_truncated = false;
        let mut total_indexed = 0usize;
        let mut folders_indexed = 0usize;

        let guard = match self.inner.roots.lock() {
            Ok(g) => g,
            Err(_) => {
                return FastSearchResponse {
                    hits: Vec::new(),
                    total_matches: 0,
                    total_indexed: 0,
                    folders_indexed: 0,
                    max_entries_limit: MAX_ENTRIES_PER_ROOT,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    from_cache: all_from_cache,
                    refreshing_in_background,
                    truncated_index: false,
                    searched_roots,
                };
            }
        };

        let cached_refs: Vec<&CachedRootIndex> = valid_roots
            .iter()
            .filter_map(|(k, _)| guard.get(k))
            .collect();

        let mut matches: Vec<MatchRef> = Vec::new();
        let mut seen_paths: HashSet<String> = HashSet::new();

        for (root_idx, cached) in cached_refs.iter().enumerate() {
            if cached.truncated {
                any_truncated = true;
            }
            total_indexed += cached.entries.len();
            folders_indexed += cached.folders_indexed;

            let root_matches =
                scan_cached_root_matches(root_idx, cached, &filter_key, &norm_query, &tokens);

            if dedup_across_roots {
                for m in root_matches {
                    let entry = &cached.entries[m.entry_idx];
                    let dir_path = cached
                        .dirs
                        .get(entry.dir_id as usize)
                        .map(|d| d.full_dir_path.as_ref())
                        .unwrap_or(&cached.root_path);
                    let dedup = join_dir_and_name(dir_path, &entry.file_name).to_lowercase();
                    if seen_paths.insert(dedup) {
                        matches.push(m);
                    }
                }
            } else {
                matches.extend(root_matches);
            }
        }

        let total_matches = matches.len();

        let cmp = |a: &MatchRef, b: &MatchRef| {
            let name_a = cached_refs[a.root_idx].entries[a.entry_idx]
                .norm_name
                .as_ref();
            let name_b = cached_refs[b.root_idx].entries[b.entry_idx]
                .norm_name
                .as_ref();
            match sort_key.as_str() {
                "newest" => b
                    .modified_epoch
                    .cmp(&a.modified_epoch)
                    .then_with(|| name_a.cmp(name_b)),
                "largest" => b
                    .size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| a.is_dir.cmp(&b.is_dir))
                    .then_with(|| name_a.cmp(name_b)),
                "name" => name_a.cmp(name_b),
                _ => b
                    .rank
                    .cmp(&a.rank)
                    .then_with(|| b.modified_epoch.cmp(&a.modified_epoch))
                    .then_with(|| name_a.cmp(name_b)),
            }
        };

        if matches.len() > clamped_limit {
            matches.select_nth_unstable_by(clamped_limit, cmp);
            matches.truncate(clamped_limit);
        }
        matches.sort_unstable_by(cmp);

        let hits: Vec<FastSearchHit> = matches
            .into_iter()
            .filter_map(|m| {
                let cached = cached_refs.get(m.root_idx)?;
                let entry = cached.entries.get(m.entry_idx)?;
                let dir = cached.dirs.get(entry.dir_id as usize);
                let full_dir_path = dir
                    .map(|d| d.full_dir_path.as_ref())
                    .unwrap_or(&cached.root_path);
                let relative_folder = dir
                    .map(|d| d.relative_folder.as_ref())
                    .unwrap_or(&cached.root_label)
                    .to_string();
                let full_path = join_dir_and_name(full_dir_path, &entry.file_name);
                let color_token = if entry.is_dir {
                    "folder".to_string()
                } else {
                    ext_color_map
                        .get(entry.extension.as_ref())
                        .cloned()
                        .unwrap_or_else(|| "other".to_string())
                };
                Some(FastSearchHit {
                    file_name: entry.file_name.to_string(),
                    extension: entry.extension.to_string(),
                    full_path,
                    relative_folder,
                    root_label: cached.root_label.clone(),
                    root_path: cached.root_path.clone(),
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
            folders_indexed,
            max_entries_limit: MAX_ENTRIES_PER_ROOT,
            elapsed_ms: started.elapsed().as_millis() as u64,
            from_cache: all_from_cache,
            refreshing_in_background,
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
        let cache = SearchIndexCache::new_ephemeral();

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
        let cache = SearchIndexCache::new_ephemeral();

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
        let cache = SearchIndexCache::new_ephemeral();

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
        let cache = SearchIndexCache::new_ephemeral();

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

    #[test]
    fn normalizes_windows_drive_roots_and_dedup_keys() {
        assert_eq!(normalize_root_path("D:"), Some(PathBuf::from(r"D:\")));
        assert_eq!(normalize_root_path("d:/"), Some(PathBuf::from(r"D:\")));
        assert_eq!(normalize_root_path(r"D:\"), Some(PathBuf::from(r"D:\")));
        assert_eq!(
            normalize_root_path(r"\\?\d:\"),
            Some(PathBuf::from(r"D:\"))
        );
        assert_eq!(
            normalize_root_path(r"D:\Proyectos\"),
            Some(PathBuf::from(r"D:\Proyectos"))
        );
        assert_eq!(norm_dedup_key(Path::new(r"D:\")), r"d:\");
        assert_eq!(norm_dedup_key(Path::new(r"D:\Proyectos\")), r"d:\proyectos");
        assert_eq!(root_display_label(Path::new(r"D:\")), "Disco D:");
        assert_eq!(join_dir_and_name(r"D:\", "doc.pdf"), r"D:\doc.pdf");
    }

    #[test]
    fn fast_search_indexes_deep_multi_folder_tree_and_ranks_folder_plus_name() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new_ephemeral();

        // Build > 20 nested directories to confirm the raised depth limit
        let mut deep = root.path().to_path_buf();
        for level in 1..=22 {
            deep = deep.join(format!("Nivel_{:02}", level));
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("Tesoro_Profundo.pdf"), b"deep").unwrap();

        // Folder + name ranking
        let sena = root.path().join("DOCUMENTOS SENA");
        fs::create_dir_all(&sena).unwrap();
        fs::write(sena.join("otro_archivo.pdf"), b"folder-only").unwrap();
        fs::write(sena.join("contrato_final.pdf"), b"name-and-folder").unwrap();

        let roots = vec![root.path().to_path_buf()];
        let deep_res = cache.search(&roots, &cfg, "tesoro profundo", None, None, false, false, 20);
        assert_eq!(deep_res.total_matches, 1);
        assert_eq!(deep_res.hits[0].file_name, "Tesoro_Profundo.pdf");
        assert!(deep_res.folders_indexed >= 22);

        let slash_res = cache.search(&roots, &cfg, "sena/contrato", None, None, false, false, 20);
        assert_eq!(slash_res.total_matches, 1);
        assert_eq!(slash_res.hits[0].file_name, "contrato_final.pdf");

        let ranked = cache.search(&roots, &cfg, "sena contrato", None, None, false, false, 20);
        assert_eq!(ranked.total_matches, 1);
        assert_eq!(ranked.hits[0].file_name, "contrato_final.pdf");
    }

    #[test]
    fn fast_search_include_hidden_finds_dotfiles_and_hidden_dirs() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new_ephemeral();

        let hidden_dir = root.path().join(".ocultas");
        fs::create_dir_all(&hidden_dir).unwrap();
        fs::write(hidden_dir.join(".env"), b"SECRET=1").unwrap();
        fs::write(hidden_dir.join("notas.txt"), b"hello").unwrap();

        let roots = vec![root.path().to_path_buf()];
        let hidden_off = cache.search(&roots, &cfg, "notas", None, None, false, false, 20);
        assert_eq!(hidden_off.total_matches, 0);

        let hidden_on = cache.search(&roots, &cfg, ".env", None, None, true, false, 20);
        assert_eq!(hidden_on.total_matches, 1);
        assert_eq!(hidden_on.hits[0].file_name, ".env");

        let hidden_notes = cache.search(&roots, &cfg, "notas", None, None, true, false, 20);
        assert_eq!(hidden_notes.total_matches, 1);
        assert_eq!(hidden_notes.hits[0].file_name, "notas.txt");
    }

    #[test]
    fn fast_search_single_flight_deduplicates_concurrent_indexing() {
        let root = tempdir().unwrap();
        for i in 0..40 {
            let dir = root.path().join(format!("carpeta_{}", i));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("archivo_{}.txt", i)), b"content").unwrap();
        }

        let cache = Arc::new(SearchIndexCache::new_ephemeral());
        let cfg = Arc::new(default_config());
        let root_path = root.path().to_path_buf();

        let mut handles = Vec::new();
        for _ in 0..3 {
            let cache_c = Arc::clone(&cache);
            let cfg_c = Arc::clone(&cfg);
            let root_c = root_path.clone();
            handles.push(std::thread::spawn(move || {
                cache_c.search(&[root_c], &cfg_c, "archivo_", None, None, false, false, 100)
            }));
        }

        for handle in handles {
            let res = handle.join().expect("thread finished");
            assert_eq!(res.total_matches, 40);
        }
    }

    #[test]
    fn invalidate_containing_roots_clears_parent_drive_or_folder_cache() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new_ephemeral();

        let sub = root.path().join("Trabajo").join("2026");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("uno.pdf"), b"1").unwrap();

        let roots = vec![root.path().to_path_buf()];
        let first = cache.search(&roots, &cfg, "dos", None, None, false, false, 20);
        assert_eq!(first.total_matches, 0);

        fs::write(sub.join("dos.pdf"), b"2").unwrap();
        cache.invalidate_containing_roots(&sub.join("dos.pdf"));

        let after = cache.search(&roots, &cfg, "dos", None, None, false, false, 20);
        assert!(!after.from_cache);
        assert_eq!(after.total_matches, 1);
    }

    #[cfg(windows)]
    #[test]
    fn list_system_drives_returns_valid_windows_drives() {
        let drives = list_system_drives();
        assert!(!drives.is_empty(), "Expected at least one Windows drive");
        for drive in &drives {
            assert!(
                drive.path.ends_with('\\'),
                "Drive path must end with backslash: {}",
                drive.path
            );
            assert!(drive.display_name.starts_with("Disco "));
        }
        assert!(drives.iter().any(|d| d.total_bytes > 0));
    }

    #[test]
    fn fast_search_large_index_parallel_scan_and_partial_sort() {
        let cache = SearchIndexCache::new_ephemeral();
        let cfg = default_config();
        let fake_root = PathBuf::from(r"D:\__synthetic_large_index__");
        let root_key = norm_dedup_key(&fake_root);

        let total = 30_000usize;
        let mut entries = Vec::with_capacity(total);
        for i in 0..total {
            let file_name = format!("doc_{:05}.pdf", i);
            entries.push(IndexedEntry {
                norm_name: file_name.to_lowercase().into_boxed_str(),
                file_name: file_name.into_boxed_str(),
                extension: Box::from("pdf"),
                dir_id: 0,
                size_bytes: (i as u64) * 10,
                modified_epoch: 1_700_000_000 + i as i64,
                is_dir: false,
                kind_group: FileKindGroup::Documents,
            });
        }

        let cached = CachedRootIndex {
            root_path: fake_root.to_string_lossy().to_string(),
            root_label: "Synthetic".to_string(),
            dirs: vec![IndexedDir {
                full_dir_path: Box::from(fake_root.to_string_lossy().as_ref()),
                relative_folder: Box::from("Synthetic"),
                norm_folder: Box::from("synthetic"),
            }],
            entries,
            folders_indexed: 1,
            indexed_at: Instant::now(),
            last_used: Instant::now(),
            include_hidden: false,
            truncated: false,
        };

        // Call scan_cached_root_matches directly since fake_root does not exist on disk
        let matches = scan_cached_root_matches(0, &cached, "documents", "doc_", &["doc_"]);
        assert_eq!(matches.len(), total);

        // Verify partial sort matches exact expected order for largest/newest/name
        let mut guard = cache.inner.roots.lock().unwrap();
        guard.insert(root_key, cached);
        drop(guard);

        let cached_ref = cache.inner.roots.lock().unwrap();
        let entry_ref = cached_ref.values().next().unwrap();
        let mut subset = scan_cached_root_matches(0, entry_ref, "documents", "doc_", &["doc_"]);
        subset.select_nth_unstable_by(5, |a, b| b.size_bytes.cmp(&a.size_bytes));
        subset.truncate(5);
        subset.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        assert_eq!(subset[0].size_bytes, ((total - 1) as u64) * 10);
        assert_eq!(subset[4].size_bytes, ((total - 5) as u64) * 10);
        assert_eq!(cfg.watch_dir.is_empty(), false);
    }

    #[test]
    fn persists_and_reloads_binary_index_snapshot() {
        let root = tempdir().unwrap();
        let snap_dir = tempdir().unwrap();
        let snap_path = snap_dir.path().join("search_index_v1.bin");
        let cfg = default_config();

        let sub = root.path().join("Contratos");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("Acuerdo_2026.pdf"), b"pdf-content").unwrap();

        let cache = SearchIndexCache::with_disk_path(snap_path.clone());
        let roots = vec![root.path().to_path_buf()];
        let initial = cache.search(&roots, &cfg, "acuerdo", None, None, false, false, 20);
        assert!(!initial.from_cache);
        assert_eq!(initial.total_matches, 1);

        cache.save_snapshot_sync().unwrap();
        assert!(snap_path.exists());

        let reloaded = SearchIndexCache::with_disk_path(snap_path);
        let loaded_roots = reloaded.load_from_disk_sync().unwrap();
        assert_eq!(loaded_roots, 1);

        let hit = reloaded.search(&roots, &cfg, "acuerdo", None, None, false, false, 20);
        assert!(hit.from_cache);
        assert_eq!(hit.total_matches, 1);
        assert_eq!(hit.hits[0].file_name, "Acuerdo_2026.pdf");
        assert_eq!(hit.hits[0].relative_folder, "Contratos");
        assert!(hit.folders_indexed >= 1);
    }

    #[test]
    fn stale_while_revalidate_serves_immediately_without_blocking() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new_ephemeral();

        fs::write(root.path().join("vigente.txt"), b"ok").unwrap();
        let root_path = root.path().to_path_buf();
        let root_key = norm_dedup_key(&root_path);

        let stale_instant = Instant::now() - Duration::from_secs(CACHE_SOFT_TTL_SECS + 60);
        let cached = CachedRootIndex {
            root_path: root_path.to_string_lossy().to_string(),
            root_label: root_display_label(&root_path),
            dirs: vec![IndexedDir {
                full_dir_path: root_path.to_string_lossy().to_string().into_boxed_str(),
                relative_folder: root_display_label(&root_path).into_boxed_str(),
                norm_folder: normalize_for_search(&root_display_label(&root_path)).into_boxed_str(),
            }],
            entries: vec![IndexedEntry {
                file_name: Box::from("vigente.txt"),
                norm_name: Box::from("vigente.txt"),
                extension: Box::from("txt"),
                dir_id: 0,
                size_bytes: 2,
                modified_epoch: 1_700_000_000,
                is_dir: false,
                kind_group: FileKindGroup::Documents,
            }],
            folders_indexed: 1,
            indexed_at: stale_instant,
            last_used: stale_instant,
            include_hidden: false,
            truncated: false,
        };

        cache.inner.roots.lock().unwrap().insert(root_key, cached);

        let res = cache.search(&[root_path], &cfg, "vigente", None, None, false, false, 20);
        assert!(res.from_cache);
        assert!(res.refreshing_in_background);
        assert_eq!(res.total_matches, 1);
        assert_eq!(res.hits[0].file_name, "vigente.txt");
    }

    #[test]
    fn incremental_on_file_moved_updates_cache_without_dropping_root() {
        let root = tempdir().unwrap();
        let cfg = default_config();
        let cache = SearchIndexCache::new_ephemeral();

        let src = root.path().join("a.txt");
        let dest = root.path().join("b.txt");
        fs::write(&src, b"hello").unwrap();

        let roots = vec![root.path().to_path_buf()];
        let first = cache.search(&roots, &cfg, "a.txt", None, None, false, false, 20);
        assert!(!first.from_cache);
        assert_eq!(first.total_matches, 1);

        fs::rename(&src, &dest).unwrap();
        cache.on_file_moved(Some(&src), &dest);

        let find_b = cache.search(&roots, &cfg, "b.txt", None, None, false, false, 20);
        assert!(find_b.from_cache);
        assert_eq!(find_b.total_matches, 1);
        assert_eq!(find_b.hits[0].file_name, "b.txt");

        let find_a = cache.search(&roots, &cfg, "a.txt", None, None, false, false, 20);
        assert!(find_a.from_cache);
        assert_eq!(find_a.total_matches, 0);
    }
}
