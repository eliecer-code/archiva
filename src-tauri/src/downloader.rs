use crate::classifier::classify_file;
use crate::config::app_config_dir;
use crate::models::{AppConfig, DownloadStatus, DownloadTaskSnapshot};
use crate::organizer::resolve_unique_path;
use anyhow::{anyhow, bail, Context};
use chrono::Local;
use futures_util::StreamExt;
use reqwest::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_TYPE, COOKIE, RANGE, REFERER, USER_AGENT,
};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt, BufWriter as AsyncBufWriter};
use uuid::Uuid;

const FLAG_RUNNING: u8 = 0;
const FLAG_PAUSE: u8 = 1;
const FLAG_CANCEL: u8 = 2;

const MULTI_SEGMENT_MIN_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB
const MIN_STEAL_BYTES: u64 = 512 * 1024; // 512 KiB minimum remaining tail to split/steal
const WRITE_BUFFER_BYTES: usize = 512 * 1024; // 512 KiB buffered positional writes
const MAX_SEGMENTS: u32 = 16;
const MIN_SEGMENTS: u32 = 1;
const MAX_RETRIES: u32 = 3;
const TICK_INTERVAL_MS: u64 = 220;
const USER_AGENT_STR: &str = "Archiva/0.4.0";

#[derive(Debug, Clone, Default)]
pub struct DownloadRequestOptions {
    pub custom_dest_dir: Option<String>,
    pub suggested_file_name: Option<String>,
    pub force_file_name: bool,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CompletedDownload {
    pub id: String,
    pub url: String,
    pub final_path: PathBuf,
    pub folder_name: String,
    pub extension: String,
    pub size_bytes: u64,
    pub created_folder: bool,
    pub color_token: String,
}

pub type OnUpdateCallback = Arc<dyn Fn(Vec<DownloadTaskSnapshot>) + Send + Sync + 'static>;
pub type OnCompleteCallback = Arc<dyn Fn(CompletedDownload) + Send + Sync + 'static>;

#[derive(Debug, Clone)]
struct ProbeInfo {
    final_url: String,
    supports_ranges: bool,
    total_bytes: Option<u64>,
    file_name: String,
}

struct ActiveHandle {
    run_id: u64,
    control: Arc<AtomicU8>,
}

struct ManagerInner {
    state_file: PathBuf,
    parts_root: PathBuf,
    tasks: Mutex<Vec<DownloadTaskSnapshot>>,
    custom_dirs: Mutex<HashMap<String, Option<String>>>,
    request_headers: Mutex<HashMap<String, DownloadRequestOptions>>,
    active: Mutex<HashMap<String, ActiveHandle>>,
    next_run_id: AtomicU64,
    client: Client,
}

#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<ManagerInner>,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        Self::with_storage_dir(app_config_dir())
    }

    pub fn with_storage_dir(base_dir: PathBuf) -> Self {
        let state_file = base_dir.join("downloads.json");
        let parts_root = base_dir.join("parts");

        let mut tasks = load_downloads(&state_file);
        let mut modified = false;
        for task in &mut tasks {
            if matches!(
                task.status,
                DownloadStatus::Queued
                    | DownloadStatus::Probing
                    | DownloadStatus::Downloading
                    | DownloadStatus::Assembling
            ) {
                task.status = DownloadStatus::Paused;
                task.speed_bps = 0;
                task.eta_seconds = None;
                task.segments_active = 0;
                modified = true;
            }
        }
        if modified {
            let _ = persist_downloads(&state_file, &tasks);
        }

        let client = build_worker_client();

        Self {
            inner: Arc::new(ManagerInner {
                state_file,
                parts_root,
                tasks: Mutex::new(tasks),
                custom_dirs: Mutex::new(HashMap::new()),
                request_headers: Mutex::new(HashMap::new()),
                active: Mutex::new(HashMap::new()),
                next_run_id: AtomicU64::new(1),
                client,
            }),
        }
    }

    pub fn list_snapshots(&self) -> Vec<DownloadTaskSnapshot> {
        self.inner
            .tasks
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn start_download(
        &self,
        url: String,
        requested_segments: u32,
        custom_dest_dir: Option<String>,
        config: AppConfig,
        on_update: OnUpdateCallback,
        on_complete: OnCompleteCallback,
    ) -> anyhow::Result<DownloadTaskSnapshot> {
        self.start_download_with_options(
            url,
            requested_segments,
            DownloadRequestOptions {
                custom_dest_dir,
                ..Default::default()
            },
            config,
            on_update,
            on_complete,
        )
    }

    pub fn start_download_with_options(
        &self,
        url: String,
        requested_segments: u32,
        options: DownloadRequestOptions,
        config: AppConfig,
        on_update: OnUpdateCallback,
        on_complete: OnCompleteCallback,
    ) -> anyhow::Result<DownloadTaskSnapshot> {
        let trimmed_url = validate_http_url(&url)?;
        let segments_total = requested_segments.clamp(MIN_SEGMENTS, MAX_SEGMENTS);
        let custom_dir = options
            .custom_dest_dir
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let initial_name = options
            .suggested_file_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_download_name)
            .filter(|s| !s.is_empty() && s != "descarga.bin")
            .unwrap_or_else(|| extract_file_name(&trimmed_url, None));
        let (dest_dir, folder_name, color_token) =
            resolve_destination(&initial_name, custom_dir.as_deref(), &config);

        let id = Uuid::new_v4().to_string();
        let snapshot = DownloadTaskSnapshot {
            id: id.clone(),
            url: trimmed_url,
            file_name: initial_name,
            dest_dir: dest_dir.to_string_lossy().to_string(),
            folder_name,
            final_path: None,
            total_bytes: None,
            downloaded_bytes: 0,
            speed_bps: 0,
            eta_seconds: None,
            segments_total,
            segments_active: 0,
            supports_ranges: false,
            status: DownloadStatus::Queued,
            error: None,
            created_at: Local::now().to_rfc3339(),
            color_token,
        };

        {
            let mut tasks = self
                .inner
                .tasks
                .lock()
                .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
            tasks.insert(0, snapshot.clone());
            persist_downloads(&self.inner.state_file, &tasks)?;
        }

        if let Ok(mut custom_map) = self.inner.custom_dirs.lock() {
            custom_map.insert(id.clone(), custom_dir.clone());
        }
        if let Ok(mut hdr_map) = self.inner.request_headers.lock() {
            hdr_map.insert(id.clone(), options);
        }

        let all = self.list_snapshots();
        on_update(all);

        self.launch_task(
            id,
            custom_dir,
            false,
            config,
            on_update,
            on_complete,
        );

        Ok(snapshot)
    }

    pub fn pause(&self, id: &str) -> anyhow::Result<()> {
        let control_flag = self
            .inner
            .active
            .lock()
            .ok()
            .and_then(|map| map.get(id).map(|h| h.control.clone()));

        if let Some(flag) = control_flag {
            flag.store(FLAG_PAUSE, Ordering::Release);
        }

        let mut tasks = self
            .inner
            .tasks
            .lock()
            .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
        let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
            bail!("No se encontró la descarga solicitada");
        };

        if matches!(
            task.status,
            DownloadStatus::Queued
                | DownloadStatus::Probing
                | DownloadStatus::Downloading
                | DownloadStatus::Assembling
        ) {
            task.status = DownloadStatus::Paused;
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
            persist_downloads(&self.inner.state_file, &tasks)?;
        }

        Ok(())
    }

    pub fn resume(
        &self,
        id: &str,
        config: AppConfig,
        on_update: OnUpdateCallback,
        on_complete: OnCompleteCallback,
    ) -> anyhow::Result<()> {
        let custom_dir = self
            .inner
            .custom_dirs
            .lock()
            .ok()
            .and_then(|map| map.get(id).cloned())
            .flatten();

        {
            let mut tasks = self
                .inner
                .tasks
                .lock()
                .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
            let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
                bail!("No se encontró la descarga solicitada");
            };

            if is_active_status(task.status) && self.is_task_active(id) {
                bail!("La descarga ya está en curso");
            }
            if !matches!(task.status, DownloadStatus::Paused | DownloadStatus::Failed) {
                bail!("Solo se pueden reanudar descargas pausadas o con error");
            }

            task.status = DownloadStatus::Queued;
            task.error = None;
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
            persist_downloads(&self.inner.state_file, &tasks)?;
        }

        let all = self.list_snapshots();
        on_update(all);

        self.launch_task(
            id.to_string(),
            custom_dir,
            true,
            config,
            on_update,
            on_complete,
        );

        Ok(())
    }

    pub fn cancel(&self, id: &str) -> anyhow::Result<()> {
        if let Ok(mut active) = self.inner.active.lock() {
            if let Some(handle) = active.remove(id) {
                handle.control.store(FLAG_CANCEL, Ordering::Release);
            }
        }

        {
            let mut tasks = self
                .inner
                .tasks
                .lock()
                .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
            let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
                bail!("No se encontró la descarga solicitada");
            };
            task.status = DownloadStatus::Cancelled;
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
            persist_downloads(&self.inner.state_file, &tasks)?;
        }

        cleanup_parts_dir(&self.inner.parts_root, id);
        Ok(())
    }

    pub fn retry(
        &self,
        id: &str,
        config: AppConfig,
        on_update: OnUpdateCallback,
        on_complete: OnCompleteCallback,
    ) -> anyhow::Result<()> {
        let custom_dir = self
            .inner
            .custom_dirs
            .lock()
            .ok()
            .and_then(|map| map.get(id).cloned())
            .flatten();

        let should_clean_parts = {
            let mut tasks = self
                .inner
                .tasks
                .lock()
                .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
            let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
                bail!("No se encontró la descarga solicitada");
            };

            if is_active_status(task.status) && self.is_task_active(id) {
                bail!("La descarga ya está en curso");
            }
            if task.status == DownloadStatus::Completed {
                bail!("La descarga ya se completó");
            }

            let was_cancelled = task.status == DownloadStatus::Cancelled;
            if was_cancelled {
                task.downloaded_bytes = 0;
                task.final_path = None;
            }
            task.status = DownloadStatus::Queued;
            task.error = None;
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
            persist_downloads(&self.inner.state_file, &tasks)?;
            was_cancelled
        };

        if should_clean_parts {
            cleanup_parts_dir(&self.inner.parts_root, id);
        }

        let all = self.list_snapshots();
        on_update(all);

        self.launch_task(
            id.to_string(),
            custom_dir,
            !should_clean_parts,
            config,
            on_update,
            on_complete,
        );

        Ok(())
    }

    pub fn remove_record(&self, id: &str) -> anyhow::Result<()> {
        let is_running = self.is_task_active(id);

        {
            let mut tasks = self
                .inner
                .tasks
                .lock()
                .map_err(|_| anyhow!("Error interno al bloquear la cola de descargas"))?;
            let Some(pos) = tasks.iter().position(|t| t.id == id) else {
                bail!("No se encontró la descarga solicitada");
            };

            if is_running || is_active_status(tasks[pos].status) {
                bail!("Pausa o cancela la descarga antes de quitarla de la lista");
            }

            tasks.remove(pos);
            persist_downloads(&self.inner.state_file, &tasks)?;
        }

        if let Ok(mut custom_map) = self.inner.custom_dirs.lock() {
            custom_map.remove(id);
        }

        // Only remove internal temporary segments; NEVER delete user's completed destination file.
        cleanup_parts_dir(&self.inner.parts_root, id);
        Ok(())
    }

    fn is_task_active(&self, id: &str) -> bool {
        self.inner
            .active
            .lock()
            .ok()
            .and_then(|map| map.get(id).map(|h| h.control.load(Ordering::Acquire) == FLAG_RUNNING))
            .unwrap_or(false)
    }

    fn launch_task(
        &self,
        id: String,
        custom_dest_dir: Option<String>,
        preserve_existing_dest: bool,
        config: AppConfig,
        on_update: OnUpdateCallback,
        on_complete: OnCompleteCallback,
    ) {
        let run_id = self.inner.next_run_id.fetch_add(1, Ordering::Relaxed);
        let control = Arc::new(AtomicU8::new(FLAG_RUNNING));

        if let Ok(mut active) = self.inner.active.lock() {
            if let Some(prev) = active.insert(
                id.clone(),
                ActiveHandle {
                    run_id,
                    control: control.clone(),
                },
            ) {
                prev.control.store(FLAG_PAUSE, Ordering::Release);
            }
        }

        let inner = self.inner.clone();
        spawn_task(async move {
            run_download_task(
                inner,
                id,
                run_id,
                control,
                custom_dest_dir,
                preserve_existing_dest,
                config,
                on_update,
                on_complete,
            )
            .await;
        });
    }
}

