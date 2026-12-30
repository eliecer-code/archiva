use anyhow::Context;
use base64::Engine;
use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

const MAX_THUMBNAIL_BYTES: u64 = 20 * 1024 * 1024;
const THUMBNAIL_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];
const HASH_CHUNK_BYTES: usize = 64 * 1024;

fn extract_host_from_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("about:") {
        return None;
    }

    let rest = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        return None;
    };

    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    if authority.is_empty() {
        return None;
    }

    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host_raw = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        &host_port[..=end]
    } else {
        host_port.split(':').next().unwrap_or("")
    };

    let normalized = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let stripped = normalized
        .strip_prefix("www.")
        .unwrap_or(&normalized)
        .trim_end_matches('.');

    if stripped.is_empty() {
        return None;
    }

    if stripped.starts_with('[') && stripped.ends_with(']') {
        return Some(stripped.to_string());
    }

    let valid = stripped
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    if !valid || stripped.starts_with('.') || stripped.starts_with('-') {
        return None;
    }

    Some(stripped.to_string())
}

/// Parses Windows `Zone.Identifier` INI content and extracts the origin hostname.
/// Prefers `HostUrl=...` and falls back to `ReferrerUrl=...`.
pub fn parse_zone_identifier_domain(content: &str) -> Option<String> {
    let mut host_url: Option<String> = None;
    let mut referrer_url: Option<String> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key_lower = key.trim().to_ascii_lowercase();
        if key_lower == "hosturl" && host_url.is_none() {
            host_url = extract_host_from_url(value);
        } else if key_lower == "referrerurl" && referrer_url.is_none() {
            referrer_url = extract_host_from_url(value);
        }
    }

    host_url.or(referrer_url)
}

/// Reads the origin domain from a file's Windows `Zone.Identifier` alternate data stream.
pub fn read_origin_domain(path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        let ads_path = format!("{}:Zone.Identifier", path.to_string_lossy());
        let content = fs::read_to_string(&ads_path).ok()?;
        parse_zone_identifier_domain(&content)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// Streams a file in 64 KB chunks and returns its hex-encoded BLAKE3 digest.
pub fn hash_file_blake3(path: &Path) -> anyhow::Result<String> {
    let mut file =
        File::open(path).with_context(|| format!("No se pudo abrir {:?} para hash", path))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];

    loop {
        let read = file
            .read(&mut buf)
            .with_context(|| format!("Error leyendo {:?} para hash", path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(hasher.finalize().to_hex().to_string())
}

/// Finds the first top-level regular file in `dest_dir` with identical byte length
/// and BLAKE3 content hash to `source`, skipping `source` itself.
pub fn find_duplicate_in_dir(source: &Path, dest_dir: &Path) -> Option<PathBuf> {
    if !source.exists() || !dest_dir.exists() {
        return None;
    }

    let source_meta = fs::metadata(source).ok()?;
    if !source_meta.is_file() {
        return None;
    }
    let source_len = source_meta.len();
    let source_can = fs::canonicalize(source).ok();
    let mut source_hash: Option<String> = None;

    let read_dir = fs::read_dir(dest_dir).ok()?;
    for entry in read_dir.flatten() {
        let candidate = entry.path();
        let Ok(meta) = fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }

        if let Some(ref src_c) = source_can {
            if fs::canonicalize(&candidate).ok().as_ref() == Some(src_c) {
                continue;
            }
        }

        if meta.len() != source_len {
            continue;
        }

        let src_digest = match source_hash {
            Some(ref h) => h,
            None => {
                let computed = hash_file_blake3(source).ok()?;
                source_hash.insert(computed)
            }
        };

        if let Ok(cand_digest) = hash_file_blake3(&candidate) {
            if &cand_digest == src_digest {
                return Some(candidate);
            }
        }
    }

    None
}

/// Generates a 96x96 PNG thumbnail data URL for supported image files up to 20 MB.
pub fn generate_thumbnail_data_url(path: &Path) -> Option<String> {
    let ext = path
        .extension()?
        .to_string_lossy()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if !THUMBNAIL_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }

    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_THUMBNAIL_BYTES {
        return None;
    }

    let img = image::open(path).ok()?;
    let thumb = img.thumbnail(96, 96);

    let mut buffer = Cursor::new(Vec::<u8>::new());
    thumb
        .write_to(&mut buffer, image::ImageFormat::Png)
        .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buffer.into_inner());
    Some(format!("data:image/png;base64,{}", b64))
}

fn resolve_unique_dir_path(parent_dir: &Path, base_name: &str) -> PathBuf {
    let candidate = parent_dir.join(base_name);
    if !candidate.exists() {
        return candidate;
    }

    let mut counter: u32 = 1;
    loop {
        let numbered = parent_dir.join(format!("{} ({})", base_name, counter));
        if !numbered.exists() {
            return numbered;
        }
        counter += 1;
    }
}

