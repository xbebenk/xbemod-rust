//! Builder Base 2.0 Attack routine:
//! - Optional Star Bonus availability check (`only_if_star_bonus`).
//! - Opens `StartAttackWindow` -> `Find Now!` -> waits for BB `AttackPage`.
//! - Forces `zoom_out` first (BB opponent always starts zoomed-in), resolves `BL`/`BH` diamond.
//! - Scans `assets/templates/attack_bar_bb/` (all BB troops/heroes act as special single-slot cards
//!   with repeatable/timed ability activation, no `AmountX` needed).
//! - Deploys tanks first, then wall-breakers / DPS / air, then Hero, activates abilities
//!   periodically while cards remain active, and surrenders immediately at 2 stars (skipping Stage 2).

use super::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::attack::bar::AttackBarAssets;
use crate::attack::deploy::{edge_from_diamond, interpolate_deploy_points, Side4};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{rand_range, tap, tap_rect_random};
use crate::helpers::image_search::Rect;
use crate::helpers::pixels::grab_screen;
use crate::screen::{
    check_main_screen, detect_screen, dismiss_screen_step_with_image, wait_main_screen_kind,
    MainKind, ScreenStep,
};
use crate::village::objects::find_tree_with_probe;
use crate::village::scenery::{
    compute_dynamic_diamond, expand_diamond_tiles, get_scenery_ref, resolve_ref_1080, ScanScope,
    BUILDER_SCENERIES,
};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, SymbolOcr, Template, TemplateMatcher};

/// Outcome of a single Builder Base attack attempt.
#[derive(Debug, Clone, Default)]
pub struct BbAttackOutcome {
    pub executed: bool,
    pub skipped_reason: String,
    pub stars: u8,
    pub slots_deployed: usize,
    pub duration_secs: u64,
}

#[derive(Debug, Clone)]
struct BbSlot {
    name: String,
    tap_x: i32,
    tap_y: i32,
    w: u32,
    h: u32,
    is_hero: bool,
    deployed: bool,
}

/// Result of OCR inspection on the Builder Base Star Bonus counter (`X/Y`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BbStarBonusInfo {
    pub available: bool,
    pub current: Option<u32>,
    pub target: Option<u32>,
    pub raw_text: String,
}

fn isolate_bb_star_counter(img: &ImageBuf) -> (ImageBuf, usize) {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    let mut white_px = 0usize;
    for (px, py, p) in img.enumerate_pixels() {
        let [r, g, b, _] = p.0;
        let min_c = r.min(g).min(b);
        let max_c = r.max(g).max(b);
        if min_c >= 200 && max_c.saturating_sub(min_c) <= 45 {
            out.put_pixel(px, py, image::Rgba([255, 255, 255, 255]));
            white_px += 1;
        }
    }
    (out, white_px)
}

fn parse_bb_star_bonus_pair(raw: &str) -> Option<(u32, u32)> {
    let sep = raw.find('#').or_else(|| raw.find('/'))?;
    let cur: u32 = raw[..sep]
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()?;
    let target: u32 = raw[sep + 1..]
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()?;
    (target >= 1).then_some((cur, target))
}

fn ocr_digits_with_fallbacks(ocr: &SymbolOcr, img: &ImageBuf) -> Option<u32> {
    for font in ["coc-Builders", "coc-troopcount", "coc-ms"] {
        if !ocr.fonts.contains_key(font) {
            continue;
        }
        if let Ok(res) = ocr.recognize(img, font) {
            let digits: String = res.text.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(val) = digits.parse::<u32>() {
                return Some(val);
            }
        }
    }
    None
}

/// Inspect the Star Bonus counter (`X/Y`) above the BB Battle button via symbol OCR.
/// When Star Bonus is on cooldown, the counter disappears so OCR finds no `X/Y` pair.
pub fn inspect_bb_star_bonus(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &BuilderBaseRoiConfig,
) -> BbStarBonusInfo {
    let (rx, ry, rw, rh) = roi.bb_star_bonus_rect;
    let (iw, ih) = img.dimensions();
    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    let x1 = (rx + rw as i32).min(iw as i32).max(0) as u32;
    let y1 = (ry + rh as i32).min(ih as i32).max(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return BbStarBonusInfo::default();
    }

    let crop = image::imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
    let (white, white_px) = isolate_bb_star_counter(&crop);
    if white_px < 12 {
        return BbStarBonusInfo::default();
    }

    if ocr.fonts.contains_key("coc-Builders") {
        if let Ok(res) = ocr.recognize(&white, "coc-Builders") {
            let raw_text = res.text.trim().to_string();
            if let Some((cur, target)) = parse_bb_star_bonus_pair(&raw_text) {
                return BbStarBonusInfo {
                    available: cur < target,
                    current: Some(cur),
                    target: Some(target),
                    raw_text,
                };
            }
            // Fallback when '/' is recognized by coc-Builders but '8'/'9' digits are missing from coc-Builders.
            if let Some(slash_cr) = res.char_results.iter().find(|cr| cr.ch == '#') {
                let (cw, ch) = white.dimensions();
                let sx = (slash_cr.bbox.0.max(0) as u32).min(cw);
                let ex = ((slash_cr.bbox.0 + slash_cr.bbox.2 as i32).max(0) as u32).min(cw);
                let left_val = (sx > 0).then(|| {
                    let lcrop = image::imageops::crop_imm(&white, 0, 0, sx, ch).to_image();
                    ocr_digits_with_fallbacks(ocr, &lcrop)
                }).flatten();
                let right_val = (ex < cw).then(|| {
                    let rcrop = image::imageops::crop_imm(&white, ex, 0, cw - ex, ch).to_image();
                    ocr_digits_with_fallbacks(ocr, &rcrop)
                }).flatten();
                if let (Some(cur), Some(target)) = (left_val, right_val) {
                    if target >= 1 {
                        return BbStarBonusInfo {
                            available: cur < target,
                            current: Some(cur),
                            target: Some(target),
                            raw_text: format!("{}#{}", cur, target),
                        };
                    }
                }
            }
            return BbStarBonusInfo {
                available: false,
                current: None,
                target: None,
                raw_text,
            };
        }
    }

    BbStarBonusInfo::default()
}

/// Check whether the Star Bonus counter (`X/Y`) above the BB Battle button indicates
/// that Star Bonus is still available.
pub fn has_bb_star_bonus_available(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &BuilderBaseRoiConfig,
) -> bool {
    let info = inspect_bb_star_bonus(img, ocr, roi);
    tracing::info!(
        "BB Star Bonus OCR {:?}: text={:?} ({:?}/{:?}) -> available={}",
        roi.bb_star_bonus_rect,
        info.raw_text,
        info.current,
        info.target,
        info.available
    );
    info.available
}

