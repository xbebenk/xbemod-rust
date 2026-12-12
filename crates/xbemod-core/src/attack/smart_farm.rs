//! SmartFarm deployment (collector-side scoring, inner/outer diamond, tank-first waves)
//! and live battle monitor.

use crate::attack::bar::refresh_remaining_bar;
use crate::attack::models::{AttackBar, AttackSummary, LootInfo, UnitKind};
use crate::attack::roi::AttackRoiConfig;
use crate::attack::search::{end_battle_and_return_home_with_report, read_enemy_loot, read_return_home_loot};
use crate::attack::spells::{deploy_pre_troop_spells, step_mid_battle_spells, SpellBattleContext};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{rand_range, tap};
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, detect_screen, dismiss_screen_step, ScreenStep};
use crate::village::scenery::{expand_diamond_tiles, is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, SymbolOcr, Template, TemplateMatcher};

/// Four quadrants of the village diamond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side4 {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Side4 {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "TL",
            Self::TopRight => "TR",
            Self::BottomLeft => "BL",
            Self::BottomRight => "BR",
        }
    }

    pub fn all() -> [Self; 4] {
        [
            Self::TopLeft,
            Self::TopRight,
            Self::BottomLeft,
            Self::BottomRight,
        ]
    }
}

/// Compute the outer deploy edge `(start, end)` for `side` from a 1080x760 village `diamond`
/// `(left, right, top, bottom)` pushed outward by `outward_px` and clamped to `bounds`.
pub fn edge_from_diamond(
    diamond: (i32, i32, i32, i32),
    side: Side4,
    outward_px: i32,
    bounds: (i32, i32, i32, i32),
) -> ((i32, i32), (i32, i32)) {
    let (left, right, top, bottom) = diamond;
    let mid_x = (left + right) / 2;
    let mid_y = (top + bottom) / 2;

    let (raw_s, raw_e) = match side {
        Side4::TopLeft => ((left - outward_px, mid_y - outward_px / 2), (mid_x - outward_px / 2, top - outward_px)),
        Side4::TopRight => ((mid_x + outward_px / 2, top - outward_px), (right + outward_px, mid_y - outward_px / 2)),
        Side4::BottomLeft => ((left - outward_px, mid_y + outward_px / 2), (mid_x - outward_px / 2, bottom + outward_px)),
        Side4::BottomRight => ((right + outward_px, mid_y + outward_px / 2), (mid_x + outward_px / 2, bottom + outward_px)),
    };

    let (min_x, max_x, min_y, max_y) = (bounds.0 as f32, bounds.1 as f32, bounds.2 as f32, bounds.3 as f32);
    let (x0, y0) = (raw_s.0 as f32, raw_s.1 as f32);
    let (dx, dy) = (raw_e.0 as f32 - x0, raw_e.1 as f32 - y0);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    let mut clipped = true;
    for (p, q) in [(-dx, x0 - min_x), (dx, max_x - x0), (-dy, y0 - min_y), (dy, max_y - y0)] {
        if p.abs() < 1e-6 {
            if q < 0.0 { clipped = false; break; }
        } else {
            let r = q / p;
            if p < 0.0 { if r > t1 { clipped = false; break; } if r > t0 { t0 = r; } }
            else { if r < t0 { clipped = false; break; } if r < t1 { t1 = r; } }
        }
    }
    let clamp_pt = |(x, y): (i32, i32)| (x.clamp(bounds.0, bounds.1), y.clamp(bounds.2, bounds.3));
    if !clipped {
        return (clamp_pt(raw_s), clamp_pt(raw_e));
    }
    (
        clamp_pt(((x0 + t0 * dx).round() as i32, (y0 + t0 * dy).round() as i32)),
        clamp_pt(((x0 + t1 * dx).round() as i32, (y0 + t1 * dy).round() as i32)),
    )
}

fn classify_side(x: i32, y: i32, diamond: (i32, i32, i32, i32)) -> Side4 {
    let mid_x = (diamond.0 + diamond.1) / 2;
    let mid_y = (diamond.2 + diamond.3) / 2;
    if x < mid_x && y <= mid_y {
        Side4::TopLeft
    } else if x >= mid_x && y < mid_y {
        Side4::TopRight
    } else if x < mid_x && y > mid_y {
        Side4::BottomLeft
    } else {
        Side4::BottomRight
    }
}

fn inner_diamond(diamond: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let w = diamond.1 - diamond.0;
    let h = diamond.3 - diamond.2;
    let pad_x = (w as f32 * 0.16).round() as i32;
    let pad_y = (h as f32 * 0.16).round() as i32;
    (
        diamond.0 + pad_x,
        diamond.1 - pad_x,
        diamond.2 + pad_y,
        diamond.3 - pad_y,
    )
}

fn load_pngs_with_weight(dir: &Path, weight: u32, out: &mut Vec<(String, Template, u32)>) {
    if !xbemod_vision::assets::is_dir(dir) {
        return;
    }
    if let Ok(entries) = xbemod_vision::assets::list_files(dir) {
        for p in entries {
            if p.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if let Ok(t) = Template::load(&p) {
                out.push((stem, t, weight));
            }
        }
    }
}

