//! Main Village Clan Castle auto-locate and (next stage) Treasury collection.

use crate::bot::Bot;
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, check_main_screen, detect_screen, wait_main_screen_kind, MainKind, ScreenStep};
use crate::village::scenery::{is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::Path;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const TREASURY_TEMPLATES_DIR: &str = "assets/templates/collect/treasury";
pub const CLAN_CASTLE_TEMPLATES_DIR: &str = "assets/templates/collect/treasury/clan_castle";
pub const CLAN_CASTLE_MIN_CONFIDENCE: f32 = 0.78;
pub const TREASURY_BTN_ROI: (i32, i32, u32, u32) = (435, 560, 425, 77);
pub const COLLECT_BTN_ROI: (i32, i32, u32, u32) = (475, 495, 150, 60);
pub const TREASURY_BTN_MIN_CONF: f32 = 0.78;
pub const COLLECT_BTN_MIN_CONF: f32 = 0.78;
/// Minimum ratio of saturated green pixels inside the matched Collect button (active ~0.30+, disabled grey = 0.00).
pub const COLLECT_BTN_MIN_GREEN_RATIO: f32 = 0.12;
/// Minimum average HSV-style saturation inside the matched Collect button (active ~0.28+, disabled grey = 0.00).
pub const COLLECT_BTN_MIN_AVG_SAT: f32 = 0.12;
pub const TREASURY_CONFIRM_OK_BTN: (i32, i32) = (660, 495);
/// Offset from the cropped top-right CC corner template center to the building center.
pub const CC_CLICK_OFFSET_X: i32 = -15;
pub const CC_CLICK_OFFSET_Y: i32 = 15;

#[derive(Debug, Clone, PartialEq)]
pub struct ClanCastleMatch {
    pub confidence: f32,
    pub center: (i32, i32),
    pub click_pos: (i32, i32),
    pub norm_pos: (f32, f32),
    pub zoom: f32,
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
    pub scenery: String,
    pub diamond: (i32, i32, i32, i32),
}

/// Apply the fixed offset from the CC template center to hit the building center.
#[inline]
pub fn cc_click_point(match_center: (i32, i32)) -> (i32, i32) {
    (
        match_center.0 + CC_CLICK_OFFSET_X,
        match_center.1 + CC_CLICK_OFFSET_Y,
    )
}

/// Normalize a screen tap point relative to the converged diamond center & zoom factor.
#[inline]
pub fn cc_screen_to_norm(click: (i32, i32), diamond: (i32, i32, i32, i32), zoom: f32) -> (f32, f32) {
    let cx = (diamond.0 + diamond.1) as f32 * 0.5;
    let cy = (diamond.2 + diamond.3) as f32 * 0.5;
    let z = if zoom.abs() > 1e-4 { zoom } else { 1.0 };
    ((click.0 as f32 - cx) / z, (click.1 as f32 - cy) / z)
}

/// Project a normalized CC offset back to screen coordinates for the current diamond center & zoom.
#[inline]
pub fn cc_norm_to_screen(norm: (f32, f32), diamond: (i32, i32, i32, i32), zoom: f32) -> (i32, i32) {
    let cx = (diamond.0 + diamond.1) as f32 * 0.5;
    let cy = (diamond.2 + diamond.3) as f32 * 0.5;
    let z = if zoom.abs() > 1e-4 { zoom } else { 1.0 };
    (
        (cx + norm.0 * z).round() as i32,
        (cy + norm.1 * z).round() as i32,
    )
}

fn draw_crosshair(img: &mut Image, cx: i32, cy: i32, radius: i32, color: (u8, u8, u8, u8)) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let px = image::Rgba([color.0, color.1, color.2, color.3]);
    for d in -radius..=radius {
        let hx = cx + d;
        if hx >= 0 && hx < w && cy >= 0 && cy < h {
            img.put_pixel(hx as u32, cy as u32, px);
        }
        let vy = cy + d;
        if cx >= 0 && cx < w && vy >= 0 && vy < h {
            img.put_pixel(cx as u32, vy as u32, px);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanCastleNearMiss {
    pub confidence: f32,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ClanCastleProbeOutcome {
    pub best: Option<ClanCastleMatch>,
    pub near_miss: Option<ClanCastleNearMiss>,
    pub template_count: usize,
}

pub fn load_clan_castle_templates(dir: &Path) -> Vec<(String, Template)> {
    if !xbemod_vision::assets::is_dir(dir) {
        return Vec::new();
    }
    let Ok(mut entries) = xbemod_vision::assets::list_files(dir) else {
        return Vec::new();
    };
    entries.sort();
    let mut out = Vec::new();
    for p in entries {
        if !p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            .unwrap_or(false)
        {
            continue;
        }
        let file_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.png")
            .to_string();
        match Template::load(&p) {
            Ok(t) => out.push((file_name, t.with_scales(vec![1.0]))),
            Err(e) => tracing::warn!("treasury: failed to load {}: {}", p.display(), e),
        }
    }
    out
}

pub fn detect_clan_castle_with_probe_in_dir(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    templates_dir: &Path,
    min_confidence: f32,
    save_debug: bool,
    debug_prefix: &str,
) -> ClanCastleProbeOutcome {
    let (diamond, scenery, zoom) = match diamond_hint {
        Some(d) => (d, String::new(), 1.0_f32),
        None => {
            let vs = get_village_size_with_scope(img, ScanScope::AllSceneries);
            let z = if vs.zoom > 0.1 { vs.zoom } else { 1.0 };
            (vs.diamond.unwrap_or((99, 903, 59, 672)), vs.scenery, z)
        }
    };
    let region = (
        diamond.0.max(0),
        diamond.2.max(0),
        diamond.1.min(img.width() as i32),
        diamond.3.min(img.height() as i32),
    );
    if region.2 <= region.0 || region.3 <= region.1 {
        return ClanCastleProbeOutcome::default();
    }
    let rw = (region.2 - region.0) as u32;
    let rh = (region.3 - region.1) as u32;

    if save_debug {
        let dbg_dir = xbemod_common::logs_path("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let _ = img.save(dbg_dir.join(format!("{}_raw.png", debug_prefix)));
    }

    let templates = load_clan_castle_templates(templates_dir);
    if templates.is_empty() {
        tracing::warn!(
            "treasury: no *.png templates found in {}",
            templates_dir.display()
        );
        if save_debug {
            let dbg_dir = xbemod_common::logs_path("village_crops");
            let mut ov = img.clone();
            draw_rect(&mut ov, region.0, region.1, rw, rh, (0, 220, 255, 255), 2);
            let _ = ov.save(dbg_dir.join(format!("{}_overlay.png", debug_prefix)));
        }
        return ClanCastleProbeOutcome::default();
    }

    let Some(cache) = TemplateMatcher::prepare_region_cache(img, region) else {
        return ClanCastleProbeOutcome {
            template_count: templates.len(),
            ..Default::default()
        };
    };

    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut best: Option<ClanCastleMatch> = None;
    for (file_name, tmpl) in &templates {
        for m in matcher.find_all_region_cached(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) {
                continue;
            }
            if best.as_ref().map_or(true, |cur| m.confidence > cur.confidence) {
                let click_pos = cc_click_point((cx, cy));
                let norm_pos = cc_screen_to_norm(click_pos, diamond, zoom);
                best = Some(ClanCastleMatch {
                    confidence: m.confidence,
                    center: (cx, cy),
                    click_pos,
                    norm_pos,
                    zoom,
                    rect: (m.x, m.y, m.w, m.h),
                    template_name: file_name.clone(),
                    scenery: scenery.clone(),
                    diamond,
                });
            }
        }
    }

    let mut near_miss: Option<ClanCastleNearMiss> = None;
    if best.is_none() {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![1.0],
            ..Default::default()
        };
        for (file_name, tmpl) in &templates {
            let (tw, th) = tmpl.image.dimensions();
            if tw > rw || th > rh {
                continue;
            }
            if let Some(m) = probe.find_best_region_cached(&cache, tmpl) {
                let (cx, cy) = m.center();
                if !is_inside_diamond(cx, cy, diamond) {
                    continue;
                }
                if near_miss
                    .as_ref()
                    .map_or(true, |cur| m.confidence > cur.confidence)
                {
                    near_miss = Some(ClanCastleNearMiss {
                        confidence: m.confidence,
                        center: (cx, cy),
                        rect: (m.x, m.y, m.w, m.h),
                        template_name: file_name.clone(),
                    });
                }
            }
        }
    }

    if save_debug {
        let dbg_dir = xbemod_common::logs_path("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let mut ov = img.clone();
        draw_rect(&mut ov, region.0, region.1, rw, rh, (0, 220, 255, 255), 2);
        if let Some(ref hit) = best {
            draw_rect(
                &mut ov,
                hit.rect.0,
                hit.rect.1,
                hit.rect.2,
                hit.rect.3,
                (0, 255, 0, 255),
                3,
            );
            // Magenta crosshair at adjusted tap target (match_center + offset).
            draw_crosshair(&mut ov, hit.click_pos.0, hit.click_pos.1, 10, (255, 0, 255, 255));
            draw_rect(&mut ov, hit.click_pos.0 - 4, hit.click_pos.1 - 4, 9, 9, (255, 0, 255, 255), 2);
        } else if let Some(ref nm) = near_miss {
            draw_rect(
                &mut ov,
                nm.rect.0,
                nm.rect.1,
                nm.rect.2,
                nm.rect.3,
                (255, 70, 70, 255),
                2,
            );
        }
        let _ = ov.save(dbg_dir.join(format!("{}_overlay.png", debug_prefix)));
    }

    ClanCastleProbeOutcome {
        best,
        near_miss,
        template_count: templates.len(),
    }
}

pub async fn locate_clan_castle_with_probe(
    bot: &mut Bot,
    save_debug: bool,
) -> Result<ClanCastleProbeOutcome> {
    let mut img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            let k = wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                std::time::Duration::from_secs(20),
            )
            .await?;
            img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            k
        }
    };
    if kind != MainKind::Normal {
        tracing::warn!(
            "locate_cc: requires MainKind::Normal, got {:?}",
            kind
        );
        return Ok(ClanCastleProbeOutcome::default());
    }
    let outcome = detect_clan_castle_with_probe_in_dir(
        &img,
        None,
        Path::new(CLAN_CASTLE_TEMPLATES_DIR),
        CLAN_CASTLE_MIN_CONFIDENCE,
        save_debug,
        "locate_cc",
    );
    if let Some(ref h) = outcome.best {
        if bot.village_diamond.is_none() {
            bot.village_diamond = Some(h.diamond);
        }
        tracing::info!(
            "locate_cc: FOUND tmpl={} conf={:.2} match=({},{}) click=({},{}) norm=({:.1},{:.1}) zoom={:.3} diamond={:?}",
            h.template_name,
            h.confidence,
            h.center.0,
            h.center.1,
            h.click_pos.0,
            h.click_pos.1,
            h.norm_pos.0,
            h.norm_pos.1,
            h.zoom,
            h.diamond
        );
    } else if let Some(ref nm) = outcome.near_miss {
        tracing::info!(
            "locate_cc: NOT FOUND (near-miss: {} conf={:.2}@({},{}), {} tmpl)",
            nm.template_name,
            nm.confidence,
            nm.center.0,
            nm.center.1,
            outcome.template_count
        );
    } else {
        tracing::info!(
            "locate_cc: NOT FOUND ({} tmpl in {})",
            outcome.template_count,
            CLAN_CASTLE_TEMPLATES_DIR
        );
    }
    Ok(outcome)
}


#[derive(Debug, Clone, PartialEq)]
pub enum TreasuryOutcome {
    Collected {
        cc_click: (i32, i32),
        treasury_pos: (i32, i32),
        treasury_conf: f32,
        collect_conf: f32,
    },
    TreasuryBtnNotFound {
        cc_click: (i32, i32),
        best_conf: Option<f32>,
    },
    CollectBtnDisabled {
        cc_click: (i32, i32),
        treasury_pos: (i32, i32),
        collect_conf: f32,
        green_ratio: f32,
        avg_sat: f32,
    },
    CollectBtnNotFound {
        cc_click: (i32, i32),
        treasury_pos: (i32, i32),
        best_conf: Option<f32>,
    },
    CcNotFound {
        template_count: usize,
    },
    MissingTemplate(String),
}

fn find_btn_in_roi(
    img: &Image,
    tmpl: &Template,
    roi: (i32, i32, u32, u32),
    min_conf: f32,
) -> (Option<xbemod_vision::Match>, Option<f32>) {
    let bounds = crate::helpers::image_search::rect_bounds(roi);
    let matcher = TemplateMatcher {
        scales: vec![1.0],
        min_confidence: min_conf,
        ..Default::default()
    };
    if let Some(m) = matcher.find_best_region(img, tmpl, bounds) {
        let c = m.confidence;
        return (Some(m), Some(c));
    }
    let probe = TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.0,
        ..Default::default()
    };
    let best_conf = probe.find_best_region(img, tmpl, bounds).map(|m| m.confidence);
    (None, best_conf)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollectBtnColorStats {
    pub avg_rgb: (f32, f32, f32),
    pub avg_sat: f32,
    pub green_px: u32,
    pub total_px: u32,
    pub green_ratio: f32,
}

impl CollectBtnColorStats {
    #[inline]
    pub fn is_active(&self) -> bool {
        self.total_px > 0
            && self.green_ratio >= COLLECT_BTN_MIN_GREEN_RATIO
            && self.avg_sat >= COLLECT_BTN_MIN_AVG_SAT
    }
}

/// Measure inner RGB saturation and green-pixel ratio of a matched Collect button
/// (insets by 4px on each side to exclude button border/overlay edges).
pub fn probe_collect_btn_green(img: &Image, rect: (i32, i32, u32, u32)) -> CollectBtnColorStats {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let inset = if rect.2 > 12 && rect.3 > 12 { 4 } else { 0 };
    let x0 = (rect.0 + inset).clamp(0, iw);
    let y0 = (rect.1 + inset).clamp(0, ih);
    let x1 = (rect.0 + rect.2 as i32 - inset).clamp(0, iw);
    let y1 = (rect.1 + rect.3 as i32 - inset).clamp(0, ih);

    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut sum_sat = 0.0f64;
    let mut green_px = 0u32;
    let mut total_px = 0u32;

    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x as u32, y as u32);
            let (r, g, b) = (p[0], p[1], p[2]);
            sum_r += r as u64;
            sum_g += g as u64;
            sum_b += b as u64;
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let sat = if mx > 0 {
                (mx - mn) as f64 / mx as f64
            } else {
                0.0
            };
            sum_sat += sat;
            if g as i16 > r as i16 + 20 && g as i16 > b as i16 + 20 && sat > 0.25 {
                green_px += 1;
            }
            total_px += 1;
        }
    }

    if total_px == 0 {
        return CollectBtnColorStats {
            avg_rgb: (0.0, 0.0, 0.0),
            avg_sat: 0.0,
            green_px: 0,
            total_px: 0,
            green_ratio: 0.0,
        };
    }
    let denom = total_px as f64;
    CollectBtnColorStats {
        avg_rgb: (
            (sum_r as f64 / denom) as f32,
            (sum_g as f64 / denom) as f32,
            (sum_b as f64 / denom) as f32,
        ),
        avg_sat: (sum_sat / denom) as f32,
        green_px,
        total_px,
        green_ratio: green_px as f32 / total_px as f32,
    }
}

