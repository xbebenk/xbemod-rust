//! High-level click, click_away, and drag helpers (domain-agnostic).

use crate::bot::Bot;
use crate::helpers::image_search::{rect_center, Rect};
use anyhow::Result;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xbemod_emulator::EmulatorControl;

static RNG_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_random_u64() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = RNG_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    s ^= s << 13;
    s ^= s >> 7;
    s ^= s << 17;
    s
}

pub(crate) fn rand_range(lo: i32, hi: i32) -> i32 {
    if hi <= lo {
        return lo;
    }
    let span = (hi - lo + 1) as u64;
    lo + ((next_random_u64() >> 33) % span) as i32
}

/// Standard delay between taps (ms).
pub const TAP_DELAY_MS: u64 = 300;

/// Wait for specified milliseconds (cooperative with Pause/Stop).
#[inline]
pub async fn wait_ms(ms: u64) {
    let _ = crate::control::sleep_control(Duration::from_millis(ms)).await;
}

async fn tap_inner(emulator: &dyn EmulatorControl, x: i32, y: i32) -> Result<()> {
    crate::control::check_control().await?;
    emulator.tap(x, y).await?;
    crate::control::sleep_control(Duration::from_millis(TAP_DELAY_MS)).await?;
    Ok(())
}

/// Tap at specific coordinates via emulator with standard delay (cooperative with Pause/Stop).
pub async fn tap(emulator: &dyn EmulatorControl, x: i32, y: i32) -> Result<()> {
    if xbemod_common::debug_flags().is_click() {
        tracing::info!("[CLICK] tap ({}, {}) delay={}ms", x, y, TAP_DELAY_MS);
    }
    tap_inner(emulator, x, y).await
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
    } else if xbemod_common::debug_flags().is_click() {
        tracing::info!("[CLICK] click ({}, {}) x{}", x, y, count);
    }
    for _ in 0..count {
        tap_inner(emulator, x, y).await?;
    }
    Ok(())
}

/// Tap at center of a rectangle `(x, y, w, h)`.
#[inline]
pub async fn tap_rect_center(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    let (cx, cy) = rect_center(rect);
    if xbemod_common::debug_flags().is_click() {
        tracing::info!(
            "[CLICK] tap_rect_center ({}, {}) in rect ({},{},{},{})",
            cx, cy, rect.0, rect.1, rect.2, rect.3
        );
    }
    tap_inner(emulator, cx, cy).await
}

/// Tap at random point within a rectangle `(x, y, w, h)`.
pub async fn tap_rect_random(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    let (x, y, w, h) = rect;
    if w == 0 || h == 0 {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] tap_rect_random ({}, {}) [point]", x, y);
        }
        return tap_inner(emulator, x, y).await;
    }
    let s1 = next_random_u64();
    let rx = x + (s1 % w as u64) as i32;
    let s2 = next_random_u64();
    let ry = y + (s2 % h as u64) as i32;

    if xbemod_common::debug_flags().is_click() {
        tracing::info!(
            "[CLICK] tap_rect_random ({}, {}) in rect ({},{},{},{})",
            rx, ry, x, y, w, h
        );
    }
    tap_inner(emulator, rx, ry).await
}

/// Dismiss dialog/popup dengan mengetuk area `rect` (domain-agnostic).
#[inline]
pub async fn click_away(emulator: &dyn EmulatorControl, rect: Rect) -> Result<()> {
    tap_rect_center(emulator, rect).await
}

/// Drag dari `(sx, sy)` ke `(ex, ey)` (game-space) dengan delay akhir `stop_delay_ms`.
pub async fn click_drag(
    bot: &Bot,
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    stop_delay_ms: u32,
) {
    if xbemod_common::debug_flags().is_click() {
        tracing::info!(
            "[CLICK] click_drag ({},{})->({},{}) stop_delay={}ms",
            sx, sy, ex, ey, stop_delay_ms
        );
    }
    if let Err(e) = bot.emulator.swipe(sx, sy, ex, ey, stop_delay_ms).await {
        tracing::warn!("click_drag: gagal: {}", e);
    }
}

/// Drag centering halus dengan titik awal acak +-100px di sekitar pusat layar `(sw, sh)`.
pub async fn random_center_drag(
    emulator: &dyn EmulatorControl,
    dx: i32,
    dy: i32,
    sw: u32,
    sh: u32,
) {
    let cx = sw as i32 / 2;
    let cy = sh as i32 / 2;
    let sx = (cx + rand_range(-100, 100)).clamp(0, sw as i32 - 1);
    let sy = (cy + rand_range(-100, 100)).clamp(0, sh as i32 - 1);

    if xbemod_common::debug_flags().is_click() {
        tracing::info!(
            "[CLICK] random_center_drag start=({},{}) delta=({},{})",
            sx, sy, dx, dy
        );
    }
    match emulator.swipe(sx, sy, sx + dx, sy + dy, 1000).await {
        Ok(()) => {
            if xbemod_common::debug_flags().is_click() {
                tracing::info!("[CLICK] random_center_drag selesai (start={},{})", sx, sy);
            }
        }
        Err(e) => tracing::warn!("run_drag: gagal: {}", e),
    }
}