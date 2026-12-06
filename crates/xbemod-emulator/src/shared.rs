//! Shared-folder resolution and writability check.

use crate::detect::parse_shared_from_nemu;
use crate::MuMuPaths;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Resolve the MuMu shared folder path.
///
/// Priority: config override → parse `.nemu` of the selected instance → default
/// (`%USERPROFILE%\Documents\MuMuSharedFolder`).
pub fn resolve_shared_folder(
    paths: &MuMuPaths,
    override_path: &Option<PathBuf>,
    instance: &str,
) -> PathBuf {
    if let Some(p) = override_path {
        if !p.as_os_str().is_empty() {
            return p.clone();
        }
    }

    if let Some(p) = shared_from_instance_nemu(paths, instance) {
        return p;
    }

    default_shared_folder()
}

pub(crate) fn shared_from_instance_nemu(paths: &MuMuPaths, instance: &str) -> Option<PathBuf> {
    let vms = paths.install_dir.join("vms");
    let entries = std::fs::read_dir(&vms).ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let matches = if instance.is_empty() {
            true
        } else {
            name.ends_with(&format!("-{}", instance)) || name == instance
        };
        if !matches {
            continue;
        }
        let nemu_files = std::fs::read_dir(&dir).ok()?;
        for f in nemu_files.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) == Some("nemu") {
                if let Some(shared) = parse_shared_from_nemu(&p) {
                    return Some(shared);
                }
            }
        }
    }
    None
}

fn default_shared_folder() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        PathBuf::from(profile).join("Documents").join("MuMuSharedFolder")
    } else {
        PathBuf::from(r"C:\Users\Public\Documents\MuMuSharedFolder")
    }
}

/// Verify the shared folder exists and is writable (write a temp file, then delete).
pub fn check_shared_folder(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(anyhow!("shared folder does not exist: {}", path.display()));
    }
    if !path.is_dir() {
        return Err(anyhow!("shared folder is not a directory: {}", path.display()));
    }

    let probe = path.join(format!(".xbemod_write_test_{}", std::process::id()));
    std::fs::write(&probe, b"ok")
        .map_err(|e| anyhow!("shared folder not writable ({}): {}", path.display(), e))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_paths(install: &Path) -> MuMuPaths {
        MuMuPaths {
            install_dir: install.to_path_buf(),
            mumu_manager: install.join("nx_main").join("MuMuManager.exe"),
            adb: install.join("shell").join("adb.exe"),
        }
    }

    #[test]
    fn check_writable_temp_dir() {
        let dir = std::env::temp_dir().join(format!("xbemod_shared_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(check_shared_folder(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_missing_path_errors() {
        let p = std::env::temp_dir().join("xbemod_nonexistent_shared_dir_zzz");
        let _ = std::fs::remove_dir_all(&p);
        assert!(check_shared_folder(&p).is_err());
    }

    #[test]
    fn override_takes_priority() {
        let paths = dummy_paths(Path::new(r"C:\nonexistent"));
        let override_path = Some(PathBuf::from(r"C:\custom\shared"));
        let got = resolve_shared_folder(&paths, &override_path, "0");
        assert_eq!(got, PathBuf::from(r"C:\custom\shared"));
    }
}