fn save_roi_overlay(
    img: &Image,
    roi: (i32, i32, u32, u32),
    hit: Option<&xbemod_vision::Match>,
    hit_color: (u8, u8, u8, u8),
    file_name: &str,
) {
    let dbg_dir = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut ov = img.clone();
    draw_rect(&mut ov, roi.0, roi.1, roi.2, roi.3, (255, 220, 0, 255), 2);
    if let Some(m) = hit {
        draw_rect(&mut ov, m.x, m.y, m.w, m.h, hit_color, 3);
    }
    let _ = ov.save(dbg_dir.join(file_name));
}

/// Tap an already-known CC center coordinate -> wait 1s -> find & click `treasury_btn.png`
/// -> wait 1s -> find `collect_btn.png` & tap randomly inside `COLLECT_BTN_ROI` -> `click_away`.
pub async fn collect_treasury_from_cc_click(
    bot: &mut Bot,
    cc_click: (i32, i32),
    save_debug: bool,
) -> Result<TreasuryOutcome> {
    let treasury_path = Path::new(TREASURY_TEMPLATES_DIR).join("treasury_btn.png");
    let collect_path = Path::new(TREASURY_TEMPLATES_DIR).join("collect_btn.png");
    if !xbemod_vision::assets::exists(&treasury_path) {
        let p = treasury_path.display().to_string();
        tracing::warn!("treasury: missing template {}", p);
        return Ok(TreasuryOutcome::MissingTemplate(p));
    }
    if !xbemod_vision::assets::exists(&collect_path) {
        let p = collect_path.display().to_string();
        tracing::warn!("treasury: missing template {}", p);
        return Ok(TreasuryOutcome::MissingTemplate(p));
    }
    let treasury_tmpl = Template::load(&treasury_path)?.with_scales(vec![1.0]);
    let collect_tmpl = Template::load(&collect_path)?.with_scales(vec![1.0]);

    tracing::info!("treasury: tapping CC @ ({},{})", cc_click.0, cc_click.1);
    crate::helpers::click::tap(&*bot.emulator, cc_click.0, cc_click.1).await?;
    crate::helpers::click::wait_ms(1000).await;

    let modal_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (t_hit, t_best) = find_btn_in_roi(&modal_img, &treasury_tmpl, TREASURY_BTN_ROI, TREASURY_BTN_MIN_CONF);
    if save_debug {
        save_roi_overlay(
            &modal_img,
            TREASURY_BTN_ROI,
            t_hit.as_ref(),
            (0, 255, 0, 255),
            "treasury_btn_overlay.png",
        );
    }
    let Some(t_m) = t_hit else {
        tracing::info!(
            "treasury: treasury_btn not found in ROI {:?} (best_conf={:?}) -> click_away",
            TREASURY_BTN_ROI,
            t_best
        );
        let _ = crate::helpers::click::click_away(&*bot.emulator).await;
        return Ok(TreasuryOutcome::TreasuryBtnNotFound {
            cc_click,
            best_conf: t_best,
        });
    };
    let treasury_pos = t_m.center();
    let treasury_conf = t_m.confidence;
    tracing::info!(
        "treasury: found treasury_btn conf={:.2} @ ({},{}) -> clicking",
        treasury_conf,
        treasury_pos.0,
        treasury_pos.1
    );
    crate::helpers::click::tap(&*bot.emulator, treasury_pos.0, treasury_pos.1).await?;
    crate::helpers::click::wait_ms(1000).await;

    let win_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (c_hit, c_best) = find_btn_in_roi(&win_img, &collect_tmpl, COLLECT_BTN_ROI, COLLECT_BTN_MIN_CONF);
    let c_stats = c_hit
        .as_ref()
        .map(|m| probe_collect_btn_green(&win_img, (m.x, m.y, m.w, m.h)));
    let c_active = c_stats.map_or(false, |s| s.is_active());
    if save_debug {
        let col = if c_active {
            (0, 255, 0, 255)
        } else {
            (255, 140, 0, 255)
        };
        save_roi_overlay(
            &win_img,
            COLLECT_BTN_ROI,
            c_hit.as_ref(),
            col,
            "treasury_collect_overlay.png",
        );
    }
    let Some(c_m) = c_hit else {
        tracing::info!(
            "treasury: collect_btn not found in ROI {:?} (best_conf={:?}) -> click_away",
            COLLECT_BTN_ROI,
            c_best
        );
        let _ = crate::helpers::click::click_away(&*bot.emulator).await;
        return Ok(TreasuryOutcome::CollectBtnNotFound {
            cc_click,
            treasury_pos,
            best_conf: c_best,
        });
    };
    let collect_conf = c_m.confidence;
    let stats = c_stats.unwrap();
    tracing::info!(
        "treasury: collect_btn match conf={:.2} @ ({},{},{}x{}) inner_rgb=({:.1},{:.1},{:.1}) avg_sat={:.3} green={}/{} ({:.1}%) -> {}",
        collect_conf,
        c_m.x,
        c_m.y,
        c_m.w,
        c_m.h,
        stats.avg_rgb.0,
        stats.avg_rgb.1,
        stats.avg_rgb.2,
        stats.avg_sat,
        stats.green_px,
        stats.total_px,
        stats.green_ratio * 100.0,
        if stats.is_active() { "ACTIVE" } else { "DISABLED_GREY" }
    );
    if !stats.is_active() {
        tracing::info!(
            "treasury: skip clicking disabled grey collect_btn (min_green={:.0}%, min_sat={:.2}) -> click_away",
            COLLECT_BTN_MIN_GREEN_RATIO * 100.0,
            COLLECT_BTN_MIN_AVG_SAT
        );
        let _ = crate::helpers::click::click_away(&*bot.emulator).await;
        return Ok(TreasuryOutcome::CollectBtnDisabled {
            cc_click,
            treasury_pos,
            collect_conf,
            green_ratio: stats.green_ratio,
            avg_sat: stats.avg_sat,
        });
    }
    tracing::info!(
        "treasury: found active collect_btn conf={:.2} -> tapping random inside ROI {:?}",
        collect_conf,
        COLLECT_BTN_ROI
    );
    crate::helpers::click::tap_rect_random(&*bot.emulator, COLLECT_BTN_ROI).await?;
    crate::helpers::click::wait_ms(1000).await;

    let after_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, &after_img, &bot.screen_cfg) == ScreenStep::ConfirmAttackWindow {
        tracing::info!(
            "treasury: ConfirmAttackWindow detected after Collect -> tapping OK @ ({},{})",
            TREASURY_CONFIRM_OK_BTN.0,
            TREASURY_CONFIRM_OK_BTN.1
        );
        crate::helpers::click::tap(
            &*bot.emulator,
            TREASURY_CONFIRM_OK_BTN.0,
            TREASURY_CONFIRM_OK_BTN.1,
        )
        .await?;
        crate::helpers::click::wait_ms(1000).await;
    }

    let _ = crate::helpers::click::click_away(&*bot.emulator).await;
    crate::helpers::click::wait_ms(700).await;
    tracing::info!(
        "treasury: COLLECTED (cc=({},{}), treasury=({},{}), t_conf={:.2}, c_conf={:.2})",
        cc_click.0,
        cc_click.1,
        treasury_pos.0,
        treasury_pos.1,
        treasury_conf,
        collect_conf
    );
    Ok(TreasuryOutcome::Collected {
        cc_click,
        treasury_pos,
        treasury_conf,
        collect_conf,
    })
}

