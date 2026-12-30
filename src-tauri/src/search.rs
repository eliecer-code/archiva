use crate::classifier::is_ignored_file;
use crate::models::{AppConfig, OrganizedFileHit};
use chrono::{DateTime, Local};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "$recycle.bin",
    "system volume information",
];

const WATCH_DIR_MAX_DEPTH: usize = 4;
const CUSTOM_DIR_MAX_DEPTH: usize = 1;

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

fn should_skip_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return true;
    };
    if name.starts_with('.') || SKIP_DIR_NAMES.contains(&name.as_str()) {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = fs::metadata(path) {
            let attrs = meta.file_attributes();
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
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
        let root_name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| root.to_string_lossy().to_string());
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
    path.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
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

        if file_type.is_symlink() {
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

    let watch_root = PathBuf::from(&config.watch_dir);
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

    for custom_dir in &config.recent_custom_dirs {
        let custom_root = PathBuf::from(custom_dir);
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
}