fn spawn_task<F>(future: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future);
    } else {
        tauri::async_runtime::spawn(future);
    }
}

fn is_active_status(status: DownloadStatus) -> bool {
    matches!(
        status,
        DownloadStatus::Queued
            | DownloadStatus::Probing
            | DownloadStatus::Downloading
            | DownloadStatus::Assembling
    )
}

pub(crate) fn validate_http_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        bail!("La URL debe comenzar con http:// o https://");
    }
    let parsed = Url::parse(trimmed).context("La URL proporcionada no es válida")?;
    if parsed.host_str().is_none() {
        bail!("La URL no contiene un dominio o servidor válido");
    }
    Ok(trimmed.to_string())
}

fn load_downloads(path: &Path) -> Vec<DownloadTaskSnapshot> {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(items) = serde_json::from_str::<Vec<DownloadTaskSnapshot>>(&raw) {
            return items;
        }
    }
    Vec::new()
}

fn persist_downloads(path: &Path, tasks: &[DownloadTaskSnapshot]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("No se pudo crear {:?}", parent))?;
    }
    let json = serde_json::to_string_pretty(tasks)?;
    fs::write(path, json).with_context(|| format!("No se pudo guardar {:?}", path))?;
    Ok(())
}

fn parts_dir_for(parts_root: &Path, id: &str) -> Option<PathBuf> {
    let safe_id = id.trim();
    if safe_id.is_empty()
        || !safe_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(parts_root.join(safe_id))
}

fn cleanup_parts_dir(parts_root: &Path, id: &str) {
    let Some(dir) = parts_dir_for(parts_root, id) else {
        return;
    };
    if dir.parent() != Some(parts_root) {
        return;
    }
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
}

fn extract_extension(file_name: &str) -> String {
    Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default()
}

fn folder_display_name(dir: &Path) -> String {
    dir.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dir.to_string_lossy().to_string())
}

pub(crate) fn resolve_destination(
    file_name: &str,
    custom_dest_dir: Option<&str>,
    config: &AppConfig,
) -> (PathBuf, String, String) {
    let classified = classify_file(Path::new(file_name), config);
    if let Some(custom) = custom_dest_dir {
        let dest = PathBuf::from(custom);
        let folder = folder_display_name(&dest);
        let color = classified
            .map(|c| c.color_token)
            .unwrap_or_else(|| "other".to_string());
        return (dest, folder, color);
    }

    if let Some(result) = classified {
        return (result.dest_dir, result.folder_name, result.color_token);
    }

    let watch_dir = PathBuf::from(&config.watch_dir);
    let folder = folder_display_name(&watch_dir);
    (watch_dir, folder, "other".to_string())
}

pub fn compute_ranges(total_bytes: u64, segments: u32) -> Vec<(u64, u64)> {
    if total_bytes == 0 || segments == 0 {
        return Vec::new();
    }
    let seg_count = (segments as u64).min(total_bytes).max(1);
    let base = total_bytes / seg_count;
    let remainder = total_bytes % seg_count;

    let mut ranges = Vec::with_capacity(seg_count as usize);
    let mut start = 0u64;
    for i in 0..seg_count {
        let extra = if i < remainder { 1 } else { 0 };
        let len = base + extra;
        let end = start + len - 1;
        ranges.push((start, end));
        start = end + 1;
    }
    ranges
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn sanitize_download_name(raw: &str) -> String {
    // Keep only the final path segment to prevent traversal.
    let base = raw
        .rsplit(['/', '\\'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or("");

    let stripped: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();

    let collapsed = stripped
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = collapsed.trim().trim_end_matches(['.', ' ']);

    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "descarga.bin".to_string();
    }

    let safe = guard_reserved_windows_name(trimmed);
    truncate_filename_preserving_ext(&safe, 180)
}

fn guard_reserved_windows_name(name: &str) -> String {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let is_reserved = matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        format!("_{}", name)
    } else {
        name.to_string()
    }
}

fn truncate_filename_preserving_ext(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }
    let path = Path::new(name);
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let ext_len = ext.chars().count();
    if ext_len >= max_chars {
        return name.chars().take(max_chars).collect();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let keep = max_chars.saturating_sub(ext_len);
    let truncated_stem: String = stem.chars().take(keep).collect();
    format!("{}{}", truncated_stem.trim_end_matches(['.', ' ']), ext)
}

fn parse_content_disposition(header_val: &str) -> Option<String> {
    let mut fallback_filename: Option<String> = None;

    for raw_part in header_val.split(';') {
        let part = raw_part.trim();
        let Some((key_raw, val_raw)) = part.split_once('=') else {
            continue;
        };
        let key = key_raw.trim().to_ascii_lowercase();
        let val = val_raw.trim();

        if key == "filename*" {
            // RFC 5987 format: charset'language'percent-encoded-value
            if let Some((_, encoded)) = val.split_once("''") {
                let decoded = percent_decode(encoded.trim_matches('"'));
                let cleaned = sanitize_download_name(&decoded);
                if cleaned != "descarga.bin" {
                    return Some(cleaned);
                }
            }
        } else if key == "filename" {
            let unquoted = if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
                val[1..val.len() - 1]
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\")
            } else {
                val.trim_matches('"').to_string()
            };
            let cleaned = sanitize_download_name(&unquoted);
            if cleaned != "descarga.bin" {
                fallback_filename = Some(cleaned);
            }
        }
    }

    fallback_filename
}

pub fn extract_file_name(url: &str, content_disposition: Option<&str>) -> String {
    if let Some(cd) = content_disposition {
        if let Some(parsed) = parse_content_disposition(cd) {
            return parsed;
        }
    }

    let path_str = Url::parse(url)
        .ok()
        .map(|u| u.path().to_string())
        .unwrap_or_else(|| {
            let without_frag = url.split('#').next().unwrap_or(url);
            without_frag.split('?').next().unwrap_or(without_frag).to_string()
        });

    if let Some(last_segment) = path_str.rsplit('/').find(|seg| !seg.is_empty()) {
        let decoded = percent_decode(last_segment);
        let sanitized = sanitize_download_name(&decoded);
        if sanitized != "descarga.bin" {
            return sanitized;
        }
    }

    "descarga.bin".to_string()
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_part) = header_val.split_once('/')?;
    let trimmed = total_part.trim();
    if trimmed == "*" {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

fn header_str<'a>(resp: &'a reqwest::Response, name: &reqwest::header::HeaderName) -> Option<&'a str> {
    resp.headers().get(name).and_then(|v| v.to_str().ok())
}