/// Detect the red `End Battle` button on BB `AttackPage` (`(18, 554, 120, 34)`).
pub fn is_bb_end_battle_visible(img: &Image, roi: &BuilderBaseRoiConfig) -> bool {
    let (rx, ry, rw, rh) = roi.bb_end_battle_btn;
    let (iw, ih) = img.dimensions();
    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    let x1 = (rx + rw as i32).min(iw as i32).max(0) as u32;
    let y1 = (ry + rh as i32).min(ih as i32).max(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let mut red_px = 0usize;
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[0] >= 175 && p[1] <= 55 && p[2] <= 55 {
                red_px += 1;
                if red_px >= 35 {
                    return true;
                }
            }
        }
    }
    false
}

/// Detect Builder Base matchmaking clouds (`"Searching for opponents..."` with red `Cancel` button
/// centered at `(470, 592, 140, 46)`).
pub fn is_bb_searching_clouds(img: &Image) -> bool {
    let (iw, ih) = img.dimensions();
    if iw < 700 || ih < 650 {
        return false;
    }
    let mut red_cancel = 0usize;
    for y in (592u32..638).step_by(2) {
        for x in (470u32..610).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[0] >= 175 && p[1] <= 65 && p[2] <= 65 {
                red_cancel += 1;
            }
        }
    }
    if red_cancel < 300 {
        return false;
    }
    let mut cloud_bright = 0usize;
    for y in (200u32..320).step_by(3) {
        for x in (340u32..740).step_by(3) {
            let p = img.get_pixel(x, y).0;
            if p[0] >= 195 && p[1] >= 195 && p[2] >= 195 {
                cloud_bright += 1;
                if cloud_bright >= 400 {
                    return true;
                }
            }
        }
    }
    false
}

/// Detect the top-center scout/battle timer text (`Battle starts in: XXs` / `Battle ends in:`)
/// at `(475, 12, 135, 46)` so we only zoom out after clouds/fade-in finish completely.
pub fn is_bb_scout_timer_visible(img: &Image) -> bool {
    let (iw, ih) = img.dimensions();
    let x0 = 475u32.min(iw);
    let y0 = 12u32.min(ih);
    let x1 = 610u32.min(iw);
    let y1 = 58u32.min(ih);
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let mut white_px = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0;
            let min_c = p[0].min(p[1]).min(p[2]);
            let max_c = p[0].max(p[1]).max(p[2]);
            if min_c >= 225 && max_c.saturating_sub(min_c) <= 30 {
                white_px += 1;
                if white_px >= 60 {
                    return true;
                }
            }
        }
    }
    false
}

/// Detect BB `Return Home` screen (green `Return Home` button at `(425, 644, 160, 54)`).
/// Never matches while the red `End Battle` / `Surrender` button is visible (prevents false-positive
/// from green active-card headers on slots #4/#5 during battle).


/// Count lit stars (`0..=3`) inside the BB `Overall Damage` box.
pub fn detect_bb_stars(img: &Image, roi: &BuilderBaseRoiConfig) -> u8 {
    let (iw, ih) = img.dimensions();
    let mut stars = 0u8;
    for (idx, &(sx, sy)) in roi.bb_stars.iter().enumerate() {
        let mut lit = false;
        for dy in -3i32..=3 {
            for dx in -3i32..=3 {
                let px = sx as i32 + dx;
                let py = sy as i32 + dy;
                if px < 0 || py < 0 || px >= iw as i32 || py >= ih as i32 {
                    continue;
                }
                let p = img.get_pixel(px as u32, py as u32).0;
                let warm_gold = p[0] >= 180 && p[1] >= 95 && p[2] <= 95;
                let bright_star = p[0] >= 220 && p[1] >= 205 && p[2] >= 165;
                if warm_gold || bright_star {
                    lit = true;
                    break;
                }
            }
            if lit {
                break;
            }
        }
        if lit {
            stars = (idx + 1) as u8;
        }
    }
    stars
}

fn region_luma_chroma(
    img: &Image,
    x0: i32,
    y0: i32,
    w: u32,
    h: u32,
    ignore_transparent: bool,
) -> (f32, f32) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let rx0 = x0.max(0);
    let ry0 = y0.max(0);
    let rx1 = (x0 + w as i32).min(iw);
    let ry1 = (y0 + h as i32).min(ih);
    let mut sum_luma = 0.0f64;
    let mut sum_chroma = 0.0f64;
    let mut count = 0u64;
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            let p = img.get_pixel(x as u32, y as u32).0;
            if ignore_transparent && p[3] < 128 {
                continue;
            }
            let r = p[0] as f64;
            let g = p[1] as f64;
            let b = p[2] as f64;
            sum_luma += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum_chroma += r.max(g).max(b) - r.min(g).min(b);
            count += 1;
        }
    }
    if count == 0 {
        return (0.0, 0.0);
    }
    (
        (sum_luma / count as f64) as f32,
        (sum_chroma / count as f64) as f32,
    )
}

fn bb_patch_is_colorful(img: &Image, cx: i32, cy: i32, w: u32, h: u32) -> bool {
    let x0 = cx - (w as i32) / 2;
    let y0 = cy - (h as i32) / 2;
    let (luma, chroma) = region_luma_chroma(img, x0, y0, w, h, false);
    luma >= 65.0 && chroma >= 14.0
}

fn bb_slot_chroma_active(img: &Image, cx: i32, cy: i32, mw: u32, mh: u32, tmpl: &Template) -> bool {
    let (tl, tc) = region_luma_chroma(
        &tmpl.image,
        0,
        0,
        tmpl.image.width(),
        tmpl.image.height(),
        true,
    );
    let x0 = cx - (mw as i32) / 2;
    let y0 = cy - (mh as i32) / 2;
    let (pl, pc) = region_luma_chroma(img, x0, y0, mw, mh, false);
    if pl < tl * 0.60 {
        return false;
    }
    if tc >= 10.0 && pc < (tc * 0.40).max(6.0) {
        return false;
    }
    true
}

fn is_bb_hero_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("battlemachine")
        || lower.contains("battlecopter")
        || lower.contains("builderhero")
}

fn is_bb_toggle_ability(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("cannoncart") || lower.contains("electrofirewizard")
}

/// Deploy order priority (lower = deployed first):
/// Tanks -> Wall-breakers -> DPS/Air -> Heroes.
fn bb_troop_deploy_priority(name: &str) -> (u8, &'static str) {
    let base = name
        .split('_')
        .next()
        .unwrap_or(name)
        .trim_end_matches('+')
        .to_ascii_lowercase();
    match base.as_str() {
        "boxergiant" | "dropship" => (1, "Tank"),
        "powerpekka" => (2, "Heavy"),
        "bomber" => (3, "Breaker"),
        "cannoncart" | "hogglider" | "electrofirewizard" | "nightwitch" | "babydragon" => {
            (4, "Core")
        }
        "ragedbarbarian" | "sneakyarcher" | "betaminion" => (5, "Light"),
        "battlemachine" | "battlecopter" | "builderhero" => (6, "Hero"),
        _ => (4, "Other"),
    }
}

