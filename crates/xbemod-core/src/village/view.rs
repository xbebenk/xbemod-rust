//! Village view convergence: zoom-out + center base using stone & village size.

use crate::helpers::minitouch::minitouch_random_center_drag;
use crate::village::objects::StoneResult;
use crate::village::scenery::diamond_center;
use crate::village::size::get_village_size;
use std::path::Path;

/// Preset pinch-in (zoom-out) statis yang di-push sekali ke device.
#[derive(Debug, Clone, Copy)]
pub enum ZoomPreset {
    /// Langkah besar (saat stone belum terdeteksi).
    Coarse,
    /// Langkah halus (saat sudah terdeteksi tapi zoom masih > zmax).
    Fine,
}

impl ZoomPreset {
    fn file_name(self) -> &'static str {
        match self {
            ZoomPreset::Coarse => "ZoomOut.MuMu.minitouch",
            ZoomPreset::Fine => "ZoomOutFine.MuMu.minitouch",
        }
    }
}

/// Jalankan satu langkah zoom-out memakai preset statis (push sekali, pakai ulang).
async fn run_zoomout(bot: &crate::bot::Bot, preset: ZoomPreset) {
    let name = preset.file_name();
    let local = Path::new("tools").join("minitouch").join(name);
    let script = match std::fs::read_to_string(&local) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("run_zoomout: gagal baca {}: {}", local.display(), e);
            return;
        }
    };
    match bot.emulator.run_touch_script(&script).await {
        Ok(()) => tracing::info!("run_zoomout: {:?} selesai", preset),
        Err(e) => tracing::warn!("run_zoomout: {:?} gagal: {}", preset, e),
    }
}

/// Cek apakah bot masih running (tanpa panic jika Mutex poisoned).
#[inline]
fn is_bot_running(bot: &crate::bot::Bot) -> bool {
    matches!(
        bot.control.lock().as_deref(),
        Ok(crate::bot::RunState::Running)
    )
}

/// Hasil konvergensi zoom + centering.
#[derive(Debug, Clone, Default)]
pub struct CenterResult {
    pub scenery: String,
    pub stone: StoneResult,
    pub zoom: f32,
    pub delta: (i32, i32),
    pub iterations: usize,
    pub centered: bool,
    pub success: bool,
    pub reason: String,
}

/// Konvergensi hybrid: zoom-out (preset pinch-in statis) + centering stone.
pub async fn converge_view(
    bot: &mut crate::bot::Bot,
    max_iters: usize,
    tol: i32,
    zmin: f32,
    zmax: f32,
    dry_run: bool,
) -> anyhow::Result<CenterResult> {
    let mut last = CenterResult::default();
    let mut prev_drag_from: Option<(i32, i32)> = None;

    for i in 1..=max_iters {
        if !is_bot_running(bot) {
            tracing::info!("converge_view: bot stopped, keluar (iter {})", i);
            last.reason = "stopped".to_string();
            return Ok(last);
        }

        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        let screen = bot.capture.capture(None).await?;
        let (sw, sh) = screen.dimensions();
        let vs = get_village_size(&screen);
        let stone = vs.stone.clone();

        // Cek lagi setelah screenshot & vision (jaga-jaga Ctrl+C masuk di tengah proses)
        if !is_bot_running(bot) {
            tracing::info!("converge_view: bot stopped, batal aksi di iter {}", i);
            last.reason = "stopped".to_string();
            return Ok(last);
        }

        if let Some((px, py)) = prev_drag_from {
            let moved = ((stone.x - px) * (stone.x - px) + (stone.y - py) * (stone.y - py)) as f32;
            if moved.sqrt() < 3.0 {
                tracing::warn!(
                    "converge_view: stone bergeser <3px setelah drag (no_move); exit iter {}",
                    i
                );
                last.iterations = i;
                last.reason = "no_move".to_string();
                return Ok(last);
            }
        }

        if stone.scenery.is_empty() {
            tracing::warn!(
                "converge_view (iter {}/{}): stone belum terdeteksi, zoom-out coarse...",
                i, max_iters
            );
            if !dry_run {
                run_zoomout(bot, ZoomPreset::Coarse).await;
            }
            if !is_bot_running(bot) {
                last.reason = "stopped".to_string();
                return Ok(last);
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            continue;
        }

        let reference = stone
            .reference
            .or_else(|| vs.diamond.map(diamond_center))
            .unwrap_or((stone.x, stone.y));
        let dx = reference.0 - stone.x;
        let dy = reference.1 - stone.y;
        let centered = dx.abs() <= tol && dy.abs() <= tol;

        last = CenterResult {
            scenery: stone.scenery.clone(),
            stone: stone.clone(),
            zoom: vs.zoom,
            delta: (dx, dy),
            iterations: i,
            centered,
            success: false,
            reason: String::new(),
        };

        if vs.tree.template.is_empty() || vs.size <= 0.0 {
            tracing::info!(
                "converge_view (iter {}/{}): scenery={} belum terukur (tree?); centered={} delta=({},{})",
                i, max_iters, stone.scenery, centered, dx, dy
            );
            if !dry_run {
                if !centered {
                    prev_drag_from = Some((stone.x, stone.y));
                    minitouch_random_center_drag(bot, dx, dy, sw, sh).await;
                } else {
                    run_zoomout(bot, ZoomPreset::Fine).await;
                }
            }
            if !is_bot_running(bot) {
                last.reason = "stopped".to_string();
                return Ok(last);
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            continue;
        }

        let z = vs.zoom;
        tracing::info!(
            "converge_view (iter {}/{}): scenery={} size={:.2} zoom={:.3} centered={} delta=({},{})",
            i, max_iters, stone.scenery, vs.size, z, centered, dx, dy
        );

        if centered && zmin <= z && z <= zmax {
            last.success = true;
            last.reason = "ok".to_string();
            tracing::info!("converge_view: SUKSES zoom={:.3} delta=({},{})", z, dx, dy);
            return Ok(last);
        }

        if z < zmin {
            tracing::warn!(
                "converge_view: undershoot zoom={:.3} < zmin={:.2}; tolak (tanpa zoom-in)",
                z, zmin
            );
            if !dry_run && !centered {
                minitouch_random_center_drag(bot, dx, dy, sw, sh).await;
                last.centered = true;
                last.delta = (0, 0);
            }
            last.reason = "undershoot".to_string();
            return Ok(last);
        }

        if !dry_run {
            if !centered {
                prev_drag_from = Some((stone.x, stone.y));
                minitouch_random_center_drag(bot, dx, dy, sw, sh).await;
            } else {
                run_zoomout(bot, ZoomPreset::Fine).await;
            }
        }
        if !is_bot_running(bot) {
            last.reason = "stopped".to_string();
            return Ok(last);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }

    if last.reason.is_empty() {
        last.reason = "no_converge".to_string();
    }
    tracing::warn!(
        "converge_view: max_iters tercapai (zoom={:.3} centered={})",
        last.zoom, last.centered
    );
    Ok(last)
}