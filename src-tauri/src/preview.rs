use crate::models::{
    AppConfig, ArchiveEntryPreview, FilePreviewData, FolderEntryPreview, PreviewSlide,
};
use crate::smart::read_origin_domain;
use chrono::{DateTime, Local};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Read, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

const MAX_REGISTERED_FILES: usize = 32;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const MAX_TEXT_PREVIEW_BYTES: usize = 128 * 1024;
const MAX_OFFICE_XML_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DOCX_PARAGRAPHS: usize = 400;
const MAX_DOCX_TEXT_BYTES: usize = 64 * 1024;
const MAX_TABLE_ROWS: usize = 100;
const MAX_CSV_ROWS: usize = 80;
const MAX_TABLE_COLS: usize = 20;
const MAX_SLIDES: usize = 30;
const MAX_ARCHIVE_ENTRIES: usize = 150;
const MAX_FOLDER_ENTRIES: usize = 120;

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "svg", "avif",
];
const DIM_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "webm", "m4v", "mov"];
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "ogg", "m4a", "aac", "flac", "opus"];
const TEXT_EXTENSIONS: &[&str] = &[
    "txt",
    "md",
    "json",
    "xml",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "env",
    "log",
    "sql",
    "html",
    "htm",
    "css",
    "scss",
    "js",
    "jsx",
    "ts",
    "tsx",
    "mjs",
    "cjs",
    "rs",
    "py",
    "java",
    "kt",
    "cs",
    "cpp",
    "c",
    "h",
    "hpp",
    "go",
    "rb",
    "php",
    "sh",
    "ps1",
    "bat",
    "cmd",
    "gitignore",
    "editorconfig",
    "lock",
    "sln",
    "csproj",
    "gradle",
    "properties",
    "tex",
];

// ============================================================
// Token-gated local HTTP Range streaming server for media & PDF
// ============================================================

pub struct PreviewMediaServer {
    pub port: u16,
    token: String,
    entries: Arc<Mutex<VecDeque<(String, PathBuf)>>>,
}

impl PreviewMediaServer {
    pub fn register_file(&self, path: &Path) -> String {
        let normalized = normalize_preview_path(path);
        let target_key = normalized.to_string_lossy().to_lowercase();

        let id = if let Ok(mut queue) = self.entries.lock() {
            if let Some(pos) = queue
                .iter()
                .position(|(_, p)| p.to_string_lossy().to_lowercase() == target_key)
            {
                let (existing_id, existing_path) = queue.remove(pos).unwrap();
                queue.push_back((existing_id.clone(), existing_path));
                existing_id
            } else {
                let new_id = Uuid::new_v4().simple().to_string();
                queue.push_back((new_id.clone(), normalized));
                while queue.len() > MAX_REGISTERED_FILES {
                    queue.pop_front();
                }
                new_id
            }
        } else {
            Uuid::new_v4().simple().to_string()
        };

        format!(
            "http://127.0.0.1:{}/preview/{}/{}",
            self.port, self.token, id
        )
    }

