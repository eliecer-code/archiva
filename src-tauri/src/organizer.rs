use crate::classifier::{classify_file, is_ignored_file};
use crate::models::{AppConfig, HistoryEntry};
use anyhow::{bail, Context};
use chrono::Local;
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

/// Safely moves a file into `dest_dir` without ever deleting or overwriting data.
/// Returns `(final_destination_path, created_new_folder)`.
pub fn move_file_safely(source: &Path, dest_dir: &Path) -> anyhow::Result<(PathBuf, bool)> {
    if !source.exists() {
        bail!("El archivo de origen ya no existe: {:?}", source);
    }
    if source.is_dir() {
        bail!("No se mueven carpetas automáticamente: {:?}", source);
    }

    let file_name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .context("El archivo no tiene un nombre válido")?;

    let created_folder = !dest_dir.exists();
    if created_folder {
        fs::create_dir_all(dest_dir)
            .with_context(|| format!("No se pudo crear la carpeta destino: {:?}", dest_dir))?;
    }

    let final_dest = resolve_unique_path(dest_dir, &file_name);

    // If source and destination are identical paths, treat as no-op.
    if let (Ok(src_can), Ok(dst_dir_can)) = (fs::canonicalize(source), fs::canonicalize(dest_dir)) {
        if src_can.parent() == Some(dst_dir_can.as_path()) {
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
        let Some(classification) = classify_file(&path, config) else {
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
}
