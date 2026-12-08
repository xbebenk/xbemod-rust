use crate::bot::Bot;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
pub use xbemod_emulator::{
    adjust_click_coordinates, build_drag_script, build_drag_script_with_delay,
};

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

/// Generic minitouch swipe: game-space start -> end, routed through the persistent daemon.
pub async fn minitouch_swipe(
    bot: &Bot,
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
    _duration_ms: u32,
) {
    let (dsx, dsy) = adjust_click_coordinates(sx, sy);
    let (dex, dey) = adjust_click_coordinates(ex, ey);
    let script = build_drag_script(dsx, dsy, dex, dey);

    tracing::debug!(
        "minitouch_swipe: game ({},{})->({},{}) -> device ({},{})->({},{})",
        sx, sy, ex, ey, dsx, dsy, dex, dey
    );
    match bot.emulator.run_touch_script(&script).await {
        Ok(()) => tracing::info!("minitouch_swipe: swipe selesai"),
        Err(e) => tracing::warn!("minitouch_swipe: gagal: {}", e),
    }
}

/// Drag centering halus dengan titik awal acak ±100px di sekitar pusat layar `(sw, sh)`.
pub async fn minitouch_random_center_drag(
    bot: &Bot,
    dx: i32,
    dy: i32,
    sw: u32,
    sh: u32,
) {
    let cx = sw as i32 / 2;
    let cy = sh as i32 / 2;
    let sx = (cx + rand_range(-100, 100)).clamp(0, sw as i32 - 1);
    let sy = (cy + rand_range(-100, 100)).clamp(0, sh as i32 - 1);

    let (dsx, dsy) = adjust_click_coordinates(sx, sy);
    let (dex, dey) = adjust_click_coordinates(sx + dx, sy + dy);
    let script = build_drag_script(dsx, dsy, dex, dey);

    tracing::debug!(
        "minitouch_random_center_drag: game start=({},{}) delta=({},{}) -> device ({},{})->({},{})\n{}",
        sx, sy, dx, dy, dsx, dsy, dex, dey, script
    );
    match bot.emulator.run_touch_script(&script).await {
        Ok(()) => tracing::info!("run_drag: drag selesai (start={},{})", sx, sy),
        Err(e) => tracing::warn!("run_drag: gagal: {}", e),
    }
}