use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, Serialize)]
struct BridgeDiscovery {
    port: u16,
    token: String,
    #[serde(default)]
    exe_path: String,
}

fn discovery_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Archiva")
        .join("bridge.json")
}

fn read_discovery() -> Option<BridgeDiscovery> {
    let raw = fs::read_to_string(discovery_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

fn read_native_message() -> io::Result<Option<Value>> {
    let mut len_buf = [0u8; 4];
    match io::stdin().read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }

    let msg_len = u32::from_le_bytes(len_buf) as usize;
    if msg_len == 0 || msg_len > 2 * 1024 * 1024 {
        return Ok(None);
    }

    let mut msg_buf = vec![0u8; msg_len];
    io::stdin().read_exact(&mut msg_buf)?;
    let val: Value = serde_json::from_slice(&msg_buf).unwrap_or_else(|_| json!({}));
    Ok(Some(val))
}

fn write_native_message(payload: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(payload)?;
    let len_bytes = (bytes.len() as u32).to_le_bytes();
    let mut out = io::stdout().lock();
    out.write_all(&len_bytes)?;
    out.write_all(&bytes)?;
    out.flush()
}

fn send_http(
    disc: &BridgeDiscovery,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
) -> io::Result<Value> {
    let addr = format!("127.0.0.1:{}", disc.port);
    let mut stream = TcpStream::connect_timeout(&addr.parse().unwrap(), Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    let payload = body.unwrap_or(&[]);
    let header = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Archiva-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        method,
        path,
        disc.port,
        disc.token,
        payload.len()
    );
    stream.write_all(header.as_bytes())?;
    if !payload.is_empty() {
        stream.write_all(payload)?;
    }
    stream.flush()?;

    let mut resp = Vec::new();
    stream.read_to_end(&mut resp)?;
    let sep = b"\r\n\r\n";
    let body_start = resp
        .windows(sep.len())
        .position(|w| w == sep)
        .map(|i| i + sep.len())
        .unwrap_or(0);

    serde_json::from_slice(&resp[body_start..])
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn try_launch_archiva(existing: Option<&BridgeDiscovery>) {
    let mut candidate = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("archiva.exe")));

    if candidate.as_ref().is_none_or(|p| !p.exists()) {
        if let Some(disc) = existing {
            if !disc.exe_path.is_empty() {
                candidate = Some(PathBuf::from(&disc.exe_path));
            }
        }
    }

    if let Some(exe) = candidate {
        if exe.exists() {
            let _ = Command::new(exe).arg("--minimized").spawn();
        }
    }
}

fn handle_message(msg: &Value) -> Value {
    let action = msg.get("action").and_then(|v| v.as_str()).unwrap_or("ping");

    if action == "ping" {
        if let Some(disc) = read_discovery() {
            if let Ok(resp) = send_http(&disc, "GET", "/health", None) {
                return resp;
            }
        }
        return json!({ "ok": false, "error": "archiva_not_running" });
    }

    if action == "intercept" {
        let body = match serde_json::to_vec(msg) {
            Ok(b) => b,
            Err(_) => return json!({ "accepted": false, "reason": "encode_error" }),
        };

        if let Some(disc) = read_discovery() {
            if let Ok(resp) = send_http(&disc, "POST", "/intercept", Some(&body)) {
                return resp;
            }
        }

        // Archiva is not running yet: launch silently and wait up to 5 seconds.
        let prev = read_discovery();
        try_launch_archiva(prev.as_ref());

        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(250));
            if let Some(disc) = read_discovery() {
                if let Ok(resp) = send_http(&disc, "POST", "/intercept", Some(&body)) {
                    return resp;
                }
            }
        }

        return json!({ "accepted": false, "reason": "archiva_not_running" });
    }

    json!({ "ok": false, "error": "unknown_action" })
}

fn main() {
    while let Ok(Some(msg)) = read_native_message() {
        let reply = handle_message(&msg);
        if write_native_message(&reply).is_err() {
            break;
        }
    }
}