    fn resolve_id(&self, token: &str, id: &str) -> Option<PathBuf> {
        if !constant_time_eq(token.as_bytes(), self.token.as_bytes()) {
            return None;
        }
        let guard = self.entries.lock().ok()?;
        guard
            .iter()
            .find(|(entry_id, _)| entry_id == id)
            .map(|(_, path)| path.clone())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn prepare_server() -> Option<(Arc<PreviewMediaServer>, std::net::TcpListener)> {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    std_listener.set_nonblocking(true).ok()?;
    let port = std_listener.local_addr().ok()?.port();
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let server = Arc::new(PreviewMediaServer {
        port,
        token,
        entries: Arc::new(Mutex::new(VecDeque::new())),
    });
    Some((server, std_listener))
}

async fn run_accept_loop(server: Arc<PreviewMediaServer>, std_listener: std::net::TcpListener) {
    let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else {
        return;
    };
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let srv = Arc::clone(&server);
        tokio::spawn(async move {
            let _ = handle_media_connection(stream, srv).await;
        });
    }
}

pub fn start_preview_server() -> Option<Arc<PreviewMediaServer>> {
    let (server, std_listener) = prepare_server()?;
    let server_bg = Arc::clone(&server);
    tauri::async_runtime::spawn(async move {
        run_accept_loop(server_bg, std_listener).await;
    });
    Some(server)
}

fn mime_type_for_ext(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "opus" => "audio/opus",
        "json" => "application/json",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "txt" | "md" | "log" => "text/plain; charset=utf-8",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_byte_range(header_val: &str, total_len: u64) -> Result<(u64, u64), ()> {
    let trimmed = header_val.trim();
    let spec = trimmed
        .strip_prefix("bytes=")
        .or_else(|| trimmed.strip_prefix("BYTES="))
        .ok_or(())?;
    // Support single byte range
    let first = spec.split(',').next().unwrap_or("").trim();
    let (start_str, end_str) = first.split_once('-').ok_or(())?;
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if total_len == 0 {
        return Err(());
    }

    if start_str.is_empty() {
        // Suffix range: bytes=-N
        let suffix: u64 = end_str.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total_len.saturating_sub(suffix);
        return Ok((start, total_len - 1));
    }

    let start: u64 = start_str.parse().map_err(|_| ())?;
    if start >= total_len {
        return Err(());
    }
    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        let parsed_end: u64 = end_str.parse().map_err(|_| ())?;
        parsed_end.min(total_len - 1)
    };
    if end < start {
        return Err(());
    }
    Ok((start, end))
}

async fn write_simple_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        status,
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn handle_media_connection(
    mut stream: TcpStream,
    server: Arc<PreviewMediaServer>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > 32 * 1024 {
            write_simple_response(&mut stream, "431 Request Header Fields Too Large", "").await;
            return Ok(());
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.split("\r\n");
    let Some(req_line) = lines.next() else {
        write_simple_response(&mut stream, "400 Bad Request", "").await;
        return Ok(());
    };
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");

    if method.eq_ignore_ascii_case("OPTIONS") {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range\r\nConnection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await?;
        stream.flush().await?;
        return Ok(());
    }

    let is_head = method.eq_ignore_ascii_case("HEAD");
    if !is_head && !method.eq_ignore_ascii_case("GET") {
        write_simple_response(&mut stream, "405 Method Not Allowed", "Method Not Allowed").await;
        return Ok(());
    }

    let clean_path = raw_target.split('?').next().unwrap_or(raw_target);
    let Some(rest) = clean_path.strip_prefix("/preview/") else {
        write_simple_response(&mut stream, "404 Not Found", "Not Found").await;
        return Ok(());
    };
    let Some((token, id)) = rest.split_once('/') else {
        write_simple_response(&mut stream, "404 Not Found", "Not Found").await;
        return Ok(());
    };

    let Some(file_path) = server.resolve_id(token, id) else {
        write_simple_response(&mut stream, "404 Not Found", "Not Found").await;
        return Ok(());
    };

    let mut range_header: Option<String> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
                break;
            }
        }
    }

    let mut file = match tokio::fs::File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => {
            write_simple_response(&mut stream, "404 Not Found", "File Not Found").await;
            return Ok(());
        }
    };
    let total_len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let ext = file_path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();
    let content_type = mime_type_for_ext(&ext);

    let (status_line, start, end, content_range_hdr) = if let Some(ref rh) = range_header {
        match parse_byte_range(rh, total_len) {
            Ok((s, e)) => (
                "HTTP/1.1 206 Partial Content",
                s,
                e,
                format!("Content-Range: bytes {}-{}/{}\r\n", s, e, total_len),
            ),
            Err(_) => {
                let resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    total_len
                );
                stream.write_all(resp.as_bytes()).await?;
                stream.flush().await?;
                return Ok(());
            }
        }
    } else if total_len == 0 {
        ("HTTP/1.1 200 OK", 0, 0, String::new())
    } else {
        ("HTTP/1.1 200 OK", 0, total_len - 1, String::new())
    };

    let content_length = if total_len == 0 { 0 } else { end - start + 1 };
    let headers = format!(
        "{}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{}Accept-Ranges: bytes\r\nContent-Disposition: inline\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: private, max-age=60\r\nConnection: close\r\n\r\n",
        status_line, content_type, content_length, content_range_hdr
    );
    stream.write_all(headers.as_bytes()).await?;

    if !is_head && content_length > 0 {
        if start > 0 {
            file.seek(SeekFrom::Start(start)).await?;
        }
        let mut remaining = content_length;
        let mut chunk = vec![0u8; STREAM_CHUNK_BYTES];
        while remaining > 0 {
            let to_read = (remaining as usize).min(STREAM_CHUNK_BYTES);
            let n = file.read(&mut chunk[..to_read]).await?;
            if n == 0 {
                break;
            }
            if stream.write_all(&chunk[..n]).await.is_err() {
                break;
            }
            remaining -= n as u64;
        }
    }

    let _ = stream.flush().await;
    Ok(())
}

// ============================================================
// Preview builder & format parsers
// ============================================================

fn normalize_preview_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        PathBuf::from(stripped)
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

