//! High-level click, click_away, and drag helpers (domain-agnostic).

use crate::bot::Bot;
use crate::helpers::image_search::{rect_center, Rect};
use crate::helpers::minitouch::{
    adjust_click_coordinates, build_drag_script_with_delay, next_random_u64
};
use anyhow::Result;
use std::time::Duration;
use tokio::time::sleep;
use xbemod_emulator::EmulatorControl;


/// Standard delay between taps (ms).
pub const TAP_DELAY_MS: u64 = 300;

/// Wait for specified milliseconds.
#[inline]
pub async fn wait_ms(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

/// Tap at specific coordinates via emulator with standard delay.
pub async fn tap(emulator: &dyn EmulatorControl, x: i32, y: i32) -> Result<()> {
    emulator.tap(x, y).await?;
    wait_ms(TAP_DELAY_MS).await;
    Ok(())
}

/// Tap at specific coordinates `count` times with an optional log message.
pub async fn click(
    emulator: &dyn EmulatorControl,
    x: i32,
    y: i32,
    count: u32,
    message: &str,
) -> Result<()> {
    if !message.is_empty() {
        tracing::info!("click ({}, {}) x{}: {}", x, y, count, message);
    }
    for _ in 0..count {
        tap(emulator, x, y).await?;
    }
    Ok(())
}

/// Tap at center of a rectangle `(x, y, w, h)`.
#[inline]
pub async fn tap_rect_center(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    let (cx, cy) = rect_center(rect);
    tap(emulator, cx, cy).await
}

/// Tap at random point within a rectangle `(x, y, w, h)`.
pub async fn tap_rect_random(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    let (x, y, w, h) = rect;
    if w == 0 || h == 0 {
        return tap(emulator, x, y).await;
    }
    let s1 = next_random_u64();
    let rx = x + (s1 % w as u64) as i32;
    let s2 = next_random_u64();
    let ry = y + (s2 % h as u64) as i32;

    tracing::info!(
        "tap_rect_random: klik ({}, {}) di dalam rect ({}, {}, {}, {})",
        rx, ry, x, y, w, h
    );
    tap(emulator, rx, ry).await
}

/// Dismiss dialog/popup dengan mengetuk area `rect` (domain-agnostic).
#[inline]
pub async fn click_away(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    tap_rect_center(emulator, rect).await
}

/// Drag dari `(sx, sy)` ke `(ex, ey)` (game-space) dengan delay akhir `stop_delay_ms` via minitouch.
pub async fn click_drag(
    bot: &Bot,
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    stop_delay_ms: u32,
) {
    let (dsx, dsy) = adjust_click_coordinates(sx, sy);
    let (dex, dey) = adjust_click_coordinates(ex, ey);
    let script = build_drag_script_with_delay(dsx, dsy, dex, dey, stop_delay_ms);

    tracing::debug!(
        "click_drag: game ({},{})->({},{}) stop_delay={}ms -> device ({},{})->({},{})",
        sx, sy, ex, ey, stop_delay_ms, dsx, dsy, dex, dey
    );
    if let Err(e) = bot.emulator.run_touch_script(&script).await {
        tracing::warn!("click_drag: gagal: {}", e);
    }
}