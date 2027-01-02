//! Collect Gem Box: ensure MainKind::Normal -> converge -> collect resources ->
//! scan `gembox*.png` inside outer diamond ROI -> pan camera away from Chat/Shop edges
//! if needed -> tap -> wait 1s -> scan & tap `elixir_remove_gembox.png`.

use crate::bot::Bot;
use crate::control::sleep_control;
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, check_main_screen, wait_main_screen_kind, MainKind};
use crate::village::collect_resources_with_mode;
use crate::village::scenery::is_inside_diamond;
use crate::village::size::get_village_size;
use crate::village::view::converge_view;
use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

/// Default ekspansi horizontal ROI scan gembox di luar batas diamond desa (px).
pub const DEFAULT_GEMBOX_MARGIN_X: i32 = 70;
/// Default ekspansi vertikal ROI scan gembox di luar batas diamond desa (px).
pub const DEFAULT_GEMBOX_MARGIN_Y: i32 = 40;
/// Batas kiri aman dari tombol Chat tab.
pub const SAFE_X_MIN: i32 = 120;
/// Batas kanan aman dari tombol Shop.
pub const SAFE_X_MAX: i32 = 950;
/// Jarak pan kamera horizontal saat gembox terlalu dekat tepi Chat/Shop (px).
const PAN_STEP_PX: i32 = 160;
/// Batas maksimum pengulangan pan + rescan sebelum membatalkan tap.
const MAX_PAN_ATTEMPTS: usize = 2;
/// Jeda setelah pan kamera agar gambar stabil sebelum rescan.
const POST_PAN_SETTLE: Duration = Duration::from_millis(600);
/// Confidence minimum deteksi template `gembox*.png`.
const GEMBOX_MIN_CONF: f32 = 0.78;
/// Batas bawah diagnostic near-miss di overlay/log.
const GEMBOX_DIAG_CONF: f32 = 0.50;
/// Rectangle `(x, y, w, h)` untuk tombol hapus gembox (`elixir_remove_gembox.png`).
const REMOVE_BTN_ROI_XYWH: (i32, i32, u32, u32) = (420, 560, 240, 100);
/// Confidence minimum deteksi tombol `elixir_remove_gembox.png`.
const REMOVE_BTN_MIN_CONF: f32 = 0.78;
/// Jeda setelah klik gembox sebelum scan tombol konfirmasi hapus.
const REMOVE_BTN_DELAY: Duration = Duration::from_secs(1);
/// Jeda singkat setelah collect resources agar ikon/animasi selesai menghilang.
const POST_COLLECT_SETTLE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone)]
struct GemboxHit {
    template: String,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    cx: i32,
    cy: i32,
    conf: f32,
}

/// Perluas diamond `(left, right, top, bottom)` menjadi outer diamond dengan margin X/Y.
pub fn expand_diamond_xy(
    diamond: (i32, i32, i32, i32),
    margin_x: i32,
    margin_y: i32,
) -> (i32, i32, i32, i32) {
    let (left, right, top, bottom) = diamond;
    let mx = margin_x.max(0);
    let my = margin_y.max(0);
    (left - mx, right + mx, top - my, bottom + my)
}

/// Hitung ROI scan `(x0, y0, x1, y1)` dari `diamond (left, right, top, bottom)` + margin X/Y (clamp layar).
pub fn gembox_scan_roi(
    diamond: (i32, i32, i32, i32),
    margin_x: i32,
    margin_y: i32,
    screen_w: u32,
    screen_h: u32,
) -> (i32, i32, i32, i32) {
    let (ol, or_, ot, ob) = expand_diamond_xy(diamond, margin_x, margin_y);
    let x0 = ol.max(0);
    let y0 = ot.max(0);
    let x1 = or_.min(screen_w as i32);
    let y1 = ob.min(screen_h as i32);
    (x0, y0, x1, y1)
}

