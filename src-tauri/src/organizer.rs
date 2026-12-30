use crate::classifier::{classify_file_with_origin, is_ignored_file};
use crate::models::{AppConfig, FolderPreviewGroup, HistoryEntry, OrganizePreview};
use crate::smart::read_origin_domain;
use anyhow::{bail, Context};
use chrono::Local;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn resolve_unique_path(dest_dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dest_dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file_name.to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    let mut counter: u32 = 1;
    loop {
        let numbered = dest_dir.join(format!("{} ({}){}", stem, counter, ext));
        if !numbered.exists() {
            return numbered;
        }
        counter += 1;
    }
}

pub fn sanitize_file_name(name: &str, original_ext: &str) -> String {
    let cleaned_base: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let cleaned = cleaned_base.trim().trim_end_matches(['.', ' ']);

    let ext = original_ext.trim().trim_start_matches('.');
    if cleaned.is_empty() {
        return if ext.is_empty() {
            "archivo".to_string()
        } else {
            format!("archivo.{}", ext)
        };
    }

    let has_extension = Path::new(cleaned)
        .extension()
        .map(|e| !e.is_empty())
        .unwrap_or(false);
    if !has_extension && !ext.is_empty() {
        format!("{}.{}", cleaned, ext)
    } else {
        cleaned.to_string()
    }
}

/// Safely moves a file into `dest_dir` without ever deleting or overwriting data.
/// When `custom_file_name` is provided, sanitizes it and preserves the original extension if omitted.
/// Returns `(final_destination_path, created_new_folder)`.
pub fn move_file_safely_named(
    source: &Path,
    dest_dir: &Path,
    custom_file_name: Option<&str>,
) -> anyhow::Result<(PathBuf, bool)> {
    if !source.exists() {
        bail!("El archivo de origen ya no existe: {:?}", source);
    }
    if source.is_dir() {
        bail!("No se mueven carpetas automáticamente: {:?}", source);
    }

    let original_ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();

    let file_name = match custom_file_name {
        Some(custom) if !custom.trim().is_empty() => sanitize_file_name(custom, &original_ext),
        _ => source
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .context("El archivo no tiene un nombre válido")?,
    };

    let created_folder = !dest_dir.exists();
    if created_folder {
        fs::create_dir_all(dest_dir)
            .with_context(|| format!("No se pudo crear la carpeta destino: {:?}", dest_dir))?;
    }

    let final_dest = resolve_unique_path(dest_dir, &file_name);

    // If source and destination are identical paths and names, treat as no-op.
    if let (Ok(src_can), Ok(dst_dir_can)) = (fs::canonicalize(source), fs::canonicalize(dest_dir)) {
        if src_can.parent() == Some(dst_dir_can.as_path())
            && src_can
                .file_name()
                .map(|n| n.to_string_lossy().eq_ignore_ascii_case(&file_name))
                .unwrap_or(false)
        {
            return Ok((source.to_path_buf(), false));
        }
    }

    match fs::rename(source, &final_dest) {
        Ok(()) => Ok((final_dest, created_folder)),
        Err(rename_err) => {
            // Fall back to verified copy + remove ONLY for cross-volume moves.
            let is_cross_device = rename_err.raw_os_error() == Some(17)
                || rename_err.raw_os_error() == Some(18);
            if !is_cross_device && rename_err.kind() != std::io::ErrorKind::CrossesDevices {
                // Retry once via copy+verify only if drives differ; otherwise surface error.
                let src_root = source.components().next();
                let dst_root = final_dest.components().next();
                if src_root == dst_root {
                    return Err(rename_err).with_context(|| {
                        format!(
                            "No se pudo mover {:?} hacia {:?}. Verifica que no esté abierto en otro programa.",
                            source, final_dest
                        )
                    });
                }
            }

            let src_len = fs::metadata(source)
                .with_context(|| format!("No se pudo leer metadatos de {:?}", source))?
                .len();

            let copied = fs::copy(source, &final_dest).with_context(|| {
                format!("Error al copiar {:?} hacia {:?}", source, final_dest)
            })?;

            let dst_len = fs::metadata(&final_dest)
                .with_context(|| format!("No se pudo verificar destino {:?}", final_dest))?
                .len();

            if copied != src_len || dst_len != src_len {
                bail!(
                    "Verificación de copia incompleta ({} / {} bytes); el archivo original se conservó intacto.",
                    dst_len,
                    src_len
                );
            }

            fs::remove_file(source).with_context(|| {
                format!(
                    "El archivo se copió y verificó en {:?}, pero no se pudo quitar el origen {:?}.",
                    final_dest, source
                )
            })?;

            Ok((final_dest, created_folder))
        }
    }
}

/// Safely moves a file into `dest_dir` without ever deleting or overwriting data.
/// Returns `(final_destination_path, created_new_folder)`.
pub fn move_file_safely(source: &Path, dest_dir: &Path) -> anyhow::Result<(PathBuf, bool)> {
    move_file_safely_named(source, dest_dir, None)
}

