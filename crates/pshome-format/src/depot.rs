//! Fetching and unpacking item archives from PSHomeCacheDepot.
//!
//! The depot serves one zip per item, laid out as
//!
//! ```text
//! OBJECTS/<uuid>/OBJECT.XML        object definition (slot, LODs, skeleton)
//! OBJECTS/<uuid>/RESOURCES.XML     resource name -> file path
//! OBJECTS/<uuid>/<asset tree>      MDL, DDS, PNG thumbnails
//! ```
//!
//! Archives are resolved through `…/resolve/main/<path>`, which redirects to the
//! xet CDN with `Access-Control-Allow-Origin: *`, so the same URL works from a
//! browser. HTTP is done by shelling out to `curl`: it avoids pulling a TLS
//! stack into a format crate, and the redirect handling is already correct.

use std::path::{Path, PathBuf};

pub const DEFAULT_BASE: &str =
    "https://huggingface.co/datasets/pebxcvi/PSHomeCacheDepot/resolve/main/";

/// Fetch a depot path (relative to the repo root) into memory.
pub fn fetch(base: &str, rel_path: &str) -> Result<Vec<u8>, String> {
    let url = format!("{}{}", base, rel_path);
    let out = std::process::Command::new("curl")
        .args(["-sL", "--fail", "--max-time", "120", &url])
        .output()
        .map_err(|e| format!("spawn curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "fetch {rel_path}: curl exited {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if out.stdout.is_empty() {
        return Err(format!("fetch {rel_path}: empty response"));
    }
    Ok(out.stdout)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Path inside the archive, normalised to forward slashes.
    pub path: String,
}

/// Reject archive entries that would escape the destination directory.
fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Read every file entry of a zip into memory.
///
/// The browser has no filesystem, so this is what `extract_all` is on the native
/// side. Path traversal is refused for the same reason: a hostile archive should
/// fail loudly rather than write outside a tree.
pub fn entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not a zip: {e}"))?;
    let mut out = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
        if file.is_dir() {
            continue;
        }
        let raw = file.name().to_string();
        if safe_relative(&raw).is_none() {
            return Err(format!("refusing unsafe archive path {raw:?}"));
        }
        let mut buf = Vec::with_capacity(file.size() as usize);
        std::io::copy(&mut file, &mut buf).map_err(|e| format!("read {raw}: {e}"))?;
        out.push((raw.replace('\\', "/"), buf));
    }
    Ok(out)
}

/// Unpack every file entry of a zip into `dest`.
///
/// Returns the entry paths that were written. Directory entries are skipped.
/// Path traversal (`..`, drive letters) is refused rather than sanitised, so a
/// hostile archive fails loudly.
pub fn extract_all(bytes: &[u8], dest: &Path) -> Result<Vec<Entry>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not a zip: {e}"))?;
    let mut written = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("entry {i}: {e}"))?;
        if file.is_dir() {
            continue;
        }
        let raw = file.name().to_string();
        let Some(rel) = safe_relative(&raw) else {
            return Err(format!("refusing unsafe archive path {raw:?}"));
        };
        let path = dest.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let mut buf = Vec::with_capacity(file.size() as usize);
        std::io::copy(&mut file, &mut buf).map_err(|e| format!("read {raw}: {e}"))?;
        std::fs::write(&path, &buf).map_err(|e| format!("write {}: {e}", path.display()))?;
        written.push(Entry {
            path: raw.replace('\\', "/"),
        });
    }
    Ok(written)
}

/// Read `uuid -> first archive path` out of a manifest produced by
/// `pshome-cli manifest --zip-log`. Saves guessing variant codes: the manifest
/// already knows which code exists for an item.
pub fn zip_index_from_manifest(json: &str) -> Result<std::collections::HashMap<String, String>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let items = v
        .get("items")
        .and_then(|i| i.as_array())
        .ok_or("manifest has no items array")?;
    let mut out = std::collections::HashMap::new();
    for item in items {
        let Some(uuid) = item.get("uuid").and_then(|u| u.as_str()) else {
            continue;
        };
        if let Some(path) = item
            .get("zips")
            .and_then(|z| z.as_array())
            .and_then(|a| a.first())
            .and_then(|z| z.as_str())
        {
            out.insert(uuid.to_string(), path.to_string());
        }
    }
    Ok(out)
}

/// Locate the object definition inside an extracted item.
///
/// Archives nest everything under `OBJECTS/<uuid>/`, but the exact prefix has
/// varied between dumps, so this searches rather than assuming.
pub fn find_object_dir(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize) -> Option<PathBuf> {
        if depth > 6 {
            return None;
        }
        if dir.join("OBJECT.XML").is_file() {
            return Some(dir.to_path_buf());
        }
        let entries = std::fs::read_dir(dir).ok()?;
        for e in entries.flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if let Some(found) = walk(&e.path(), depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(root, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts: zip::write::FileOptions<()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn extracts_files_with_nested_dirs() {
        let zip = make_zip(&[
            ("OBJECTS/u1/OBJECT.XML", b"<objectdef/>"),
            ("OBJECTS/u1/CHARACTERS_V2/A/B.MDL", b"MDL"),
        ]);
        let dir = std::env::temp_dir().join(format!("pshome-depot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let entries = extract_all(&zip, &dir).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(dir.join("OBJECTS/u1/OBJECT.XML").is_file());
        assert_eq!(
            std::fs::read(dir.join("OBJECTS/u1/CHARACTERS_V2/A/B.MDL")).unwrap(),
            b"MDL"
        );
        assert_eq!(
            find_object_dir(&dir).unwrap(),
            dir.join("OBJECTS").join("u1")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_path_traversal() {
        let zip = make_zip(&[("../escape.txt", b"x")]);
        let dir = std::env::temp_dir().join(format!("pshome-depot-esc-{}", std::process::id()));
        let err = extract_all(&zip, &dir).unwrap_err();
        assert!(err.contains("unsafe"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_zip_bytes() {
        let err = extract_all(b"not a zip at all", Path::new(".")).unwrap_err();
        assert!(err.contains("not a zip"), "{err}");
    }

    #[test]
    fn manifest_index_maps_uuid_to_first_zip() {
        let json = r#"{"items":[
            {"uuid":"a","zips":["OBJECTS-MAPPED/ARCHIVE/a/a_T031.zip","x/a_T032.zip"]},
            {"uuid":"b","zips":[]},
            {"uuid":"c"}
        ]}"#;
        let idx = zip_index_from_manifest(json).unwrap();
        assert_eq!(idx.len(), 1);
        assert_eq!(
            idx.get("a").map(String::as_str),
            Some("OBJECTS-MAPPED/ARCHIVE/a/a_T031.zip")
        );
    }

    #[test]
    fn returns_none_when_no_object_dir_exists() {
        let dir = std::env::temp_dir().join(format!("pshome-depot-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(find_object_dir(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