/// Tentukan arah drag horizontal (`dx`) bila `cx` terlalu dekat tombol Chat (`< 120`) atau Shop (`> 950`).
/// - `cx < 120` -> `Some(+PAN_STEP_PX)` (swipe kiri->kanan, kamera ke kiri, objek pindah ke kanan).
/// - `cx > 950` -> `Some(-PAN_STEP_PX)` (swipe kanan->kiri, kamera ke kanan, objek pindah ke kiri).
pub fn gembox_safe_pan_dx(cx: i32) -> Option<i32> {
    if cx < SAFE_X_MIN {
        Some(PAN_STEP_PX)
    } else if cx > SAFE_X_MAX {
        Some(-PAN_STEP_PX)
    } else {
        None
    }
}

/// Filter nama file template `gembox*.png` (case-insensitive).
pub fn is_gembox_template_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with("gembox") && lower.ends_with(".png")
}

fn load_gembox_templates(dir: &Path) -> Vec<(String, Template)> {
    let Ok(entries) = xbemod_vision::assets::list_files(dir) else {
        tracing::warn!("gembox: template directory {} not found", dir.display());
        return Vec::new();
    };
    let mut files = Vec::new();
    for path in entries {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_gembox_template_name(&name) {
            files.push((name, path));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (name, path) in files {
        match Template::load(&path) {
            Ok(tmpl) => out.push((name, tmpl)),
            Err(e) => tracing::warn!("gembox: failed to load {}: {}", path.display(), e),
        }
    }
    out
}

fn draw_line(img: &mut Image, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: (u8, u8, u8, u8)) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let px = Rgba([color.0, color.1, color.2, color.3]);
    loop {
        if x0 >= 0 && x0 < w && y0 >= 0 && y0 < h {
            img.put_pixel(x0 as u32, y0 as u32, px);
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

fn draw_diamond(img: &mut Image, diamond: (i32, i32, i32, i32), color: (u8, u8, u8, u8)) {
    let (l, r, t, b) = diamond;
    let mx = (l + r) / 2;
    let my = (t + b) / 2;
    let pts = [(mx, t), (r, my), (mx, b), (l, my)];
    for i in 0..4 {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % 4];
        draw_line(img, x0, y0, x1, y1, color);
        draw_line(img, x0, y0 + 1, x1, y1 + 1, color);
    }
}

fn save_gembox_overlay(
    screen: &Image,
    diamond: (i32, i32, i32, i32),
    outer_diamond: (i32, i32, i32, i32),
    roi: (i32, i32, i32, i32),
    hit: Option<&GemboxHit>,
    near_miss: Option<&GemboxHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx0, ry0, rx1, ry1) = roi;
    draw_rect(
        &mut ov,
        rx0,
        ry0,
        (rx1 - rx0).max(0) as u32,
        (ry1 - ry0).max(0) as u32,
        (80, 140, 220, 255),
        1,
    );
    // Garis batas aman Chat (x=120) dan Shop (x=950)
    let max_y = ov.height() as i32 - 1;
    draw_line(&mut ov, SAFE_X_MIN, 0, SAFE_X_MIN, max_y, (255, 80, 80, 255));
    draw_line(&mut ov, SAFE_X_MAX, 0, SAFE_X_MAX, max_y, (255, 80, 80, 255));
    draw_diamond(&mut ov, outer_diamond, (0, 220, 255, 255));
    draw_diamond(&mut ov, diamond, (0, 255, 0, 255));
    if let Some(h) = hit {
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, (255, 230, 0, 255), 3);
        draw_line(&mut ov, h.cx - 8, h.cy, h.cx + 8, h.cy, (255, 230, 0, 255));
        draw_line(&mut ov, h.cx, h.cy - 8, h.cx, h.cy + 8, (255, 230, 0, 255));
    } else if let Some(nm) = near_miss {
        draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 130, 0, 255), 2);
    }
    ov.save(dir.join("gembox_overlay.png")).is_ok()
}

fn save_remove_overlay(
    screen: &Image,
    roi_xywh: (i32, i32, u32, u32),
    hit: Option<&GemboxHit>,
    near_miss: Option<&GemboxHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    draw_rect(
        &mut ov,
        roi_xywh.0,
        roi_xywh.1,
        roi_xywh.2,
        roi_xywh.3,
        (0, 220, 255, 255),
        2,
    );
    if let Some(h) = hit {
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, (0, 255, 120, 255), 3);
    } else if let Some(nm) = near_miss {
        draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 130, 0, 255), 2);
    }
    ov.save(dir.join("gembox_remove_overlay.png")).is_ok()
}

