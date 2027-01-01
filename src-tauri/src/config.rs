use crate::models::{AppConfig, CategoryRule, DashboardStats, HistoryEntry};
use anyhow::Context;
use chrono::{DateTime, Local};
use std::fs;
use std::path::PathBuf;

pub const MAX_HISTORY_ENTRIES: usize = 500;
pub const MAX_RECENT_CUSTOM_DIRS: usize = 5;

pub fn default_watch_dir() -> String {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .to_string_lossy()
        .to_string()
}

pub fn app_config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Archiva")
}

pub fn config_file_path() -> PathBuf {
    app_config_dir().join("config.json")
}

pub fn history_file_path() -> PathBuf {
    app_config_dir().join("history.json")
}

fn rule(
    id: &str,
    name: &str,
    folder_name: &str,
    extensions: &[&str],
    color_token: &str,
) -> CategoryRule {
    CategoryRule {
        id: id.to_string(),
        name: name.to_string(),
        folder_name: folder_name.to_string(),
        extensions: extensions.iter().map(|e| (*e).to_string()).collect(),
        enabled: true,
        color_token: color_token.to_string(),
        subfolder_by_month: false,
        domains: Vec::new(),
        keywords: Vec::new(),
    }
}

pub fn default_rules() -> Vec<CategoryRule> {
    vec![
        rule("pdf", "Documentos PDF", "Documentos PDF", &["pdf"], "pdf"),
        rule(
            "images",
            "Imágenes",
            "Imágenes",
            &[
                "jpeg", "jpg", "png", "heic", "webp", "gif", "bmp", "svg", "avif", "ico", "tiff",
                "tif",
            ],
            "image",
        ),
        rule(
            "word",
            "Documentos Word",
            "Documentos Word",
            &["docx", "doc", "odt", "rtf"],
            "word",
        ),
        rule(
            "sheets",
            "Hojas de Cálculo y Datos",
            "Hojas de Cálculo y Datos",
            &["xlsx", "xls", "csv", "ods", "tsv"],
            "sheet",
        ),
        rule(
            "slides",
            "Presentaciones",
            "Presentaciones",
            &["pptx", "ppt", "odp", "key"],
            "slides",
        ),
        rule(
            "text",
            "Documentos de Texto",
            "Documentos de Texto",
            &[
                "txt", "md", "log", "json", "xml", "yaml", "yml", "ini", "toml",
            ],
            "text",
        ),
        rule(
            "video",
            "Videos",
            "Videos",
            &["mp4", "mkv", "mov", "avi", "webm", "wmv", "flv", "m4v"],
            "video",
        ),
        rule(
            "audio",
            "Archivos de Audio",
            "Archivos de Audio",
            &[
                "mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus", "mpeg",
            ],
            "audio",
        ),
        rule(
            "installers",
            "Instaladores y Ejecutables",
            "Instaladores y Ejecutables",
            &["exe", "msi", "msix", "appx", "bat", "cmd", "ps1"],
            "installer",
        ),
        rule(
            "archives",
            "Archivos Comprimidos",
            "Archivos Comprimidos",
            &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "tgz"],
            "archive",
        ),
        rule(
            "iso",
            "Imágenes de Disco ISO",
            "Imágenes de Disco ISO",
            &["iso", "img", "vhd", "vhdx"],
            "system",
        ),
        rule(
            "system",
            "Archivos de Sistema y Librerías",
            "Archivos de Sistema y Librerías",
            &["winmd", "dll", "sys", "inf", "cab"],
            "system",
        ),
        rule(
            "fonts",
            "Fuentes Tipográficas",
            "Fuentes Tipográficas",
            &["ttf", "otf", "woff", "woff2"],
            "text",
        ),
        rule(
            "design",
            "Diseño y CAD",
            "Diseño y CAD",
            &[
                "psd", "ai", "fig", "xd", "sketch", "blend", "dwg", "dxf", "stl", "step", "obj",
            ],
            "image",
        ),
        rule(
            "ebooks",
            "Libros Electrónicos",
            "Libros Electrónicos",
            &["epub", "mobi", "azw3"],
            "pdf",
        ),
    ]
}

pub fn default_config() -> AppConfig {
    AppConfig {
        watch_dir: default_watch_dir(),
        watch_enabled: true,
        countdown_seconds: 6,
        auto_create_unknown_folder: true,
        minimize_to_tray: true,
        autostart_enabled: false,
        auto_check_updates: true,
        silent_mode: false,
        download_segments: 8,
        max_concurrent_downloads: 3,
        detect_duplicates: true,
        onboarding_completed: false,
        browser_intercept_enabled: true,
        theme: "light".to_string(),
        recent_custom_dirs: Vec::new(),
        search_roots: Vec::new(),
        rules: default_rules(),
    }
}

