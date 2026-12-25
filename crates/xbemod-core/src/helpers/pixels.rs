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
    let img = capture.capture(None).await?;
    crate::bot::publish_live_preview_if_due(&img);
    Ok(img)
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

/// Draw a semi-transparent filled rectangle onto an RGBA image using alpha blending.
pub fn draw_filled_rect_alpha(
    img: &mut Image,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    rgba: (u8, u8, u8, u8),
) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 || w == 0 || h == 0 || rgba.3 == 0 {
        return;
    }
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = (x + w as i32).min(iw as i32).max(0) as u32;
    let y1 = (y + h as i32).min(ih as i32).max(0) as u32;
    let a = rgba.3 as u32;
    let inv_a = 255 - a;
    for py in y0..y1 {
        for px in x0..x1 {
            let dst = img.get_pixel(px, py).0;
            let r = ((rgba.0 as u32 * a + dst[0] as u32 * inv_a) / 255) as u8;
            let g = ((rgba.1 as u32 * a + dst[1] as u32 * inv_a) / 255) as u8;
            let b = ((rgba.2 as u32 * a + dst[2] as u32 * inv_a) / 255) as u8;
            img.put_pixel(px, py, Rgba([r, g, b, 255]));
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x0E, 0x11, 0x02, 0x04, 0x04, 0x00, 0x04],
    }
}

/// Measure `(width, height)` in pixels of text rendered via [`draw_text_5x7`].
#[inline]
pub fn measure_text_5x7(text: &str, scale: i32) -> (i32, i32) {
    let s = scale.max(1);
    let len = text.chars().count() as i32;
    if len == 0 {
        return (0, 7 * s);
    }
    ((len * 6 - 1) * s, 7 * s)
}

/// Draw crisp 5x7 ASCII bitmap text onto an RGBA image.
pub fn draw_text_5x7(
    img: &mut Image,
    x: i32,
    y: i32,
    text: &str,
    scale: i32,
    rgba: (u8, u8, u8, u8),
) {
    let (iw, ih) = img.dimensions();
    let s = scale.max(1);
    let color = Rgba([rgba.0, rgba.1, rgba.2, rgba.3]);
    let mut cx = x;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..s {
                        for sx in 0..s {
                            let px = cx + rx * s + sx;
                            let py = y + (ry as i32) * s + sy;
                            if px >= 0 && py >= 0 && (px as u32) < iw && (py as u32) < ih {
                                img.put_pixel(px as u32, py as u32, color);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * s;
    }
}