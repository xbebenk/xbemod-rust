//! Village view convergence: zoom-out + center base using stone & village size.

use crate::helpers::click::random_center_drag;
use crate::screen::{check_main_screen, detect_screen, dismiss_screen_step_with_image, MainKind, ScreenStep};
use crate::village::objects::StoneResult;
use crate::village::scenery::{diamond_center, get_scenery_ref, resolve_stone_ref_1080};
use xbemod_vision::ColorAnalyzer;


/// Preset pinch-in (zoom-out) statis yang di-push sekali ke device.
#[derive(Debug, Clone, Copy)]
pub enum ZoomPreset {
    /// Langkah besar (saat stone belum terdeteksi).
    Coarse,
    /// Langkah halus (saat sudah terdeteksi tapi zoom masih > zmax).
    Fine,
}

/// Jalankan satu langkah zoom-out melalui emulator backend.
async fn run_zoomout(bot: &crate::bot::Bot, preset: ZoomPreset) {
    let fine = matches!(preset, ZoomPreset::Fine);
    match bot.emulator.zoom_out(fine).await {
        Ok(()) => tracing::info!("run_zoomout: {:?} selesai", preset),
        Err(e) => tracing::warn!("run_zoomout: {:?} gagal: {}", preset, e),
    }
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
    let mut centered_tree_misses = 0usize;
    let mut stone_misses = 0usize;
    let mut tunnel_taps = 0usize;
    let analyzer = ColorAnalyzer::new();
    let mut popup_retries = 0usize;

    for i in 1..=max_iters {
        let screen = loop {
            crate::control::check_control_or(&bot.control).await?;

            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
            let img = bot.capture.capture(None).await?;
            crate::control::check_control_or(&bot.control).await?;

            let step = detect_screen(&analyzer, &img, &bot.screen_cfg);
            if step == ScreenStep::MainScreen {
                if !dry_run && bot.force_zoomout_on_converge {
                    bot.force_zoomout_on_converge = false;
                    tracing::info!("converge_view: force zoom-out (Coarse) before checking stone/tree");
                    run_zoomout(bot, ZoomPreset::Coarse).await;
                    continue;
                }
                break img;
            }

            popup_retries += 1;
            if popup_retries > 8 {
                tracing::warn!(
                    "converge_view: terhalang {:?} terlalu lama ({}x); batalkan converge",
                    step,
                    popup_retries
                );
                last.iterations = i;
                last.reason = format!("blocked:{:?}", step);
                return Ok(last);
            }

            tracing::info!(
                "converge_view: popup/screen {:?} menghalangi MainScreen, dismiss ({}/8)...",
                step,
                popup_retries
            );
            let acted =
                dismiss_screen_step_with_image(&*bot.emulator, step, Some(&img), &bot.screen_cfg)
                    .await?;
            let wait_ms = if acted { 900 } else { 700 };
            crate::control::sleep_control(std::time::Duration::from_millis(wait_ms)).await?;
        };

        let (sw, sh) = screen.dimensions();
        let is_builder =
            check_main_screen(&analyzer, &screen, &bot.screen_cfg) == Some(MainKind::Builder);

        if is_builder && tunnel_taps < 2 {
            if let Some(m) =
                crate::screen::detect_middle_builder_tunnel(&screen, &bot.screen_cfg)
            {
                let (cx, cy) = m.center();
                if !dry_run {
                    tracing::info!(
                        "converge_view (iter {}/{}): [BB] middle_builder_tunnel terdeteksi di ({},{}) conf={:.2} -> tap & tunggu 2s...",
                        i, max_iters, cx, cy, m.confidence
                    );
                    crate::helpers::click::tap_rect_random(
                        &*bot.emulator,
                        (m.x, m.y, m.w, m.h),
                    )
                    .await?;
                    tunnel_taps += 1;
                    stone_misses = 0;
                    crate::control::sleep_control(std::time::Duration::from_millis(2000)).await?;
                    continue;
                } else {
                    tracing::info!(
                        "converge_view (iter {}/{}): [BB] middle_builder_tunnel terdeteksi di ({},{}) conf={:.2} (dry-run)",
                        i, max_iters, cx, cy, m.confidence
                    );
                }
            }
        }

        let vs = if is_builder {
            crate::village::size::get_village_size_with_scope(&screen, crate::village::scenery::ScanScope::BuilderBase)
        } else {
            let res = crate::village::size::get_village_size_with_scope(&screen, crate::village::scenery::ScanScope::NormalVillage);
            if res.scenery == "DS_FALLBACK" && stone_misses >= 2 {
                crate::village::size::get_village_size_strict_all(&screen)
            } else {
                res
            }
        };
        let stone = vs.stone.clone();

        // Cek lagi setelah screenshot & vision (jaga-jaga Stop/Pause masuk di tengah proses)
        crate::control::check_control_or(&bot.control).await?;

        if stone.scenery.is_empty() {
            prev_drag_from = None;
            centered_tree_misses = 0;
            stone_misses += 1;
            if !dry_run {
                if !is_builder || stone_misses == 1 {
                    tracing::warn!(
                        "converge_view (iter {}/{}): stone belum terdeteksi, zoom-out coarse...",
                        i, max_iters
                    );
                    run_zoomout(bot, ZoomPreset::Coarse).await;
                } else {
                    // Khusus Builder Base: jika stone belum ketemu setelah zoom-out,
                    // kamera kemungkinan mentok sudut; drag halus untuk mengembalikan stone ke layar.
                    let recovery_deltas = [(0, 200), (180, -180), (0, -220), (-180, 180)];
                    let (rx, ry) = recovery_deltas[(stone_misses - 2) % recovery_deltas.len()];
                    tracing::warn!(
                        "converge_view (iter {}/{}): [BB] stone belum terdeteksi ({}x), recovery drag ({},{})...",
                        i, max_iters, stone_misses, rx, ry
                    );
                    random_center_drag(&*bot.emulator, rx, ry, sw, sh).await;
                    if stone_misses >= 5 {
                        run_zoomout(bot, ZoomPreset::Coarse).await;
                    }
                }
            } else {
                tracing::warn!(
                    "converge_view (iter {}/{}): stone belum terdeteksi (dry-run)",
                    i, max_iters
                );
            }
            crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
            continue;
        }
        stone_misses = 0;

        let no_move_after_drag = prev_drag_from
            .map(|(px, py)| {
                let d2 = ((stone.x - px) * (stone.x - px) + (stone.y - py) * (stone.y - py)) as f32;
                d2.sqrt() < 3.0
            })
            .unwrap_or(false);

        let reference = match (stone.reference, get_scenery_ref(&stone.scenery)) {
            (Some(pos), Some(r)) => resolve_stone_ref_1080(r, pos),
            (Some(pos), None) => pos,
            (None, _) => vs.diamond.map(diamond_center).unwrap_or((stone.x, stone.y)),
        };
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
            if no_move_after_drag {
                tracing::warn!(
                    "converge_view (iter {}/{}): stone {} bergeser <3px setelah drag & tree belum ketemu -> fallback zoom-out coarse...",
                    i, max_iters, stone.scenery
                );
                prev_drag_from = None;
                centered_tree_misses = 0;
                if !dry_run {
                    run_zoomout(bot, ZoomPreset::Coarse).await;
                }
                crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
                continue;
            }

            tracing::info!(
                "converge_view (iter {}/{}): scenery={} stone ketemu, tree belum terukur; centered={} delta=({},{})",
                i, max_iters, stone.scenery, centered, dx, dy
            );
            if !dry_run {
                if !centered {
                    centered_tree_misses = 0;
                    prev_drag_from = Some((stone.x, stone.y));
                    random_center_drag(&*bot.emulator, dx, dy, sw, sh).await;
                } else {
                    prev_drag_from = None;
                    centered_tree_misses += 1;
                    let preset = if centered_tree_misses >= 2 {
                        ZoomPreset::Coarse
                    } else {
                        ZoomPreset::Fine
                    };
                    run_zoomout(bot, preset).await;
                }
            }
            crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
            continue;
        }

        centered_tree_misses = 0;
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
                random_center_drag(&*bot.emulator, dx, dy, sw, sh).await;
                last.centered = true;
                last.delta = (0, 0);
            }
            last.reason = "undershoot".to_string();
            return Ok(last);
        }

        if no_move_after_drag && !centered {
            if z > zmax {
                tracing::warn!(
                    "converge_view (iter {}/{}): drag tidak menggeser stone (mentok tepi?) saat zoom={:.3} > zmax -> zoom-out fine...",
                    i, max_iters, z
                );
                prev_drag_from = None;
                if !dry_run {
                    run_zoomout(bot, ZoomPreset::Fine).await;
                }
                crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
                continue;
            }
            tracing::warn!(
                "converge_view: stone bergeser <3px setelah drag (no_move); exit iter {}",
                i
            );
            last.iterations = i;
            last.reason = "no_move".to_string();
            return Ok(last);
        }

        if !dry_run {
            if !centered {
                prev_drag_from = Some((stone.x, stone.y));
                random_center_drag(&*bot.emulator, dx, dy, sw, sh).await;
            } else {
                prev_drag_from = None;
                run_zoomout(bot, ZoomPreset::Fine).await;
            }
        }
        crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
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