pub fn undo_move(entry: &HistoryEntry) -> anyhow::Result<PathBuf> {
    let moved_path = Path::new(&entry.dest_path);
    if !moved_path.exists() {
        bail!(
            "El archivo archivado ya no se encuentra en {:?}",
            moved_path
        );
    }

    let original_parent = Path::new(&entry.source_path)
        .parent()
        .context("La ruta de origen no tiene carpeta padre válida")?;

    let (restored, _) = move_file_safely(moved_path, original_parent)?;
    Ok(restored)
}

pub fn build_history_entry(
    source_path: &Path,
    dest_path: &Path,
    extension: &str,
    size_bytes: u64,
    folder_name: &str,
    was_custom_path: bool,
    created_folder: bool,
    color_token: &str,
) -> HistoryEntry {
    let file_name = dest_path
        .file_name()
        .or_else(|| source_path.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archivo".to_string());

    HistoryEntry {
        id: Uuid::new_v4().to_string(),
        file_name,
        extension: extension.to_string(),
        size_bytes,
        source_path: source_path.to_string_lossy().to_string(),
        dest_path: dest_path.to_string_lossy().to_string(),
        folder_name: folder_name.to_string(),
        moved_at: Local::now().to_rfc3339(),
        was_custom_path,
        created_folder,
        undone: false,
        color_token: color_token.to_string(),
    }
}

pub fn organize_all_in_watch_dir(config: &AppConfig) -> anyhow::Result<Vec<HistoryEntry>> {
    let watch_dir = Path::new(&config.watch_dir);
    if !watch_dir.exists() {
        bail!("La carpeta vigilada no existe: {:?}", watch_dir);
    }

    let read_dir = fs::read_dir(watch_dir)
        .with_context(|| format!("No se pudo leer {:?}", watch_dir))?;

    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        if is_ignored_file(&path) {
            continue;
        }
        let origin = read_origin_domain(&path);
        let Some(classification) =
            classify_file_with_origin(&path, origin.as_deref(), config)
        else {
            continue;
        };
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if let Ok((dest_path, created_folder)) = move_file_safely(&path, &classification.dest_dir)
        {
            entries.push(build_history_entry(
                &path,
                &dest_path,
                &classification.extension,
                size_bytes,
                &classification.folder_name,
                false,
                created_folder,
                &classification.color_token,
            ));
        }
    }

    Ok(entries)
}

