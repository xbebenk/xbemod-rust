//! Input/emulator interaction utilities.

use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::helpers::image_search::{rect_bounds, rect_center};
use crate::helpers::pixels::grab_screen;
use anyhow::Result;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::time::sleep;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::Image;

/// Standard delay between taps (ms).
pub const TAP_DELAY_MS: u64 = 300;

/// Global RNG counter for tap randomization.
static RNG_COUNTER: AtomicU64 = AtomicU64::new(1);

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

/// Tap at center of a rectangle (x, y, w, h).
#[inline]
pub async fn tap_rect_center(emulator: &dyn EmulatorControl, rect: (i32, i32, u32, u32)) -> Result<()> {
    let (cx, cy) = rect_center(rect);
    tap(emulator, cx, cy).await
}

/// Tap at random point within a rectangle (x, y, w, h).
pub async fn tap_rect_random(emulator: &dyn EmulatorControl, rect: (i32, i32, u32, u32)) -> Result<()> {
    let (x, y, w, h) = rect;
    if w == 0 || h == 0 {
        return tap(emulator, x, y).await;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = RNG_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    s ^= s << 13;
    s ^= s >> 7;
    s ^= s << 17;
    let rx = x + (s % w as u64) as i32;

    s ^= s << 13;
    s ^= s >> 7;
    s ^= s << 17;
    let ry = y + (s % h as u64) as i32;

    tracing::info!(
        "tap_rect_random: klik ({}, {}) di dalam rect ({}, {}, {}, {})",
        rx,
        ry,
        x,
        y,
        w,
        h
    );
    tap(emulator, rx, ry).await
}

/// Click away (tap close button) for test mode.
#[inline]
pub async fn click_away(emulator: &dyn EmulatorControl, roi: &AutoUpgradeRoiConfig) -> Result<()> {
    tap_rect_center(emulator, roi.cancel_btn).await
}