fn load_smartfarm_templates(dir: &Path) -> Vec<(String, Template, u32)> {
    let mut out = Vec::new();
    // Backward-compatible flat PNGs in smartfarm/ + weighted category subfolders
    load_pngs_with_weight(dir, 1, &mut out);
    load_pngs_with_weight(&dir.join("collector"), 1, &mut out);
    load_pngs_with_weight(&dir.join("storage"), 2, &mut out);
    // Single shared source for TH templates (`assets/templates/townhall/`), plus legacy fallback
    let shared_th = Path::new(crate::village::townhall::TOWNHALL_TEMPLATES_DIR);
    let prev_len = out.len();
    load_pngs_with_weight(shared_th, 4, &mut out);
    if out.len() == prev_len {
        load_pngs_with_weight(&dir.join("townhall"), 4, &mut out);
    }
    out
}

fn side_idx(s: Side4) -> usize {
    match s {
        Side4::TopLeft => 0,
        Side4::TopRight => 1,
        Side4::BottomLeft => 2,
        Side4::BottomRight => 3,
    }
}

fn fallback_adjacent_sides(max_sides: usize) -> Vec<Side4> {
    let pairs = [
        (Side4::TopLeft, Side4::TopRight),
        (Side4::TopRight, Side4::BottomRight),
        (Side4::BottomLeft, Side4::BottomRight),
        (Side4::TopLeft, Side4::BottomLeft),
    ];
    let pick = pairs[rand_range(0, 3).clamp(0, 3) as usize];
    if max_sides <= 1 {
        vec![pick.0]
    } else {
        vec![pick.0, pick.1]
    }
}

/// Choose 1 focused side or 2 adjacent sides from quadrant scores `[TL, TR, BL, BR]`.
pub fn choose_sides_from_scores(
    scores: [u32; 4],
    in_count: u32,
    out_count: u32,
    inside_pct_threshold: u32,
    max_sides: usize,
) -> Vec<Side4> {
    let max_s = max_sides.clamp(1, 2);
    let total = in_count + out_count;
    if total == 0 || scores.iter().all(|&v| v == 0) {
        return fallback_adjacent_sides(max_s);
    }

    let mut ranked = [
        (Side4::TopLeft, scores[0]),
        (Side4::TopRight, scores[1]),
        (Side4::BottomLeft, scores[2]),
        (Side4::BottomRight, scores[3]),
    ];
    ranked.sort_by(|a, b| b.1.cmp(&a.1));

    let best_side = ranked[0].0;
    let best_score = ranked[0].1;
    let second_score = ranked[1].1;
    let pct_in = (in_count * 100) / total;

    if max_s == 1
        || pct_in > inside_pct_threshold
        || (best_score >= second_score.saturating_mul(2) && best_score >= 3)
    {
        return vec![best_side];
    }

    // Pick best adjacent pair (never opposite corners like TL+BR), with stronger side first.
    let adjacent_pairs = [
        (Side4::TopLeft, Side4::TopRight),
        (Side4::TopRight, Side4::BottomRight),
        (Side4::BottomLeft, Side4::BottomRight),
        (Side4::TopLeft, Side4::BottomLeft),
    ];
    let mut best_pair = adjacent_pairs[0];
    let mut best_pair_score = 0u32;
    let mut best_contains_top = false;

    for (a, b) in adjacent_pairs {
        let sa = scores[side_idx(a)];
        let sb = scores[side_idx(b)];
        let pscore = sa + sb;
        let has_top = a == best_side || b == best_side;
        if pscore > best_pair_score || (pscore == best_pair_score && has_top && !best_contains_top) {
            best_pair = (a, b);
            best_pair_score = pscore;
            best_contains_top = has_top;
        }
    }

    let (first, second) = if scores[side_idx(best_pair.1)] > scores[side_idx(best_pair.0)] {
        (best_pair.1, best_pair.0)
    } else {
        (best_pair.0, best_pair.1)
    };

    if scores[side_idx(second)] == 0 {
        vec![first]
    } else {
        vec![first, second]
    }
}

