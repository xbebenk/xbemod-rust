//! Screen capture backends.
//!
//! Two modes per spec:
//!   1. SharedFolderCapture (TRUE BACKGROUND, any renderer, file-based)
//!   2. DxgiCapture / WinAPI (DirectX only, screen visible, memory-based) - NOT COMPILING ON THIS PLATFORM
//! Plus an AdbCapture fallback.

use async_trait::async_trait;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio::process::Command;
use xbemod_common::{Result, XbeModError};

use crate::{ImageBuf, Rect};

/// Abstract screen capture interface.
#[async_trait]
pub trait ScreenCapture: Send + Sync {
    /// Capture the screen (or a region) into an image buffer.
    async fn capture(&mut self, region: Option<Rect>) -> Result<ImageBuf>;
}

/// TRUE BACKGROUND MODE: emulator writes screen region to a shared folder
/// (e.g. MuMu shared folder), bot reads the file.
///
/// Works regardless of graphics renderer (OpenGL / DirectX / Vulkan).
/// Downside: slower due to file I/O.
pub struct SharedFolderCapture {
    pub shared_folder: PathBuf,
    pub region: Option<Rect>,
}

impl SharedFolderCapture {
    pub fn new(shared_folder: impl Into<PathBuf>) -> Self {
        Self {
            shared_folder: shared_folder.into(),
            region: None,
        }
    }

    pub fn with_region(mut self, region: Rect) -> Self {
        self.region = Some(region);
        self
    }
}

/// Recursively collect all .png files under a directory.
fn collect_png_files(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut images: Vec<(PathBuf, SystemTime)> = Vec::new();

    fn walk(dir: &Path, out: &mut Vec<(PathBuf, SystemTime)>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().and_then(|e| e.to_str()) == Some("png") {
                    if let Ok(metadata) = entry.metadata() {
                        if let Ok(modified) = metadata.modified() {
                            out.push((path, modified));
                        }
                    }
                }
            }
        }
    }

    walk(dir, &mut images);
    images
}

#[async_trait]
impl ScreenCapture for SharedFolderCapture {
    async fn capture(&mut self, _region: Option<Rect>) -> Result<ImageBuf> {
        // Find ANY .png file in the shared folder (recursively, most recently modified first)
        // This works with any emulator that saves screenshots to subfolders like Screenshots/
        let mut images = collect_png_files(&self.shared_folder);

        // Sort by modification time, newest first
        images.sort_by(|a, b| b.1.cmp(&a.1));

        if let Some((path, _)) = images.first() {
            let img = image::open(path)
                .map_err(|e| XbeModError::Capture(format!("failed to open {}: {}", path.display(), e)))?
                .to_rgba8();
            return Ok(img);
        }

        Err(XbeModError::Capture(format!(
            "no screenshot file found in shared folder {}",
            self.shared_folder.display()
        )))
    }
}

/// ADB capture fallback (universal, works on all emulators).
pub struct AdbCapture {
    pub serial: String,
    pub adb_path: PathBuf,
}

impl AdbCapture {
    pub fn new(serial: impl Into<String>, adb_path: impl Into<PathBuf>) -> Self {
        Self {
            serial: serial.into(),
            adb_path: adb_path.into(),
        }
    }
}

#[async_trait]
impl ScreenCapture for AdbCapture {
    async fn capture(&mut self, _region: Option<Rect>) -> Result<ImageBuf> {
        let output = Command::new(&self.adb_path)
            .arg("-s")
            .arg(&self.serial)
            .arg("exec-out")
            .arg("screencap")
            .arg("-p")
            .output()
            .await
            .map_err(|e| XbeModError::Capture(format!("adb screencap failed: {}", e)))?;

        if !output.status.success() {
            return Err(XbeModError::Capture(format!(
                "adb screencap returned non-zero: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }

        let img = image::load_from_memory(&output.stdout)
            .map_err(|e| XbeModError::Capture(format!("failed to decode screencap PNG: {}", e)))?
            .to_rgba8();

        Ok(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_folder_new() {
        let cap = SharedFolderCapture::new("C:\\MuMu\\shared");
        assert_eq!(cap.shared_folder, std::path::PathBuf::from("C:\\MuMu\\shared"));
        assert!(cap.region.is_none());
    }

    #[test]
    fn shared_folder_with_region() {
        let cap = SharedFolderCapture::new("C:\\MuMu\\shared").with_region((0, 0, 860, 676));
        assert_eq!(cap.region, Some((0, 0, 860, 676)));
    }

    #[test]
    fn adb_capture_new() {
        let cap = AdbCapture::new("127.0.0.1:7555", "C:\\MuMu\\adb.exe");
        assert_eq!(cap.serial, "127.0.0.1:7555");
        assert_eq!(cap.adb_path, std::path::PathBuf::from("C:\\MuMu\\adb.exe"));
    }
}