pub fn load_config() -> AppConfig {
    let path = config_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
            if cfg.watch_dir.trim().is_empty() {
                cfg.watch_dir = default_watch_dir();
            }
            if cfg.countdown_seconds == 0 {
                cfg.countdown_seconds = 6;
            }
            if !cfg.theme.trim().eq_ignore_ascii_case("dark") {
                cfg.theme = "light".to_string();
            } else {
                cfg.theme = "dark".to_string();
            }
            return cfg;
        }
    }
    let cfg = default_config();
    let _ = save_config(&cfg);
    cfg
}

pub fn save_config(cfg: &AppConfig) -> anyhow::Result<()> {
    let dir = app_config_dir();
    fs::create_dir_all(&dir).with_context(|| format!("No se pudo crear {:?}", dir))?;
    let json = serde_json::to_string_pretty(cfg)?;
    let path = config_file_path();
    fs::write(&path, json).with_context(|| format!("No se pudo guardar {:?}", path))?;
    Ok(())
}

pub fn load_history() -> Vec<HistoryEntry> {
    let path = history_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(entries) = serde_json::from_str::<Vec<HistoryEntry>>(&raw) {
            return entries;
        }
    }
    Vec::new()
}

pub fn save_history(entries: &[HistoryEntry]) -> anyhow::Result<()> {
    let dir = app_config_dir();
    fs::create_dir_all(&dir).with_context(|| format!("No se pudo crear {:?}", dir))?;
    let capped: Vec<&HistoryEntry> = entries.iter().take(MAX_HISTORY_ENTRIES).collect();
    let json = serde_json::to_string_pretty(&capped)?;
    let path = history_file_path();
    fs::write(&path, json).with_context(|| format!("No se pudo guardar {:?}", path))?;
    Ok(())
}

pub fn record_recent_custom_dir(cfg: &mut AppConfig, dir: &str) {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return;
    }
    let normalized = crate::search::normalize_root_path(trimmed)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| trimmed.trim_end_matches(['\\', '/']).to_string());
    if normalized.is_empty() {
        return;
    }
    let watch_norm = crate::search::normalize_root_path(&cfg.watch_dir)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| cfg.watch_dir.trim().trim_end_matches(['\\', '/']).to_string());
    if normalized.eq_ignore_ascii_case(&watch_norm) {
        return;
    }
    cfg.recent_custom_dirs
        .retain(|item| !item.eq_ignore_ascii_case(&normalized));
    cfg.recent_custom_dirs.insert(0, normalized);
    cfg.recent_custom_dirs.truncate(MAX_RECENT_CUSTOM_DIRS);
}

pub fn compute_stats(history: &[HistoryEntry]) -> DashboardStats {
    let today = Local::now().date_naive();
    let mut total_organized = 0usize;
    let mut organized_today = 0usize;
    let mut folders_created = 0usize;

    for entry in history {
        if entry.undone {
            continue;
        }
        total_organized += 1;
        if entry.created_folder {
            folders_created += 1;
        }
        if let Ok(dt) = DateTime::parse_from_rfc3339(&entry.moved_at) {
            if dt.with_timezone(&Local).date_naive() == today {
                organized_today += 1;
            }
        }
    }

    DashboardStats {
        total_organized,
        organized_today,
        folders_created,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_v02_fields_uses_safe_defaults() {
        let legacy_json = r#"{
            "watch_dir": "C:\\Users\\Test\\Downloads",
            "watch_enabled": true,
            "countdown_seconds": 6,
            "auto_create_unknown_folder": true,
            "minimize_to_tray": true,
            "autostart_enabled": false,
            "recent_custom_dirs": [],
            "rules": [
                {
                    "id": "pdf",
                    "name": "Documentos PDF",
                    "folder_name": "Documentos PDF",
                    "extensions": ["pdf"],
                    "enabled": true,
                    "color_token": "pdf"
                }
            ]
        }"#;
        let parsed: AppConfig = serde_json::from_str(legacy_json).expect("legacy config parses");
        assert!(parsed.auto_check_updates);
        assert!(!parsed.silent_mode);
        assert_eq!(parsed.download_segments, 8);
        assert_eq!(parsed.max_concurrent_downloads, 3);
        assert!(parsed.detect_duplicates);
        assert!(!parsed.onboarding_completed);
        assert!(parsed.browser_intercept_enabled);
        assert_eq!(parsed.theme, "light");
        assert!(parsed.search_roots.is_empty());
        assert!(!parsed.rules[0].subfolder_by_month);
        assert!(parsed.rules[0].domains.is_empty());
        assert!(parsed.rules[0].keywords.is_empty());
    }
}