/// Locate CC inside diamond and run the full Treasury collection flow.
pub async fn locate_and_collect_treasury(
    bot: &mut Bot,
    save_debug: bool,
) -> Result<TreasuryOutcome> {
    let outcome = locate_clan_castle_with_probe(bot, save_debug).await?;
    let Some(hit) = outcome.best else {
        return Ok(TreasuryOutcome::CcNotFound {
            template_count: outcome.template_count,
        });
    };
    collect_treasury_from_cc_click(bot, hit.click_pos, save_debug).await
}

fn cache_slot_cc_norm(bot: &mut Bot, slot: u32, norm: (f32, f32)) {
    bot.config.general.set_account_cc_pos(slot, Some(norm));
    if let Ok(mut t) = bot.telemetry.lock() {
        t.account_cc_positions.insert(slot, norm);
    }
}

/// Main-loop Collect Treasury routine for the active account slot:
/// 1. If a normalized CC coordinate is cached for this slot, measure current (diamond, zoom),
///    project cc_norm_to_screen, and tap CC directly.
/// 2. If missing OR tapping cached pos fails to show 	reasury_btn, auto-locate CC inside diamond,
///    update the cached normalized coordinate, and collect Treasury.
pub async fn collect_treasury_for_bot(
    bot: &mut Bot,
    save_debug: bool,
) -> Result<TreasuryOutcome> {
    let slot = bot.current_snapshot_slot();
    if let Some(norm) = bot.config.general.account_cc_pos(slot) {
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let vs = crate::village::size::get_village_size(&img);
        if let Some(diamond) = vs.diamond {
            let zoom = if vs.zoom > 0.1 { vs.zoom } else { 1.0 };
            let click_pos = cc_norm_to_screen(norm, diamond, zoom);
            tracing::info!(
                "treasury [slot #{}]: using cached CC norm=({:.1},{:.1}) -> click=({},{}) [zoom={:.3}, diamond={:?}]",
                slot,
                norm.0,
                norm.1,
                click_pos.0,
                click_pos.1,
                zoom,
                diamond
            );
            let res = collect_treasury_from_cc_click(bot, click_pos, save_debug).await?;
            match res {
                TreasuryOutcome::TreasuryBtnNotFound { .. } => {
                    tracing::info!(
                        "treasury [slot #{}]: cached CC tap missed treasury_btn -> re-locating Clan Castle",
                        slot
                    );
                }
                other => return Ok(other),
            }
        } else {
            tracing::info!(
                "treasury [slot #{}]: diamond unavailable on cached tap -> falling back to locate_cc",
                slot
            );
        }
    } else {
        tracing::info!(
            "treasury [slot #{}]: no cached CC coordinate -> locating Clan Castle",
            slot
        );
    }

    let probe = locate_clan_castle_with_probe(bot, save_debug).await?;
    let Some(hit) = probe.best else {
        return Ok(TreasuryOutcome::CcNotFound {
            template_count: probe.template_count,
        });
    };
    cache_slot_cc_norm(bot, slot, hit.norm_pos);
    collect_treasury_from_cc_click(bot, hit.click_pos, save_debug).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    fn write_textured_patch(img: &mut ImageBuf, x0: u32, y0: u32) {
        for y in y0..(y0 + 40) {
            for x in x0..(x0 + 40) {
                let r = (((x - x0) * 19 + (y - y0) * 7) % 256) as u8;
                let g = (((x - x0) * 31 + (y - y0) * 13) % 256) as u8;
                let b = (((x - x0) * 11 + (y - y0) * 23) % 256) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
    }

    #[test]
    fn detects_highest_confidence_cc_inside_diamond() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_hit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([15, 25, 15, 255]));
        write_textured_patch(&mut img, 500, 350);
        image::imageops::crop_imm(&img, 500, 350, 40, 40)
            .to_image()
            .save(tmp.join("castle_match.png"))
            .unwrap();
        let mut decoy = ImageBuf::from_pixel(40, 40, Rgba([200, 40, 200, 255]));
        decoy.put_pixel(10, 10, Rgba([10, 200, 10, 255]));
        decoy.save(tmp.join("castle_decoy.png")).unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.85,
            false,
            "test",
        );
        let hit = res.best.expect("castle_match.png should match");
        assert_eq!(hit.template_name, "castle_match.png");
        assert_eq!(res.template_count, 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skips_match_outside_diamond() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_out_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([15, 25, 15, 255]));
        // Inside bounding box (99..903, 59..672) but outside diamond polygon.
        write_textured_patch(&mut img, 100, 60);
        image::imageops::crop_imm(&img, 100, 60, 40, 40)
            .to_image()
            .save(tmp.join("castle_corner.png"))
            .unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.80,
            false,
            "test",
        );
        assert!(res.best.is_none());
        assert!(res.near_miss.is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reports_near_miss_when_below_threshold() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_nm_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([20, 30, 20, 255]));
        write_textured_patch(&mut img, 500, 350);
        let mut tmpl = image::imageops::crop_imm(&img, 500, 350, 40, 40).to_image();
        for y in 0..20 {
            for x in 0..40 {
                tmpl.put_pixel(x, y, Rgba([128, 128, 128, 255]));
            }
        }
        tmpl.save(tmp.join("castle_partial.png")).unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.99,
            false,
            "test",
        );
        assert!(res.best.is_none());
        let nm = res.near_miss.expect("near_miss should be recorded");
        assert_eq!(nm.template_name, "castle_partial.png");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cc_click_offset_and_norm_roundtrip_with_zoom_and_shift() {
        let match_center = (572, 428);
        let click = cc_click_point(match_center);
        assert_eq!(click, (557, 443));

        let diamond1 = (99, 903, 59, 672); // center = (501.0, 365.5)
        let norm = cc_screen_to_norm(click, diamond1, 0.944);
        assert_eq!(cc_norm_to_screen(norm, diamond1, 0.944), click);

        // Simulate a shifted & slightly zoomed-in converged view (+20px X, -10px Y, zoom=1.0).
        let diamond2 = (119, 923, 49, 662); // center = (521.0, 355.5)
        let projected = cc_norm_to_screen(norm, diamond2, 1.0);
        assert!(projected.0 > click.0 + 18 && projected.0 < click.0 + 30);
        assert!(projected.1 < click.1 - 3 && projected.1 > click.1 - 12);
    }

    #[test]
    fn probe_collect_btn_green_accepts_active_green_button() {
        let mut img = ImageBuf::from_pixel(100, 60, Rgba([120, 200, 60, 255]));
        for y in 20..30 {
            for x in 20..70 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let stats = probe_collect_btn_green(&img, (20, 10, 50, 25));
        assert!(stats.is_active(), "expected active green stats={:?}", stats);
        assert!(stats.green_ratio > 0.30);
        assert!(stats.avg_sat > 0.25);
    }

    #[test]
    fn probe_collect_btn_green_rejects_disabled_grey_button() {
        let mut img = ImageBuf::from_pixel(100, 60, Rgba([182, 182, 182, 255]));
        // Even if the outer border happens to be green (like overlay noise), inner pixels are grey.
        for x in 20..70 {
            img.put_pixel(x, 10, Rgba([0, 255, 0, 255]));
            img.put_pixel(x, 34, Rgba([0, 255, 0, 255]));
        }
        let stats = probe_collect_btn_green(&img, (20, 10, 50, 25));
        assert!(!stats.is_active(), "expected disabled grey stats={:?}", stats);
        assert_eq!(stats.green_px, 0);
        assert_eq!(stats.avg_sat, 0.0);
    }
}