/// Extracts a ZIP archive into a new unique folder inside `dest_parent_dir`.
/// Never deletes `zip_path` and strictly blocks zip-slip entries via `enclosed_name()`.
pub fn extract_zip_safely(zip_path: &Path, dest_parent_dir: &Path) -> anyhow::Result<PathBuf> {
    let stem = zip_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "archivo_extraido".to_string());

    if !dest_parent_dir.exists() {
        fs::create_dir_all(dest_parent_dir).with_context(|| {
            format!(
                "No se pudo crear la carpeta destino para extracción: {:?}",
                dest_parent_dir
            )
        })?;
    }

    let target_dir = resolve_unique_dir_path(dest_parent_dir, &stem);
    let file = File::open(zip_path)
        .with_context(|| format!("No se pudo abrir el archivo ZIP: {:?}", zip_path))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("El archivo no es un ZIP válido: {:?}", zip_path))?;

    fs::create_dir_all(&target_dir).with_context(|| {
        format!(
            "No se pudo crear la carpeta de extracción: {:?}",
            target_dir
        )
    })?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .with_context(|| format!("No se pudo leer la entrada {} del ZIP", i))?;

        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        if rel_path.as_os_str().is_empty() {
            continue;
        }

        let out_path = target_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out_file = File::create(&out_path)
                .with_context(|| format!("No se pudo crear archivo extraído {:?}", out_path))?;
            io::copy(&mut entry, &mut out_file)
                .with_context(|| format!("Error extrayendo {:?}", out_path))?;
        }
    }

    Ok(target_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_zone_identifier_host_and_referrer() {
        let both = "\
[ZoneTransfer]
ZoneId=3
ReferrerUrl=https://www.referrer.example/downloads
HostUrl=https://www.GitHub.com:443/org/repo/releases/download/v1/app.zip?token=abc
";
        assert_eq!(
            parse_zone_identifier_domain(both).as_deref(),
            Some("github.com")
        );

        let fallback = "\
[ZoneTransfer]
ZoneId=3
HostUrl=about:internet
ReferrerUrl=http://www.docs.example.org/file
";
        assert_eq!(
            parse_zone_identifier_domain(fallback).as_deref(),
            Some("docs.example.org")
        );

        let ignored = "\
[ZoneTransfer]
ZoneId=3
HostUrl=about:internet
";
        assert_eq!(parse_zone_identifier_domain(ignored), None);
        assert_eq!(parse_zone_identifier_domain(""), None);
    }

    #[test]
    fn detects_blake3_duplicate_only_on_matching_content() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();

        let source = dir.path().join("sample.bin");
        fs::write(&source, b"ABCDEFGH12345678").unwrap();

        // Same byte length, different bytes: must NOT be flagged.
        let diff = dest.join("different.bin");
        fs::write(&diff, b"ABCDEFGH87654321").unwrap();
        assert_eq!(find_duplicate_in_dir(&source, &dest), None);

        // Identical content: MUST be detected.
        let same = dest.join("identical.bin");
        fs::write(&same, b"ABCDEFGH12345678").unwrap();
        assert_eq!(find_duplicate_in_dir(&source, &dest), Some(same));

        // Source inside dest must not match itself when no copy exists.
        fs::remove_file(dest.join("identical.bin")).unwrap();
        let solo = dest.join("solo.bin");
        fs::write(&solo, b"UNIQUE_BYTES").unwrap();
        assert_eq!(find_duplicate_in_dir(&solo, &dest), None);
    }

    #[test]
    fn extracts_zip_safely_and_blocks_zip_slip() {
        let dir = tempdir().unwrap();
        let zip_path = dir.path().join("bundle.zip");

        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default();

            writer.start_file("folder/hello.txt", options).unwrap();
            writer.write_all(b"hola mundo").unwrap();

            writer.start_file("../evil.txt", options).unwrap();
            writer.write_all(b"malicious").unwrap();

            writer.finish().unwrap();
        }

        let extracted_root = dir.path().join("extracted");
        let target_dir = extract_zip_safely(&zip_path, &extracted_root).unwrap();

        assert!(zip_path.exists(), "Original ZIP must never be deleted");
        assert!(target_dir.join("folder").join("hello.txt").exists());
        assert_eq!(
            fs::read_to_string(target_dir.join("folder").join("hello.txt")).unwrap(),
            "hola mundo"
        );
        assert!(
            !extracted_root.join("evil.txt").exists(),
            "Zip-slip entry must not escape target directory"
        );
        assert!(
            !dir.path().join("evil.txt").exists(),
            "Zip-slip entry must not escape parent directory"
        );
    }
}
