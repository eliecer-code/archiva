use crate::classifier::classify_file_with_origin;
use crate::config::app_config_dir;
use crate::downloader::{
    extract_file_name, sanitize_download_name, validate_http_url, DownloadRequestOptions,
};
use crate::models::PendingDownload;
use crate::{emit_state_updated, make_downloader_callbacks, show_and_position_popup, AppState};
use chrono::Local;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

pub const FOCUS_DOWNLOADS_EVENT: &str = "archiva:focus-downloads";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeDiscovery {
    pub port: u16,
    pub token: String,
    pub exe_path: String,
}

#[derive(Debug, Clone)]
pub struct PendingRemoteDownload {
    pub url: String,
    pub suggested_file_name: Option<String>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InterceptPayload {
    url: String,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    referrer: Option<String>,
    #[serde(default)]
    cookies: Option<String>,
    #[serde(default, rename = "userAgent")]
    user_agent: Option<String>,
    #[serde(default, rename = "fileSize")]
    file_size: Option<u64>,
}

fn extract_origin_domain(referrer: Option<&str>, url: &str) -> Option<String> {
    for candidate in [referrer, Some(url)].into_iter().flatten() {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(parsed) = Url::parse(trimmed) {
            if let Some(host) = parsed.host_str() {
                let clean = host.trim().trim_start_matches("www.").to_lowercase();
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

pub fn bridge_file_path() -> PathBuf {
    app_config_dir().join("bridge.json")
}

fn write_discovery(port: u16, token: &str) {
    let dir = app_config_dir();
    let _ = fs::create_dir_all(&dir);
    let exe_path = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let info = BridgeDiscovery {
        port,
        token: token.to_string(),
        exe_path,
    };
    if let Ok(json) = serde_json::to_string_pretty(&info) {
        let _ = fs::write(bridge_file_path(), json);
    }
}

pub fn start_bridge_server(app: AppHandle) {
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let Ok(local_addr) = listener.local_addr() else {
            return;
        };
        write_discovery(local_addr.port(), &token);

        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let app_conn = app.clone();
            let token_conn = token.clone();
            tauri::async_runtime::spawn(async move {
                let _ = handle_connection(stream, &token_conn, app_conn).await;
            });
        }
    });
}

async fn read_http_request(stream: &mut TcpStream) -> anyhow::Result<(String, String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut temp = [0u8; 4096];
    let header_end;

    loop {
        let n = stream.read(&mut temp).await?;
        if n == 0 {
            anyhow::bail!("EOF before headers");
        }
        buf.extend_from_slice(&temp[..n]);
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            anyhow::bail!("Headers too large");
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
    let mut lines = header_str.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts.next().unwrap_or_default().to_string();
    let path = req_parts.next().unwrap_or_default().to_string();

    let mut content_length: usize = 0;
    let mut token = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_length = vt.parse::<usize>().unwrap_or(0);
            } else if kl == "x-archiva-token" {
                token = vt.to_string();
            }
        }
    }

    if content_length > 2 * 1024 * 1024 {
        anyhow::bail!("Body too large");
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut temp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&temp[..n]);
    }
    body.truncate(content_length);

    Ok((method, path, token, body))
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    payload: &serde_json::Value,
) -> anyhow::Result<()> {
    let body = serde_json::to_vec(payload)?;
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        reason,
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await?;
    Ok(())
}

