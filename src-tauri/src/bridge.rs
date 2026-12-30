use crate::config::app_config_dir;
use crate::downloader::DownloadRequestOptions;
use crate::{emit_state_updated, make_downloader_callbacks, reveal_main_window, AppState};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};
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

            let opts = DownloadRequestOptions {
                custom_dest_dir: None,
                suggested_file_name: payload.filename,
                cookies: payload.cookies,
                referer: payload.referrer,
                user_agent: payload.user_agent,
            };

            let (on_update, on_complete) = make_downloader_callbacks(app.clone());
            let segments = cfg.download_segments;
            match state.downloader.start_download_with_options(
                payload.url,
                segments,
                opts,
                cfg,
                on_update,
                on_complete,
            ) {
                Ok(snap) => {
                    emit_state_updated(&app);
                    reveal_main_window(&app);
                    let _ = app.emit(FOCUS_DOWNLOADS_EVENT, ());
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
}
