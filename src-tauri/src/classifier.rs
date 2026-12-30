use crate::models::AppConfig;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ClassificationResult {
    pub folder_name: String,
    pub dest_dir: PathBuf,
    pub will_create_folder: bool,
    pub color_token: String,
    pub extension: String,
}

const TEMP_EXTENSIONS: &[&str] = &[
    "crdownload",
    "part",
    "tmp",
    "opdownload",
    "download",
    "filepart",
    "!qb",
    "partial",
];

const IGNORED_NAMES: &[&str] = &["desktop.ini", "thumbs.db"];

fn has_hidden_or_system_attr(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let attrs = meta.file_attributes();
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            return (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0;
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    false
}

pub fn is_ignored_file(path: &Path) -> bool {
    if path.is_dir() {
        return true;
    }

    let Some(file_name_os) = path.file_name() else {
        return true;
    };
    let file_name = file_name_os.to_string_lossy();
    let lower_name = file_name.to_lowercase();

    if IGNORED_NAMES.contains(&lower_name.as_str()) {
        return true;
    }
    if file_name.starts_with("~$")
        || file_name.starts_with('.')
        || lower_name.starts_with("unconfirmed ")
    {
        return true;
    }

    if let Some(ext) = path.extension() {
        let ext_lower = ext.to_string_lossy().to_lowercase();
        if TEMP_EXTENSIONS.contains(&ext_lower.as_str()) {
            return true;
        }
    }

    if has_hidden_or_system_attr(path) {
        return true;
    }

    false
}

fn sanitize_ext_label(ext: &str) -> String {
    let cleaned: String = ext
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase();
    if cleaned.is_empty() {
        "Otros Archivos".to_string()
    } else {
        format!("Archivos {}", cleaned)
    }
}

pub fn classify_file(path: &Path, config: &AppConfig) -> Option<ClassificationResult> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();

    let watch_dir = Path::new(&config.watch_dir);

    if !ext.is_empty() {
        for rule in &config.rules {
            if !rule.enabled {
                continue;
            }
            let matched = rule.extensions.iter().any(|candidate| {
                candidate
                    .trim()
                    .trim_start_matches('.')
                    .eq_ignore_ascii_case(&ext)
            });
            if matched {
                let folder_name = rule.folder_name.trim().to_string();
                let dest_dir = watch_dir.join(&folder_name);
                return Some(ClassificationResult {
                    will_create_folder: !dest_dir.exists(),
                    folder_name,
                    dest_dir,
                    color_token: rule.color_token.clone(),
                    extension: ext,
                });
            }
        }
    }

    if !config.auto_create_unknown_folder {
        return None;
    }

    let folder_name = if ext.is_empty() {
        "Otros Archivos".to_string()
    } else {
        sanitize_ext_label(&ext)
    };
    let dest_dir = watch_dir.join(&folder_name);
    Some(ClassificationResult {
        will_create_folder: !dest_dir.exists(),
        folder_name,
        dest_dir,
        color_token: "other".to_string(),
        extension: ext,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_config;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn ignores_browser_temp_and_system_files() {
        let dir = tempdir().unwrap();
        for name in [
            "report.pdf.crdownload",
            "video.mp4.part",
            "file.tmp",
            "download.opdownload",
            "Unconfirmed 12345.crdownload",
            "~$documento.docx",
            ".hiddenfile",
            "desktop.ini",
            "Thumbs.db",
        ] {
            let p = dir.path().join(name);
            fs::write(&p, b"data").unwrap();
            assert!(is_ignored_file(&p), "Expected ignored: {}", name);
        }

        let valid = dir.path().join("factura_2026.pdf");
        fs::write(&valid, b"%PDF-1.7").unwrap();
        assert!(!is_ignored_file(&valid));
    }

    #[test]
    fn ignores_directories() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("Documentos PDF");
        fs::create_dir(&sub).unwrap();
        assert!(is_ignored_file(&sub));
    }

    #[test]
    fn classifies_known_extensions_case_insensitively() {
        let dir = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = dir.path().to_string_lossy().to_string();

        let pdf = dir.path().join("Contrato.PDF");
        let res = classify_file(&pdf, &cfg).expect("should classify PDF");
        assert_eq!(res.folder_name, "Documentos PDF");
        assert_eq!(res.extension, "pdf");
        assert!(res.will_create_folder);

        fs::create_dir(dir.path().join("Documentos PDF")).unwrap();
        let res2 = classify_file(&pdf, &cfg).expect("should classify PDF");
        assert!(!res2.will_create_folder);

        let heic = dir.path().join("IMG_6739.HEIC");
        let res_img = classify_file(&heic, &cfg).expect("should classify HEIC");
        assert_eq!(res_img.folder_name, "Imágenes");
    }

    #[test]
    fn creates_dynamic_folder_for_unknown_extension() {
        let dir = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = dir.path().to_string_lossy().to_string();

        let unknown = dir.path().join("modelo.gcode");
        let res = classify_file(&unknown, &cfg).expect("should classify unknown");
        assert_eq!(res.folder_name, "Archivos GCODE");
        assert!(res.will_create_folder);

        let no_ext = dir.path().join("LICENSE");
        let res_no_ext = classify_file(&no_ext, &cfg).expect("should classify no ext");
        assert_eq!(res_no_ext.folder_name, "Otros Archivos");

        cfg.auto_create_unknown_folder = false;
        assert!(classify_file(&unknown, &cfg).is_none());
    }
}