fn build_worker_client() -> Client {
    Client::builder()
        .tcp_nodelay(true)
        .tcp_keepalive(Some(Duration::from_secs(15)))
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(12))
        .http2_adaptive_window(true)
        .http2_initial_stream_window_size(Some(4 * 1024 * 1024))
        .http2_initial_connection_window_size(Some(16 * 1024 * 1024))
        .pool_max_idle_per_host(4)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn extension_from_mime(content_type: &str) -> Option<&'static str> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/x-matroska" => Some("mkv"),
        "video/quicktime" => Some("mov"),
        "video/x-msvideo" => Some("avi"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" => Some("m4a"),
        "audio/ogg" => Some("ogg"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "audio/flac" => Some("flac"),
        "application/pdf" => Some("pdf"),
        "application/zip" | "application/x-zip-compressed" => Some("zip"),
        "application/x-rar-compressed" | "application/vnd.rar" => Some("rar"),
        "application/x-7z-compressed" => Some("7z"),
        "application/gzip" => Some("gz"),
        "application/x-msdownload" => Some("exe"),
        "application/x-msi" => Some("msi"),
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

fn has_file_extension(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())
}

fn finalize_file_name(
    final_url: &str,
    cd: Option<&str>,
    content_type: Option<&str>,
    suggested: Option<&str>,
    force_file_name: bool,
) -> String {
    let sanitized_suggested = suggested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_download_name)
        .filter(|s| !s.is_empty() && s != "descarga.bin");

    let base = if force_file_name {
        if let Some(s) = sanitized_suggested {
            s
        } else if cd.is_some() {
            extract_file_name(final_url, cd)
        } else {
            extract_file_name(final_url, None)
        }
    } else if cd.is_some() {
        extract_file_name(final_url, cd)
    } else if let Some(s) = sanitized_suggested {
        s
    } else {
        extract_file_name(final_url, None)
    };

    let with_ext = if !has_file_extension(&base) {
        if let Some(ext) = content_type.and_then(extension_from_mime) {
            format!("{}.{}", base, ext)
        } else {
            base
        }
    } else {
        base
    };

    truncate_filename_preserving_ext(&with_ext, 120)
}

fn apply_request_headers(
    mut req: reqwest::RequestBuilder,
    opts: &DownloadRequestOptions,
) -> reqwest::RequestBuilder {
    let ua = opts
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(USER_AGENT_STR);
    req = req
        .header(USER_AGENT, ua)
        .header(ACCEPT, "*/*")
        .header(ACCEPT_ENCODING, "identity")
        .header(ACCEPT_LANGUAGE, "es-ES,es;q=0.9,en;q=0.8");

    if let Some(cookie) = opts
        .cookies
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        req = req.header(COOKIE, cookie);
    }
    if let Some(referer) = opts
        .referer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        req = req.header(REFERER, referer);
    }
    req
}

async fn probe_url(
    client: &Client,
    url: &str,
    opts: &DownloadRequestOptions,
) -> anyhow::Result<ProbeInfo> {
    let head_result = apply_request_headers(client.head(url), opts).send().await;

    let mut fallback_needed = true;
    let mut head_info: Option<ProbeInfo> = None;

    if let Ok(resp) = head_result {
        let status = resp.status();
        if status.is_success() {
            let accept_ranges = header_str(&resp, &ACCEPT_RANGES)
                .map(|v| v.to_ascii_lowercase().contains("bytes"))
                .unwrap_or(false);
            let content_range = header_str(&resp, &CONTENT_RANGE);
            let supports_ranges =
                accept_ranges || status == StatusCode::PARTIAL_CONTENT || content_range.is_some();
            let total_bytes = content_range
                .and_then(parse_content_range_total)
                .or_else(|| {
                    header_str(&resp, &CONTENT_LENGTH).and_then(|v| v.trim().parse::<u64>().ok())
                });
            let cd = header_str(&resp, &CONTENT_DISPOSITION);
            let ct = header_str(&resp, &CONTENT_TYPE);
            let final_url = resp.url().to_string();
            let file_name = finalize_file_name(
                &final_url,
                cd,
                ct,
                opts.suggested_file_name.as_deref(),
                opts.force_file_name,
            );

            let opaque_without_meta = cd.is_none()
                && (!has_file_extension(&file_name) || file_name.len() > 50);

            head_info = Some(ProbeInfo {
                final_url,
                supports_ranges,
                total_bytes,
                file_name,
            });
            fallback_needed = opaque_without_meta;
        } else if status != StatusCode::FORBIDDEN
            && status != StatusCode::METHOD_NOT_ALLOWED
            && status != StatusCode::NOT_IMPLEMENTED
            && status != StatusCode::BAD_REQUEST
        {
            bail!("El servidor respondió con HTTP {}", status.as_u16());
        }
    }

    if !fallback_needed {
        if let Some(info) = head_info {
            return Ok(info);
        }
    }

    // Fall back to ranged GET (first byte only) when HEAD fails, returns 403/405,
    // or lacks Content-Disposition/extension metadata.
    let resp_res = apply_request_headers(client.get(url), opts)
        .header(RANGE, "bytes=0-0")
        .send()
        .await;

    let resp = match resp_res {
        Ok(r) => r,
        Err(err) => {
            if let Some(info) = head_info {
                return Ok(info);
            }
            return Err(err).context("No se pudo conectar con el servidor de descarga");
        }
    };

    let status = resp.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        if let Some(info) = head_info {
            return Ok(info);
        }
        bail!("El servidor respondió con HTTP {}", status.as_u16());
    }

    let accept_ranges = header_str(&resp, &ACCEPT_RANGES)
        .map(|v| v.to_ascii_lowercase().contains("bytes"))
        .unwrap_or(false);
    let content_range = header_str(&resp, &CONTENT_RANGE);
    let supports_ranges =
        accept_ranges || status == StatusCode::PARTIAL_CONTENT || content_range.is_some();
    let total_bytes = content_range
        .and_then(parse_content_range_total)
        .or_else(|| {
            header_str(&resp, &CONTENT_LENGTH).and_then(|v| v.trim().parse::<u64>().ok())
        });
    let cd = header_str(&resp, &CONTENT_DISPOSITION);
    let ct = header_str(&resp, &CONTENT_TYPE);
    let final_url = resp.url().to_string();
    let file_name = finalize_file_name(
        &final_url,
        cd,
        ct,
        opts.suggested_file_name.as_deref(),
        opts.force_file_name,
    );

    drop(resp);

    Ok(ProbeInfo {
        final_url,
        supports_ranges,
        total_bytes,
        file_name,
    })
}

fn is_current_run(inner: &ManagerInner, id: &str, run_id: u64, control: &AtomicU8) -> bool {
    if control.load(Ordering::Acquire) != FLAG_RUNNING {
        return false;
    }
    inner
        .active
        .lock()
        .ok()
        .and_then(|map| map.get(id).map(|h| h.run_id == run_id))
        .unwrap_or(false)
}

fn release_active_handle(inner: &ManagerInner, id: &str, run_id: u64) {
    if let Ok(mut map) = inner.active.lock() {
        if map.get(id).is_some_and(|h| h.run_id == run_id) {
            map.remove(id);
        }
    }
}

fn update_snapshot<F>(
    inner: &ManagerInner,
    id: &str,
    persist: bool,
    on_update: &OnUpdateCallback,
    mutate: F,
) where
    F: FnOnce(&mut DownloadTaskSnapshot),
{
    let snapshots = {
        let Ok(mut tasks) = inner.tasks.lock() else {
            return;
        };
        let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        mutate(task);
        if persist {
            let _ = persist_downloads(&inner.state_file, &tasks);
        }
        tasks.clone()
    };
    on_update(snapshots);
}