fn format_system_time(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.to_rfc3339()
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

fn base_preview(path: &Path, config: &AppConfig, is_dir: bool) -> FilePreviewData {
    let meta = fs::metadata(path).ok();
    let size_bytes = if is_dir {
        0
    } else {
        meta.as_ref().map(|m| m.len()).unwrap_or(0)
    };
    let modified_at = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .map(format_system_time)
        .unwrap_or_else(|| format_system_time(SystemTime::UNIX_EPOCH));
    let created_at = meta
        .as_ref()
        .and_then(|m| m.created().ok())
        .map(format_system_time);
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let extension = if is_dir {
        String::new()
    } else {
        path.extension()
            .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
            .unwrap_or_default()
    };
    let parent_dir = path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let color_token = if is_dir {
        "folder".to_string()
    } else {
        resolve_color_token(&extension, config)
    };
    let origin_domain = if is_dir {
        None
    } else {
        read_origin_domain(path)
    };
    let mime_type = if is_dir {
        "inode/directory".to_string()
    } else {
        mime_type_for_ext(&extension).to_string()
    };

    FilePreviewData {
        kind: "unsupported".to_string(),
        file_name,
        extension,
        full_path: path.to_string_lossy().to_string(),
        parent_dir,
        size_bytes,
        modified_at,
        created_at,
        color_token,
        origin_domain,
        mime_type,
        media_url: None,
        image_width: None,
        image_height: None,
        text_content: None,
        text_truncated: false,
        line_count: None,
        paragraphs: Vec::new(),
        table_headers: Vec::new(),
        table_rows: Vec::new(),
        sheet_names: Vec::new(),
        slides: Vec::new(),
        archive_entries: Vec::new(),
        archive_total_entries: 0,
        archive_total_uncompressed_bytes: 0,
        folder_entries: Vec::new(),
        folder_total_items: 0,
        note: None,
    }
}

fn read_text_preview(path: &Path, max_bytes: usize) -> anyhow::Result<(String, bool)> {
    let file = File::open(path)?;
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    file.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
        // Trim any trailing incomplete UTF-8 sequence
        while !buf.is_empty() && std::str::from_utf8(&buf).is_err() {
            let err = std::str::from_utf8(&buf).unwrap_err();
            if err.error_len().is_none() {
                buf.truncate(err.valid_up_to());
                break;
            }
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
    Ok((text, truncated))
}

fn is_likely_text_file(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut sample = Vec::with_capacity(4096);
    if file.take(4096).read_to_end(&mut sample).is_err() {
        return false;
    }
    if sample.is_empty() {
        return true;
    }
    if sample.contains(&0u8) {
        return false;
    }
    match std::str::from_utf8(&sample) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    }
}

fn detect_csv_delimiter(content: &str, ext: &str) -> char {
    if ext == "tsv" {
        return '\t';
    }
    let first_line = content
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    let mut in_quotes = false;
    let mut commas = 0usize;
    let mut semis = 0usize;
    let mut tabs = 0usize;
    for ch in first_line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => commas += 1,
            ';' if !in_quotes => semis += 1,
            '\t' if !in_quotes => tabs += 1,
            _ => {}
        }
    }
    if tabs > commas && tabs > semis {
        '\t'
    } else if semis > commas {
        ';'
    } else {
        ','
    }
}

fn parse_csv_rows(content: &str, delim: char, max_rows: usize, max_cols: usize) -> (Vec<String>, Vec<Vec<String>>, bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();
    let mut truncated = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    current_field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(ch);
            }
            continue;
        }

        if ch == '"' && current_field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            if current_row.len() < max_cols {
                current_row.push(current_field.trim().to_string());
            }
            current_field.clear();
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if current_row.len() < max_cols {
                current_row.push(current_field.trim().to_string());
            }
            current_field.clear();
            let has_data = current_row.iter().any(|c| !c.is_empty());
            if has_data {
                rows.push(std::mem::take(&mut current_row));
                if rows.len() >= max_rows {
                    truncated = chars.peek().is_some();
                    break;
                }
            } else {
                current_row.clear();
            }
        } else {
            current_field.push(ch);
        }
    }

    if !truncated && (!current_field.is_empty() || !current_row.is_empty()) {
        if current_row.len() < max_cols {
            current_row.push(current_field.trim().to_string());
        }
        if current_row.iter().any(|c| !c.is_empty()) {
            rows.push(current_row);
        }
    }

    if rows.is_empty() {
        return (Vec::new(), Vec::new(), truncated);
    }

    let max_seen = rows.iter().map(|r| r.len()).max().unwrap_or(0).min(max_cols);
    for row in &mut rows {
        row.resize(max_seen, String::new());
    }
    let headers = rows.remove(0);
    (headers, rows, truncated)
}

// ---------- Minimal safe XML helpers for Office Open XML ----------

fn unescape_xml(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after = &rest[amp_idx + 1..];
        let Some(semi_idx) = after.find(';') else {
            out.push_str(&rest[amp_idx..]);
            return out;
        };
        let entity = &after[..semi_idx];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                if let Ok(code) = u32::from_str_radix(&entity[2..], 16) {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
            }
            _ if entity.starts_with('#') => {
                if let Ok(code) = entity[1..].parse::<u32>() {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
            }
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &after[semi_idx + 1..];
    }
    out.push_str(rest);
    out
}

fn is_tag_boundary(ch: Option<char>) -> bool {
    matches!(ch, Some('>') | Some('/') | Some(' ') | Some('\t') | Some('\r') | Some('\n'))
}

fn extract_tag_blocks<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open_needle = format!("<{}", tag);
    let close_needle = format!("</{}>", tag);
    let mut results = Vec::new();
    let mut cursor = 0usize;

    while cursor < xml.len() {
        let Some(rel_start) = xml[cursor..].find(&open_needle) else {
            break;
        };
        let start = cursor + rel_start;
        let after_name = start + open_needle.len();
        let next_ch = xml[after_name..].chars().next();
        if !is_tag_boundary(next_ch) {
            cursor = after_name;
            continue;
        }
        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        let gt_pos = after_name + gt_rel;
        let attrs_raw = &xml[after_name..gt_pos];
        if attrs_raw.trim_end().ends_with('/') {
            cursor = gt_pos + 1;
            continue;
        }
        let content_start = gt_pos + 1;
        let Some(close_rel) = xml[content_start..].find(&close_needle) else {
            break;
        };
        let close_pos = content_start + close_rel;
        results.push((attrs_raw, &xml[content_start..close_pos]));
        cursor = close_pos + close_needle.len();
    }

    results
}

