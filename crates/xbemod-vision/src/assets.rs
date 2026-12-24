//! Virtual asset loader: checks disk first (for dev & hotfix overrides),
//! then falls back to assets embedded at compile time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use xbemod_common::{Result, XbeModError};

use crate::ImageBuf;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));
}

/// Normalize a path under `assets/...` into a forward-slash key relative to `assets/`
/// (e.g. `"assets/templates/donate/buttons/donate_btn.png"` -> `"templates/donate/buttons/donate_btn.png"`).
/// Returns `Some("")` for the root `"assets"` directory itself, or `None` for non-asset paths.
fn normalize_asset_key(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_start_matches("./").trim_end_matches('/');
    if trimmed == "assets" {
        return Some(String::new());
    }
    if let Some(rest) = trimmed.strip_prefix("assets/") {
        return Some(rest.to_string());
    }
    if let Some(idx) = trimmed.rfind("/assets/") {
        return Some(trimmed[idx + "/assets/".len()..].to_string());
    }
    if trimmed.ends_with("/assets") {
        return Some(String::new());
    }
    None
}

fn find_embedded_bytes(key: &str) -> Option<&'static [u8]> {
    embedded::EMBEDDED_ASSETS
        .binary_search_by_key(&key, |(k, _)| *k)
        .ok()
        .map(|idx| embedded::EMBEDDED_ASSETS[idx].1)
}

fn has_embedded_dir(dir_key: &str) -> bool {
    if dir_key.is_empty() {
        return !embedded::EMBEDDED_ASSETS.is_empty();
    }
    let prefix = format!("{}/", dir_key);
    embedded::EMBEDDED_ASSETS
        .iter()
        .any(|(k, _)| k.starts_with(&prefix))
}

/// Read asset bytes: disk override first, embedded fallback second.
pub fn read_bytes(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    let p = path.as_ref();
    if p.is_file() {
        return std::fs::read(p).map_err(XbeModError::Io);
    }
    if let Some(key) = normalize_asset_key(p) {
        if !key.is_empty() {
            if let Some(bytes) = find_embedded_bytes(&key) {
                return Ok(bytes.to_vec());
            }
        }
    }
    Err(XbeModError::NotFound(format!(
        "asset not found: {}",
        p.display()
    )))
}

/// Decode an image asset (PNG/etc.) from disk override or embedded fallback.
pub fn load_image(path: impl AsRef<Path>) -> Result<ImageBuf> {
    let p = path.as_ref();
    let bytes = read_bytes(p).map_err(|e| {
        XbeModError::Image(format!("failed to load image {}: {}", p.display(), e))
    })?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| XbeModError::Image(format!("failed to decode {}: {}", p.display(), e)))?
        .to_rgba8();
    Ok(img)
}

/// Returns `true` if `path` exists on disk OR in embedded assets (file or directory).
pub fn exists(path: impl AsRef<Path>) -> bool {
    let p = path.as_ref();
    if p.exists() {
        return true;
    }
    if let Some(key) = normalize_asset_key(p) {
        if key.is_empty() {
            return !embedded::EMBEDDED_ASSETS.is_empty();
        }
        return find_embedded_bytes(&key).is_some() || has_embedded_dir(&key);
    }
    false
}

/// Returns `true` if `path` is a directory on disk OR an embedded asset directory.
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    let p = path.as_ref();
    if p.is_dir() {
        return true;
    }
    if let Some(key) = normalize_asset_key(p) {
        return has_embedded_dir(&key);
    }
    false
}

/// List direct child files inside `dir`, merging disk entries (override) + embedded entries.
pub fn list_files(dir: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
    let dir = dir.as_ref();
    let mut map: BTreeMap<String, PathBuf> = BTreeMap::new();

    if let Some(dir_key) = normalize_asset_key(dir) {
        let prefix = if dir_key.is_empty() {
            String::new()
        } else {
            format!("{}/", dir_key)
        };
        for (k, _) in embedded::EMBEDDED_ASSETS {
            let Some(rest) = k.strip_prefix(&prefix) else {
                continue;
            };
            if !rest.is_empty() && !rest.contains('/') {
                map.insert(rest.to_string(), dir.join(rest));
            }
        }
    }

    if dir.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(XbeModError::Io)? {
            let entry = entry.map_err(XbeModError::Io)?;
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    map.insert(name.to_string(), p);
                }
            }
        }
    } else if map.is_empty() {
        return Err(XbeModError::NotFound(format!(
            "asset directory not found: {}",
            dir.display()
        )));
    }

    Ok(map.into_values().collect())
}