#[allow(clippy::too_many_arguments)]
async fn run_download_task(
    inner: Arc<ManagerInner>,
    id: String,
    run_id: u64,
    control: Arc<AtomicU8>,
    custom_dest_dir: Option<String>,
    preserve_existing_dest: bool,
    config: AppConfig,
    on_update: OnUpdateCallback,
    on_complete: OnCompleteCallback,
) {
    let (original_url, segments_total, existing_dest_dir, existing_folder_name, existing_color) = {
        let Ok(tasks) = inner.tasks.lock() else {
            release_active_handle(&inner, &id, run_id);
            return;
        };
        let Some(task) = tasks.iter().find(|t| t.id == id) else {
            release_active_handle(&inner, &id, run_id);
            return;
        };
        (
            task.url.clone(),
            task.segments_total.clamp(MIN_SEGMENTS, MAX_SEGMENTS),
            task.dest_dir.clone(),
            task.folder_name.clone(),
            task.color_token.clone(),
        )
    };

    if !is_current_run(&inner, &id, run_id, &control) {
        finalize_interrupted(&inner, &id, run_id, &control, &on_update);
        return;
    }

    update_snapshot(&inner, &id, true, &on_update, |task| {
        task.status = DownloadStatus::Probing;
        task.error = None;
        task.speed_bps = 0;
        task.eta_seconds = None;
        task.segments_active = 0;
    });

    let req_opts = inner
        .request_headers
        .lock()
        .ok()
        .and_then(|map| map.get(&id).cloned())
        .unwrap_or_default();

    let probe = match probe_url(&inner.client, &original_url, &req_opts).await {
        Ok(info) => info,
        Err(err) => {
            if control.load(Ordering::Acquire) != FLAG_RUNNING
                || is_superseded(&inner, &id, run_id)
            {
                finalize_interrupted(&inner, &id, run_id, &control, &on_update);
            } else {
                update_snapshot(&inner, &id, true, &on_update, |task| {
                    task.status = DownloadStatus::Failed;
                    task.error = Some(err.to_string());
                    task.speed_bps = 0;
                    task.eta_seconds = None;
                    task.segments_active = 0;
                });
                release_active_handle(&inner, &id, run_id);
            }
            return;
        }
    };

    if !is_current_run(&inner, &id, run_id, &control) {
        finalize_interrupted(&inner, &id, run_id, &control, &on_update);
        return;
    }

    let (dest_dir, folder_name, color_token) = if preserve_existing_dest
        && custom_dest_dir.is_none()
        && !existing_dest_dir.trim().is_empty()
    {
        (
            PathBuf::from(existing_dest_dir),
            existing_folder_name,
            existing_color,
        )
    } else {
        resolve_destination(&probe.file_name, custom_dest_dir.as_deref(), &config)
    };

    let Some(task_parts_dir) = parts_dir_for(&inner.parts_root, &id) else {
        update_snapshot(&inner, &id, true, &on_update, |task| {
            task.status = DownloadStatus::Failed;
            task.error = Some("Identificador de descarga inválido".to_string());
        });
        release_active_handle(&inner, &id, run_id);
        return;
    };

    if let Err(err) = fs::create_dir_all(&task_parts_dir) {
        update_snapshot(&inner, &id, true, &on_update, |task| {
            task.status = DownloadStatus::Failed;
            task.error = Some(format!("No se pudo preparar carpeta temporal: {}", err));
        });
        release_active_handle(&inner, &id, run_id);
        return;
    }

    let use_multi = probe.supports_ranges
        && probe
            .total_bytes
            .is_some_and(|total| total >= MULTI_SEGMENT_MIN_BYTES)
        && segments_total > 1;

    update_snapshot(&inner, &id, true, &on_update, |task| {
        task.file_name = probe.file_name.clone();
        task.dest_dir = dest_dir.to_string_lossy().to_string();
        task.folder_name = folder_name.clone();
        task.color_token = color_token.clone();
        task.total_bytes = probe.total_bytes;
        task.supports_ranges = probe.supports_ranges;
        task.status = DownloadStatus::Downloading;
        task.error = None;
    });

    let download_result = if use_multi {
        let total = probe.total_bytes.unwrap_or(0);
        download_multi_segment(
            inner.clone(),
            &id,
            run_id,
            control.clone(),
            &probe,
            total,
            segments_total,
            &task_parts_dir,
            &dest_dir,
            &req_opts,
            &on_update,
        )
        .await
    } else {
        download_single_stream(
            inner.clone(),
            &id,
            run_id,
            control.clone(),
            &probe,
            &task_parts_dir,
            &dest_dir,
            &req_opts,
            &on_update,
        )
        .await
    };

    match download_result {
        Ok(DownloadOutcome::Interrupted) => {
            finalize_interrupted(&inner, &id, run_id, &control, &on_update);
        }
        Ok(DownloadOutcome::Completed {
            final_path,
            size_bytes,
            created_folder,
        }) => {
            cleanup_parts_dir(&inner.parts_root, &id);

            let extension = extract_extension(&probe.file_name);
            let final_path_str = final_path.to_string_lossy().to_string();
            update_snapshot(&inner, &id, true, &on_update, |task| {
                task.status = DownloadStatus::Completed;
                task.final_path = Some(final_path_str);
                task.total_bytes = Some(size_bytes);
                task.downloaded_bytes = size_bytes;
                task.speed_bps = 0;
                task.eta_seconds = None;
                task.segments_active = 0;
                task.error = None;
            });
            release_active_handle(&inner, &id, run_id);

            on_complete(CompletedDownload {
                id,
                url: original_url,
                final_path,
                folder_name,
                extension,
                size_bytes,
                created_folder,
                color_token,
            });
        }
        Err(err) => {
            if control.load(Ordering::Acquire) != FLAG_RUNNING
                || is_superseded(&inner, &id, run_id)
            {
                finalize_interrupted(&inner, &id, run_id, &control, &on_update);
            } else {
                update_snapshot(&inner, &id, true, &on_update, |task| {
                    task.status = DownloadStatus::Failed;
                    task.error = Some(err.to_string());
                    task.speed_bps = 0;
                    task.eta_seconds = None;
                    task.segments_active = 0;
                });
                release_active_handle(&inner, &id, run_id);
            }
        }
    }
}

fn is_superseded(inner: &ManagerInner, id: &str, run_id: u64) -> bool {
    inner
        .active
        .lock()
        .ok()
        .is_some_and(|map| map.get(id).is_some_and(|h| h.run_id != run_id))
}

fn finalize_interrupted(
    inner: &ManagerInner,
    id: &str,
    run_id: u64,
    control: &AtomicU8,
    on_update: &OnUpdateCallback,
) {
    if is_superseded(inner, id, run_id) {
        return;
    }

    let flag = control.load(Ordering::Acquire);
    release_active_handle(inner, id, run_id);

    if flag == FLAG_CANCEL {
        cleanup_parts_dir(&inner.parts_root, id);
        update_snapshot(inner, id, true, on_update, |task| {
            task.status = DownloadStatus::Cancelled;
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
        });
    } else {
        update_snapshot(inner, id, true, on_update, |task| {
            if task.status != DownloadStatus::Cancelled && task.status != DownloadStatus::Completed
            {
                task.status = DownloadStatus::Paused;
            }
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
        });
    }
}

enum DownloadOutcome {
    Completed {
        final_path: PathBuf,
        size_bytes: u64,
        created_folder: bool,
    },
    Interrupted,
}

enum SegmentOutcome {
    Complete,
    Interrupted,
}