fn extract_self_closing_or_open_attrs<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open_needle = format!("<{}", tag);
    let mut results = Vec::new();
    let mut cursor = 0usize;

    while cursor < xml.len() {
        let Some(rel_start) = xml[cursor..].find(&open_needle) else {
            break;
        };
        let start = cursor + rel_start;
        let after_name = start + open_needle.len();
        let next_ch = xml[after_name..].chars().next();
        if !is_tag_boundary(next_ch) {
            cursor = after_name;
            continue;
        }
        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        let gt_pos = after_name + gt_rel;
        let attrs = xml[after_name..gt_pos].trim_end_matches('/').trim();
        results.push(attrs);
        cursor = gt_pos + 1;
    }

    results
}

fn get_xml_attr(attrs: &str, name: &str) -> Option<String> {
    let pattern = format!("{}=\"", name);
    let idx = attrs.find(&pattern)?;
    // Ensure match is not a suffix of another attribute name
    if idx > 0 {
        let prev = attrs[..idx].chars().last()?;
        if !prev.is_whitespace() {
            return None;
        }
    }
    let val_start = idx + pattern.len();
    let end_rel = attrs[val_start..].find('"')?;
    Some(unescape_xml(&attrs[val_start..val_start + end_rel]))
}

fn read_zip_entry_capped(
    archive: &mut zip::ZipArchive<File>,
    entry_name: &str,
    max_bytes: u64,
) -> Option<String> {
    let entry = archive.by_name(entry_name).ok()?;
    let mut buf = Vec::new();
    entry.take(max_bytes).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_docx_paragraph_text(p_xml: &str) -> String {
    let mut out = String::new();
    let mut cursor = 0usize;
    while cursor < p_xml.len() {
        let Some(lt_rel) = p_xml[cursor..].find('<') else {
            break;
        };
        let lt = cursor + lt_rel;
        if p_xml[lt..].starts_with("<w:t") && is_tag_boundary(p_xml[lt + 4..].chars().next()) {
            let Some(gt_rel) = p_xml[lt + 4..].find('>') else {
                break;
            };
            let gt = lt + 4 + gt_rel;
            if p_xml[lt + 4..gt].trim_end().ends_with('/') {
                cursor = gt + 1;
                continue;
            }
            let content_start = gt + 1;
            let Some(end_rel) = p_xml[content_start..].find("</w:t>") else {
                break;
            };
            out.push_str(&unescape_xml(&p_xml[content_start..content_start + end_rel]));
            cursor = content_start + end_rel + 6;
        } else if (p_xml[lt..].starts_with("<w:br")
            && is_tag_boundary(p_xml[lt + 5..].chars().next()))
            || (p_xml[lt..].starts_with("<w:cr")
                && is_tag_boundary(p_xml[lt + 5..].chars().next()))
        {
            out.push('\n');
            cursor = p_xml[lt..].find('>').map(|g| lt + g + 1).unwrap_or(lt + 5);
        } else if p_xml[lt..].starts_with("<w:tab")
            && is_tag_boundary(p_xml[lt + 6..].chars().next())
        {
            out.push('\t');
            cursor = p_xml[lt..].find('>').map(|g| lt + g + 1).unwrap_or(lt + 6);
        } else {
            cursor = lt + 1;
        }
    }
    out
}

fn parse_docx_preview(path: &Path) -> Result<(Vec<String>, bool), ()> {
    let file = File::open(path).map_err(|_| ())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| ())?;
    let doc_xml = read_zip_entry_capped(&mut archive, "word/document.xml", MAX_OFFICE_XML_BYTES)
        .ok_or(())?;

    let mut paragraphs = Vec::new();
    let mut total_bytes = 0usize;
    let mut truncated = false;

    for (_, p_inner) in extract_tag_blocks(&doc_xml, "w:p") {
        let text = extract_docx_paragraph_text(p_inner);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if paragraphs.len() >= MAX_DOCX_PARAGRAPHS || total_bytes >= MAX_DOCX_TEXT_BYTES {
            truncated = true;
            break;
        }
        total_bytes += trimmed.len();
        paragraphs.push(trimmed.to_string());
    }

    Ok((paragraphs, truncated))
}

fn excel_col_index(cell_ref: &str) -> Option<usize> {
    let mut col = 0usize;
    let mut found = false;
    for ch in cell_ref.chars() {
        if ch.is_ascii_alphabetic() {
            found = true;
            col = col * 26 + ((ch.to_ascii_uppercase() as u8 - b'A') as usize + 1);
        } else {
            break;
        }
    }
    if found { Some(col - 1) } else { None }
}