/// Strictly read-only dry-run preview of what `organize_all_in_watch_dir` would do.
pub fn preview_organize_watch_dir(config: &AppConfig) -> anyhow::Result<OrganizePreview> {
    let watch_dir = Path::new(&config.watch_dir);
    if !watch_dir.exists() {
        bail!("La carpeta vigilada no existe: {:?}", watch_dir);
    }

    let read_dir = fs::read_dir(watch_dir)
        .with_context(|| format!("No se pudo leer {:?}", watch_dir))?;

    let mut grouped: HashMap<String, FolderPreviewGroup> = HashMap::new();
    let mut total_files = 0usize;

    for item in read_dir.flatten() {
        let path = item.path();
        if is_ignored_file(&path) {
            continue;
        }
        let origin = read_origin_domain(&path);
        let Some(classification) =
            classify_file_with_origin(&path, origin.as_deref(), config)
        else {
            continue;
        };

        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "archivo".to_string());

        let key = classification.dest_dir.to_string_lossy().to_string();
        let entry = grouped.entry(key.clone()).or_insert_with(|| FolderPreviewGroup {
            folder_name: classification.folder_name.clone(),
            dest_dir: key,
            color_token: classification.color_token.clone(),
            will_create_folder: classification.will_create_folder,
            file_count: 0,
            sample_files: Vec::new(),
        });

        entry.file_count += 1;
        if entry.sample_files.len() < 4 {
            entry.sample_files.push(file_name);
        }
        total_files += 1;
    }

    let mut groups: Vec<FolderPreviewGroup> = grouped.into_values().collect();
    groups.sort_by(|a, b| {
        b.file_count
            .cmp(&a.file_count)
            .then_with(|| a.folder_name.to_lowercase().cmp(&b.folder_name.to_lowercase()))
    });

    let folders_to_create = groups.iter().filter(|g| g.will_create_folder).count();

    Ok(OrganizePreview {
        watch_dir: config.watch_dir.clone(),
        total_files,
        folders_to_create,
        groups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_config;
    use tempfile::tempdir;

    #[test]
    fn resolve_unique_path_never_overwrites() {
        let dir = tempdir().unwrap();
        let first = resolve_unique_path(dir.path(), "factura.pdf");
        assert_eq!(first.file_name().unwrap(), "factura.pdf");

        fs::write(&first, b"v1").unwrap();
        let second = resolve_unique_path(dir.path(), "factura.pdf");
        assert_eq!(second.file_name().unwrap(), "factura (1).pdf");

        fs::write(&second, b"v2").unwrap();
        let third = resolve_unique_path(dir.path(), "factura.pdf");
        assert_eq!(third.file_name().unwrap(), "factura (2).pdf");
    }

    #[test]
    fn move_creates_folder_preserves_content_and_undoes() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("informe.pdf");
        let content = b"Contenido de prueba seguro 12345";
        fs::write(&source, content).unwrap();

        let dest_dir = dir.path().join("Documentos PDF");
        let (dest_path, created_folder) = move_file_safely(&source, &dest_dir).unwrap();
        assert!(created_folder);
        assert!(!source.exists());
        assert!(dest_path.exists());
        assert_eq!(fs::read(&dest_path).unwrap(), content);

        let entry = build_history_entry(
            &source,
            &dest_path,
            "pdf",
            content.len() as u64,
            "Documentos PDF",
            false,
            created_folder,
            "pdf",
        );

        let restored = undo_move(&entry).unwrap();
        assert!(!dest_path.exists());
        assert!(restored.exists());
        assert_eq!(fs::read(&restored).unwrap(), content);
    }

    #[test]
    fn organize_all_moves_only_regular_files() {
        let dir = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = dir.path().to_string_lossy().to_string();

        fs::write(dir.path().join("a.pdf"), b"pdf").unwrap();
        fs::write(dir.path().join("b.png"), b"png").unwrap();
        fs::write(dir.path().join("c.xyz"), b"xyz").unwrap();
        fs::write(dir.path().join("parcial.crdownload"), b"tmp").unwrap();
        fs::create_dir(dir.path().join("Subcarpeta")).unwrap();

        let moved = organize_all_in_watch_dir(&cfg).unwrap();
        assert_eq!(moved.len(), 3);
        assert!(dir.path().join("Documentos PDF").join("a.pdf").exists());
        assert!(dir.path().join("Imágenes").join("b.png").exists());
        assert!(dir.path().join("Archivos XYZ").join("c.xyz").exists());
        assert!(dir.path().join("parcial.crdownload").exists());
        assert!(dir.path().join("Subcarpeta").exists());
    }

    #[test]
    fn preview_organize_groups_without_moving_files() {
        let dir = tempdir().unwrap();
        let mut cfg = default_config();
        cfg.watch_dir = dir.path().to_string_lossy().to_string();

        fs::write(dir.path().join("uno.pdf"), b"pdf1").unwrap();
        fs::write(dir.path().join("dos.pdf"), b"pdf2").unwrap();
        fs::write(dir.path().join("foto.png"), b"png").unwrap();
        fs::write(dir.path().join("baja.crdownload"), b"tmp").unwrap();
        fs::create_dir(dir.path().join("Imágenes")).unwrap();

        let preview = preview_organize_watch_dir(&cfg).unwrap();
        assert_eq!(preview.total_files, 3);
        assert_eq!(preview.groups.len(), 2);
        assert_eq!(preview.folders_to_create, 1); // Documentos PDF is new; Imágenes already exists
        assert_eq!(preview.groups[0].folder_name, "Documentos PDF");
        assert_eq!(preview.groups[0].file_count, 2);
        assert!(preview.groups[0].will_create_folder);
        assert_eq!(preview.groups[1].folder_name, "Imágenes");
        assert!(!preview.groups[1].will_create_folder);

        // Strictly read-only: files remain untouched in root
        assert!(dir.path().join("uno.pdf").exists());
        assert!(dir.path().join("dos.pdf").exists());
        assert!(dir.path().join("foto.png").exists());
        assert!(!dir.path().join("Documentos PDF").exists());
    }

    #[test]
    fn sanitize_and_rename_on_move_preserves_ext_and_avoids_collision() {
        assert_eq!(sanitize_file_name("  mi:archivo*nuevo?  ", "pdf"), "miarchivonuevo.pdf");
        assert_eq!(sanitize_file_name("reporte.final", "pdf"), "reporte.final");
        assert_eq!(sanitize_file_name("\\/:*?\"<>| ... ", "zip"), "archivo.zip");
        assert_eq!(sanitize_file_name("sin_ext", ""), "sin_ext");

        let dir = tempdir().unwrap();
        let dest_dir = dir.path().join("Documentos PDF");

        let src1 = dir.path().join("original_1.pdf");
        fs::write(&src1, b"primero").unwrap();
        let (moved1, created) =
            move_file_safely_named(&src1, &dest_dir, Some("Factura: Enero / 2026")).unwrap();
        assert!(created);
        assert_eq!(moved1.file_name().unwrap(), "Factura Enero  2026.pdf");
        assert!(!src1.exists());
        assert_eq!(fs::read(&moved1).unwrap(), b"primero");

        let src2 = dir.path().join("original_2.pdf");
        fs::write(&src2, b"segundo").unwrap();
        let (moved2, created2) =
            move_file_safely_named(&src2, &dest_dir, Some("Factura: Enero / 2026")).unwrap();
        assert!(!created2);
        assert_eq!(moved2.file_name().unwrap(), "Factura Enero  2026 (1).pdf");
        assert_eq!(fs::read(&moved1).unwrap(), b"primero");
        assert_eq!(fs::read(&moved2).unwrap(), b"segundo");
    }
}