/// Scan the BB bottom attack bar using `assets/templates/attack_bar_bb/` (no `AmountX` needed).
fn scan_bb_attack_bar(
    screen: &Image,
    roi: &BuilderBaseRoiConfig,
    assets: &AttackBarAssets,
) -> Vec<BbSlot> {
    let Some(bar_cache) = TemplateMatcher::prepare_region_cache(screen, roi.bb_bar_region) else {
        return Vec::new();
    };
    let matcher = TemplateMatcher {
        min_confidence: roi.bb_bar_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    let mut raw: Vec<(String, i32, i32, u32, u32, f32)> = Vec::new();
    for (stem, tmpl) in &assets.units {
        for m in matcher.find_all_cached(&bar_cache, tmpl) {
            let (cx, cy) = m.center();
            if !bb_slot_chroma_active(screen, cx, cy, m.w, m.h, tmpl) {
                continue;
            }
            let name = stem.split('_').next().unwrap_or(stem).trim_end_matches('+').to_string();
            raw.push((name, cx, cy, m.w, m.h, m.confidence));
        }
    }

    raw.sort_by(|a, b| b.5.total_cmp(&a.5));
    let mut deduped: Vec<(String, i32, u32, u32, f32)> = Vec::new();
    for (name, cx, _cy, mw, mh, conf) in raw {
        if deduped.iter().any(|k| (k.1 - cx).abs() < 55) {
            continue;
        }
        deduped.push((name, cx, mw, mh, conf));
    }
    deduped.sort_by_key(|d| d.1);

    let slots: Vec<BbSlot> = deduped
        .into_iter()
        .map(|(name, cx, w, h, conf)| {
            tracing::info!(
                "BB AttackBar: {} at ({},{}) conf={:.2}",
                name,
                cx,
                roi.bb_slot_tap_y,
                conf
            );
            let is_hero = is_bb_hero_name(&name);
            BbSlot {
                name,
                tap_x: cx,
                tap_y: roi.bb_slot_tap_y,
                w,
                h,
                is_hero,
                deployed: false,
            }
        })
        .collect();



    slots
}

fn is_bb_attack_page(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &crate::screen::CoCScreenConfig,
    roi: &BuilderBaseRoiConfig,
    assets: &AttackBarAssets,
) -> bool {
    if check_main_screen(analyzer, img, cfg).is_some() {
        return false;
    }
    if crate::screen::is_return_home_bb(analyzer, img, cfg) {
        return false;
    }
    let step = detect_screen(analyzer, img, cfg);
    if matches!(
        step,
        ScreenStep::StartAttackWindow
            | ScreenStep::ConfirmSurrenderWindow
            | ScreenStep::OkCancelPage
            | ScreenStep::ReturnHome
            | ScreenStep::ReturnHomeLose
            | ScreenStep::ReturnHomeBb
            | ScreenStep::Problem
            | ScreenStep::Loading
            | ScreenStep::Logo
    ) {
        return false;
    }
    if is_bb_end_battle_visible(img, roi) {
        return true;
    }
    is_bb_scout_timer_visible(img) && !scan_bb_attack_bar(img, roi, assets).is_empty()
}

fn safe_bb_point(pt: (i32, i32), bounds: (i32, i32, i32, i32)) -> (i32, i32) {
    let x = pt.0.clamp(bounds.0, bounds.1);
    let mut y = pt.1.clamp(bounds.2, bounds.3);
    // Avoid the purple Boost Heroes button around (155..335, 535..595) during scouting.
    if (155..=335).contains(&x) && (535..=595).contains(&y) {
        y = 528;
    }
    (x, y)
}

fn resolve_bb_diamond_from_tree(img: &Image) -> Option<(&'static str, (i32, i32), f32, f32, (i32, i32, i32, i32))> {
    let mut best: Option<(&'static str, crate::village::objects::TreeResult, f32)> = None;
    for &code in BUILDER_SCENERIES {
        let (tree, probe) = find_tree_with_probe(img, code);
        if tree.template.is_empty() {
            continue;
        }
        let zoom = probe.map(|p| p.4).filter(|&s| s > 0.0).unwrap_or(1.0);
        if best.as_ref().map_or(true, |b| tree.confidence > b.1.confidence) {
            best = Some((code, tree, zoom));
        }
    }
    let (code, tree, zoom) = best?;
    let r = get_scenery_ref(code)?;
    let diamond = compute_dynamic_diamond(r, (tree.x, tree.y), tree.reference, zoom);
    Some((code, (tree.x, tree.y), tree.confidence, zoom, diamond))
}

async fn resolve_bb_enemy_diamond(bot: &mut Bot) -> Result<(i32, i32, i32, i32)> {
    // 4b. BB opponent always starts zoomed-in -> force zoom-out before measuring BL/BH diamond.
    let mut last_img: Option<Image> = None;
    let mut last_diag = String::from("no_attempt");
    for z_attempt in 1..=2 {
        check_control().await?;
        tracing::info!("BB Attack: zoom_out enemy base ({}/2)...", z_attempt);
        if let Err(e) = bot.emulator.zoom_out(false).await {
            tracing::warn!("BB Attack: zoom_out failed: {}", e);
        }
        sleep_control(Duration::from_millis(650)).await?;

        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let vs = get_village_size_with_scope(&img, ScanScope::BuilderBase);
        if vs.is_measured() {
            if let Some(d) = vs.diamond {
                tracing::info!(
                    "BB Attack: scenery={} terukur zoom={:.3} diamond={:?}",
                    vs.scenery,
                    vs.zoom,
                    d
                );
                return Ok(d);
            }
        }
        last_diag = format!(
            "scenery={} stone_conf={:.3} tree_found={} diamond={:?}",
            vs.scenery,
            vs.stone.confidence,
            !vs.tree.template.is_empty(),
            vs.diamond
        );
        last_img = Some(img);
    }

    // 4c. Saat scouting BB, stoneBL/stoneBH sering ketutupan tombol Boost Heroes di kiri-bawah.
    // Pakai treeBL/treeBH di pojok kanan-atas yang bersih untuk deteksi BL vs BH & geser diamond.
    if let Some(ref img) = last_img {
        if let Some((code, pos, conf, zoom, d)) = resolve_bb_diamond_from_tree(img) {
            tracing::info!(
                "BB Attack: stone ketutupan HUD -> scenery={} terukur via tree ({},{}) conf={:.3} zoom={:.3} diamond={:?}",
                code,
                pos.0,
                pos.1,
                conf,
                zoom,
                d
            );
            return Ok(d);
        }
    }

    // 4a. Only if both zoom-out & tree-only failed: wait for Boost Army/Heroes buttons to vanish, then re-measure.
    if let Some(ref img) = last_img {
        if crate::attack::search::has_attack_boost_buttons(img) {
            tracing::info!("BB Attack: Boost Army/Heroes button visible & scenery unmeasured -> waiting until gone...");
            let analyzer = ColorAnalyzer::new();
            let mut boost_deadline = tokio::time::Instant::now() + Duration::from_secs(35);
            let mut post_boost_img: Option<Image> = None;
            loop {
                boost_deadline += check_control().await?;
                boost_deadline += sleep_control(Duration::from_millis(500)).await?;
                let frame = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if check_main_screen(&analyzer, &frame, &bot.screen_cfg).is_some()
                    || crate::screen::is_return_home_bb(&analyzer, &frame, &bot.screen_cfg)
                    || matches!(
                        detect_screen(&analyzer, &frame, &bot.screen_cfg),
                        ScreenStep::Problem | ScreenStep::OkCancelPage | ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose
                    )
                {
                    tracing::warn!("BB Attack: left scouting screen while waiting for Boost button");
                    break;
                }
                if !crate::attack::search::has_attack_boost_buttons(&frame) {
                    tracing::info!("BB Attack: Boost button gone -> re-measuring scenery!");
                    post_boost_img = Some(frame);
                    break;
                }
                if tokio::time::Instant::now() >= boost_deadline {
                    tracing::warn!("BB Attack: timeout 35s waiting for Boost button -> re-measuring scenery");
                    post_boost_img = Some(frame);
                    break;
                }
            }

            if let Some(ref p_img) = post_boost_img {
                let vs = get_village_size_with_scope(p_img, ScanScope::BuilderBase);
                if vs.is_measured() {
                    if let Some(d) = vs.diamond {
                        tracing::info!(
                            "BB Attack: scenery={} terukur pasca-boost zoom={:.3} diamond={:?}",
                            vs.scenery,
                            vs.zoom,
                            d
                        );
                        return Ok(d);
                    }
                }
                last_diag = format!(
                    "post_boost scenery={} stone_conf={:.3} tree_found={} diamond={:?}",
                    vs.scenery,
                    vs.stone.confidence,
                    !vs.tree.template.is_empty(),
                    vs.diamond
                );
                if let Some((code, pos, conf, zoom, d)) = resolve_bb_diamond_from_tree(p_img) {
                    tracing::info!(
                        "BB Attack: scenery={} terukur via tree pasca-boost ({},{}) conf={:.3} zoom={:.3} diamond={:?}",
                        code,
                        pos.0,
                        pos.1,
                        conf,
                        zoom,
                        d
                    );
                    return Ok(d);
                }
            }
        }
    }

    // 4d. Last-resort BL diamond when all measurement paths failed (logged with full diagnostics).
    let fallback = get_scenery_ref("BL")
        .map(|r| resolve_ref_1080(r).1)
        .unwrap_or((154, 917, 69, 638));
    tracing::warn!(
        "BB Attack: scenery unmeasured after 2x zoom_out + tree_fallback + boost-wait ({}) -> using last-resort BL diamond {:?}",
        last_diag,
        fallback
    );
    Ok(fallback)
}

async fn surrender_and_return_home_bb(bot: &mut Bot, roi: &BuilderBaseRoiConfig) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    let mut last_end_tap: Option<tokio::time::Instant> = None;

    loop {
        deadline += check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;

        if let Some(kind) = check_main_screen(&analyzer, &img, &bot.screen_cfg) {
            tracing::info!("BB Attack: returned to MainScreen({:?})", kind);
            return Ok(());
        }

        if crate::screen::is_return_home_bb(&analyzer, &img, &bot.screen_cfg) {
            tracing::info!("BB Attack: BB ReturnHome detected -> tapping Return Home");
            tap_rect_random(&*bot.emulator, roi.bb_return_home_btn).await?;
            sleep_control(Duration::from_millis(1500)).await?;
            continue;
        }

        let step = detect_screen(&analyzer, &img, &bot.screen_cfg);
        match step {
            ScreenStep::ReturnHome
            | ScreenStep::ReturnHomeLose
            | ScreenStep::ReturnHomeBb
            | ScreenStep::StarBonusPage
            | ScreenStep::PostDefense => {
                dismiss_screen_step_with_image(&*bot.emulator, step, Some(&img), &bot.screen_cfg)
                    .await?;
                sleep_control(Duration::from_millis(1000)).await?;
                continue;
            }
            ScreenStep::ConfirmSurrenderWindow | ScreenStep::OkCancelPage => {
                tracing::info!("BB Attack: Confirm Surrender detected -> tapping Okay");
                tap_rect_random(&*bot.emulator, roi.bb_surrender_ok_btn).await?;
                sleep_control(Duration::from_millis(900)).await?;
                continue;
            }
            ScreenStep::Problem | ScreenStep::Loading | ScreenStep::Logo => {
                dismiss_screen_step_with_image(&*bot.emulator, step, Some(&img), &bot.screen_cfg)
                    .await?;
            }
            _ => {
                let end_ready = last_end_tap
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(3));
                if is_bb_end_battle_visible(&img, roi) && end_ready {
                    tracing::info!("BB Attack: tap End Battle {:?}", roi.bb_end_battle_btn);
                    tap_rect_random(&*bot.emulator, roi.bb_end_battle_btn).await?;
                    last_end_tap = Some(tokio::time::Instant::now());
                    sleep_control(Duration::from_millis(750)).await?;
                    let after =
                        grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
                            .await?;
                    let next = detect_screen(&analyzer, &after, &bot.screen_cfg);
                    if matches!(
                        next,
                        ScreenStep::ConfirmSurrenderWindow | ScreenStep::OkCancelPage
                    ) {
                        tracing::info!("BB Attack: tap confirm Surrender Okay");
                        tap_rect_random(&*bot.emulator, roi.bb_surrender_ok_btn).await?;
                    }
                    sleep_control(Duration::from_millis(900)).await?;
                    continue;
                }
            }
        }

        if tokio::time::Instant::now() >= deadline {
            tracing::warn!("BB Attack: timeout waiting for Return Home (75s) -> verifying main screen");
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(20),
            )
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "BB Attack: timeout waiting for Return Home (75s) and MainScreen not detected: {}",
                    e
                )
            })?;
            return Ok(());
        }
        deadline += sleep_control(Duration::from_millis(600)).await?;
    }
}

