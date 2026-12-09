//! Screen capture backends.

use async_trait::async_trait;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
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
        let mut images = collect_png_files(&self.shared_folder);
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
}