struct ScanOutcome {
    outer_diamond: (i32, i32, i32, i32),
    roi: (i32, i32, i32, i32),
    best_hit: Option<GemboxHit>,
    best_diag: Option<GemboxHit>,
    outside_rejected: usize,
}

fn scan_gembox_once(
    screen: &Image,
    templates: &[(String, Template)],
    diamond: (i32, i32, i32, i32),
    margin_x: i32,
    margin_y: i32,
) -> Option<ScanOutcome> {
    let outer_diamond = expand_diamond_xy(diamond, margin_x, margin_y);
    let roi = gembox_scan_roi(diamond, margin_x, margin_y, screen.width(), screen.height());
    if roi.2 <= roi.0 || roi.3 <= roi.1 {
        return None;
    }
    let cache = TemplateMatcher::prepare_region_cache(screen, roi)?;
    let matcher = TemplateMatcher {
        min_confidence: GEMBOX_MIN_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let diag_matcher = TemplateMatcher {
        min_confidence: GEMBOX_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut best_hit: Option<GemboxHit> = None;
    let mut best_diag: Option<GemboxHit> = None;
    let mut outside_rejected = 0usize;

    for (name, tmpl) in templates {
        for m in matcher.find_all_region_cached_nms(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, outer_diamond) {
                outside_rejected += 1;
                tracing::debug!(
                    "gembox: ignoring {}@({},{}) conf={:.2} outside outer_diamond {:?}",
                    name,
                    cx,
                    cy,
                    m.confidence,
                    outer_diamond
                );
                continue;
            }
            let cand = GemboxHit {
                template: name.clone(),
                x: m.x,
                y: m.y,
                w: m.w,
                h: m.h,
                cx,
                cy,
                conf: m.confidence,
            };
            if best_hit.as_ref().map_or(true, |b| cand.conf > b.conf) {
                best_hit = Some(cand);
            }
        }
        if best_hit.is_none() {
            if let Some(m) = diag_matcher.find_best_region_cached(&cache, tmpl) {
                let (cx, cy) = m.center();
                let cand = GemboxHit {
                    template: name.clone(),
                    x: m.x,
                    y: m.y,
                    w: m.w,
                    h: m.h,
                    cx,
                    cy,
                    conf: m.confidence,
                };
                if best_diag.as_ref().map_or(true, |b| cand.conf > b.conf) {
                    best_diag = Some(cand);
                }
            }
        }
    }

    Some(ScanOutcome {
        outer_diamond,
        roi,
        best_hit,
        best_diag,
        outside_rejected,
    })
}

/// Entrypoint produksi: pakai `DEFAULT_GEMBOX_MARGIN_X` (70px), `DEFAULT_GEMBOX_MARGIN_Y` (40px), dan mode live.
pub async fn collect_gembox(bot: &mut Bot) -> Result<bool> {
    let (removed, _msg) = collect_gembox_with_options(
        bot,
        DEFAULT_GEMBOX_MARGIN_X,
        DEFAULT_GEMBOX_MARGIN_Y,
        false,
    )
    .await?;
    Ok(removed)
}

/// Collect Gem Box dengan opsi `margin_x`/`margin_y` (untuk tuning di Vision Tester) dan `dry_run`.
pub async fn collect_gembox_with_options(
    bot: &mut Bot,
    margin_x: i32,
    margin_y: i32,
    dry_run: bool,
) -> Result<(bool, String)> {
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(20),
            )
            .await?
        }
    };
    if kind != MainKind::Normal {
        let msg = format!("gembox: butuh MainKind::Normal, terbaca {:?}", kind);
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }

    // 2. Converge sebelum mulai agar diamond & posisi kamera akurat.
    let conv = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    if !conv.success {
        tracing::warn!("gembox: converge_view not optimal yet ({})", conv.reason);
    }

    // 3. Bersihkan ikon resource dulu (saat dry-run tetap tanpa tap).
    let collect_msg = collect_resources_with_mode(bot, dry_run).await?;
    tracing::info!("gembox: pre-collect -> {}", collect_msg);
    if !dry_run {
        sleep_control(POST_COLLECT_SETTLE).await?;
    }

    // 4. Load template `assets/templates/collect/gembox*.png`.
    let collect_dir = Path::new("assets").join("templates").join("collect");
    let templates = load_gembox_templates(&collect_dir);
    if templates.is_empty() {
        let msg = format!("gembox: tidak ada template gembox*.png di {}", collect_dir.display());
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }

    // 5. Capture layar terbaru & ambil diamond.
    let mut screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let mut diamond = match bot.village_diamond {
        Some(d) => d,
        None => {
            let vs = get_village_size(&screen);
            match vs.diamond {
                Some(d) => {
                    bot.village_diamond = Some(d);
                    d
                }
                None => {
                    let msg = "gembox: diamond tidak diketahui, batalkan scan".to_string();
                    tracing::warn!("{}", msg);
                    return Ok((false, msg));
                }
            }
        }
    };

    let save_ov = dry_run || xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    // 6. Scan di dalam outer_diamond; jika live & dekat tepi Chat/Shop, pan kamera & rescan.
    let mut final_hit: Option<GemboxHit> = None;
    let mut final_roi = (0, 0, 0, 0);
    let mut saved_ov = false;

    for attempt in 0..=MAX_PAN_ATTEMPTS {
        let Some(scan) = scan_gembox_once(&screen, &templates, diamond, margin_x, margin_y) else {
            let msg = format!(
                "gembox: ROI tidak valid (diamond={:?}, margin={}x{})",
                diamond, margin_x, margin_y
            );
            tracing::warn!("{}", msg);
            return Ok((false, msg));
        };
        final_roi = scan.roi;
        saved_ov = save_ov
            && save_gembox_overlay(
                &screen,
                diamond,
                scan.outer_diamond,
                scan.roi,
                scan.best_hit.as_ref(),
                scan.best_diag.as_ref(),
            );
        let ov_suffix = if saved_ov {
            " | saved Logs/village_crops/gembox_overlay.png"
        } else {
            ""
        };

        let Some(hit) = scan.best_hit else {
            let diag_str = match scan.best_diag {
                Some(nm) => format!(
                    "near_miss={}@({},{}) conf={:.2} in_outer={}",
                    nm.template,
                    nm.cx,
                    nm.cy,
                    nm.conf,
                    is_inside_diamond(nm.cx, nm.cy, scan.outer_diamond)
                ),
                None => "near_miss=none".to_string(),
            };
            let msg = format!(
                "gembox: tidak ditemukan (attempt={} margin={}x{}px roi={:?} outer={:?} outside_rej={} {}){}",
                attempt,
                margin_x,
                margin_y,
                scan.roi,
                scan.outer_diamond,
                scan.outside_rejected,
                diag_str,
                ov_suffix
            );
            tracing::info!("{}", msg);
            return Ok((false, msg));
        };

        let pan_dx = gembox_safe_pan_dx(hit.cx);
        if dry_run {
            let edge_note = match pan_dx {
                Some(dx) => format!(
                    " | EDGE_WARN: x={} di luar {}..={}, live akan pan dx={:+}",
                    hit.cx, SAFE_X_MIN, SAFE_X_MAX, dx
                ),
                None => String::new(),
            };
            let msg = format!(
                "gembox (dry-run): FOUND {}@({},{}) conf={:.2} | margin={}x{}px roi={:?} outer={:?} outside_rej={}{}{}",
                hit.template,
                hit.cx,
                hit.cy,
                hit.conf,
                margin_x,
                margin_y,
                scan.roi,
                scan.outer_diamond,
                scan.outside_rejected,
                edge_note,
                ov_suffix
            );
            tracing::info!("{}", msg);
            return Ok((false, msg));
        }

        match pan_dx {
            None => {
                final_hit = Some(hit);
                break;
            }
            Some(dx) if attempt < MAX_PAN_ATTEMPTS => {
                let sx = if dx > 0 { 380 } else { 700 };
                let sy = 380;
                tracing::info!(
                    "gembox: {}@({},{}) too close to edge ({}..={}), panning camera swipe ({},{})->({},{}) then rescan (attempt {}/{})",
                    hit.template,
                    hit.cx,
                    hit.cy,
                    SAFE_X_MIN,
                    SAFE_X_MAX,
                    sx,
                    sy,
                    sx + dx,
                    sy,
                    attempt + 1,
                    MAX_PAN_ATTEMPTS
                );
                bot.emulator.swipe(sx, sy, sx + dx, sy, 500).await?;
                sleep_control(POST_PAN_SETTLE).await?;
                screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                let shifted_diamond = (diamond.0 + dx, diamond.1 + dx, diamond.2, diamond.3);
                let vs = get_village_size(&screen);
                diamond = match vs.diamond {
                    Some(d) if vs.is_measured() => d,
                    _ => {
                        tracing::warn!(
                            "gembox: post-pan village size unmeasured (scenery={}, tree='{}'), keeping shifted diamond {:?}",
                            vs.scenery,
                            vs.tree.template,
                            shifted_diamond
                        );
                        shifted_diamond
                    }
                };
            }
            Some(_) => {
                let msg = format!(
                    "gembox: batal tap {}@({},{}) — masih dekat tepi ({}..={}) setelah {}x pan{}",
                    hit.template,
                    hit.cx,
                    hit.cy,
                    SAFE_X_MIN,
                    SAFE_X_MAX,
                    MAX_PAN_ATTEMPTS,
                    ov_suffix
                );
                tracing::warn!("{}", msg);
                return Ok((false, msg));
            }
        }
    }

    let Some(hit) = final_hit else {
        return Ok((false, "gembox: tidak ada kandidat aman untuk di-tap".to_string()));
    };
    let ov_suffix = if saved_ov {
        " | saved Logs/village_crops/gembox_overlay.png"
    } else {
        ""
    };

    // 7. Tap gembox -> tunggu 1 detik -> scan & tap `elixir_remove_gembox.png`.
    tracing::info!(
        "gembox: tapping {} at ({},{}) conf={:.2} (margin={}x{}px roi={:?})",
        hit.template,
        hit.cx,
        hit.cy,
        hit.conf,
        margin_x,
        margin_y,
        final_roi
    );
    bot.emulator.tap(hit.cx, hit.cy).await?;
    sleep_control(REMOVE_BTN_DELAY).await?;

    let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let remove_roi = (
        REMOVE_BTN_ROI_XYWH.0,
        REMOVE_BTN_ROI_XYWH.1,
        REMOVE_BTN_ROI_XYWH.0 + REMOVE_BTN_ROI_XYWH.2 as i32,
        REMOVE_BTN_ROI_XYWH.1 + REMOVE_BTN_ROI_XYWH.3 as i32,
    );
    let remove_path = collect_dir.join("elixir_remove_gembox.png");
    if !xbemod_vision::assets::exists(&remove_path) {
        let msg = format!(
            "gembox: tapped {}@({},{}) tapi template {} tidak ditemukan",
            hit.template,
            hit.cx,
            hit.cy,
            remove_path.display()
        );
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }
    let remove_tmpl = Template::load(&remove_path)?;
    let Some(remove_cache) = TemplateMatcher::prepare_region_cache(&after, remove_roi) else {
        let msg = format!("gembox: gagal prepare cache remove ROI {:?}", remove_roi);
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    };

    let remove_matcher = TemplateMatcher {
        min_confidence: REMOVE_BTN_MIN_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let remove_diag_matcher = TemplateMatcher {
        min_confidence: GEMBOX_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };

    let remove_hit = remove_matcher
        .find_best_region_cached(&remove_cache, &remove_tmpl)
        .map(|m| {
            let (cx, cy) = m.center();
            GemboxHit {
                template: "elixir_remove_gembox.png".to_string(),
                x: m.x,
                y: m.y,
                w: m.w,
                h: m.h,
                cx,
                cy,
                conf: m.confidence,
            }
        });
    let remove_near = if remove_hit.is_none() {
        remove_diag_matcher
            .find_best_region_cached(&remove_cache, &remove_tmpl)
            .map(|m| {
                let (cx, cy) = m.center();
                GemboxHit {
                    template: "elixir_remove_gembox.png".to_string(),
                    x: m.x,
                    y: m.y,
                    w: m.w,
                    h: m.h,
                    cx,
                    cy,
                    conf: m.confidence,
                }
            })
    } else {
        None
    };

    let saved_rem = save_ov
        && save_remove_overlay(
            &after,
            REMOVE_BTN_ROI_XYWH,
            remove_hit.as_ref(),
            remove_near.as_ref(),
        );
    let rem_suffix = if saved_rem {
        " | saved Logs/village_crops/gembox_remove_overlay.png"
    } else {
        ""
    };

    if let Some(rh) = remove_hit {
        bot.emulator.tap(rh.cx, rh.cy).await?;
        let msg = format!(
            "gembox: REMOVED {}@({},{}) conf={:.2} -> remove@({},{}) conf={:.2}{}{}",
            hit.template, hit.cx, hit.cy, hit.conf, rh.cx, rh.cy, rh.conf, ov_suffix, rem_suffix
        );
        tracing::info!("{}", msg);
        Ok((true, msg))
    } else {
        let diag_str = match remove_near {
            Some(nm) => format!("near_miss@({},{}) conf={:.2}", nm.cx, nm.cy, nm.conf),
            None => "near_miss=none".to_string(),
        };
        let msg = format!(
            "gembox: tapped {}@({},{}) conf={:.2}, tombol remove tidak ditemukan di {:?} ({}){}{}",
            hit.template, hit.cx, hit.cy, hit.conf, REMOVE_BTN_ROI_XYWH, diag_str, ov_suffix, rem_suffix
        );
        tracing::warn!("{}", msg);
        Ok((false, msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gembox_scan_roi_expands_and_clamps_to_screen() {
        assert_eq!(
            gembox_scan_roi((105, 902, 52, 652), 70, 40, 1080, 760),
            (35, 12, 972, 692)
        );
        assert_eq!(
            gembox_scan_roi((20, 1060, 10, 740), 70, 40, 1080, 760),
            (0, 0, 1080, 760)
        );
        assert_eq!(
            gembox_scan_roi((120, 960, 40, 670), -10, -5, 1080, 760),
            (120, 40, 960, 670)
        );
    }

    #[test]
    fn expand_diamond_xy_and_inside_check() {
        let inner = (105, 902, 52, 652);
        let outer = expand_diamond_xy(inner, 70, 40);
        assert_eq!(outer, (35, 972, 12, 692));
        // Bounding-box corner lies outside the diamond and must be rejected.
        assert!(!is_inside_diamond(35, 12, outer));
        assert!(!is_inside_diamond(972, 692, outer));
        // Margin points near the outer vertices must be accepted.
        assert!(is_inside_diamond(503, 25, outer));
        assert!(is_inside_diamond(55, 352, outer));
        assert!(is_inside_diamond(950, 352, outer));
        assert!(is_inside_diamond(408, 102, outer));
    }

    #[test]
    fn gembox_safe_pan_dx_protects_chat_and_shop_edges() {
        assert_eq!(gembox_safe_pan_dx(80), Some(PAN_STEP_PX));
        assert_eq!(gembox_safe_pan_dx(119), Some(PAN_STEP_PX));
        assert_eq!(gembox_safe_pan_dx(120), None);
        assert_eq!(gembox_safe_pan_dx(540), None);
        assert_eq!(gembox_safe_pan_dx(950), None);
        assert_eq!(gembox_safe_pan_dx(951), Some(-PAN_STEP_PX));
        assert_eq!(gembox_safe_pan_dx(1020), Some(-PAN_STEP_PX));
    }

    #[test]
    fn is_gembox_template_name_matches_expected_files() {
        assert!(is_gembox_template_name("gembox_1.png"));
        assert!(is_gembox_template_name("gembox_2.png"));
        assert!(is_gembox_template_name("GemBox_alt.PNG"));
        assert!(!is_gembox_template_name("elixir_remove_gembox.png"));
        assert!(!is_gembox_template_name("gold.png"));
    }
}