/// Run a full Builder Base attack cycle (assuming currently on `MainScreen(MainKind::Builder)`).
pub async fn run_builder_base_attack(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
) -> Result<BbAttackOutcome> {
    let analyzer = ColorAnalyzer::new();
    let cfg = bot.screen_cfg.clone();

    let mut main_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if check_main_screen(&analyzer, &main_img, &cfg) != Some(MainKind::Builder) {
        if is_bb_end_battle_visible(&main_img, roi) || crate::screen::is_return_home_bb(&analyzer, &main_img, &cfg) {
            tracing::warn!("BB Attack: still on BB battle/result screen (Stage 2?) -> surrender_and_return_home_bb first");
            surrender_and_return_home_bb(bot, roi).await?;
            main_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        }
    }
    if check_main_screen(&analyzer, &main_img, &cfg) != Some(MainKind::Builder) {
        let cur_step = detect_screen(&analyzer, &main_img, &cfg);
        tracing::info!(
            "BB Attack: not on MainScreen(Builder) yet (current={:?}) -> waiting/dismissing to MainScreen...",
            cur_step
        );
        let kind = wait_main_screen_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &cfg,
            Duration::from_secs(20),
        )
        .await?;
        if kind != MainKind::Builder {
            return Ok(BbAttackOutcome {
                executed: false,
                skipped_reason: format!("not_on_builder_base({:?})", kind),
                ..Default::default()
            });
        }
        main_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    }

    if bot.config.village.builder_base_attack_only_star_bonus && bot.cg_active_bb_challenge {
        tracing::info!("BB Attack: priority on Clan Games challenge (bypassing Star Bonus guard)");
    } else if bot.config.village.builder_base_attack_only_star_bonus {
        let mut star_avail = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            has_bb_star_bonus_available(&main_img, &ocr, roi)
        };
        if !star_avail {
            sleep_control(Duration::from_millis(350)).await?;
            let retry_img =
                grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let ocr = bot.auto_upgrade_ocr.borrow();
            star_avail = has_bb_star_bonus_available(&retry_img, &ocr, roi);
        }
        if !star_avail {
            tracing::info!("BB Attack: Star Bonus already depleted -> skipping attack");
            return Ok(BbAttackOutcome {
                executed: false,
                skipped_reason: "no_star_bonus".to_string(),
                ..Default::default()
            });
        }
    }

    let assets = AttackBarAssets::load(Path::new(asset_paths::ATTACK_BAR_BB_DIR));
    if assets.units.is_empty() {
        tracing::warn!(
            "BB Attack: no templates in {} -> skip",
            asset_paths::ATTACK_BAR_BB_DIR
        );
        return Ok(BbAttackOutcome {
            executed: false,
            skipped_reason: "no_bb_templates".to_string(),
            ..Default::default()
        });
    }

    // 1. Open StartAttackWindow
    tracing::info!("BB Attack: tapping Battle button {:?}", roi.bb_attack_btn);
    tap_rect_random(&*bot.emulator, roi.bb_attack_btn).await?;

    let mut opened = false;
    for _ in 0..16 {
        check_control().await?;
        sleep_control(Duration::from_millis(450)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &cfg) == ScreenStep::StartAttackWindow {
            opened = true;
            break;
        }
    }
    if !opened {
        tracing::warn!("BB Attack: StartAttackWindow did not appear, aborting attack");
        let _ = wait_main_screen_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &cfg,
            Duration::from_secs(10),
        )
        .await;
        return Ok(BbAttackOutcome {
            executed: false,
            skipped_reason: "start_attack_window_timeout".to_string(),
            ..Default::default()
        });
    }

    // 2. Tap Find Now! and wait for BB AttackPage (15s per attempt; auto Cancel + retry if clouds stall)
    const MAX_SEARCH_ATTEMPTS: usize = 2;
    const SEARCH_ATTEMPT_SECS: u64 = 25;
    const BB_CLOUD_CANCEL_BTN: Rect = (475, 596, 130, 38);

    let mut found_opponent = false;
    for search_try in 1..=MAX_SEARCH_ATTEMPTS {
        check_control().await?;
        tracing::info!(
            "BB Attack: tap Find Now! {:?} (attempt {}/{})",
            roi.bb_find_now_btn,
            search_try,
            MAX_SEARCH_ATTEMPTS
        );
        tap_rect_random(&*bot.emulator, roi.bb_find_now_btn).await?;
        sleep_control(Duration::from_millis(900)).await?;

        let mut search_deadline =
            tokio::time::Instant::now() + Duration::from_secs(SEARCH_ATTEMPT_SECS);
        let mut retapped_find = false;
        let mut attempt_timed_out = false;

        loop {
            search_deadline += check_control().await?;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if is_bb_attack_page(&analyzer, &s, &cfg, roi, &assets) {
                found_opponent = true;
                break;
            }
            if !retapped_find && detect_screen(&analyzer, &s, &cfg) == ScreenStep::StartAttackWindow {
                retapped_find = true;
                tap_rect_random(&*bot.emulator, roi.bb_find_now_btn).await?;
            }
            if tokio::time::Instant::now() >= search_deadline {
                if is_bb_end_battle_visible(&s, roi) || is_bb_scout_timer_visible(&s) {
                    found_opponent = true;
                    break;
                }
                attempt_timed_out = true;
                if is_bb_searching_clouds(&s) {
                    tracing::warn!(
                        "BB Attack: awan search > {}s (attempt {}/{}) -> tap Cancel {:?}",
                        SEARCH_ATTEMPT_SECS,
                        search_try,
                        MAX_SEARCH_ATTEMPTS,
                        BB_CLOUD_CANCEL_BTN
                    );
                    tap_rect_random(&*bot.emulator, BB_CLOUD_CANCEL_BTN).await?;
                    sleep_control(Duration::from_millis(1200)).await?;
                } else {
                    tracing::warn!(
                        "BB Attack: timeout {}s waiting for opponent (attempt {}/{})",
                        SEARCH_ATTEMPT_SECS,
                        search_try,
                        MAX_SEARCH_ATTEMPTS
                    );
                }
                break;
            }
            search_deadline += sleep_control(Duration::from_millis(600)).await?;
        }

        if found_opponent {
            break;
        }
        if !attempt_timed_out || search_try >= MAX_SEARCH_ATTEMPTS {
            break;
        }

        // After tapping Cancel, return to StartAttackWindow for retry #2
        let mut ready_for_retry = false;
        for _ in 0..10 {
            check_control().await?;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if is_bb_attack_page(&analyzer, &s, &cfg, roi, &assets) {
                found_opponent = true;
                break;
            }
            let step = detect_screen(&analyzer, &s, &cfg);
            if step == ScreenStep::StartAttackWindow {
                ready_for_retry = true;
                break;
            }
            if check_main_screen(&analyzer, &s, &cfg) == Some(MainKind::Builder) {
                tracing::info!("BB Attack: back on MainScreen(Builder) after Cancel -> reopening Attack");
                tap_rect_random(&*bot.emulator, roi.bb_attack_btn).await?;
                sleep_control(Duration::from_millis(700)).await?;
                continue;
            }
            if is_bb_searching_clouds(&s) {
                tap_rect_random(&*bot.emulator, BB_CLOUD_CANCEL_BTN).await?;
            }
            sleep_control(Duration::from_millis(500)).await?;
        }
        if found_opponent {
            break;
        }
        if !ready_for_retry {
            break;
        }
    }

    if !found_opponent {
        tracing::warn!("BB Attack: failed to find opponent after {} attempts -> returning to MainScreen", MAX_SEARCH_ATTEMPTS);
        let _ = wait_main_screen_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &cfg,
            Duration::from_secs(15),
        )
        .await;
        return Ok(BbAttackOutcome {
            executed: false,
            skipped_reason: "bb_search_timeout".to_string(),
            ..Default::default()
        });
    }

    sleep_control(Duration::from_millis(600)).await?;

    // 3. Zoom-out & resolve diamond
    let raw_diamond = resolve_bb_enemy_diamond(bot).await?;
    let deploy_diamond = expand_diamond_tiles(raw_diamond, 1.5);

    // 4. Scan BB AttackBar & sort in tactical order (Tank -> Heavy -> Breaker -> Core -> Light -> Hero)
    let bar_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let mut slots = scan_bb_attack_bar(&bar_img, roi, &assets);
    if slots.is_empty() {
        tracing::warn!("BB Attack: no active troop/hero slots detected -> returning home");
        surrender_and_return_home_bb(bot, roi).await?;
        return Ok(BbAttackOutcome {
            executed: false,
            skipped_reason: "empty_bb_bar".to_string(),
            ..Default::default()
        });
    }

    let (tl_s, tl_e) = edge_from_diamond(deploy_diamond, Side4::TopLeft, 1, roi.bb_deploy_bounds);
    let (tr_s, tr_e) = edge_from_diamond(deploy_diamond, Side4::TopRight, 1, roi.bb_deploy_bounds);
    // Concentrate deployment on the upper 50% of TopLeft and upper 50% of TopRight around the top apex.
    let tl_upper_s = ((tl_s.0 + tl_e.0) / 2, (tl_s.1 + tl_e.1) / 2);
    let tr_upper_e = ((tr_s.0 + tr_e.0) / 2, (tr_s.1 + tr_e.1) / 2);
    let tl_pts = interpolate_deploy_points(tl_upper_s, tl_e, 4);
    let tr_pts = interpolate_deploy_points(tr_s, tr_upper_e, 4);
    let mut drop_pts = Vec::with_capacity(tl_pts.len() + tr_pts.len());
    for i in 0..tl_pts.len().max(tr_pts.len()) {
        if let Some(&p) = tl_pts.get(i) {
            drop_pts.push(p);
        }
        if let Some(&p) = tr_pts.get(tr_pts.len().saturating_sub(1 + i)) {
            drop_pts.push(p);
        }
    }
    let top_apex = ((tl_e.0 + tr_s.0) / 2, (tl_e.1 + tr_s.1) / 2);

    let mut deploy_order: Vec<usize> = (0..slots.len()).collect();
    deploy_order.sort_by_key(|&i| (bb_troop_deploy_priority(&slots[i].name).0, i));

    let started = Instant::now();
    let mut deployed_count = 0usize;
    let mut tank_pts: Vec<(i32, i32)> = Vec::new();
    let mut spread_idx = 0usize;
    let mut breaker_idx = 0usize;

    for (wave_idx, slot_idx) in deploy_order.into_iter().enumerate() {
        check_control().await?;
        let (name, tap_x, tap_y, is_hero) = {
            let s = &slots[slot_idx];
            (s.name.clone(), s.tap_x, s.tap_y, s.is_hero)
        };
        let (prio, role) = bb_troop_deploy_priority(&name);
        let raw_pt = if is_hero {
            // Hero drops at the top apex behind the concentrated push
            top_apex
        } else if role == "Breaker" && !tank_pts.is_empty() {
            // Bomber drops directly behind a deployed Tank (Giant/DropShip/Pekka)
            let p = tank_pts[breaker_idx % tank_pts.len()];
            breaker_idx += 1;
            p
        } else {
            let p = drop_pts[spread_idx % drop_pts.len()];
            spread_idx += 1;
            p
        };
        let pt = safe_bb_point(
            (raw_pt.0 + rand_range(-3, 3), raw_pt.1 + rand_range(-3, 3)),
            roi.bb_deploy_bounds,
        );
        if prio <= 2 {
            tank_pts.push(pt);
        }
        tracing::info!(
            "BB Deploy [{}/{}]: {} ({},{}) -> map ({},{})",
            wave_idx + 1,
            slots.len(),
            name,
            tap_x,
            tap_y,
            pt.0,
            pt.1
        );
        tap(&*bot.emulator, tap_x, tap_y).await?;
        sleep_control(Duration::from_millis(160)).await?;
        tap(&*bot.emulator, pt.0, pt.1).await?;
        slots[slot_idx].deployed = true;
        deployed_count += 1;
        // Let the first tank step forward and soak defense aggro before Bomber/DPS drop
        sleep_control(Duration::from_millis(if prio == 1 && wave_idx == 0 {
            500
        } else if wave_idx == 0 {
            350
        } else {
            180
        }))
        .await?;
    }

    // 5. Monitor Stars & trigger abilities periodically; surrender as soon as 2 Stars are reached!
    let mut max_stars = 0u8;
    let max_dur = Duration::from_secs(roi.bb_max_battle_secs);
    let mut slot_last_ability: Vec<Option<Instant>> = vec![None; slots.len()];
    let mut all_dead_streak = 0u8;
    let mut speedup_tapped = false;

    loop {
        check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;

        if check_main_screen(&analyzer, &img, &cfg).is_some() {
            tracing::info!("BB Attack: already back on MainScreen");
            break;
        }
        if crate::screen::is_return_home_bb(&analyzer, &img, &cfg)
            || matches!(
                detect_screen(&analyzer, &img, &cfg),
                ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose | ScreenStep::ReturnHomeBb
            )
        {
            tracing::info!("BB Attack: battle finished (ReturnHome)");
            surrender_and_return_home_bb(bot, roi).await?;
            break;
        }

        if is_bb_end_battle_visible(&img, roi)
            || detect_screen(&analyzer, &img, &cfg) == ScreenStep::AttackPage
        {
            crate::helpers::pixels::maybe_tap_battle_speedup(
                &*bot.emulator,
                &img,
                started.elapsed(),
                &mut speedup_tapped,
                "BB",
            )
            .await;
        }

        let stars = detect_bb_stars(&img, roi);
        max_stars = max_stars.max(stars);
        if !bot.cg_active_bb_challenge && max_stars >= 2 {
            tracing::info!(
                "BB Attack: {} Stars reached (>= 2) in {}s -> Surrender!",
                max_stars,
                started.elapsed().as_secs()
            );
            surrender_and_return_home_bb(bot, roi).await?;
            break;
        }
        if bot.cg_active_bb_challenge && max_stars >= 3 {
            tracing::info!(
                "BB Attack [CG]: 3 Stars (Stage 1 100%) in {}s -> waiting for Stage 2 (~15s), deploying 1 troop/hero, then Surrender!",
                started.elapsed().as_secs()
            );
            sleep_control(Duration::from_secs(15)).await?;
            let mut stage2_img: Option<xbemod_vision::Image> = None;
            let mut exited_battle = false;
            for _ in 0..16 {
                check_control().await?;
                let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if check_main_screen(&analyzer, &s, &cfg).is_some() {
                    exited_battle = true;
                    break;
                }
                if crate::screen::is_return_home_bb(&analyzer, &s, &cfg) {
                    surrender_and_return_home_bb(bot, roi).await?;
                    exited_battle = true;
                    break;
                }
                if is_bb_end_battle_visible(&s, roi) || is_bb_scout_timer_visible(&s) {
                    stage2_img = Some(s);
                    break;
                }
                sleep_control(Duration::from_millis(500)).await?;
            }
            if !exited_battle {
                if let Some(ref s2) = stage2_img {
                    let pick = slots
                        .iter()
                        .filter(|sl| bb_patch_is_colorful(s2, sl.tap_x, sl.tap_y, sl.w.min(64), sl.h.min(64)))
                        .min_by_key(|sl| if sl.is_hero { 0 } else { 1 })
                        .or_else(|| slots.first());
                    if let Some(sl) = pick {
                        let p1 = safe_bb_point(top_apex, roi.bb_deploy_bounds);
                        let p2 = safe_bb_point(drop_pts.first().copied().unwrap_or(top_apex), roi.bb_deploy_bounds);
                        tracing::info!(
                            "BB Attack [CG Stage 2]: deploying 1 {} ({},{}) -> ({},{}) / ({},{}) before Surrender",
                            sl.name,
                            sl.tap_x,
                            sl.tap_y,
                            p1.0,
                            p1.1,
                            p2.0,
                            p2.1
                        );
                        tap(&*bot.emulator, sl.tap_x, sl.tap_y).await?;
                        sleep_control(Duration::from_millis(180)).await?;
                        tap(&*bot.emulator, p1.0, p1.1).await?;
                        sleep_control(Duration::from_millis(250)).await?;
                        tap(&*bot.emulator, p2.0, p2.1).await?;
                        sleep_control(Duration::from_millis(500)).await?;
                    }
                }
                surrender_and_return_home_bb(bot, roi).await?;
            }
            break;
        }

        if started.elapsed() >= max_dur {
            tracing::warn!(
                "BB Attack: timeout {}s (stars={}) -> Surrender!",
                roi.bb_max_battle_secs,
                max_stars
            );
            surrender_and_return_home_bb(bot, roi).await?;
            break;
        }

        let active_slots = slots
            .iter()
            .filter(|s| {
                s.deployed
                    && bb_patch_is_colorful(&img, s.tap_x, s.tap_y, s.w.min(64), s.h.min(64))
            })
            .count();

        if started.elapsed() >= Duration::from_secs(12) && active_slots == 0 {
            all_dead_streak = all_dead_streak.saturating_add(1);
            if all_dead_streak >= 5 {
                tracing::info!(
                    "BB Attack: all cards grayed out ~7s (stars={}) -> Surrender!",
                    max_stars
                );
                surrender_and_return_home_bb(bot, roi).await?;
                break;
            }
        } else {
            all_dead_streak = 0;
        }

        // Trigger active abilities: toggle units (CannonCart/ElectroFireWizard) start at 6s and
        // re-toggle every 16s; normal/hero abilities start at 3s and trigger every 4s.
        if active_slots > 0 {
            let elapsed = started.elapsed();
            let mut active_taps = 0usize;
            for (idx, slot) in slots.iter().enumerate() {
                if !slot.deployed {
                    continue;
                }
                let is_toggle = is_bb_toggle_ability(&slot.name);
                let first_delay = Duration::from_secs(if is_toggle { 6 } else { 3 });
                let cooldown = Duration::from_secs(if is_toggle { 16 } else { 4 });
                if elapsed < first_delay {
                    continue;
                }
                if let Some(prev) = slot_last_ability[idx] {
                    if prev.elapsed() < cooldown {
                        continue;
                    }
                }
                if bb_patch_is_colorful(&img, slot.tap_x, slot.tap_y, slot.w.min(64), slot.h.min(64))
                {
                    check_control().await?;
                    tap(&*bot.emulator, slot.tap_x, slot.tap_y).await?;
                    slot_last_ability[idx] = Some(Instant::now());
                    active_taps += 1;
                    sleep_control(Duration::from_millis(120)).await?;
                }
            }
            if active_taps > 0 {
                tracing::debug!(
                    "BB Attack: tapping {} active ability slot (stars={})",
                    active_taps,
                    max_stars
                );
            }
        }

        sleep_control(Duration::from_millis(1400)).await?;
    }

    Ok(BbAttackOutcome {
        executed: true,
        skipped_reason: String::new(),
        stars: max_stars,
        slots_deployed: deployed_count,
        duration_secs: started.elapsed().as_secs(),
    })
}