/// Analyze enemy village diamond + optional weighted templates to choose 1 or 2 adjacent SmartFarm sides.
fn plan_smart_farm_sides(
    screen: &Image,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> ((i32, i32, i32, i32), Vec<Side4>) {
    let vs = get_village_size_with_scope(screen, ScanScope::AllSceneries);
    let diamond = vs.diamond.unwrap_or((99, 903, 59, 672));
    let small_diamond = inner_diamond(diamond);

    let templates = load_smartfarm_templates(&roi.smartfarm_templates_dir);
    if templates.is_empty() {
        let chosen = fallback_adjacent_sides(roi.smartfarm_max_sides);
        tracing::info!(
            "SmartFarm: scenery={} diamond={:?} (tanpa template {:?} -> serang {:?})",
            vs.scenery,
            diamond,
            roi.smartfarm_templates_dir,
            chosen.iter().map(|s| s.as_str()).collect::<Vec<_>>()
        );
        return (diamond, chosen);
    }

    let matcher = TemplateMatcher {
        min_confidence: roi.smartfarm_min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };

    let region = (
        diamond.0.max(0),
        diamond.2.max(0),
        diamond.1.min(screen.width() as i32),
        diamond.3.min(screen.height() as i32),
    );

    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, region) else {
        return (diamond, fallback_adjacent_sides(roi.smartfarm_max_sides));
    };

    let mut scores = [0u32; 4]; // TL, TR, BL, BR
    let mut in_count = 0u32;
    let mut out_count = 0u32;
    let mut detected_pts: Vec<(i32, i32, bool, u32)> = Vec::new();

    for (_name, tmpl, weight) in &templates {
        for m in matcher.find_all_region_cached(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) {
                continue;
            }
            let dedup = detected_pts
                .iter()
                .any(|&(px, py, _, _)| (px - cx).abs() < 12 && (py - cy).abs() < 12);
            if dedup {
                continue;
            }
            let is_in = is_inside_diamond(cx, cy, small_diamond);
            if is_in {
                in_count += 1;
            } else {
                out_count += 1;
            }
            let s = classify_side(cx, cy, diamond);
            scores[side_idx(s)] += *weight;
            detected_pts.push((cx, cy, is_in, *weight));
        }
    }

    let chosen = choose_sides_from_scores(
        scores,
        in_count,
        out_count,
        roi.smartfarm_inside_pct,
        roi.smartfarm_max_sides,
    );

    if save_debug {
        let mut ov = screen.clone();
        for &(px, py, is_in, w) in &detected_pts {
            let color = if w >= 4 {
                (255, 0, 255, 255)
            } else if w >= 2 {
                (255, 165, 0, 255)
            } else if is_in {
                (255, 60, 60, 255)
            } else {
                (0, 255, 255, 255)
            };
            let thick = if w >= 4 { 3 } else { 2 };
            draw_rect(&mut ov, px - 6, py - 6, 12, 12, color, thick);
        }
        let dir = Path::new("Logs").join("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ov.save(dir.join("smartfarm_debug.png"));
    }

    tracing::info!(
        "SmartFarm: scenery={} scores(TL={} TR={} BL={} BR={}) In={}/Out={} -> pilih sisi {:?}",
        vs.scenery,
        scores[0],
        scores[1],
        scores[2],
        scores[3],
        in_count,
        out_count,
        chosen.iter().map(|s| s.as_str()).collect::<Vec<_>>()
    );
    (diamond, chosen)
}

/// Tactical deploy wave priority (lower = deployed first, mirroring AutoIt `$listInfoDeploy`).
fn troop_deploy_priority(name: &str) -> (u8, usize) {
    let order: &[(&str, u8)] = &[
        ("Gole", 1),
        ("Lava", 1),
        ("IceH", 1),
        ("IceG", 1),
        ("Yeti", 1),
        ("Giant", 2),
        ("SGiant", 2),
        ("RootR", 2),
        ("GSkel", 2),
        ("Drag", 3),
        ("SDrag", 3),
        ("Ball", 3),
        ("RBall", 3),
        ("EDrag", 3),
        ("RDrag", 3),
        ("ETitan", 3),
        ("BabyD", 3),
        ("InfernoD", 3),
        ("Hogs", 3),
        ("SHogs", 3),
        ("Valk", 3),
        ("SValk", 3),
        ("Bowl", 3),
        ("SBowl", 3),
        ("Mine", 3),
        ("Wall", 4),
        ("SWall", 4),
        ("Barb", 5),
        ("SBarb", 5),
        ("Arch", 5),
        ("SArch", 5),
        ("Wiza", 5),
        ("SWiza", 5),
        ("PWiza", 5),
        ("IWiza", 5),
        ("Mini", 5),
        ("SMini", 5),
        ("Witc", 5),
        ("SWitc", 5),
        ("Gobl", 5),
        ("SGobl", 5),
        ("Heal", 6),
        ("Pekk", 6),
        ("Hunt", 6),
        ("AppWard", 6),
    ];
    for (idx, &(prefix, tier)) in order.iter().enumerate() {
        if name.eq_ignore_ascii_case(prefix) {
            return (tier, idx);
        }
    }
    (7, usize::MAX)
}

pub(crate) fn interpolate_points(
    start: (i32, i32),
    end: (i32, i32),
    count: usize,
) -> Vec<(i32, i32)> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![((start.0 + end.0) / 2, (start.1 + end.1) / 2)];
    }
    let mut pts = Vec::with_capacity(count);
    for i in 0..count {
        let t = i as f32 / (count - 1) as f32;
        let x = (start.0 as f32 + (end.0 - start.0) as f32 * t).round() as i32;
        let y = (start.1 as f32 + (end.1 - start.1) as f32 * t).round() as i32;
        pts.push((x, y));
    }
    pts
}

async fn dismiss_battle_card_if_present(bot: &mut Bot) -> Result<bool> {
    if !bot
        .screen_cfg
        .battle_card_choice
        .iter()
        .any(|p| p.is_calibrated())
    {
        return Ok(false);
    }
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if detect_screen(&analyzer, &img, &bot.screen_cfg) == ScreenStep::BattleCardChoice {
        tracing::info!("SmartFarm: BattleCardChoice popup terdeteksi saat deploy, memilih kartu...");
        let acted =
            dismiss_screen_step(&*bot.emulator, ScreenStep::BattleCardChoice, &bot.screen_cfg)
                .await?;
        if acted {
            sleep_control(Duration::from_millis(2500)).await?;
        }
        return Ok(acted);
    }
    Ok(false)
}

