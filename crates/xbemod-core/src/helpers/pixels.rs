//! Pixel color checking and waiting utilities.

use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ScreenCapture};

/// Check if a single pixel matches the target color within tolerance.
/// Returns false if coordinates are out of bounds.
#[inline]
pub fn check_pixel(
    screen: &Image,
    pos: (i32, i32),
    rgba: (u8, u8, u8, u8),
    tolerance: u8,
) -> bool {
    let (x, y) = pos;
    if x < 0 || y < 0 || (x as u32) >= screen.width() || (y as u32) >= screen.height() {
        return false;
    }
    let analyzer = ColorAnalyzer::new();
    let color = Rgba([rgba.0, rgba.1, rgba.2, rgba.3]);
    analyzer.color_at(screen, x as u32, y as u32, color, tolerance)
}

/// Check if gem window is open by checking a single pixel.
pub async fn is_gem_open(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (gx, gy) = roi.gem_open;
    if gx < 0 || gy < 0 {
        return false;
    }
    // Use check_pixel with appropriate tolerance
    check_pixel(screen, (gx, gy), (255, 255, 255, 255), 10)
}

/// Wait for a specific pixel to match target color within timeout.
/// Returns `Some(screen)` on match, `None` on timeout.
pub async fn wait_for_pixel(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    pos: (i32, i32),
    rgba: (u8, u8, u8, u8),
    tolerance: u8,
    timeout_ms: u64,
) -> Result<Option<Image>> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let screen = grab_screen(emulator, capture, screenshot_path).await?;
        if check_pixel(&screen, pos, rgba, tolerance) {
            return Ok(Some(screen));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        sleep(Duration::from_millis(150)).await;
    }
}

/// Capture fresh screen from emulator.
#[inline]
pub async fn grab_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
) -> Result<Image> {
    emulator.take_screenshot(screenshot_path).await?;
    Ok(capture.capture(None).await?)
}