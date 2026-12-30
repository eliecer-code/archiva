use crate::config::app_config_dir;
use crate::models::BrowserIntegrationStatus;
use anyhow::Context;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

pub const NATIVE_HOST_NAME: &str = "com.archiva.desktop";
pub const EXTENSION_ID: &str = "ofbnaphfljhafifpnjpjapgnhlcgceia";

pub fn manifest_file_path() -> PathBuf {
    app_config_dir().join(format!("{}.json", NATIVE_HOST_NAME))
}

pub fn resolve_bridge_exe_path() -> PathBuf {
    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            let beside = dir.join("archiva-bridge.exe");
            if beside.exists() {
                return beside;
            }
            let sidecar = dir.join("archiva-bridge-x86_64-pc-windows-msvc.exe");
            if sidecar.exists() {
                return sidecar;
            }
        }
    }

    let dev_sidecar = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join("archiva-bridge-x86_64-pc-windows-msvc.exe");
    if dev_sidecar.exists() {
        return dev_sidecar;
    }

    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("release")
        .join("archiva-bridge.exe")
}

pub fn resolve_extension_dir(app: &AppHandle) -> PathBuf {
    if let Ok(res_dir) = app.path().resource_dir() {
        let candidate = res_dir.join("browser-extension");
        if candidate.exists() {
            return candidate;
        }
        let nested = res_dir.join("_up_").join("browser-extension");
        if nested.exists() {
            return nested;
        }
    }

    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("browser-extension")
}

pub fn build_native_host_manifest(bridge_exe: &PathBuf) -> serde_json::Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "Puente nativo de Archiva para interceptar y acelerar descargas del navegador",
        "path": bridge_exe.to_string_lossy().to_string(),
        "type": "stdio",
        "allowed_origins": [
            format!("chrome-extension://{}/", EXTENSION_ID)
        ]
    })
}

pub fn register_native_messaging_host() -> anyhow::Result<PathBuf> {
    let dir = app_config_dir();
    fs::create_dir_all(&dir).with_context(|| format!("No se pudo crear {:?}", dir))?;

    let bridge_exe = resolve_bridge_exe_path();
    let manifest_path = manifest_file_path();
    let manifest = build_native_host_manifest(&bridge_exe);
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)
        .with_context(|| format!("No se pudo escribir {:?}", manifest_path))?;

    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let manifest_str = manifest_path.to_string_lossy().to_string();

        for subkey in [
            format!(r"Software\Google\Chrome\NativeMessagingHosts\{}", NATIVE_HOST_NAME),
            format!(r"Software\Microsoft\Edge\NativeMessagingHosts\{}", NATIVE_HOST_NAME),
            format!(
                r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\{}",
                NATIVE_HOST_NAME
            ),
        ] {
            if let Ok((key, _)) = hkcu.create_subkey(&subkey) {
                let _ = key.set_value("", &manifest_str);
            }
        }
    }

    Ok(manifest_path)
}

pub fn get_status(app: &AppHandle) -> BrowserIntegrationStatus {
    let manifest_path = manifest_file_path();
    let bridge_path = resolve_bridge_exe_path();
    let extension_dir = resolve_extension_dir(app);

    #[cfg(windows)]
    let reg_ok = {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let chrome_key = format!(
            r"Software\Google\Chrome\NativeMessagingHosts\{}",
            NATIVE_HOST_NAME
        );
        let edge_key = format!(
            r"Software\Microsoft\Edge\NativeMessagingHosts\{}",
            NATIVE_HOST_NAME
        );
        hkcu.open_subkey(&chrome_key).is_ok() || hkcu.open_subkey(&edge_key).is_ok()
    };
    #[cfg(not(windows))]
    let reg_ok = false;

    BrowserIntegrationStatus {
        registered: reg_ok && manifest_path.exists() && bridge_path.exists(),
        bridge_path: bridge_path.to_string_lossy().to_string(),
        extension_dir: extension_dir.to_string_lossy().to_string(),
        extension_id: EXTENSION_ID.to_string(),
        manifest_path: manifest_path.to_string_lossy().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_chrome_native_host_manifest() {
        let exe = PathBuf::from(r"C:\Apps\Archiva\archiva-bridge.exe");
        let manifest = build_native_host_manifest(&exe);
        assert_eq!(manifest["name"], NATIVE_HOST_NAME);
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(manifest["path"], r"C:\Apps\Archiva\archiva-bridge.exe");
        let origins = manifest["allowed_origins"].as_array().unwrap();
        assert_eq!(origins.len(), 1);
        assert_eq!(
            origins[0].as_str().unwrap(),
            format!("chrome-extension://{}/", EXTENSION_ID)
        );
    }
}