async fn deploy_slot_along_diamond(
    bot: &mut Bot,
    slot_name: &str,
    slot_tap: (i32, i32),
    amount: u32,
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    max_points_per_edge: usize,
) -> Result<u32> {
    if amount == 0 || sides.is_empty() {
        return Ok(0);
    }

    if dismiss_battle_card_if_present(bot).await? {
        sleep_control(Duration::from_millis(150)).await?;
    }

    check_control().await?;
    bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
    sleep_control(Duration::from_millis(180)).await?;

    let mut remaining = amount;
    let mut deployed = 0u32;
    let mut last_card_check = Instant::now();

    for (edge_idx, &side) in sides.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        let edges_left = sides.len() - edge_idx;
        let edge_quota = ((remaining as usize) + edges_left - 1) / edges_left;
        let (start, end) = edge_from_diamond(
            diamond,
            side,
            1,
            bot.attack_roi.deploy_bounds,
        );
        let drop_n = edge_quota.min(max_points_per_edge.max(1)).max(1);
        tracing::debug!("SmartFarm: edge {} {:?} -> {:?} (pts={})", side.as_str(), start, end, drop_n);
        let pts = interpolate_points(start, end, drop_n);
        let base_taps = edge_quota / drop_n;
        let extra_taps = edge_quota % drop_n;

        for (pt_idx, (px, py)) in pts.into_iter().enumerate() {
            let taps_here = base_taps + usize::from(pt_idx < extra_taps);
            for _ in 0..taps_here {
                if remaining == 0 {
                    break;
                }
                check_control().await?;
                let jx = (px + rand_range(-1, 1)).clamp(
                    bot.attack_roi.deploy_bounds.0,
                    bot.attack_roi.deploy_bounds.1,
                );
                let jy = (py + rand_range(-1, 1)).clamp(
                    bot.attack_roi.deploy_bounds.2,
                    bot.attack_roi.deploy_bounds.3,
                );
                tracing::info!("  -> {} select ({},{}) -> tap {} ({},{})", slot_name, slot_tap.0, slot_tap.1, side.as_str(), jx, jy);
                if last_card_check.elapsed() >= Duration::from_millis(1500) {
                    if dismiss_battle_card_if_present(bot).await? {
                        check_control().await?;
                        bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
                        sleep_control(Duration::from_millis(180)).await?;
                    }
                    last_card_check = Instant::now();
                }
                bot.emulator.tap(jx, jy).await?;
                remaining -= 1;
                deployed += 1;
                sleep_control(Duration::from_millis(65)).await?;
            }
        }
    }

    if remaining > 0 {
        let (start, end) = edge_from_diamond(
            diamond,
            sides[0],
            1,
            bot.attack_roi.deploy_bounds,
        );
        let mid = ((start.0 + end.0) / 2, (start.1 + end.1) / 2);
        for _ in 0..remaining {
            check_control().await?;
            tracing::info!("  -> {} select ({},{}) -> tap {} ({},{})", slot_name, slot_tap.0, slot_tap.1, sides[0].as_str(), mid.0, mid.1);
            bot.emulator.tap(mid.0, mid.1).await?;
            deployed += 1;
            sleep_control(Duration::from_millis(55)).await?;
        }
    }

    Ok(deployed)
}

#[derive(Debug, Clone, Default)]
pub struct BattleEboSnapshot {
    pub damage_pct: Option<u8>,
    pub damage_raw: String,
    pub stars: u8,
    pub star_hits: [bool; 3],
    pub storage_hits: [bool; 3],
    pub storage_full: bool,
}

