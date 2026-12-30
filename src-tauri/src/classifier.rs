use crate::models::{AppConfig, CategoryRule};
use chrono::Local;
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

fn build_rule_result(rule: &CategoryRule, watch_dir: &Path, ext: String) -> ClassificationResult {
    let base_folder = rule.folder_name.trim();
    let (folder_name, dest_dir) = if rule.subfolder_by_month {
        let ym = Local::now().format("%Y-%m").to_string();
        (
            format!("{} / {}", base_folder, ym),
            watch_dir.join(base_folder).join(&ym),
        )
    } else {
        (base_folder.to_string(), watch_dir.join(base_folder))
    };

    ClassificationResult {
        will_create_folder: !dest_dir.exists(),
        folder_name,
        dest_dir,
        color_token: rule.color_token.clone(),
        extension: ext,
    }
}

pub fn classify_file_with_origin(
    path: &Path,
    origin_domain: Option<&str>,
    config: &AppConfig,
) -> Option<ClassificationResult> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();

    let file_name_lower = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let normalized_domain = origin_domain
        .map(|d| d.trim().to_lowercase())
        .map(|d| d.strip_prefix("www.").unwrap_or(&d).to_string())
        .filter(|d| !d.is_empty());

    let watch_dir = Path::new(&config.watch_dir);

    // 1. Domain rule (highest priority among enabled rules)
    if let Some(host) = normalized_domain.as_deref() {
        for rule in config.rules.iter().filter(|r| r.enabled) {
            let matched = rule.domains.iter().any(|raw| {
                let d = raw.trim().to_lowercase();
                let d = d.strip_prefix("www.").unwrap_or(&d);
                !d.is_empty() && (host == d || host.ends_with(&format!(".{}", d)))
            });
            if matched {
                return Some(build_rule_result(rule, watch_dir, ext));
            }
        }
    }

    // 2. Keyword rule
    if !file_name_lower.is_empty() {
        for rule in config.rules.iter().filter(|r| r.enabled) {
            let matched = rule.keywords.iter().any(|raw| {
                let kw = raw.trim().to_lowercase();
                !kw.is_empty() && file_name_lower.contains(&kw)
            });
            if matched {
                return Some(build_rule_result(rule, watch_dir, ext));
            }
        }
    }

    // 3. Extension rule
    if !ext.is_empty() {
        for rule in config.rules.iter().filter(|r| r.enabled) {
            let matched = rule.extensions.iter().any(|candidate| {
                candidate
                    .trim()
                    .trim_start_matches('.')
                    .eq_ignore_ascii_case(&ext)
            });
            if matched {
                return Some(build_rule_result(rule, watch_dir, ext));
            }
        }
    }

    // 4. Dynamic fallback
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

pub fn classify_file(path: &Path, config: &AppConfig) -> Option<ClassificationResult> {
    classify_file_with_origin(path, None, config)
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

    #[test]
    fn prioritizes_domain_over_keyword_over_extension_and_supports_monthly_subfolder() {
        let dir = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = dir.path().to_string_lossy().to_string();
        cfg.rules = vec![
            CategoryRule {
                id: "ext-rule".to_string(),
                name: "PDFs".to_string(),
                folder_name: "Documentos PDF".to_string(),
                extensions: vec!["pdf".to_string()],
                enabled: true,
                color_token: "pdf".to_string(),
                subfolder_by_month: false,
                domains: vec![],
                keywords: vec![],
            },
            CategoryRule {
                id: "kw-rule".to_string(),
                name: "Facturas".to_string(),
                folder_name: "Facturas".to_string(),
                extensions: vec![],
                enabled: true,
                color_token: "doc".to_string(),
                subfolder_by_month: true,
                domains: vec![],
                keywords: vec!["factura".to_string()],
            },
            CategoryRule {
                id: "dom-rule".to_string(),
                name: "GitHub".to_string(),
                folder_name: "Proyectos GitHub".to_string(),
                extensions: vec![],
                enabled: true,
                color_token: "code".to_string(),
                subfolder_by_month: false,
                domains: vec!["github.com".to_string()],
                keywords: vec![],
            },
        ];

        let file = dir.path().join("Factura_2026.pdf");

        // Domain beats keyword and extension (including subdomain and leading www.).
        let by_domain =
            classify_file_with_origin(&file, Some("www.releases.github.com"), &cfg).unwrap();
        assert_eq!(by_domain.folder_name, "Proyectos GitHub");
        assert_eq!(by_domain.dest_dir, dir.path().join("Proyectos GitHub"));

        // Keyword beats extension and applies subfolder_by_month.
        let by_kw = classify_file_with_origin(&file, Some("other.example"), &cfg).unwrap();
        let ym = Local::now().format("%Y-%m").to_string();
        assert_eq!(by_kw.folder_name, format!("Facturas / {}", ym));
        assert_eq!(by_kw.dest_dir, dir.path().join("Facturas").join(&ym));
        assert!(by_kw.will_create_folder);

        // Extension matches when neither domain nor keyword matches.
        let plain_pdf = dir.path().join("manual.pdf");
        let by_ext = classify_file_with_origin(&plain_pdf, None, &cfg).unwrap();
        assert_eq!(by_ext.folder_name, "Documentos PDF");
    }
}
