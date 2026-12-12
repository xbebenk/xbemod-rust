//! Pixel color checking, waiting, and debug drawing utilities.

use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::time::Duration;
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
    let mut deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        deadline += crate::control::check_control().await?;
        let screen = grab_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;
        if check_pixel(&screen, pos, rgba, tolerance) {
            return Ok(Some(screen));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        deadline += crate::control::sleep_control(Duration::from_millis(150)).await?;
    }
}

/// Capture fresh screen from emulator (cooperative with Pause/Stop).
#[inline]
pub async fn grab_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
) -> Result<Image> {
    crate::control::check_control().await?;
    emulator.take_screenshot(screenshot_path).await?;
    Ok(capture.capture(None).await?)
}

/// Draw a rectangle outline on an RGBA image with configurable thickness.
pub fn draw_rect(
    img: &mut Image,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    rgba: (u8, u8, u8, u8),
    thickness: i32,
) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 || w == 0 || h == 0 || thickness <= 0 {
        return;
    }
    let color = Rgba([rgba.0, rgba.1, rgba.2, rgba.3]);
    for t in 0..thickness {
        for dx in 0..w {
            for yy in [y + t, y + h as i32 - 1 - t] {
                if yy >= 0 && (yy as u32) < ih {
                    let xx = x + dx as i32;
                    if xx >= 0 && (xx as u32) < iw {
                        img.put_pixel(xx as u32, yy as u32, color);
                    }
                }
            }
        }
        for dy in 0..h {
            for xx in [x + t, x + w as i32 - 1 - t] {
                if xx >= 0 && (xx as u32) < iw {
                    let yy = y + dy as i32;
                    if yy >= 0 && (yy as u32) < ih {
                        img.put_pixel(xx as u32, yy as u32, color);
                    }
                }
            }
        }
    }
}

/// Draw a line segment between p0 and p1 on an RGBA image with configurable thickness.
pub fn draw_line(
    img: &mut Image,
    p0: (i32, i32),
    p1: (i32, i32),
    rgba: (u8, u8, u8, u8),
    thickness: i32,
) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 || thickness <= 0 {
        return;
    }
    let color = Rgba([rgba.0, rgba.1, rgba.2, rgba.3]);
    let radius = (thickness - 1) / 2;
    let mut x0 = p0.0;
    let mut y0 = p0.1;
    let (x1, y1) = p1;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        for oy in -radius..=radius {
            for ox in -radius..=radius {
                let px = x0 + ox;
                let py = y0 + oy;
                if px >= 0 && py >= 0 && (px as u32) < iw && (py as u32) < ih {
                    img.put_pixel(px as u32, py as u32, color);
                }
            }
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}