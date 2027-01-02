//! ADB-based screen capture backends.

use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use xbemod_common::{Result, XbeModError};
use xbemod_vision::{ImageBuf, Rect, ScreenCapture};

pub struct AdbMemoryCapture {
    pub adb_path: PathBuf,
    serial: Arc<RwLock<String>>,
    pub region: Option<Rect>,
    pub use_png: bool,
    raw_fail_streak: u8,
}

impl AdbMemoryCapture {
    pub fn new(adb_path: impl Into<PathBuf>, serial: impl Into<String>) -> Self {
        Self::with_shared_serial(adb_path, Arc::new(RwLock::new(serial.into())))
    }

    pub fn with_shared_serial(
        adb_path: impl Into<PathBuf>,
        serial: Arc<RwLock<String>>,
    ) -> Self {
        Self {
            adb_path: adb_path.into(),
            serial,
            region: None,
            use_png: false,
            raw_fail_streak: 0,
        }
    }

    pub fn current_serial(&self) -> String {
        self.serial.read().map(|g| g.clone()).unwrap_or_default()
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
        let serial = self.current_serial();
        const MAX_ATTEMPTS: usize = 2;
        const SCREENCAP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

        for attempt in 1..=MAX_ATTEMPTS {
            let mut cmd = crate::adb_command(&self.adb_path);
            cmd.arg("-s").arg(&serial).arg("exec-out").arg("screencap");
            if png {
                cmd.arg("-p");
            }

            let output = match tokio::time::timeout(SCREENCAP_TIMEOUT, cmd.output()).await {
                Ok(res) => res.map_err(|e| {
                    XbeModError::Capture(format!("adb exec-out screencap failed: {}", e))
                })?,
                Err(_) => {
                    if attempt < MAX_ATTEMPTS {
                        tracing::warn!(
                            "adb exec-out screencap timed out after {}s (attempt {}/{}), retrying in 1s...",
                            SCREENCAP_TIMEOUT.as_secs(),
                            attempt,
                            MAX_ATTEMPTS
                        );
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        continue;
                    }
                    return Err(XbeModError::Capture(format!(
                        "adb exec-out screencap timed out after {}s ({} attempts)",
                        SCREENCAP_TIMEOUT.as_secs(),
                        MAX_ATTEMPTS
                    )));
                }
            };

            if !output.status.success() {
                return Err(XbeModError::Capture(format!(
                    "adb screencap returned non-zero: {}",
                    String::from_utf8_lossy(&output.stderr)
                )));
            }

            return Ok(output.stdout);
        }

        unreachable!("run_screencap loop always returns within MAX_ATTEMPTS")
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
                Ok(img) => {
                    self.raw_fail_streak = 0;
                    return Ok(img);
                }
                Err(e) => {
                    self.raw_fail_streak = self.raw_fail_streak.saturating_add(1);
                    if self.raw_fail_streak >= 3 {
                        tracing::warn!(
                            "raw screencap failed 3x in a row ({}), locking fallback to PNG in-memory",
                            e
                        );
                        self.use_png = true;
                    } else {
                        tracing::warn!(
                            "raw screencap failed ({}/3: {}), using PNG for this frame only",
                            self.raw_fail_streak,
                            e
                        );
                    }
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
        let mut cmd = crate::adb_command(&self.adb_path);
        cmd.arg("-s")
            .arg(&self.serial)
            .arg("exec-out")
            .arg("screencap")
            .arg("-p");
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            cmd.output(),
        )
        .await
        .map_err(|_| XbeModError::Capture("adb screencap timed out after 15s".into()))?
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
    fn adb_capture_new() {
        let cap = AdbCapture::new("127.0.0.1:7555", "C:\\MuMu\\adb.exe");
        assert_eq!(cap.serial, "127.0.0.1:7555");
        assert_eq!(cap.adb_path, std::path::PathBuf::from("C:\\MuMu\\adb.exe"));
    }
}