fn spawn_progress_ticker(
    inner: Arc<ManagerInner>,
    id: String,
    run_id: u64,
    control: Arc<AtomicU8>,
    downloaded: Arc<AtomicU64>,
    active_segments: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    total_bytes: Option<u64>,
    initial_bytes: u64,
    on_update: OnUpdateCallback,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_bytes = initial_bytes;
        let mut last_time = Instant::now();
        let mut smoothed_speed: f64 = 0.0;

        loop {
            tokio::time::sleep(Duration::from_millis(TICK_INTERVAL_MS)).await;
            if stop.load(Ordering::Acquire) || !is_current_run(&inner, &id, run_id, &control) {
                break;
            }

            let now = Instant::now();
            let dt = now.duration_since(last_time).as_secs_f64().max(0.001);
            let current = downloaded.load(Ordering::Relaxed);
            let delta = current.saturating_sub(last_bytes);
            let instant_speed = delta as f64 / dt;

            if smoothed_speed <= 0.0 {
                smoothed_speed = instant_speed;
            } else {
                smoothed_speed = smoothed_speed * 0.65 + instant_speed * 0.35;
            }

            let speed_bps = smoothed_speed.round().max(0.0) as u64;
            let eta_seconds = match (total_bytes, speed_bps > 0) {
                (Some(total), true) => Some(total.saturating_sub(current) / speed_bps),
                _ => None,
            };
            let seg_active = active_segments.load(Ordering::Relaxed);

            update_snapshot(&inner, &id, false, &on_update, |task| {
                if task.status == DownloadStatus::Downloading {
                    task.downloaded_bytes = current;
                    task.speed_bps = speed_bps;
                    task.eta_seconds = eta_seconds;
                    task.segments_active = seg_active;
                }
            });

            last_bytes = current;
            last_time = now;
        }
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedRange {
    current: u64,
    end: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RangesState {
    url: String,
    total_bytes: u64,
    ranges: Vec<SavedRange>,
}

struct WorkSegment {
    current: Arc<AtomicU64>,
    end: Arc<AtomicU64>,
    in_progress: bool,
}

struct WorkQueue {
    segments: Vec<WorkSegment>,
}

impl WorkQueue {
    fn from_saved(ranges: Vec<SavedRange>) -> Self {
        let segments = ranges
            .into_iter()
            .filter(|r| r.current <= r.end)
            .map(|r| WorkSegment {
                current: Arc::new(AtomicU64::new(r.current)),
                end: Arc::new(AtomicU64::new(r.end)),
                in_progress: false,
            })
            .collect();
        Self { segments }
    }

    fn claim_initial(&mut self, index: usize) -> Option<(usize, Arc<AtomicU64>, Arc<AtomicU64>)> {
        let seg = self.segments.get_mut(index)?;
        if seg.in_progress {
            return None;
        }
        let cur = seg.current.load(Ordering::Acquire);
        let end = seg.end.load(Ordering::Acquire);
        if cur > end {
            return None;
        }
        seg.in_progress = true;
        Some((index, seg.current.clone(), seg.end.clone()))
    }

    /// Claim an unclaimed range first; otherwise steal the trailing half of the largest active range.
    fn claim_or_steal(&mut self) -> Option<(usize, Arc<AtomicU64>, Arc<AtomicU64>)> {
        // 1. Any unclaimed pending range (e.g., released after HTTP 429/503 step-down)
        for (idx, seg) in self.segments.iter_mut().enumerate() {
            if !seg.in_progress {
                let cur = seg.current.load(Ordering::Acquire);
                let end = seg.end.load(Ordering::Acquire);
                if cur <= end {
                    seg.in_progress = true;
                    return Some((idx, seg.current.clone(), seg.end.clone()));
                }
            }
        }

        // 2. Steal trailing half of the active segment with the most remaining bytes
        let mut best_idx: Option<usize> = None;
        let mut best_rem: u64 = 0;
        let mut best_cur: u64 = 0;
        let mut best_end: u64 = 0;

        for (idx, seg) in self.segments.iter().enumerate() {
            if !seg.in_progress {
                continue;
            }
            let cur = seg.current.load(Ordering::Acquire);
            let end = seg.end.load(Ordering::Acquire);
            if end >= cur {
                let rem = end - cur + 1;
                if rem > best_rem {
                    best_rem = rem;
                    best_cur = cur;
                    best_end = end;
                    best_idx = Some(idx);
                }
            }
        }

        let target_idx = best_idx?;
        if best_rem < MIN_STEAL_BYTES {
            return None;
        }

        // Split strictly past current cursor so neither worker overlaps bytes.
        let mid = best_cur + best_rem / 2;
        if mid >= best_end {
            return None;
        }

        // Atomically shrink donor segment's end FIRST before creating stolen tail.
        let prev_end = self.segments[target_idx].end.fetch_min(mid, Ordering::AcqRel);
        if prev_end <= mid {
            return None;
        }

        let new_start = mid + 1;
        let cur_arc = Arc::new(AtomicU64::new(new_start));
        let end_arc = Arc::new(AtomicU64::new(prev_end));
        let new_idx = self.segments.len();
        self.segments.push(WorkSegment {
            current: cur_arc.clone(),
            end: end_arc.clone(),
            in_progress: true,
        });

        Some((new_idx, cur_arc, end_arc))
    }

    fn release(&mut self, index: usize) {
        if let Some(seg) = self.segments.get_mut(index) {
            seg.in_progress = false;
        }
    }

    fn remaining_ranges(&self) -> Vec<SavedRange> {
        self.segments
            .iter()
            .filter_map(|seg| {
                let cur = seg.current.load(Ordering::Acquire);
                let end = seg.end.load(Ordering::Acquire);
                if cur <= end {
                    Some(SavedRange { current: cur, end })
                } else {
                    None
                }
            })
            .collect()
    }

    fn has_remaining(&self) -> bool {
        self.segments.iter().any(|seg| {
            seg.current.load(Ordering::Acquire) <= seg.end.load(Ordering::Acquire)
        })
    }
}

fn write_all_at_offset(file: &File, mut offset: u64, mut data: &[u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !data.is_empty() {
            let written = file.seek_write(data, offset)?;
            if written == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "seek_write wrote 0 bytes",
                ));
            }
            offset += written as u64;
            data = &data[written..];
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::FileExt;
        file.write_all_at(data, offset)
    }
}

async fn flush_chunk_buffer(
    file: Arc<File>,
    offset: u64,
    buffer: Vec<u8>,
) -> anyhow::Result<Vec<u8>> {
    if buffer.is_empty() {
        return Ok(buffer);
    }
    tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        write_all_at_offset(&file, offset, &buffer)
            .context("Error escribiendo bloque en disco")?;
        let mut reused = buffer;
        reused.clear();
        Ok(reused)
    })
    .await
    .context("Error en tarea de escritura")?
}

fn load_or_init_payload(
    task_parts_dir: &Path,
    url: &str,
    total_bytes: u64,
    worker_count: u32,
) -> anyhow::Result<(PathBuf, Vec<SavedRange>, u64)> {
    let payload_path = task_parts_dir.join("payload.part");
    let ranges_path = task_parts_dir.join("ranges.json");

    if payload_path.exists() && ranges_path.exists() {
        if let (Ok(meta), Ok(raw)) = (fs::metadata(&payload_path), fs::read_to_string(&ranges_path)) {
            if meta.len() == total_bytes {
                if let Ok(state) = serde_json::from_str::<RangesState>(&raw) {
                    if state.url == url && state.total_bytes == total_bytes {
                        let remaining: u64 = state
                            .ranges
                            .iter()
                            .filter(|r| r.current <= r.end)
                            .map(|r| r.end - r.current + 1)
                            .sum();
                        let done = total_bytes.saturating_sub(remaining);
                        return Ok((payload_path, state.ranges, done));
                    }
                }
            }
        }
    }

    // Fresh pre-allocated single payload file (zero fragmentation & 0 ms assembly!)
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&payload_path)
        .context("No se pudo crear archivo temporal preasignado")?;
    file.set_len(total_bytes)
        .context("No se pudo preasignar espacio en disco")?;
    drop(file);

    let initial_ranges: Vec<SavedRange> = compute_ranges(total_bytes, worker_count)
        .into_iter()
        .map(|(start, end)| SavedRange { current: start, end })
        .collect();

    Ok((payload_path, initial_ranges, 0))
}