/// Run Builder Base attacks up to `max_attack_bb` (1..=10) per visit,
/// stopping early if `builder_base_attack_only_star_bonus` is enabled and Star Bonus depletes.
pub async fn run_builder_base_attack_loop(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
) -> Result<Vec<BbAttackOutcome>> {
    let max_attacks = bot.config.village.max_attack_bb.clamp(1, 10) as usize;
    let mut outcomes = Vec::new();
    let analyzer = ColorAnalyzer::new();

    for idx in 1..=max_attacks {
        check_control().await?;
        let res = run_builder_base_attack(bot, roi).await?;
        let executed = res.executed;
        let skip = res.skipped_reason.clone();
        tracing::info!(
            "BB Attack #{}/{}: executed={} stars={} deployed={} dur={}s skip={:?}",
            idx,
            max_attacks,
            res.executed,
            res.stars,
            res.slots_deployed,
            res.duration_secs,
            res.skipped_reason
        );
        outcomes.push(res);

        if !executed {
            if skip == "no_star_bonus" {
                tracing::info!("BB Attack loop finished: Star Bonus depleted.");
            }
            break;
        }

        if executed && crate::clan_games::is_cg_runtime_active(bot) && bot.cg_active_bb_challenge {
            let settled =
                grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if detect_screen(&analyzer, &settled, &bot.screen_cfg) != ScreenStep::MainScreen {
                let _ = wait_main_screen_kind(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.screen_cfg,
                    Duration::from_secs(15),
                )
                .await;
            }
            let cg_was_bb_active = bot.cg_active_bb_challenge;
            let _ = crate::clan_games::check_post_attack_progress(
                bot,
                crate::clan_games::CgRunScope::BbOnly,
            )
            .await?;
            if cg_was_bb_active && !bot.cg_active_bb_challenge {
                tracing::info!(
                    "BB Attack loop finished: BB Clan Games challenge done & no new BB challenge."
                );
                break;
            }
        }

        if idx < max_attacks {
            sleep_control(Duration::from_millis(1500)).await?;
            let settled =
                grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if detect_screen(&analyzer, &settled, &bot.screen_cfg) != ScreenStep::MainScreen {
                let _ = wait_main_screen_kind(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.screen_cfg,
                    Duration::from_secs(15),
                )
                .await;
            }
            if bot.config.donate.request_enabled || bot.config.donate.donate_enabled {
                crate::donate::maybe_run_chat_routine(bot).await?;
            }
        }
    }

    Ok(outcomes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    #[test]
    fn bb_scout_timer_detects_white_text_in_top_center() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([30, 40, 50, 255]));
        assert!(!is_bb_scout_timer_visible(&img));

        for y in 36u32..46 {
            for x in 520u32..535 {
                img.put_pixel(x, y, Rgba([248, 250, 252, 255]));
            }
        }
        assert!(is_bb_scout_timer_visible(&img));
    }

    #[test]
    fn bb_star_bonus_check_detects_available_vs_completed() {
        assert_eq!(parse_bb_star_bonus_pair("0#7"), Some((0, 7)));
        assert_eq!(parse_bb_star_bonus_pair("1#7"), Some((1, 7)));
        assert_eq!(parse_bb_star_bonus_pair("7#7"), Some((7, 7)));
        assert_eq!(parse_bb_star_bonus_pair("5#12"), Some((5, 12)));
        assert_eq!(parse_bb_star_bonus_pair(""), None);

        let ocr_dir = [
            Path::new("assets/ocr_symbols"),
            Path::new("../../assets/ocr_symbols"),
        ]
        .into_iter()
        .find(|p| p.is_dir())
        .expect("assets/ocr_symbols dir should exist");
        let mut ocr = SymbolOcr::new();
        ocr.load_fonts_dir(ocr_dir).unwrap();

        let roi = BuilderBaseRoiConfig::default();
        let draw_glyphs = |img: &mut ImageBuf, glyphs: &[&str]| {
            let mut cursor_x = 54u32;
            for name in glyphs {
                let path = ocr_dir.join("coc-Builders").join(format!("{}.png", name));
                let g = image::open(path).unwrap().to_rgba8();
                for y in 0..g.height() {
                    for x in 0..g.width() {
                        let p = g.get_pixel(x, y).0;
                        if p[0].min(p[1]).min(p[2]) >= 180 {
                            img.put_pixel(cursor_x + x, 606 + y, Rgba([255, 255, 255, 255]));
                        }
                    }
                }
                cursor_x += g.width() + 2;
            }
        };

        // Available: white "1/7" drawn on top of green progress bar inside bb_star_bonus_rect (52,605,45,18)
        let mut avail = ImageBuf::from_pixel(1080, 760, Rgba([30, 80, 30, 255]));
        for y in 605u32..623 {
            for x in 52u32..97 {
                avail.put_pixel(x, y, Rgba([55, 195, 55, 255]));
            }
        }
        draw_glyphs(&mut avail, &["1", "#", "7"]);
        let info_avail = inspect_bb_star_bonus(&avail, &ocr, &roi);
        assert!(info_avail.available, "expected 1/7 on green bar to be available: {:?}", info_avail);
        assert_eq!((info_avail.current, info_avail.target), (Some(1), Some(7)));

        // Completed/equal "7/7" -> unavailable
        let mut equal_done = ImageBuf::from_pixel(1080, 760, Rgba([30, 80, 30, 255]));
        draw_glyphs(&mut equal_done, &["7", "#", "7"]);
        let info_eq = inspect_bb_star_bonus(&equal_done, &ocr, &roi);
        assert!(!info_eq.available);
        assert_eq!((info_eq.current, info_eq.target), (Some(7), Some(7)));

        // Cooldown: empty grass area -> unavailable
        let empty = ImageBuf::from_pixel(1080, 760, Rgba([50, 140, 45, 255]));
        assert!(!has_bb_star_bonus_available(&empty, &ocr, &roi));
    }

    #[test]
    fn bb_stars_detection_counts_gold_stars() {
        let roi = BuilderBaseRoiConfig::default();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([35, 45, 65, 255]));
        assert_eq!(detect_bb_stars(&img, &roi), 0);

        for idx in 0..2 {
            let (sx, sy) = roi.bb_stars[idx];
            img.put_pixel(sx, sy, Rgba([245, 165, 30, 255]));
        }
        assert_eq!(detect_bb_stars(&img, &roi), 2);
    }

    #[test]
    fn bb_return_home_and_end_battle_detectors() {
        let roi = BuilderBaseRoiConfig::default();
        let analyzer = xbemod_vision::ColorAnalyzer::new();
        let cfg = crate::screen::CoCScreenConfig::default();

        // Plain green grass/bar patch must NOT falsely trigger ReturnHomeBb.
        let mut green_patch = ImageBuf::from_pixel(1080, 760, Rgba([20, 20, 20, 255]));
        for y in 655u32..685 {
            for x in 440u32..560 {
                green_patch.put_pixel(x, y, Rgba([110, 190, 35, 255]));
            }
        }
        assert!(!crate::screen::is_return_home_bb(&analyzer, &green_patch, &cfg));
        assert!(!is_bb_end_battle_visible(&green_patch, &roi));

        let mut eb = ImageBuf::from_pixel(1080, 760, Rgba([20, 20, 20, 255]));
        for y in 560u32..582 {
            for x in 25u32..120 {
                eb.put_pixel(x, y, Rgba([210, 20, 20, 255]));
            }
        }
        assert!(is_bb_end_battle_visible(&eb, &roi));
        assert!(!crate::screen::is_return_home_bb(&analyzer, &eb, &cfg));
    }

    #[test]
    fn bb_searching_clouds_detects_bright_clouds_and_red_cancel() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 50, 60, 255]));
        assert!(!is_bb_searching_clouds(&img));

        for y in 210u32..300 {
            for x in 360u32..700 {
                img.put_pixel(x, y, Rgba([235, 235, 235, 255]));
            }
        }
        for y in 596u32..634 {
            for x in 475u32..605 {
                img.put_pixel(x, y, Rgba([220, 30, 30, 255]));
            }
        }
        assert!(is_bb_searching_clouds(&img));
    }

    #[test]
    fn bb_troop_priority_puts_tanks_before_core_and_hero() {
        assert!(
            bb_troop_deploy_priority("BoxerGiant").0
                < bb_troop_deploy_priority("CannonCart").0
        );
        assert!(
            bb_troop_deploy_priority("Bomber").0
                < bb_troop_deploy_priority("BattleMachine").0
        );
    }
}