fn parse_xlsx_preview(path: &Path) -> Result<(Vec<String>, Vec<String>, Vec<Vec<String>>, bool), ()> {
    let file = File::open(path).map_err(|_| ())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| ())?;

    let mut sheet_names = Vec::new();
    if let Some(wb_xml) = read_zip_entry_capped(&mut archive, "xl/workbook.xml", MAX_OFFICE_XML_BYTES)
    {
        for attrs in extract_self_closing_or_open_attrs(&wb_xml, "sheet") {
            if let Some(name) = get_xml_attr(attrs, "name") {
                if !name.is_empty() {
                    sheet_names.push(name);
                }
            }
        }
    }

    let mut shared_strings: Vec<String> = Vec::new();
    if let Some(ss_xml) =
        read_zip_entry_capped(&mut archive, "xl/sharedStrings.xml", MAX_OFFICE_XML_BYTES)
    {
        for (_, si_inner) in extract_tag_blocks(&ss_xml, "si") {
            let mut combined = String::new();
            for (_, t_inner) in extract_tag_blocks(si_inner, "t") {
                combined.push_str(&unescape_xml(t_inner));
            }
            shared_strings.push(combined);
        }
    }

    let mut worksheet_candidates: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name();
            if let Some(rest) = name.strip_prefix("xl/worksheets/sheet") {
                if let Some(num_str) = rest.strip_suffix(".xml") {
                    if let Ok(num) = num_str.parse::<usize>() {
                        worksheet_candidates.push((num, name.to_string()));
                    }
                }
            }
        }
    }
    worksheet_candidates.sort_by_key(|(num, _)| *num);
    let sheet_entry_name = worksheet_candidates
        .first()
        .map(|(_, name)| name.clone())
        .ok_or(())?;

    let sheet_xml =
        read_zip_entry_capped(&mut archive, &sheet_entry_name, MAX_OFFICE_XML_BYTES).ok_or(())?;

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut max_col_seen = 0usize;
    let mut truncated = false;

    for (_, row_inner) in extract_tag_blocks(&sheet_xml, "row") {
        if rows.len() >= MAX_TABLE_ROWS {
            truncated = true;
            break;
        }
        let mut row_cells: Vec<String> = Vec::new();
        let mut fallback_col = 0usize;

        for (c_attrs, c_inner) in extract_tag_blocks(row_inner, "c") {
            let col_idx = get_xml_attr(c_attrs, "r")
                .and_then(|r| excel_col_index(&r))
                .unwrap_or(fallback_col);
            fallback_col = col_idx + 1;
            if col_idx >= MAX_TABLE_COLS {
                continue;
            }
            let cell_type = get_xml_attr(c_attrs, "t").unwrap_or_default();
            let value = if cell_type == "inlineStr" {
                let mut text = String::new();
                for (_, is_inner) in extract_tag_blocks(c_inner, "is") {
                    for (_, t_inner) in extract_tag_blocks(is_inner, "t") {
                        text.push_str(&unescape_xml(t_inner));
                    }
                }
                text
            } else {
                let raw_v = extract_tag_blocks(c_inner, "v")
                    .first()
                    .map(|(_, v)| unescape_xml(v))
                    .unwrap_or_default();
                match cell_type.as_str() {
                    "s" => raw_v
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|idx| shared_strings.get(idx).cloned())
                        .unwrap_or(raw_v),
                    "b" => match raw_v.trim() {
                        "1" => "VERDADERO".to_string(),
                        "0" => "FALSO".to_string(),
                        _ => raw_v,
                    },
                    _ => raw_v,
                }
            };

            if row_cells.len() <= col_idx {
                row_cells.resize(col_idx + 1, String::new());
            }
            row_cells[col_idx] = value;
            if col_idx + 1 > max_col_seen {
                max_col_seen = col_idx + 1;
            }
        }

        if row_cells.iter().any(|c| !c.trim().is_empty()) {
            rows.push(row_cells);
        }
    }

    if rows.is_empty() {
        return Ok((sheet_names, Vec::new(), Vec::new(), truncated));
    }

    let width = max_col_seen.min(MAX_TABLE_COLS);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    let headers = rows.remove(0);
    Ok((sheet_names, headers, rows, truncated))
}

