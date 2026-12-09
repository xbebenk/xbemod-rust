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

pub struct AdbMemoryCapture {
    pub adb_path: PathBuf,
    pub serial: String,
    pub region: Option<Rect>,
    pub use_png: bool,
}

impl AdbMemoryCapture {
    pub fn new(adb_path: impl Into<PathBuf>, serial: impl Into<String>) -> Self {
        Self {
            adb_path: adb_path.into(),
            serial: serial.into(),
            region: None,
            use_png: false,
        }
    }

    pub fn with_region(mut self, region: Rect) -> Self {
        self.region = Some(region);
        self
    }

    pub fn with_png(mut self, use_png: bool) -> Self {
        self.use_png = use_png;
        self
    }

    async fn run_screencap(&self, png: bool) -> Result<Vec<u8>> {
        let mut cmd = tokio::process::Command::new(&self.adb_path);
        cmd.arg("-s").arg(&self.serial).arg("exec-out").arg("screencap");
        if png {
            cmd.arg("-p");
        }

        let output = cmd
            .output()
            .await
            .map_err(|e| XbeModError::Capture(format!("adb exec-out screencap failed: {}", e)))?;

        if !output.status.success() {
            return Err(XbeModError::Capture(format!(
                "adb screencap returned non-zero: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }

        Ok(output.stdout)
    }
}

fn decode_raw_screencap(bytes: &[u8]) -> Result<ImageBuf> {
    if bytes.len() < 12 {
        return Err(XbeModError::Capture(format!(
            "raw screencap too short ({} bytes)",
            bytes.len()
        )));
    }

    let width = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let height = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let format = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);

    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(XbeModError::Capture(format!(
            "invalid raw screencap dimensions: {}x{} (format={})",
            width, height, format
        )));
    }

    // 1 = RGBA_8888, 2 = RGBX_8888
    if format != 1 && format != 2 {
        return Err(XbeModError::Capture(format!(
            "unsupported raw screencap pixel format: {}",
            format
        )));
    }

    let expected_pixels = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| XbeModError::Capture("raw screencap size overflow".into()))?;

    // Android <=12: 12-byte header; Android 13+: 16-byte header (extra dataspace u32).
    let header_len = if bytes.len() == 12 + expected_pixels {
        12
    } else if bytes.len() == 16 + expected_pixels {
        16
    } else {
        return Err(XbeModError::Capture(format!(
            "raw screencap payload size mismatch: got {} bytes for {}x{} (expected 12+{} or 16+{})",
            bytes.len(),
            width,
            height,
            expected_pixels,
            expected_pixels
        )));
    };

    let mut pixels = bytes[header_len..].to_vec();
    if format == 2 {
        for chunk in pixels.chunks_exact_mut(4) {
            chunk[3] = 255;
        }
    }

    ImageBuf::from_raw(width, height, pixels).ok_or_else(|| {
        XbeModError::Capture(format!(
            "failed to build ImageBuf {}x{} from raw screencap",
            width, height
        ))
    })
}

#[async_trait]
impl ScreenCapture for AdbMemoryCapture {
    async fn capture(&mut self, _region: Option<Rect>) -> Result<ImageBuf> {
        if !self.use_png {
            let raw = self.run_screencap(false).await?;
            match decode_raw_screencap(&raw) {
                Ok(img) => return Ok(img),
                Err(e) => {
                    tracing::warn!(
                        "raw screencap failed ({}), falling back to PNG in-memory",
                        e
                    );
                    self.use_png = true;
                }
            }
        }

        let png_bytes = self.run_screencap(true).await?;
        let img = image::load_from_memory(&png_bytes)
            .map_err(|e| XbeModError::Capture(format!("failed to decode PNG from memory: {}", e)))?
            .to_rgba8();
        Ok(img)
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