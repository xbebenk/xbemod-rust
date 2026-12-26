//! Automatic Battle Speed activation during live attacks.
//!
//! Ported from MyBot's `IsBattleSpeedButtonVisible` / `ClickBattleSpeedButton`:
//! the Battle Speed button sits on the right edge of the battle screen and is
//! recognized by its white icon over a green background. The button center is
//! the centroid of the white pixels; the click happens as soon as the button
//! is visible (once per battle).
//!
//! MyBot works on 860x780; xbeMod captures 1080x760, so the detection box and
//! the green-count threshold are scaled accordingly.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::rand_range;
use anyhow::Result;
use std::time::Duration;
use xbemod_vision::Image;

/// Detection box `(x0, y0, x1, y1)` on 1080x760, right edge of the battle screen
/// (MyBot: x 790..852, y 420..566 on 860x780).
const REGION: (i32, i32, i32, i32) = (992, 409, 1070, 552);
/// Near-white icon pixels required to compute a centroid (MyBot: >= 20).
const WHITE_MIN: u32 = 20;
/// Half-size of the green background scan around the centroid
/// (MyBot: +/-28 x, +/-32 y on 860x780).
const GREEN_DX: i32 = 35;
const GREEN_DY: i32 = 31;
/// Green background pixels required to confirm the button (MyBot: >= 500).
const GREEN_MIN: u32 = 600;

/// Detected Battle Speed button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BattleSpeedHit {
    /// Tap center (centroid of the white icon) in 1080x760 coordinates.
    pub x: i32,
    pub y: i32,
    pub white_pixels: u32,
    pub green_pixels: u32,
}

fn is_white(r: u8, g: u8, b: u8) -> bool {
    r >= 220 && g >= 220 && b >= 220
}

fn is_green(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    g >= 145 && (70..=235).contains(&r) && b <= 140 && g > r + 20 && g > b + 45
}

/// Detect the Battle Speed button on a 1080x760 AttackPage frame.
/// Returns its tap center plus pixel stats when the green button is confirmed.
pub fn detect_battle_speed_button(img: &Image) -> Option<BattleSpeedHit> {
    let (w, h) = img.dimensions();
    let (w, h) = (w as i32, h as i32);
    let (rx0, ry0, rx1, ry1) = (
        REGION.0.clamp(0, w - 1),
        REGION.1.clamp(0, h - 1),
        REGION.2.clamp(0, w - 1),
        REGION.3.clamp(0, h - 1),
    );

    let mut white_count: u32 = 0;
    let mut sum_x: i64 = 0;
    let mut sum_y: i64 = 0;
    for y in ry0..=ry1 {
        for x in rx0..=rx1 {
            let p = img.get_pixel(x as u32, y as u32).0;
            if is_white(p[0], p[1], p[2]) {
                white_count += 1;
                sum_x += x as i64;
                sum_y += y as i64;
            }
        }
    }
    if white_count < WHITE_MIN {
        return None;
    }

    let cx = (sum_x as f64 / white_count as f64).round() as i32;
    let cy = (sum_y as f64 / white_count as f64).round() as i32;

    let gx0 = (cx - GREEN_DX).max(rx0);
    let gx1 = (cx + GREEN_DX).min(rx1);
    let gy0 = (cy - GREEN_DY).max(ry0);
    let gy1 = (cy + GREEN_DY).min(ry1);
    let mut green_count: u32 = 0;
    for y in gy0..=gy1 {
        for x in gx0..=gx1 {
            let p = img.get_pixel(x as u32, y as u32).0;
            if is_green(p[0], p[1], p[2]) {
                green_count += 1;
            }
        }
    }
    if green_count < GREEN_MIN {
        return None;
    }

    Some(BattleSpeedHit {
        x: cx,
        y: cy,
        white_pixels: white_count,
        green_pixels: green_count,
    })
}

/// Tap the Battle Speed button when enabled in config and visible in `img`.
/// `activated` becomes `true` after the first successful tap so each battle
/// clicks the button once (same behaviour as MyBot).
pub async fn try_activate_battle_speed(
    bot: &mut Bot,
    img: &Image,
    activated: &mut bool,
) -> Result<bool> {
    if *activated || !bot.config.attack.battle_speed {
        return Ok(false);
    }
    let Some(hit) = detect_battle_speed_button(img) else {
        return Ok(false);
    };

    let (w, h) = img.dimensions();
    let tap_x = (hit.x + rand_range(-6, 6)).clamp(0, w as i32 - 1);
    let tap_y = (hit.y + rand_range(-6, 6)).clamp(0, h as i32 - 1);

    check_control().await?;
    bot.emulator.tap(tap_x, tap_y).await?;
    *activated = true;
    tracing::info!(
        "Battle Speed: button at ({},{}) (white={}, green={}) -> tapped ({},{})",
        hit.x,
        hit.y,
        hit.white_pixels,
        hit.green_pixels,
        tap_x,
        tap_y
    );
    sleep_control(Duration::from_millis(120)).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    fn canvas() -> ImageBuf {
        ImageBuf::from_pixel(1080, 760, Rgba([40, 70, 55, 255]))
    }

    fn paint_speed_button(img: &mut ImageBuf, cx: i32, cy: i32) {
        // Green rounded-ish background.
        for y in (cy - 30)..=(cy + 30) {
            for x in (cx - 30)..=(cx + 30) {
                img.put_pixel(x as u32, y as u32, Rgba([90, 210, 80, 255]));
            }
        }
        // White double-chevron icon (enough near-white pixels for the centroid).
        for y in (cy - 8)..=(cy + 8) {
            for x in (cx - 10)..=(cx + 10) {
                if (x + y) % 2 == 0 || (x - cx).abs() <= 2 {
                    img.put_pixel(x as u32, y as u32, Rgba([250, 250, 250, 255]));
                }
            }
        }
    }

    #[test]
    fn detects_green_button_with_white_icon() {
        let mut img = canvas();
        paint_speed_button(&mut img, 1030, 480);
        let hit = detect_battle_speed_button(&img).expect("button should be detected");
        assert!((hit.x - 1030).abs() <= 2, "x={}", hit.x);
        assert!((hit.y - 480).abs() <= 2, "y={}", hit.y);
        assert!(hit.white_pixels >= WHITE_MIN);
        assert!(hit.green_pixels >= GREEN_MIN);
    }

    #[test]
    fn ignores_white_only_or_green_only_patches() {
        // White icon on a dark battlefield (no green button) -> rejected.
        let mut white_only = canvas();
        for y in 470..490 {
            for x in 1020..1040 {
                white_only.put_pixel(x, y, Rgba([250, 250, 250, 255]));
            }
        }
        assert!(detect_battle_speed_button(&white_only).is_none());

        // Green button without white icon -> rejected.
        let mut green_only = canvas();
        for y in 450..510 {
            for x in 1000..1060 {
                green_only.put_pixel(x, y, Rgba([90, 210, 80, 255]));
            }
        }
        assert!(detect_battle_speed_button(&green_only).is_none());
    }
}