fn collect_disk_files_recursive(
    root: &Path,
    cur: &Path,
    map: &mut BTreeMap<String, PathBuf>,
) -> Result<()> {
    for entry in std::fs::read_dir(cur).map_err(XbeModError::Io)? {
        let entry = entry.map_err(XbeModError::Io)?;
        let p = entry.path();
        if p.is_dir() {
            collect_disk_files_recursive(root, &p, map)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let key = rel.to_string_lossy().replace('\\', "/");
                if !key.is_empty() {
                    map.insert(key, p);
                }
            }
        }
    }
    Ok(())
}

/// Recursively list all files inside `dir` and subdirectories, merging disk overrides + embedded assets.
pub fn list_files_recursive(dir: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
    let dir = dir.as_ref();
    let mut map: BTreeMap<String, PathBuf> = BTreeMap::new();

    if let Some(dir_key) = normalize_asset_key(dir) {
        let prefix = if dir_key.is_empty() {
            String::new()
        } else {
            format!("{}/", dir_key)
        };
        for (k, _) in embedded::EMBEDDED_ASSETS {
            let Some(rest) = k.strip_prefix(&prefix) else {
                continue;
            };
            if !rest.is_empty() {
                let mut joined = dir.to_path_buf();
                for part in rest.split('/') {
                    joined.push(part);
                }
                map.insert(rest.to_string(), joined);
            }
        }
    }

    if dir.is_dir() {
        collect_disk_files_recursive(dir, dir, &mut map)?;
    } else if map.is_empty() {
        return Err(XbeModError::NotFound(format!(
            "asset directory not found: {}",
            dir.display()
        )));
    }

    Ok(map.into_values().collect())
}

/// List direct child subdirectories inside `dir` (`(name, path)`), merging disk + embedded.
pub fn list_subdirs(dir: impl AsRef<Path>) -> Result<Vec<(String, PathBuf)>> {
    let dir = dir.as_ref();
    let mut names: BTreeSet<String> = BTreeSet::new();

    if let Some(dir_key) = normalize_asset_key(dir) {
        let prefix = if dir_key.is_empty() {
            String::new()
        } else {
            format!("{}/", dir_key)
        };
        for (k, _) in embedded::EMBEDDED_ASSETS {
            let Some(rest) = k.strip_prefix(&prefix) else {
                continue;
            };
            if let Some((sub, _)) = rest.split_once('/') {
                if !sub.is_empty() {
                    names.insert(sub.to_string());
                }
            }
        }
    }

    if dir.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(XbeModError::Io)? {
            let entry = entry.map_err(XbeModError::Io)?;
            let p = entry.path();
            if p.is_dir() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    names.insert(name.to_string());
                }
            }
        }
    } else if names.is_empty() {
        return Err(XbeModError::NotFound(format!(
            "asset directory not found: {}",
            dir.display()
        )));
    }

    Ok(names.into_iter().map(|n| (n.clone(), dir.join(n))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "embed-assets")]
    #[test]
    fn embedded_assets_are_bundled_and_readable() {
        assert!(is_dir(Path::new("assets/ocr_symbols")));
        assert!(exists(Path::new("assets/templates/switchaccount/splitter.png")));
        let fonts = list_subdirs(Path::new("assets/ocr_symbols")).unwrap();
        assert!(fonts.iter().any(|(n, _)| n == "coc-ms"));
        let bytes = read_bytes("assets/templates/switchaccount/splitter.png").unwrap();
        assert!(!bytes.is_empty());
    }

    #[test]
    fn non_asset_missing_path_fails() {
        let missing = std::env::temp_dir().join("xbemod_definitely_missing_12345.png");
        assert!(!exists(&missing));
        assert!(read_bytes(&missing).is_err());
    }
}