fn persist_ranges_state(
    task_parts_dir: &Path,
    url: &str,
    total_bytes: u64,
    ranges: Vec<SavedRange>,
) {
    let ranges_path = task_parts_dir.join("ranges.json");
    let state = RangesState {
        url: url.to_string(),
        total_bytes,
        ranges,
    };
    if let Ok(json) = serde_json::to_string(&state) {
        let _ = fs::write(ranges_path, json);
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_multi_segment(
    inner: Arc<ManagerInner>,
    id: &str,
    run_id: u64,
    control: Arc<AtomicU8>,
    probe: &ProbeInfo,
    total_bytes: u64,
    segments_total: u32,
    task_parts_dir: &Path,
    dest_dir: &Path,
    req_opts: &DownloadRequestOptions,
    on_update: &OnUpdateCallback,
) -> anyhow::Result<DownloadOutcome> {
    let min_split_count = (total_bytes / MULTI_SEGMENT_MIN_BYTES).max(1) as u32;
    let worker_count = segments_total.min(min_split_count).clamp(MIN_SEGMENTS, MAX_SEGMENTS);

    let (payload_path, saved_ranges, initial_bytes) =
        load_or_init_payload(task_parts_dir, &probe.final_url, total_bytes, worker_count)?;

    let shared_file = Arc::new(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&payload_path)
            .context("No se pudo abrir archivo temporal para escritura paralela")?,
    );

    let queue = Arc::new(Mutex::new(WorkQueue::from_saved(saved_ranges)));
    let initial_claims = queue
        .lock()
        .map(|q| q.segments.len())
        .unwrap_or(0)
        .min(worker_count as usize);

    let downloaded = Arc::new(AtomicU64::new(initial_bytes));
    let active_segments = Arc::new(AtomicU32::new(0));
    let stop_ticker = Arc::new(AtomicBool::new(false));
    let first_error = Arc::new(Mutex::new(None::<anyhow::Error>));

    update_snapshot(&inner, id, false, on_update, |task| {
        task.downloaded_bytes = initial_bytes;
        task.segments_active = 0;
    });

    let ticker = spawn_progress_ticker(
        inner.clone(),
        id.to_string(),
        run_id,
        control.clone(),
        downloaded.clone(),
        active_segments.clone(),
        stop_ticker.clone(),
        Some(total_bytes),
        initial_bytes,
        on_update.clone(),
    );

    let mut handles = Vec::with_capacity(worker_count as usize);
    for worker_idx in 0..(worker_count as usize) {
        // Dedicated client per worker ensures independent TCP sockets even under HTTP/2!
        let client = build_worker_client();
        let url = probe.final_url.clone();
        let file = shared_file.clone();
        let queue_clone = queue.clone();
        let control_clone = control.clone();
        let downloaded_clone = downloaded.clone();
        let active_clone = active_segments.clone();
        let seg_opts = req_opts.clone();
        let err_slot = first_error.clone();
        let prefer_idx = if worker_idx < initial_claims {
            Some(worker_idx)
        } else {
            None
        };

        handles.push(tokio::spawn(async move {
            run_worker_loop(
                client,
                url,
                total_bytes,
                file,
                queue_clone,
                prefer_idx,
                control_clone,
                downloaded_clone,
                active_clone,
                seg_opts,
                err_slot,
            )
            .await;
        }));
    }

    for handle in handles {
        let _ = handle.await;
    }

    stop_ticker.store(true, Ordering::Release);
    let _ = ticker.await;

    // Close shared file handle before rename/move.
    drop(shared_file);

    let remaining = queue
        .lock()
        .map(|q| q.remaining_ranges())
        .unwrap_or_default();
    let current_downloaded = downloaded.load(Ordering::Relaxed);

    if !is_superseded(&inner, id, run_id) {
        update_snapshot(&inner, id, true, on_update, |task| {
            task.downloaded_bytes = current_downloaded.min(total_bytes);
            task.speed_bps = 0;
            task.eta_seconds = None;
            task.segments_active = 0;
        });
    }

    if control.load(Ordering::Acquire) != FLAG_RUNNING {
        if control.load(Ordering::Acquire) == FLAG_PAUSE {
            persist_ranges_state(task_parts_dir, &probe.final_url, total_bytes, remaining);
        }
        return Ok(DownloadOutcome::Interrupted);
    }

    if !remaining.is_empty() {
        persist_ranges_state(task_parts_dir, &probe.final_url, total_bytes, remaining);
        let err = first_error
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_else(|| anyhow!("No se pudieron completar todos los segmentos de la descarga"));
        return Err(err);
    }

    // All ranges covered: move pre-allocated payload.part directly (0 ms assembly, zero re-copy!).
    update_snapshot(&inner, id, false, on_update, |task| {
        task.status = DownloadStatus::Assembling;
        task.downloaded_bytes = total_bytes;
        task.speed_bps = 0;
        task.eta_seconds = None;
        task.segments_active = 0;
    });

    let dest_dir_owned = dest_dir.to_path_buf();
    let file_name_owned = probe.file_name.clone();
    let (final_path, created_folder) =
        tokio::task::spawn_blocking(move || -> anyhow::Result<(PathBuf, bool)> {
            let disk_len = fs::metadata(&payload_path)
                .with_context(|| format!("No se pudo verificar {:?}", payload_path))?
                .len();
            if disk_len != total_bytes {
                bail!("Tamaño final inconsistente ({} / {} bytes)", disk_len, total_bytes);
            }
            let created_folder = !dest_dir_owned.exists();
            if created_folder {
                fs::create_dir_all(&dest_dir_owned).with_context(|| {
                    format!("No se pudo crear carpeta destino {:?}", dest_dir_owned)
                })?;
            }
            let final_path = resolve_unique_path(&dest_dir_owned, &file_name_owned);
            move_part_to_destination(&payload_path, &final_path, total_bytes)?;
            Ok((final_path, created_folder))
        })
        .await
        .context("Error al mover descarga al destino")??;

    Ok(DownloadOutcome::Completed {
        final_path,
        size_bytes: total_bytes,
        created_folder,
    })
}

enum RangeFetchResult {
    Complete,
    Interrupted,
    RateLimited,
}

#[allow(clippy::too_many_arguments)]
async fn run_worker_loop(
    client: Client,
    url: String,
    total_bytes: u64,
    file: Arc<File>,
    queue: Arc<Mutex<WorkQueue>>,
    mut initial_idx: Option<usize>,
    control: Arc<AtomicU8>,
    downloaded: Arc<AtomicU64>,
    active_segments: Arc<AtomicU32>,
    req_opts: DownloadRequestOptions,
    first_error: Arc<Mutex<Option<anyhow::Error>>>,
) {
    struct ActiveGuard(Arc<AtomicU32>);
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }

    active_segments.fetch_add(1, Ordering::Relaxed);
    let _active_guard = ActiveGuard(active_segments.clone());
    let mut write_buf = Vec::with_capacity(WRITE_BUFFER_BYTES);

    loop {
        if control.load(Ordering::Acquire) != FLAG_RUNNING {
            break;
        }

        let next_claim = {
            let Ok(mut q) = queue.lock() else {
                break;
            };
            if let Some(idx) = initial_idx.take() {
                q.claim_initial(idx).or_else(|| q.claim_or_steal())
            } else {
                q.claim_or_steal()
            }
        };

        let Some((seg_idx, cur_atomic, end_atomic)) = next_claim else {
            break;
        };

        let res = fetch_dynamic_segment(
            &client,
            &url,
            total_bytes,
            &file,
            &cur_atomic,
            &end_atomic,
            &mut write_buf,
            &control,
            &downloaded,
            &req_opts,
        )
        .await;

        match res {
            Ok(RangeFetchResult::Complete) => {
                if let Ok(mut q) = queue.lock() {
                    q.release(seg_idx);
                }
            }
            Ok(RangeFetchResult::Interrupted) => {
                if let Ok(mut q) = queue.lock() {
                    q.release(seg_idx);
                }
                break;
            }
            Ok(RangeFetchResult::RateLimited) => {
                if let Ok(mut q) = queue.lock() {
                    q.release(seg_idx);
                }
                // Step down gracefully when other workers are already making progress!
                if active_segments.load(Ordering::Acquire) > 1 {
                    break;
                }
                // We are the last worker alive: brief backoff and continue.
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
            Err(err) => {
                let has_more = queue.lock().map(|mut q| {
                    q.release(seg_idx);
                    q.has_remaining()
                }).unwrap_or(false);

                if control.load(Ordering::Acquire) == FLAG_RUNNING {
                    // Only surface error if this worker couldn't recover and no other worker survives.
                    if let Ok(mut slot) = first_error.lock() {
                        if slot.is_none() {
                            *slot = Some(err);
                        }
                    }
                    if !has_more || active_segments.load(Ordering::Acquire) <= 1 {
                        break;
                    }
                }
                break;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_dynamic_segment(
    client: &Client,
    url: &str,
    total_bytes: u64,
    file: &Arc<File>,
    cur_atomic: &AtomicU64,
    end_atomic: &AtomicU64,
    write_buf: &mut Vec<u8>,
    control: &AtomicU8,
    downloaded: &AtomicU64,
    req_opts: &DownloadRequestOptions,
) -> anyhow::Result<RangeFetchResult> {
    let mut attempt: u32 = 0;

    loop {
        if control.load(Ordering::Acquire) != FLAG_RUNNING {
            return Ok(RangeFetchResult::Interrupted);
        }

        let start_pos = cur_atomic.load(Ordering::Acquire);
        let target_end = end_atomic.load(Ordering::Acquire);
        if start_pos > target_end {
            return Ok(RangeFetchResult::Complete);
        }

        let range_header = format!("bytes={}-{}", start_pos, target_end);
        let attempt_res = async {
            let resp = apply_request_headers(client.get(url), req_opts)
                .header(RANGE, range_header)
                .send()
                .await
                .context("Error de conexión al descargar segmento")?;

            let status = resp.status();
            if status == StatusCode::TOO_MANY_REQUESTS
                || status == StatusCode::SERVICE_UNAVAILABLE
            {
                return Ok(RangeFetchResult::RateLimited);
            }

            let valid_partial = status == StatusCode::PARTIAL_CONTENT;
            let valid_full_single = status == StatusCode::OK
                && start_pos == 0
                && target_end + 1 == total_bytes;

            if !valid_partial && !valid_full_single {
                bail!("El servidor no aceptó el rango solicitado (HTTP {})", status.as_u16());
            }

            let mut cursor = start_pos;
            let mut buf_start_offset = cursor;
            write_buf.clear();

            let mut stream = resp.bytes_stream();
            while let Some(chunk_res) = stream.next().await {
                if control.load(Ordering::Acquire) != FLAG_RUNNING {
                    if !write_buf.is_empty() {
                        let moved = std::mem::take(write_buf);
                        let reused = flush_chunk_buffer(file.clone(), buf_start_offset, moved).await?;
                        *write_buf = reused;
                        cur_atomic.store(cursor, Ordering::Release);
                    }
                    return Ok(RangeFetchResult::Interrupted);
                }

                let chunk = chunk_res.context("Error leyendo datos del servidor")?;
                // Re-read end_atomic in case another idle worker stole our trailing half!
                let live_end = end_atomic.load(Ordering::Acquire);
                if cursor > live_end {
                    break;
                }

                let allowed = (live_end - cursor + 1) as usize;
                let to_copy = chunk.len().min(allowed);
                if to_copy == 0 {
                    break;
                }

                if write_buf.is_empty() {
                    buf_start_offset = cursor;
                }
                write_buf.extend_from_slice(&chunk[..to_copy]);
                cursor += to_copy as u64;
                downloaded.fetch_add(to_copy as u64, Ordering::Relaxed);

                if write_buf.len() >= WRITE_BUFFER_BYTES {
                    let moved = std::mem::take(write_buf);
                    let reused = flush_chunk_buffer(file.clone(), buf_start_offset, moved).await?;
                    *write_buf = reused;
                    cur_atomic.store(cursor, Ordering::Release);
                    buf_start_offset = cursor;
                }

                if cursor > live_end {
                    break;
                }
            }

            if !write_buf.is_empty() {
                let moved = std::mem::take(write_buf);
                let reused = flush_chunk_buffer(file.clone(), buf_start_offset, moved).await?;
                *write_buf = reused;
            }
            cur_atomic.store(cursor, Ordering::Release);

            let live_end = end_atomic.load(Ordering::Acquire);
            if cursor <= live_end {
                bail!(
                    "Conexión cerrada antes de completar segmento ({} / {} bytes)",
                    cursor,
                    live_end + 1
                );
            }
            Ok(RangeFetchResult::Complete)
        }
        .await;

        match attempt_res {
            Ok(outcome) => return Ok(outcome),
            Err(err) => {
                if control.load(Ordering::Acquire) != FLAG_RUNNING {
                    return Ok(RangeFetchResult::Interrupted);
                }
                attempt += 1;
                if attempt > MAX_RETRIES {
                    return Err(err);
                }
                tokio::time::sleep(Duration::from_millis(250 * attempt as u64)).await;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_single_stream(
    inner: Arc<ManagerInner>,
    id: &str,
    run_id: u64,
    control: Arc<AtomicU8>,
    probe: &ProbeInfo,
    task_parts_dir: &Path,
    dest_dir: &Path,
    req_opts: &DownloadRequestOptions,
    on_update: &OnUpdateCallback,
) -> anyhow::Result<DownloadOutcome> {
    let part_path = task_parts_dir.join("single.part");
    let mut existing = if probe.supports_ranges {
        tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0)
    } else {
        0
    };

    if let Some(total) = probe.total_bytes {
        if existing > total {
            existing = 0;
        }
    }

    let downloaded = Arc::new(AtomicU64::new(existing));
    let active_segments = Arc::new(AtomicU32::new(1));
    let stop_ticker = Arc::new(AtomicBool::new(false));

    let ticker = spawn_progress_ticker(
        inner.clone(),
        id.to_string(),
        run_id,
        control.clone(),
        downloaded.clone(),
        active_segments.clone(),
        stop_ticker.clone(),
        probe.total_bytes,
        existing,
        on_update.clone(),
    );

    let stream_res = async {
        let mut req = apply_request_headers(inner.client.get(&probe.final_url), req_opts);
        if probe.supports_ranges && existing > 0 {
            req = req.header(RANGE, format!("bytes={}-", existing));
        }

        let resp = req
            .send()
            .await
            .context("No se pudo iniciar la descarga")?;
        let status = resp.status();
        if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
            bail!("El servidor respondió con HTTP {}", status.as_u16());
        }

        let append = status == StatusCode::PARTIAL_CONTENT && existing > 0;
        if !append {
            existing = 0;
            downloaded.store(0, Ordering::Relaxed);
        }

        let raw_file = if append {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await
                .context("No se pudo abrir archivo temporal")?
        } else {
            tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part_path)
                .await
                .context("No se pudo crear archivo temporal")?
        };
        let mut file = AsyncBufWriter::with_capacity(WRITE_BUFFER_BYTES, raw_file);

        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            if control.load(Ordering::Acquire) != FLAG_RUNNING {
                let _ = file.flush().await;
                return Ok(SegmentOutcome::Interrupted);
            }
            let chunk = chunk_res.context("Error leyendo datos de la descarga")?;
            file.write_all(&chunk)
                .await
                .context("Error escribiendo archivo temporal")?;
            existing += chunk.len() as u64;
            downloaded.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }

        file.flush().await.context("Error finalizando archivo temporal")?;
        drop(file);
        Ok(SegmentOutcome::Complete)
    }
    .await;

    stop_ticker.store(true, Ordering::Release);
    let _ = ticker.await;
    active_segments.store(0, Ordering::Relaxed);

    match stream_res {
        Ok(SegmentOutcome::Interrupted) => return Ok(DownloadOutcome::Interrupted),
        Ok(SegmentOutcome::Complete) => {}
        Err(err) => {
            if control.load(Ordering::Acquire) != FLAG_RUNNING {
                return Ok(DownloadOutcome::Interrupted);
            }
            return Err(err);
        }
    }

    if control.load(Ordering::Acquire) != FLAG_RUNNING {
        return Ok(DownloadOutcome::Interrupted);
    }

    if let Some(expected_total) = probe.total_bytes {
        if existing != expected_total {
            bail!(
                "Descarga incompleta ({} / {} bytes)",
                existing,
                expected_total
            );
        }
    }

    update_snapshot(&inner, id, false, on_update, |task| {
        task.status = DownloadStatus::Assembling;
        task.downloaded_bytes = existing;
        task.speed_bps = 0;
        task.eta_seconds = None;
        task.segments_active = 0;
    });

    let dest_dir_owned = dest_dir.to_path_buf();
    let file_name_owned = probe.file_name.clone();
    let expected_size = existing;

    let (final_path, created_folder) = tokio::task::spawn_blocking(move || -> anyhow::Result<(PathBuf, bool)> {
        let created_folder = !dest_dir_owned.exists();
        if created_folder {
            fs::create_dir_all(&dest_dir_owned)
                .with_context(|| format!("No se pudo crear carpeta destino {:?}", dest_dir_owned))?;
        }

        let final_path = resolve_unique_path(&dest_dir_owned, &file_name_owned);
        move_part_to_destination(&part_path, &final_path, expected_size)?;
        Ok((final_path, created_folder))
    })
    .await
    .context("Error al mover descarga al destino")??;

    Ok(DownloadOutcome::Completed {
        final_path,
        size_bytes: expected_size,
        created_folder,
    })
}

fn move_part_to_destination(source: &Path, final_path: &Path, expected_size: u64) -> anyhow::Result<()> {
    match fs::rename(source, final_path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let copied = fs::copy(source, final_path).with_context(|| {
                format!("No se pudo copiar descarga hacia {:?}", final_path)
            })?;
            let disk_len = fs::metadata(final_path)
                .with_context(|| format!("No se pudo verificar destino {:?}", final_path))?
                .len();
            if copied != expected_size || disk_len != expected_size {
                let _ = fs::remove_file(final_path);
                bail!(
                    "Verificación de copia incompleta ({} / {} bytes)",
                    disk_len,
                    expected_size
                );
            }
            let _ = fs::remove_file(source);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_config;
    use std::sync::mpsc;
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn run_async<F: std::future::Future<Output = ()>>(future: F) {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(future);
    }

    async fn spawn_mock_http_server(
        payload: Arc<Vec<u8>>,
        support_ranges: bool,
        file_name: &'static str,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let url = format!("http://{}/files/{}", addr, file_name);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let data = payload.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::with_capacity(2048);
                    let mut tmp = [0u8; 1024];
                    loop {
                        let Ok(n) = socket.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }

                    let req = String::from_utf8_lossy(&buf);
                    let mut lines = req.lines();
                    let first_line = lines.next().unwrap_or("");
                    let method = first_line.split_whitespace().next().unwrap_or("GET");

                    let range_header = lines.find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("range") {
                            Some(v.trim().to_string())
                        } else {
                            None
                        }
                    });

                    let total = data.len();
                    let disposition = format!("attachment; filename=\"{}\"", file_name);

                    if method.eq_ignore_ascii_case("HEAD") {
                        let accept = if support_ranges {
                            "Accept-Ranges: bytes\r\n"
                        } else {
                            ""
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{}Content-Disposition: {}\r\nConnection: close\r\n\r\n",
                            total, accept, disposition
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                        let _ = socket.shutdown().await;
                        return;
                    }

                    if support_ranges {
                        if let Some(range) = range_header.and_then(|r| r.strip_prefix("bytes=").map(str::to_string)) {
                            if let Some((s_str, e_str)) = range.split_once('-') {
                                let start = s_str.trim().parse::<usize>().unwrap_or(0);
                                let end = if e_str.trim().is_empty() {
                                    total.saturating_sub(1)
                                } else {
                                    e_str.trim().parse::<usize>().unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1))
                                };
                                if start <= end && start < total {
                                    let slice = &data[start..=end];
                                    let resp = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nContent-Disposition: {}\r\nConnection: close\r\n\r\n",
                                        slice.len(), start, end, total, disposition
                                    );
                                    let _ = socket.write_all(resp.as_bytes()).await;
                                    let _ = socket.write_all(slice).await;
                                    let _ = socket.shutdown().await;
                                    return;
                                }
                            }
                        }
                    }

                    let accept = if support_ranges {
                        "Accept-Ranges: bytes\r\n"
                    } else {
                        ""
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{}Content-Disposition: {}\r\nConnection: close\r\n\r\n",
                        total, accept, disposition
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        (url, handle)
    }

    #[test]
    fn parses_and_sanitizes_filenames() {
        assert_eq!(
            extract_file_name(
                "https://example.com/dl?id=1",
                Some("attachment; filename*=UTF-8''reporte%20final%20%C3%A9.pdf")
            ),
            "reporte final é.pdf"
        );
        assert_eq!(
            extract_file_name(
                "https://example.com/dl?id=2",
                Some("attachment; filename=\"factura:2026*01?.pdf\"")
            ),
            "factura202601.pdf"
        );
        assert_eq!(
            extract_file_name("https://example.com/assets/mi%20imagen%3C1%3E%7C2.png?v=3", None),
            "mi imagen12.png"
        );
        assert_eq!(
            extract_file_name("https://example.com/", None),
            "descarga.bin"
        );
    }

    #[test]
    fn computes_exact_contiguous_ranges() {
        let even = compute_ranges(12, 4);
        assert_eq!(even, vec![(0, 2), (3, 5), (6, 8), (9, 11)]);

        for (total, segs) in [(10u64, 3u32), (100, 7), (3_000_000, 8), (5, 16)] {
            let ranges = compute_ranges(total, segs);
            assert!(!ranges.is_empty());
            assert_eq!(ranges.first().unwrap().0, 0);
            assert_eq!(ranges.last().unwrap().1, total - 1);
            let mut cursor = 0u64;
            for (start, end) in ranges {
                assert_eq!(start, cursor, "gap or overlap detected");
                assert!(start <= end);
                cursor = end + 1;
            }
            assert_eq!(cursor, total);
        }
    }

    #[test]
    fn downloads_multi_segment_range_accurately() {
        run_async(async {
            let storage = tempdir().expect("storage tempdir");
            let dest = tempdir().expect("dest tempdir");

            let size = 3 * 1024 * 1024usize;
            let payload: Arc<Vec<u8>> = Arc::new(
                (0..size)
                    .map(|i| ((i.wrapping_mul(31) ^ (i >> 7)) & 0xFF) as u8)
                    .collect(),
            );

            let (url, server) = spawn_mock_http_server(payload.clone(), true, "archivo_3mb.bin").await;
            let manager = DownloadManager::with_storage_dir(storage.path().to_path_buf());
            let mut cfg = default_config();
            cfg.watch_dir = dest.path().to_string_lossy().to_string();

            let (tx, rx) = mpsc::channel();
            let on_update: OnUpdateCallback = Arc::new(|_| {});
            let on_complete: OnCompleteCallback = Arc::new(move |done| {
                let _ = tx.send(done);
            });

            let snap = manager
                .start_download(
                    url,
                    4,
                    Some(dest.path().to_string_lossy().to_string()),
                    cfg,
                    on_update,
                    on_complete,
                )
                .expect("start download");

            let completed = rx
                .recv_timeout(Duration::from_secs(20))
                .expect("download completed");

            assert_eq!(completed.id, snap.id);
            assert_eq!(completed.size_bytes, size as u64);
            let saved = fs::read(&completed.final_path).expect("read final file");
            assert_eq!(saved.len(), payload.len());
            assert_eq!(saved, *payload);

            // Internal temp parts directory must be cleaned up.
            let parts_dir = storage.path().join("parts").join(&snap.id);
            assert!(!parts_dir.exists());

            // Snapshot reflects Completed status.
            let list = manager.list_snapshots();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].status, DownloadStatus::Completed);
            assert!(list[0].supports_ranges);

            server.abort();
        });
    }

    #[test]
    fn falls_back_to_single_stream_when_no_ranges() {
        run_async(async {
            let storage = tempdir().expect("storage tempdir");
            let dest = tempdir().expect("dest tempdir");

            let size = 512 * 1024usize;
            let payload: Arc<Vec<u8>> = Arc::new(
                (0..size)
                    .map(|i| ((i.wrapping_mul(17) + 3) & 0xFF) as u8)
                    .collect(),
            );

            let (url, server) = spawn_mock_http_server(payload.clone(), false, "simple.dat").await;
            let manager = DownloadManager::with_storage_dir(storage.path().to_path_buf());
            let mut cfg = default_config();
            cfg.watch_dir = dest.path().to_string_lossy().to_string();

            let (tx, rx) = mpsc::channel();
            let on_update: OnUpdateCallback = Arc::new(|_| {});
            let on_complete: OnCompleteCallback = Arc::new(move |done| {
                let _ = tx.send(done);
            });

            let snap = manager
                .start_download(
                    url,
                    8,
                    Some(dest.path().to_string_lossy().to_string()),
                    cfg,
                    on_update,
                    on_complete,
                )
                .expect("start download");

            let completed = rx
                .recv_timeout(Duration::from_secs(20))
                .expect("download completed");

            assert_eq!(completed.id, snap.id);
            assert_eq!(completed.size_bytes, size as u64);
            let saved = fs::read(&completed.final_path).expect("read final file");
            assert_eq!(saved, *payload);

            let parts_dir = storage.path().join("parts").join(&snap.id);
            assert!(!parts_dir.exists());

            let list = manager.list_snapshots();
            assert_eq!(list[0].status, DownloadStatus::Completed);
            assert!(!list[0].supports_ranges);

            server.abort();
        });
    }

    #[test]
    fn infers_extension_from_content_type_and_forwards_auth_headers() {
        assert_eq!(extension_from_mime("video/mp4; codecs=avc1"), Some("mp4"));
        assert_eq!(extension_from_mime("application/pdf"), Some("pdf"));
        assert_eq!(extension_from_mime("application/octet-stream"), None);

        let name = finalize_file_name(
            "https://example.com/eyJtZWRpYUlkIjoiYWJjMTIzIn0",
            None,
            Some("video/mp4"),
            None,
            false,
        );
        assert!(name.ends_with(".mp4"), "expected .mp4 extension in {}", name);

        run_async(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local_addr");
            let url = format!("http://{}/opaque_token_video", addr);
            let payload: Arc<Vec<u8>> = Arc::new(vec![42u8; 64 * 1024]);
            let saw_cookie = Arc::new(AtomicBool::new(false));
            let saw_referer = Arc::new(AtomicBool::new(false));
            let sc = saw_cookie.clone();
            let sr = saw_referer.clone();

            let server = tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        break;
                    };
                    let data = payload.clone();
                    let sc = sc.clone();
                    let sr = sr.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let method = req.lines().next().unwrap_or("").split_whitespace().next().unwrap_or("GET");
                        for line in req.lines() {
                            if line.to_ascii_lowercase().starts_with("cookie:") && line.contains("sid=secret123") {
                                sc.store(true, Ordering::Relaxed);
                            }
                            if line.to_ascii_lowercase().starts_with("referer:") && line.contains("https://example.com/") {
                                sr.store(true, Ordering::Relaxed);
                            }
                        }
                        if method.eq_ignore_ascii_case("HEAD") {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n",
                                data.len()
                            );
                            let _ = socket.write_all(resp.as_bytes()).await;
                        } else {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n",
                                data.len()
                            );
                            let _ = socket.write_all(resp.as_bytes()).await;
                            let _ = socket.write_all(&data).await;
                        }
                        let _ = socket.shutdown().await;
                    });
                }
            });

            let storage = tempdir().expect("storage");
            let dest = tempdir().expect("dest");
            let manager = DownloadManager::with_storage_dir(storage.path().to_path_buf());
            let mut cfg = default_config();
            cfg.watch_dir = dest.path().to_string_lossy().to_string();

            let (tx, rx) = mpsc::channel();
            manager
                .start_download_with_options(
                    url,
                    4,
                    DownloadRequestOptions {
                        custom_dest_dir: Some(dest.path().to_string_lossy().to_string()),
                        cookies: Some("sid=secret123".to_string()),
                        referer: Some("https://example.com/".to_string()),
                        ..Default::default()
                    },
                    cfg,
                    Arc::new(|_| {}),
                    Arc::new(move |done| {
                        let _ = tx.send(done);
                    }),
                )
                .expect("start");

            let done = rx.recv_timeout(Duration::from_secs(15)).expect("complete");
            assert!(done.final_path.to_string_lossy().ends_with(".mp4"));
            assert!(saw_cookie.load(Ordering::Relaxed));
            assert!(saw_referer.load(Ordering::Relaxed));
            server.abort();
        });
    }

    #[test]
    fn gracefully_steps_down_on_429_rate_limit() {
        run_async(async {
            let size = 4 * 1024 * 1024usize;
            let payload: Arc<Vec<u8>> = Arc::new(
                (0..size)
                    .map(|i| ((i.wrapping_mul(13) ^ (i >> 5)) & 0xFF) as u8)
                    .collect(),
            );
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local_addr");
            let url = format!("http://{}/video_4mb.mp4", addr);
            let inflight = Arc::new(AtomicU32::new(0));

            let server = tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        break;
                    };
                    let data = payload.clone();
                    let inflight = inflight.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let method = req.lines().next().unwrap_or("").split_whitespace().next().unwrap_or("GET");
                        if method.eq_ignore_ascii_case("HEAD") {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n",
                                data.len()
                            );
                            let _ = socket.write_all(resp.as_bytes()).await;
                            let _ = socket.shutdown().await;
                            return;
                        }

                        let active = inflight.fetch_add(1, Ordering::Relaxed) + 1;
                        if active > 2 {
                            inflight.fetch_sub(1, Ordering::Relaxed);
                            let _ = socket
                                .write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                            let _ = socket.shutdown().await;
                            return;
                        }

                        let range_header = req.lines().find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            if k.trim().eq_ignore_ascii_case("range") {
                                Some(v.trim().to_string())
                            } else {
                                None
                            }
                        });
                        if let Some(range) = range_header.and_then(|r| r.strip_prefix("bytes=").map(str::to_string)) {
                            if let Some((s, e)) = range.split_once('-') {
                                let start = s.trim().parse::<usize>().unwrap_or(0);
                                let end = e.trim().parse::<usize>().unwrap_or(data.len() - 1).min(data.len() - 1);
                                let slice = &data[start..=end];
                                let resp = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                    slice.len(), start, end, data.len()
                                );
                                let _ = socket.write_all(resp.as_bytes()).await;
                                let _ = socket.write_all(slice).await;
                            }
                        }
                        let _ = socket.shutdown().await;
                        inflight.fetch_sub(1, Ordering::Relaxed);
                    });
                }
            });

            let storage = tempdir().expect("storage");
            let dest = tempdir().expect("dest");
            let manager = DownloadManager::with_storage_dir(storage.path().to_path_buf());
            let mut cfg = default_config();
            cfg.watch_dir = dest.path().to_string_lossy().to_string();

            let (tx, rx) = mpsc::channel();
            manager
                .start_download(
                    url,
                    2,
                    Some(dest.path().to_string_lossy().to_string()),
                    cfg,
                    Arc::new(|_| {}),
                    Arc::new(move |done| {
                        let _ = tx.send(done);
                    }),
                )
                .expect("start");

            let done = rx.recv_timeout(Duration::from_secs(20)).expect("complete");
            assert_eq!(done.size_bytes, size as u64);
            let saved = fs::read(&done.final_path).expect("read");
            assert_eq!(saved.len(), size);
            server.abort();
        });
    }
}