async fn handle_connection(
    mut stream: TcpStream,
    expected_token: &str,
    app: AppHandle,
) -> anyhow::Result<()> {
    let (method, path, token, body) = read_http_request(&mut stream).await?;
    if !constant_time_eq(&token, expected_token) {
        write_json_response(
            &mut stream,
            401,
            "Unauthorized",
            &serde_json::json!({ "ok": false, "error": "unauthorized" }),
        )
        .await?;
        return Ok(());
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            let state = app.state::<AppState>();
            let intercept_enabled = state
                .config
                .lock()
                .map(|c| c.browser_intercept_enabled)
                .unwrap_or(true);
            write_json_response(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({
                    "ok": true,
                    "version": env!("CARGO_PKG_VERSION"),
                    "intercept_enabled": intercept_enabled
                }),
            )
            .await?;
        }
        ("POST", "/intercept") => {
            let payload: InterceptPayload = match serde_json::from_slice(&body) {
                Ok(p) => p,
                Err(_) => {
                    write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "accepted": false, "reason": "invalid_json" }),
                    )
                    .await?;
                    return Ok(());
                }
            };

            let state = app.state::<AppState>();
            let cfg_opt = state.config.lock().map(|g| g.clone()).ok();
            let Some(cfg) = cfg_opt else {
                write_json_response(
                    &mut stream,
                    500,
                    "Internal Server Error",
                    &serde_json::json!({ "accepted": false, "reason": "state_locked" }),
                )
                .await?;
                return Ok(());
            };

            if !cfg.browser_intercept_enabled {
                write_json_response(
                    &mut stream,
                    200,
                    "OK",
                    &serde_json::json!({ "accepted": false, "reason": "disabled" }),
                )
                .await?;
                return Ok(());
            }

            let trimmed_url = match validate_http_url(&payload.url) {
                Ok(u) => u,
                Err(err) => {
                    write_json_response(
                        &mut stream,
                        200,
                        "OK",
                        &serde_json::json!({
                            "accepted": false,
                            "reason": err.to_string()
                        }),
                    )
                    .await?;
                    return Ok(());
                }
            };

            let sanitized_suggested = payload
                .filename
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(sanitize_download_name)
                .filter(|s| !s.is_empty() && s != "descarga.bin");
            let initial_name = sanitized_suggested
                .clone()
                .unwrap_or_else(|| extract_file_name(&trimmed_url, None));
            let origin_domain = extract_origin_domain(payload.referrer.as_deref(), &trimmed_url);

            let (suggested_dest_dir, suggested_folder_name, will_create_folder, extension, color_token) =
                match classify_file_with_origin(
                    Path::new(&initial_name),
                    origin_domain.as_deref(),
                    &cfg,
                ) {
                    Some(c) => (
                        c.dest_dir,
                        c.folder_name,
                        c.will_create_folder,
                        c.extension,
                        c.color_token,
                    ),
                    None => {
                        let watch = PathBuf::from(&cfg.watch_dir);
                        let folder = watch
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| cfg.watch_dir.clone());
                        let ext = Path::new(&initial_name)
                            .extension()
                            .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
                            .unwrap_or_default();
                        (watch, folder, false, ext, "other".to_string())
                    }
                };

            // Silent mode: start accelerated download immediately in background without popup.
            if cfg.silent_mode {
                let opts = DownloadRequestOptions {
                    custom_dest_dir: Some(suggested_dest_dir.to_string_lossy().to_string()),
                    suggested_file_name: sanitized_suggested,
                    force_file_name: false,
                    cookies: payload.cookies,
                    referer: payload.referrer,
                    user_agent: payload.user_agent,
                };

                let (on_update, on_complete) = make_downloader_callbacks(app.clone());
                let segments = cfg.download_segments;
                match state.downloader.start_download_with_options(
                    trimmed_url,
                    segments,
                    opts,
                    cfg,
                    on_update,
                    on_complete,
                ) {
                    Ok(snap) => {
                        emit_state_updated(&app);
                        write_json_response(
                            &mut stream,
                            200,
                            "OK",
                            &serde_json::json!({
                                "accepted": true,
                                "task_id": snap.id,
                                "file_name": snap.file_name
                            }),
                        )
                        .await?;
                    }
                    Err(err) => {
                        write_json_response(
                            &mut stream,
                            200,
                            "OK",
                            &serde_json::json!({
                                "accepted": false,
                                "reason": err.to_string()
                            }),
                        )
                        .await?;
                    }
                }
                return Ok(());
            }

            // Interactive mode: show floating PopupCard so user can pick folder or rename before starting.
            let pending_id = format!("remote-{}", Uuid::new_v4());
            let remote_req = PendingRemoteDownload {
                url: trimmed_url.clone(),
                suggested_file_name: sanitized_suggested,
                cookies: payload.cookies,
                referer: payload.referrer,
                user_agent: payload.user_agent,
            };

            let pending_item = PendingDownload {
                id: pending_id.clone(),
                file_name: initial_name.clone(),
                source_path: String::new(),
                extension,
                size_bytes: payload.file_size.unwrap_or(0),
                suggested_folder_name,
                suggested_dest_dir: suggested_dest_dir.to_string_lossy().to_string(),
                will_create_folder,
                detected_at: Local::now().to_rfc3339(),
                is_preview: false,
                color_token,
                origin_domain,
                duplicate_of: None,
                thumbnail_data_url: None,
                can_extract_zip: false,
                is_remote_download: true,
                download_url: Some(trimmed_url),
            };

            if let Ok(mut remotes) = state.pending_remote_requests.lock() {
                remotes.insert(pending_id.clone(), remote_req);
            }
            if let Ok(mut pending) = state.pending.lock() {
                pending.push(pending_item);
            }

            emit_state_updated(&app);
            show_and_position_popup(&app);

            write_json_response(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({
                    "accepted": true,
                    "pending_id": pending_id,
                    "file_name": initial_name
                }),
            )
            .await?;
        }
        _ => {
            write_json_response(
                &mut stream,
                404,
                "Not Found",
                &serde_json::json!({ "ok": false, "error": "not_found" }),
            )
            .await?;
        }
    }

    Ok(())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_checks_exact_match() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc12"));
    }

    #[test]
    fn finds_header_delimiter_correctly() {
        let req = b"GET /health HTTP/1.1\r\nX-Archiva-Token: x\r\n\r\nbody";
        assert_eq!(find_subsequence(req, b"\r\n\r\n"), Some(40));
    }

    #[test]
    fn extracts_origin_domain_preferring_referrer() {
        assert_eq!(
            extract_origin_domain(
                Some("https://www.figma.com/file/abc"),
                "https://cdn.example.net/asset.zip"
            ),
            Some("figma.com".to_string())
        );
        assert_eq!(
            extract_origin_domain(None, "https://www.github.com/org/repo/archive.zip"),
            Some("github.com".to_string())
        );
        assert_eq!(extract_origin_domain(Some(""), "not-a-url"), None);
    }
}