fn isolate_white_digits_pct(img: &Image, min_rgb: u8) -> xbemod_vision::ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = xbemod_vision::ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    for (x, y, p) in img.enumerate_pixels() {
        let min_c = p[0].min(p[1]).min(p[2]);
        if min_c >= min_rgb {
            out.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    out
}

fn read_damage_pct_raw(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_crop: bool,
) -> (Option<u8>, String) {
    let r = roi.damage_pct;
    if r.2 == 0 || r.3 == 0 {
        return (None, String::new());
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x = r.0.clamp(0, (iw - 1).max(0)) as u32;
    let y = r.1.clamp(0, (ih - 1).max(0)) as u32;
    let w = (r.2 as i32).min(iw - x as i32).max(1) as u32;
    let h = (r.3 as i32).min(ih - y as i32).max(1) as u32;
    let raw_sub = image::imageops::crop_imm(img, x, y, w, h).to_image();
    let crop = isolate_white_digits_pct(&raw_sub, 200);
    if save_crop {
        let dir = Path::new("Logs").join("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = raw_sub.save(dir.join("damage_pct.png"));
        let _ = crop.save(dir.join("damage_pct_iso.png"));
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() % 100_000)
            .unwrap_or(0);
        let prefix = format!("damage_pct_{}", ts);
        let _ = xbemod_vision::ocr::extract_glyph_crops(
            &crop,
            &dir.join("glyphs"),
            &prefix,
            230,
        );
    }
    if !ocr.fonts.contains_key(&roi.damage_pct_font) {
        if save_crop {
            tracing::warn!(
                "damage_pct: font '{}' belum terisi di assets/ocr_symbols/{}; glyph crop disimpan ke Logs/attack_crops/glyphs/",
                roi.damage_pct_font,
                roi.damage_pct_font
            );
        }
        return (None, String::new());
    }
    let Ok(res) = ocr.recognize(&crop, &roi.damage_pct_font) else {
        return (None, String::new());
    };
    let raw = res.text.trim().to_string();
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return (None, raw);
    }
    let pct = digits.parse::<u16>().ok().map(|v| v.min(100) as u8);
    (pct, raw)
}

fn read_damage_pct(img: &Image, ocr: &SymbolOcr, roi: &AttackRoiConfig) -> Option<u8> {
    read_damage_pct_raw(img, ocr, roi, false).0
}

fn detect_battle_stars(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> u8 {
    let mut stars = 0u8;
    for (idx, p) in roi.battle_stars.iter().enumerate() {
        if p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 25) {
            stars = (idx + 1) as u8;
        }
    }
    stars
}

fn own_storage_is_full(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> bool {
    let mut calibrated = 0usize;
    for p in &roi.own_storage_full {
        if !p.is_calibrated() {
            continue;
        }
        calibrated += 1;
        if !analyzer.color_at(img, p.x, p.y, p.color, 25) {
            return false;
        }
    }
    calibrated > 0
}

/// Inspect battle EBO sensors (damage %, stars, own storage full) for Vision Tester.
pub fn inspect_battle_ebo(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> BattleEboSnapshot {
    let analyzer = ColorAnalyzer::new();
    let (damage_pct, damage_raw) = read_damage_pct_raw(img, ocr, roi, save_debug);

    let mut star_hits = [false; 3];
    let mut stars = 0u8;
    for (idx, p) in roi.battle_stars.iter().enumerate() {
        if p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 25) {
            star_hits[idx] = true;
            stars = (idx + 1) as u8;
        }
    }

    let mut storage_hits = [false; 3];
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        if p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 25) {
            storage_hits[idx] = true;
        }
    }
    let storage_full = own_storage_is_full(&analyzer, img, roi);

    if save_debug {
        let mut ov = img.clone();
        let r = roi.damage_pct;
        if r.2 > 0 && r.3 > 0 {
            draw_rect(&mut ov, r.0, r.1, r.2, r.3, (0, 255, 255, 255), 2);
        }
        for (idx, p) in roi.battle_stars.iter().enumerate() {
            if p.is_calibrated() {
                let c = if star_hits[idx] { (0, 255, 0, 255) } else { (255, 60, 60, 255) };
                draw_rect(&mut ov, p.x as i32 - 3, p.y as i32 - 3, 7, 7, c, 2);
            }
        }
        for (idx, p) in roi.own_storage_full.iter().enumerate() {
            if p.is_calibrated() {
                let c = if storage_hits[idx] { (0, 255, 0, 255) } else { (255, 165, 0, 255) };
                draw_rect(&mut ov, p.x as i32 - 3, p.y as i32 - 3, 7, 7, c, 2);
            }
        }
        let dir = Path::new("Logs").join("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ov.save(dir.join("ebo_overlay.png"));
    }

    BattleEboSnapshot {
        damage_pct,
        damage_raw,
        stars,
        star_hits,
        storage_hits,
        storage_full,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BattleMonitorOutcome {
    pub remaining_loot: LootInfo,
    pub gain_loot: LootInfo,
    pub bonus_loot: LootInfo,
    pub stars: u8,
    pub destruction_pct: Option<u8>,
    pub won: Option<bool>,
    pub end_reason: String,
}

/// Shared battle monitoring loop (default without SmartFarm spells, e.g. for CSV).
pub(crate) async fn monitor_battle_until_end(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    dropped_hero_taps: &[(String, i32, i32)],
    started: Instant,
) -> Result<BattleMonitorOutcome> {
    monitor_battle_with_spells(bot, bar, target_loot, dropped_hero_taps, started, None).await
}

/// Shared battle monitoring loop with optional SmartFarm mid-battle spell deployment.
pub(crate) async fn monitor_battle_with_spells(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    dropped_hero_taps: &[(String, i32, i32)],
    started: Instant,
    mut spell_ctx: Option<SpellBattleContext>,
) -> Result<BattleMonitorOutcome> {
    let analyzer = ColorAnalyzer::new();
    let max_battle = Duration::from_secs(bot.attack_roi.max_battle_secs);
    let hero_delay = Duration::from_secs(bot.attack_roi.hero_ability_delay_secs);
    let ebo = bot.config.attack.end_battle.clone();

    let mut heroes_activated = false;
    let mut last_loot: Option<(u64, u64, u64)> = None;
    let mut last_loot_change = Instant::now();
    let mut zero_loot_ticks: u8 = 0;
    let mut last_pct: Option<u8> = None;
    let mut last_pct_change = Instant::now();
    let mut last_stars: u8 = 0;
    let won: Option<bool>;
    let end_reason: String;
    let mut final_loot = *target_loot;
    let mut gain_loot = LootInfo::default();
    let mut bonus_loot = LootInfo::default();

    loop {
        check_control().await?;
        let elapsed = started.elapsed();

        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen(&analyzer, &img, &bot.screen_cfg);

        match step {
            ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose => {
                tracing::info!("Battle selesai ({:?} terdeteksi)", step);
                let is_win = step == ScreenStep::ReturnHome || last_stars >= 1;
                won = Some(is_win);
                end_reason = if step == ScreenStep::ReturnHome { "Victory".to_string() } else { "Defeat".to_string() };
                let any_rh_roi = bot.attack_roi.gain_gold.2 > 0
                    || bot.attack_roi.gain_elixir.2 > 0
                    || bot.attack_roi.win_bonus_gold.2 > 0
                    || bot.attack_roi.win_bonus_elixir.2 > 0;
                if any_rh_roi {
                    tracing::info!("ReturnHome terdeteksi ({:?}), tunggu 5.6s untuk baca loot...", step);
                    sleep_control(Duration::from_millis(5600)).await?;
                    let settled = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await.unwrap_or(img);
                    let dbg = bot.config.advanced.debug_images;
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    let rh = read_return_home_loot(&settled, &ocr, &bot.attack_roi, step == ScreenStep::ReturnHome, dbg);
                    tracing::info!(
                        "ReturnHome OCR: gain={}/{}/{} bonus={}/{}/{}",
                        rh.gain.gold, rh.gain.elixir, rh.gain.dark,
                        rh.bonus.gold, rh.bonus.elixir, rh.bonus.dark
                    );
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                }
                dismiss_screen_step(&*bot.emulator, step, &bot.screen_cfg).await?;
                break;
            }
            ScreenStep::MainScreen => {
                tracing::info!("Sudah kembali di MainScreen");
                won = if last_stars >= 1 { Some(true) } else { None };
                end_reason = "MainScreen".to_string();
                break;
            }
            ScreenStep::BattleCardChoice => {
                tracing::info!("Battle monitor: popup 3-kartu event terdeteksi, memilih kartu...");
                if dismiss_screen_step(&*bot.emulator, step, &bot.screen_cfg).await? {
                    sleep_control(Duration::from_millis(2500)).await?;
                    last_loot_change = Instant::now();
                    last_pct_change = Instant::now();
                    continue;
                }
            }
            ScreenStep::AttackPage => {
                if !heroes_activated && !dropped_hero_taps.is_empty() && elapsed >= hero_delay {
                    for (hname, hx, hy) in dropped_hero_taps {
                        tracing::info!("Battle: aktivasi ability Hero {}", hname);
                        let _ = tap(&*bot.emulator, *hx, *hy).await;
                    }
                    heroes_activated = true;
                }

                let (rem_units, cur_loot, cur_pct) = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    refresh_remaining_bar(&img, bar, &ocr, &bot.attack_roi);
                    let loot_now = read_enemy_loot(&img, &ocr, &bot.attack_roi, false);
                    let pct_now = read_damage_pct(&img, &ocr, &bot.attack_roi);
                    (bar.total_remaining(), loot_now, pct_now)
                };
                let stars = detect_battle_stars(&analyzer, &img, &bot.attack_roi);
                last_stars = last_stars.max(stars);
                let cur_tuple = (cur_loot.gold, cur_loot.elixir, cur_loot.dark);

                if cur_tuple == (0, 0, 0) {
                    zero_loot_ticks = zero_loot_ticks.saturating_add(1);
                } else {
                    zero_loot_ticks = 0;
                }
                if cur_loot.ok || zero_loot_ticks >= 2 || cur_pct == Some(100) {
                    final_loot = cur_loot;
                }

                let mut loot_changed = false;
                match last_loot {
                    Some(prev) if prev == cur_tuple => {}
                    Some(_) => {
                        last_loot = Some(cur_tuple);
                        last_loot_change = Instant::now();
                        loot_changed = true;
                    }
                    None => {
                        last_loot = Some(cur_tuple);
                        last_loot_change = Instant::now();
                    }
                }

                let mut pct_changed = false;
                if let Some(p) = cur_pct {
                    match last_pct {
                        Some(prev) if prev == p => {}
                        Some(_) => {
                            last_pct = Some(p);
                            last_pct_change = Instant::now();
                            pct_changed = true;
                        }
                        None => {
                            last_pct = Some(p);
                            last_pct_change = Instant::now();
                        }
                    }
                }

                let loot_rem = ebo.stop_on_no_loot_change.then(|| {
                    ebo.no_loot_change_secs
                        .max(3)
                        .saturating_sub(last_loot_change.elapsed().as_secs())
                });
                let pct_rem = (ebo.stop_on_pct_no_change && cur_pct.is_some()).then(|| {
                    ebo.pct_no_change_secs
                        .max(3)
                        .saturating_sub(last_pct_change.elapsed().as_secs())
                });
                let exit_str = match (loot_rem, pct_rem) {
                    (Some(a), Some(b)) => format!("Exit in {}s", a.min(b)),
                    (Some(a), None) | (None, Some(a)) => format!("Exit in {}s", a),
                    (None, None) => format!(
                        "Exit in {}s",
                        max_battle.as_secs().saturating_sub(elapsed.as_secs())
                    ),
                };
                let pct_str = cur_pct
                    .map(|p| format!("{}%", p))
                    .unwrap_or_else(|| "-".to_string());
                tracing::info!(
                    "EBO ({}): [G] {} [E] {} [DE] {} [%] {} [★] {} (unit={})",
                    exit_str,
                    cur_loot.gold,
                    cur_loot.elixir,
                    cur_loot.dark,
                    pct_str,
                    stars,
                    rem_units
                );
                if loot_changed || pct_changed {
                    let what = match (loot_changed, pct_changed) {
                        (true, true) => "Loot & Damage%",
                        (true, false) => "Loot",
                        (false, true) => "Damage%",
                        _ => "",
                    };
                    tracing::info!("{} change detected, waiting...", what);
                }

                if ebo.stop_when_loot_zero && zero_loot_ticks >= 2 {
                    tracing::info!("Battle EBO: sisa loot musuh 0/0/0 -> End Battle");
                    won = Some(last_stars >= 1);
                    end_reason = "Loot0".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    break;
                }
                if ebo.stop_on_one_star && stars >= 1 {
                    tracing::info!("Battle EBO: 1 Star tercapai -> End Battle");
                    won = Some(true);
                    end_reason = "1Star".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    break;
                }
                if ebo.stop_on_two_stars && stars >= 2 {
                    tracing::info!("Battle EBO: 2 Stars tercapai -> End Battle");
                    won = Some(true);
                    end_reason = "2Stars".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    break;
                }
                if let Some(p) = cur_pct {
                    if ebo.stop_on_pct_above && p >= ebo.pct_above_min {
                        tracing::info!(
                            "Battle EBO: destruction {}% >= {}% -> End Battle",
                            p,
                            ebo.pct_above_min
                        );
                        won = Some(last_stars >= 1);
                        end_reason = format!("Pct>={}", p);
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                        break;
                    }
                    if ebo.stop_on_pct_no_change
                        && last_pct_change.elapsed() >= Duration::from_secs(ebo.pct_no_change_secs.max(3))
                    {
                        tracing::info!(
                            "Battle EBO: destruction {}% tidak berubah {}s -> End Battle",
                            p,
                            ebo.pct_no_change_secs
                        );
                        won = Some(last_stars >= 1);
                        end_reason = format!("PctStall{}s", ebo.pct_no_change_secs);
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                        break;
                    }
                }
                if ebo.stop_when_storage_full && own_storage_is_full(&analyzer, &img, &bot.attack_roi) {
                    tracing::info!("Battle EBO: storage penuh -> End Battle");
                    won = Some(last_stars >= 1);
                    end_reason = "Full".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    break;
                }
                if let Some(ref mut sctx) = spell_ctx {
                    let _ = step_mid_battle_spells(
                        bot,
                        bar,
                        &img,
                        sctx,
                        elapsed,
                        stars,
                        cur_pct,
                        last_loot_change.elapsed(),
                    )
                    .await;
                }

                if ebo.stop_on_no_loot_change
                    && last_loot_change.elapsed() >= Duration::from_secs(ebo.no_loot_change_secs.max(3))
                {
                    tracing::info!(
                        "Battle EBO: loot tidak berubah selama {}s (sisa {}/{}/{}) -> End Battle",
                        ebo.no_loot_change_secs,
                        cur_loot.gold,
                        cur_loot.elixir,
                        cur_loot.dark
                    );
                    won = Some(last_stars >= 1);
                    end_reason = format!("NoChg{}s", ebo.no_loot_change_secs);
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    break;
                }
            }
            other => {
                tracing::debug!("Battle monitor: screen={:?}", other);
            }
        }

        if elapsed >= max_battle {
            tracing::warn!("Battle timeout {}s; keluar ke desa", max_battle.as_secs());
            won = Some(last_stars >= 1);
            end_reason = "Timeout".to_string();
            let rh = end_battle_and_return_home_with_report(bot).await?;
            gain_loot = rh.gain;
            bonus_loot = rh.bonus;
            break;
        }

        sleep_control(Duration::from_secs(2)).await?;
    }

    if last_stars == 3 || last_pct == Some(100) {
        final_loot = LootInfo { gold: 0, elixir: 0, dark: 0, ok: true };
    }

    Ok(BattleMonitorOutcome {
        remaining_loot: final_loot,
        gain_loot,
        bonus_loot,
        stars: last_stars,
        destruction_pct: last_pct,
        won,
        end_reason,
    })
}

/// Execute SmartFarm on `AttackPage`, deploy tank-first along diamond sides,
/// drop leftovers, monitor battle/remaining loot, and return home cleanly.
pub async fn run_smart_farm(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    let started = Instant::now();
    let save_debug = bot.config.advanced.debug_images;

    let initial_img =
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (raw_diamond, sides) = plan_smart_farm_sides(&initial_img, &bot.attack_roi, save_debug);
    let diamond = expand_diamond_tiles(raw_diamond, 1.0);
    let initial_troops = bar.total_troops();

    let mut units_deployed = 0u32;

    // 0. Pre-deploy spells (Earthquake wall-break / optional AirDef Lightning)
    units_deployed += deploy_pre_troop_spells(bot, bar, &initial_img, diamond, &sides).await?;

    // 1. Deploy normal troops in tactical tank-first order
    let mut troop_indices: Vec<(usize, (u8, usize))> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == UnitKind::Troop && s.amount > 0)
        .map(|(i, s)| (i, troop_deploy_priority(&s.name)))
        .collect();
    troop_indices.sort_by_key(|&(_, prio)| prio);

    for (idx, (tier, _)) in troop_indices {
        let (tap_pos, qty, name) = {
            let s = &bar.slots[idx];
            ((s.tap_x, s.tap_y), s.amount, s.name.clone())
        };
        let pts_per_edge = if tier <= 2 { 3 } else if tier == 4 { 2 } else { 10 };
        tracing::info!(
            "SmartFarm: deploy {} x{} (tier {}) di {} sisi",
            name,
            qty,
            tier,
            sides.len()
        );
        let n = deploy_slot_along_diamond(bot, &name, tap_pos, qty, diamond, &sides, pts_per_edge).await?;
        units_deployed += n;
        sleep_control(Duration::from_millis(140)).await?;
    }

    // 2. Deploy Clan Castle / Siege on primary chosen side
    let primary_side = [sides[0]];
    let cc_indices: Vec<usize> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.kind, UnitKind::ClanCastle | UnitKind::Siege) && s.amount > 0)
        .map(|(i, _)| i)
        .collect();
    for idx in cc_indices {
        let (tap_pos, name) = {
            let s = &bar.slots[idx];
            ((s.tap_x, s.tap_y), s.name.clone())
        };
        tracing::info!("SmartFarm: deploy {} di sisi {}", name, primary_side[0].as_str());
        units_deployed +=
            deploy_slot_along_diamond(bot, &name, tap_pos, 1, diamond, &primary_side, 1).await?;
    }

    // 3. Deploy Heroes on primary side(s)
    let mut dropped_hero_taps: Vec<(String, i32, i32)> = Vec::new();
    let hero_indices: Vec<usize> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == UnitKind::Hero && s.amount > 0)
        .map(|(i, _)| i)
        .collect();
    for (k, idx) in hero_indices.into_iter().enumerate() {
        let (tap_pos, name) = {
            let s = &bar.slots[idx];
            ((s.tap_x, s.tap_y), s.name.clone())
        };
        let hero_side = [sides[k % sides.len()]];
        tracing::info!("SmartFarm: deploy Hero {} di sisi {}", name, hero_side[0].as_str());
        units_deployed +=
            deploy_slot_along_diamond(bot, &name, tap_pos, 1, diamond, &hero_side, 1).await?;
        dropped_hero_taps.push((name, tap_pos.0, tap_pos.1));
    }

    // 4. Leftover sweep: re-check bar once and drop any remaining troops on primary side
    sleep_control(Duration::from_millis(800)).await?;
    let mut leftover_img =
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if detect_screen(&ColorAnalyzer::new(), &leftover_img, &bot.screen_cfg)
        == ScreenStep::BattleCardChoice
    {
        tracing::info!("SmartFarm: BattleCardChoice terdeteksi sebelum leftover sweep, memilih kartu...");
        if dismiss_screen_step(
            &*bot.emulator,
            ScreenStep::BattleCardChoice,
            &bot.screen_cfg,
        )
        .await?
        {
            sleep_control(Duration::from_millis(2500)).await?;
            leftover_img =
                capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        }
    }
    {
        let ocr = bot.auto_upgrade_ocr.borrow();
        refresh_remaining_bar(&leftover_img, bar, &ocr, &bot.attack_roi);
    }
    let leftover_indices: Vec<usize> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == UnitKind::Troop && s.amount > 0)
        .map(|(i, _)| i)
        .collect();
    for idx in leftover_indices {
        let (tap_pos, qty, name) = {
            let s = &bar.slots[idx];
            ((s.tap_x, s.tap_y), s.amount, s.name.clone())
        };
        tracing::info!("SmartFarm: deploy sisa {} x{}", name, qty);
        units_deployed +=
            deploy_slot_along_diamond(bot, &name, tap_pos, qty, diamond, &primary_side, 4).await?;
        sleep_control(Duration::from_millis(150)).await?;
    }

    // 5. Monitor live battle (with SmartFarm mid-battle spell clustering)
    let spell_ctx = SpellBattleContext::new(diamond, &sides, initial_troops);
    let outcome = monitor_battle_with_spells(
        bot,
        bar,
        target_loot,
        &dropped_hero_taps,
        started,
        Some(spell_ctx),
    )
    .await?;

    Ok(AttackSummary {
        searches: 0,
        target_loot: *target_loot,
        remaining_loot: outcome.remaining_loot,
        return_home_gain: outcome.gain_loot,
        bonus_loot: outcome.bonus_loot,
        units_deployed,
        duration_secs: started.elapsed().as_secs(),
        stars: outcome.stars,
        destruction_pct: outcome.destruction_pct,
        won: outcome.won,
        end_reason: outcome.end_reason,
        strategy: "SmartFarm".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_sides_picks_adjacent_or_single_focused() {
        // Adjacent TL + TR wins when both active
        assert_eq!(
            choose_sides_from_scores([5, 4, 1, 0], 2, 8, 65, 2),
            vec![Side4::TopLeft, Side4::TopRight]
        );
        // Opposite corners TL=3, BR=3 with TR=1 -> picks adjacent [TL, TR], never [TL, BR]
        assert_eq!(
            choose_sides_from_scores([3, 1, 0, 3], 1, 6, 65, 2),
            vec![Side4::TopLeft, Side4::TopRight]
        );
        // Strong single dominant side -> focus 1 side
        assert_eq!(
            choose_sides_from_scores([6, 1, 0, 0], 1, 6, 65, 2),
            vec![Side4::TopLeft]
        );
        // Inside majority -> focus 1 side
        assert_eq!(
            choose_sides_from_scores([4, 4, 0, 0], 8, 2, 65, 2),
            vec![Side4::TopLeft]
        );
    }

    #[test]
    fn tank_comes_before_cleanup() {
        assert!(troop_deploy_priority("Giant") < troop_deploy_priority("Arch"));
        assert!(troop_deploy_priority("Gole") < troop_deploy_priority("Ball"));
    }

    #[test]
    fn diamond_edges_stay_within_bounds() {
        let bounds = (18, 1062, 28, 590);
        for side in Side4::all() {
            let (s, e) = edge_from_diamond((99, 903, 59, 672), side, 15, bounds);
            assert!(s.0 >= bounds.0 && s.0 <= bounds.1);
            assert!(s.1 >= bounds.2 && s.1 <= bounds.3);
            assert!(e.0 >= bounds.0 && e.0 <= bounds.1);
            assert!(e.1 >= bounds.2 && e.1 <= bounds.3);
        }
    }
}