fn parse_pptx_preview(path: &Path) -> Result<(Vec<PreviewSlide>, bool), ()> {
    let file = File::open(path).map_err(|_| ())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| ())?;

    let mut slide_entries: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name();
            if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
                if let Some(num_str) = rest.strip_suffix(".xml") {
                    if let Ok(num) = num_str.parse::<usize>() {
                        slide_entries.push((num, name.to_string()));
                    }
                }
            }
        }
    }
    slide_entries.sort_by_key(|(num, _)| *num);
    let truncated = slide_entries.len() > MAX_SLIDES;

    let mut slides = Vec::new();
    for (num, entry_name) in slide_entries.into_iter().take(MAX_SLIDES) {
        let Some(xml) = read_zip_entry_capped(&mut archive, &entry_name, MAX_OFFICE_XML_BYTES)
        else {
            continue;
        };
        let mut lines = Vec::new();
        for (_, p_inner) in extract_tag_blocks(&xml, "a:p") {
            let mut text = String::new();
            for (_, t_inner) in extract_tag_blocks(p_inner, "a:t") {
                text.push_str(&unescape_xml(t_inner));
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
        slides.push(PreviewSlide { number: num, lines });
    }

    Ok((slides, truncated))
}

pub fn build_file_preview(
    raw_path: &Path,
    config: &AppConfig,
    media_server: Option<&PreviewMediaServer>,
) -> Result<FilePreviewData, String> {
    let path = normalize_preview_path(raw_path);
    if !path.exists() {
        return Err("El archivo o carpeta ya no existe en esa ubicación.".to_string());
    }

    let is_dir = path.is_dir();
    let mut data = base_preview(&path, config, is_dir);

    // 1. Folders
    if is_dir {
        data.kind = "folder".to_string();
        let mut children: Vec<FolderEntryPreview> = Vec::new();
        if let Ok(rd) = fs::read_dir(&path) {
            for entry in rd.flatten() {
                let child_path = entry.path();
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                let child_is_dir = ft.is_dir();
                let meta = entry.metadata().ok();
                let size_bytes = if child_is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len()).unwrap_or(0)
                };
                let modified_at = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .map(format_system_time)
                    .unwrap_or_else(|| format_system_time(SystemTime::UNIX_EPOCH));
                children.push(FolderEntryPreview {
                    name: entry.file_name().to_string_lossy().to_string(),
                    full_path: child_path.to_string_lossy().to_string(),
                    is_dir: child_is_dir,
                    size_bytes,
                    modified_at,
                });
            }
        }
        children.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        data.folder_total_items = children.len();
        children.truncate(MAX_FOLDER_ENTRIES);
        data.folder_entries = children;
        return Ok(data);
    }

    let ext = data.extension.as_str();

    // 2. Images
    if IMAGE_EXTENSIONS.contains(&ext) {
        data.kind = "image".to_string();
        if let Some(srv) = media_server {
            data.media_url = Some(srv.register_file(&path));
        }
        if DIM_EXTENSIONS.contains(&ext) {
            if let Ok((w, h)) = image::image_dimensions(&path) {
                data.image_width = Some(w);
                data.image_height = Some(h);
            }
        }
        return Ok(data);
    }

    // 3. PDF
    if ext == "pdf" {
        data.kind = "pdf".to_string();
        if let Some(srv) = media_server {
            data.media_url = Some(srv.register_file(&path));
        } else {
            data.note = Some("Servidor de vista previa no disponible.".to_string());
        }
        return Ok(data);
    }

    // 4. Video & Audio
    if VIDEO_EXTENSIONS.contains(&ext) {
        data.kind = "video".to_string();
        if let Some(srv) = media_server {
            data.media_url = Some(srv.register_file(&path));
        }
        return Ok(data);
    }
    if AUDIO_EXTENSIONS.contains(&ext) {
        data.kind = "audio".to_string();
        if let Some(srv) = media_server {
            data.media_url = Some(srv.register_file(&path));
        }
        return Ok(data);
    }

    // 5. CSV / TSV
    if matches!(ext, "csv" | "tsv") {
        if let Ok((content, file_truncated)) = read_text_preview(&path, MAX_TEXT_PREVIEW_BYTES) {
            let delim = detect_csv_delimiter(&content, ext);
            let (headers, rows, rows_truncated) =
                parse_csv_rows(&content, delim, MAX_CSV_ROWS, MAX_TABLE_COLS);
            data.kind = "csv".to_string();
            data.table_headers = headers;
            data.table_rows = rows;
            data.text_truncated = file_truncated || rows_truncated;
            return Ok(data);
        }
    }

    // 6. Office Open XML (.docx, .xlsx, .pptx)
    if ext == "docx" {
        match parse_docx_preview(&path) {
            Ok((paragraphs, truncated)) => {
                data.kind = "docx".to_string();
                data.text_content = Some(paragraphs.join("\n\n"));
                data.paragraphs = paragraphs;
                data.text_truncated = truncated;
            }
            Err(_) => {
                data.kind = "unsupported".to_string();
                data.note = Some(
                    "No se pudo leer este documento Word (puede estar protegido con contraseña o dañado)."
                        .to_string(),
                );
            }
        }
        return Ok(data);
    }
    if ext == "xlsx" {
        match parse_xlsx_preview(&path) {
            Ok((sheet_names, headers, rows, truncated)) => {
                data.kind = "xlsx".to_string();
                data.sheet_names = sheet_names;
                data.table_headers = headers;
                data.table_rows = rows;
                data.text_truncated = truncated;
            }
            Err(_) => {
                data.kind = "unsupported".to_string();
                data.note = Some(
                    "No se pudo leer este libro de Excel (puede estar protegido con contraseña o dañado)."
                        .to_string(),
                );
            }
        }
        return Ok(data);
    }
    if ext == "pptx" {
        match parse_pptx_preview(&path) {
            Ok((slides, truncated)) => {
                data.kind = "pptx".to_string();
                data.slides = slides;
                data.text_truncated = truncated;
            }
            Err(_) => {
                data.kind = "unsupported".to_string();
                data.note = Some(
                    "No se pudo leer esta presentación PowerPoint (puede estar protegida o dañada)."
                        .to_string(),
                );
            }
        }
        return Ok(data);
    }

    // 7. ZIP archives
    if ext == "zip" {
        if let Ok(file) = File::open(&path) {
            if let Ok(mut archive) = zip::ZipArchive::new(file) {
                let total = archive.len();
                let mut entries = Vec::with_capacity(total.min(MAX_ARCHIVE_ENTRIES));
                let mut total_uncompressed = 0u64;
                for i in 0..total {
                    if let Ok(entry) = archive.by_index(i) {
                        total_uncompressed = total_uncompressed.saturating_add(entry.size());
                        if entries.len() < MAX_ARCHIVE_ENTRIES {
                            entries.push(ArchiveEntryPreview {
                                name: entry.name().to_string(),
                                size_bytes: entry.size(),
                                is_dir: entry.is_dir(),
                            });
                        }
                    }
                }
                data.kind = "archive".to_string();
                data.archive_entries = entries;
                data.archive_total_entries = total;
                data.archive_total_uncompressed_bytes = total_uncompressed;
                return Ok(data);
            }
        }
        data.kind = "unsupported".to_string();
        data.note = Some("No se pudo abrir el archivo ZIP.".to_string());
        return Ok(data);
    }

    // 8. Text / Code / JSON / Markdown (and extensionless UTF-8 files)
    let text_candidate =
        TEXT_EXTENSIONS.contains(&ext) || (ext.is_empty() && is_likely_text_file(&path));
    if text_candidate {
        if let Ok((raw, truncated)) = read_text_preview(&path, MAX_TEXT_PREVIEW_BYTES) {
            let content = if ext == "json" && !truncated {
                serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| serde_json::to_string_pretty(&v).ok())
                    .unwrap_or(raw)
            } else {
                raw
            };
            let line_count = content.lines().count();
            data.kind = "text".to_string();
            data.text_content = Some(content);
            data.text_truncated = truncated;
            data.line_count = Some(line_count);
            return Ok(data);
        }
    }

    // 9. Fallback metadata card
    data.kind = "unsupported".to_string();
    data.note = Some(
        "Este formato no tiene vista previa integrada. Puedes abrirlo directamente con la aplicación predeterminada de Windows."
            .to_string(),
    );
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_config;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    #[test]
    fn previews_text_and_pretty_prints_json() {
        let dir = tempdir().unwrap();
        let cfg = default_config();

        let txt = dir.path().join("notas.txt");
        fs::write(&txt, "linea 1\nlinea 2\nlinea 3").unwrap();
        let res = build_file_preview(&txt, &cfg, None).unwrap();
        assert_eq!(res.kind, "text");
        assert_eq!(res.line_count, Some(3));
        assert!(!res.text_truncated);
        assert!(res.text_content.unwrap().contains("linea 2"));

        let json_path = dir.path().join("config.json");
        fs::write(&json_path, r#"{"a":1,"b":"hola"}"#).unwrap();
        let json_res = build_file_preview(&json_path, &cfg, None).unwrap();
        assert_eq!(json_res.kind, "text");
        let pretty = json_res.text_content.unwrap();
        assert!(pretty.contains("\n  \"a\": 1"));

        let no_ext = dir.path().join("LICENSE");
        fs::write(&no_ext, "MIT License\nCopyright 2026").unwrap();
        let no_ext_res = build_file_preview(&no_ext, &cfg, None).unwrap();
        assert_eq!(no_ext_res.kind, "text");
    }

    #[test]
    fn previews_spanish_semicolon_csv_with_quoted_fields() {
        let dir = tempdir().unwrap();
        let cfg = default_config();
        let csv_path = dir.path().join("reporte.csv");
        fs::write(
            &csv_path,
            "\u{feff}Nombre;Ciudad;Nota\r\n\"Díaz, Eliecer\";\"Coveñas\";\"Aprobado \"\"OK\"\"\"\r\nAna;Bogotá;Pendiente\r\n",
        )
        .unwrap();

        let res = build_file_preview(&csv_path, &cfg, None).unwrap();
        assert_eq!(res.kind, "csv");
        assert_eq!(res.table_headers, vec!["Nombre", "Ciudad", "Nota"]);
        assert_eq!(res.table_rows.len(), 2);
        assert_eq!(res.table_rows[0][0], "Díaz, Eliecer");
        assert_eq!(res.table_rows[0][2], "Aprobado \"OK\"");
    }

    #[test]
    fn previews_docx_xlsx_and_pptx_from_real_zip_packages() {
        let dir = tempdir().unwrap();
        let cfg = default_config();
        let opts = SimpleFileOptions::default();

        // DOCX
        let docx = dir.path().join("contrato.docx");
        {
            let mut zw = zip::ZipWriter::new(File::create(&docx).unwrap());
            zw.start_file("word/document.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><w:document><w:body><w:p><w:pPr/><w:r><w:t>Contrato &amp; Anexo</w:t></w:r></w:p><w:p><w:r><w:t>Segunda linea</w:t></w:r></w:p></w:body></w:document>"#,
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let docx_res = build_file_preview(&docx, &cfg, None).unwrap();
        assert_eq!(docx_res.kind, "docx");
        assert_eq!(docx_res.paragraphs, vec!["Contrato & Anexo", "Segunda linea"]);

        // XLSX
        let xlsx = dir.path().join("presupuesto.xlsx");
        {
            let mut zw = zip::ZipWriter::new(File::create(&xlsx).unwrap());
            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><workbook><sheets><sheet name="Resumen" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zw.start_file("xl/sharedStrings.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><sst><si><t>Item</t></si><si><t>Total</t></si><si><t>Planos</t></si></sst>"#,
            )
            .unwrap();
            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>4500</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let xlsx_res = build_file_preview(&xlsx, &cfg, None).unwrap();
        assert_eq!(xlsx_res.kind, "xlsx");
        assert_eq!(xlsx_res.sheet_names, vec!["Resumen"]);
        assert_eq!(xlsx_res.table_headers, vec!["Item", "Total"]);
        assert_eq!(xlsx_res.table_rows, vec![vec!["Planos", "4500"]]);

        // PPTX
        let pptx = dir.path().join("presentacion.pptx");
        {
            let mut zw = zip::ZipWriter::new(File::create(&pptx).unwrap());
            zw.start_file("ppt/slides/slide1.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?><p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Titulo Principal</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let pptx_res = build_file_preview(&pptx, &cfg, None).unwrap();
        assert_eq!(pptx_res.kind, "pptx");
        assert_eq!(pptx_res.slides.len(), 1);
        assert_eq!(pptx_res.slides[0].number, 1);
        assert_eq!(pptx_res.slides[0].lines, vec!["Titulo Principal"]);
    }

    #[test]
    fn previews_zip_archive_entries_and_folder_contents() {
        let dir = tempdir().unwrap();
        let cfg = default_config();

        let sub = dir.path().join("SubCarpeta");
        fs::create_dir_all(&sub).unwrap();
        fs::write(dir.path().join("alpha.txt"), b"abc").unwrap();

        let folder_res = build_file_preview(dir.path(), &cfg, None).unwrap();
        assert_eq!(folder_res.kind, "folder");
        assert_eq!(folder_res.folder_total_items, 2);
        assert!(folder_res.folder_entries[0].is_dir);
        assert_eq!(folder_res.folder_entries[0].name, "SubCarpeta");

        let zip_path = dir.path().join("paquete.zip");
        {
            let mut zw = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            zw.start_file("docs/readme.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"contenido").unwrap();
            zw.finish().unwrap();
        }
        let zip_res = build_file_preview(&zip_path, &cfg, None).unwrap();
        assert_eq!(zip_res.kind, "archive");
        assert_eq!(zip_res.archive_total_entries, 1);
        assert_eq!(zip_res.archive_total_uncompressed_bytes, 9);
        assert_eq!(zip_res.archive_entries[0].name, "docs/readme.txt");
    }

    #[test]
    fn previews_image_dimensions_and_streams_range_requests() {
        let dir = tempdir().unwrap();
        let cfg = default_config();

        let img_path = dir.path().join("pixel.png");
        let img = image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]));
        img.save(&img_path).unwrap();

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (server, listener) = prepare_server().expect("bind preview server");
            let srv_bg = Arc::clone(&server);
            tokio::spawn(async move {
                run_accept_loop(srv_bg, listener).await;
            });

            let res = build_file_preview(&img_path, &cfg, Some(&server)).unwrap();
            assert_eq!(res.kind, "image");
            assert_eq!(res.image_width, Some(4));
            assert_eq!(res.image_height, Some(2));
            let media_url = res.media_url.expect("media_url present");

            // Request Range: bytes=0-4
            let bin_path = dir.path().join("sample.mp4");
            fs::write(&bin_path, b"0123456789").unwrap();
            let bin_url = server.register_file(&bin_path);
            let url_path = bin_url
                .strip_prefix(&format!("http://127.0.0.1:{}", server.port))
                .unwrap();

            let mut client = TcpStream::connect(("127.0.0.1", server.port))
                .await
                .unwrap();
            let req = format!(
                "GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-4\r\nConnection: close\r\n\r\n",
                url_path
            );
            client.write_all(req.as_bytes()).await.unwrap();
            let mut resp = Vec::new();
            client.read_to_end(&mut resp).await.unwrap();
            let resp_text = String::from_utf8_lossy(&resp);
            assert!(resp_text.starts_with("HTTP/1.1 206 Partial Content\r\n"));
            assert!(resp_text.contains("Content-Range: bytes 0-4/10\r\n"));
            assert!(resp_text.ends_with("01234"));

            // Invalid token must return 404
            let mut bad_client = TcpStream::connect(("127.0.0.1", server.port))
                .await
                .unwrap();
            bad_client
                .write_all(
                    b"GET /preview/badtoken/badid HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            let mut bad_resp = Vec::new();
            bad_client.read_to_end(&mut bad_resp).await.unwrap();
            assert!(String::from_utf8_lossy(&bad_resp).starts_with("HTTP/1.1 404 Not Found"));

            assert!(media_url.contains("/preview/"));
        });
    }
}
