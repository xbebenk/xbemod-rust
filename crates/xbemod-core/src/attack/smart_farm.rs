//! SmartFarm deployment (collector-side scoring, inner/outer diamond, tank-first waves)
//! and live battle monitor.

use crate::attack::bar::{merge_post_event_bar, sync_hero_positions};
use crate::attack::models::{AttackBar, AttackSummary, LootInfo, UnitKind};
use crate::attack::roi::AttackRoiConfig;
use crate::attack::search::{
    end_battle_and_return_home_with_report, read_enemy_loot, read_return_home_loot,
    ReturnHomeReportLoot,
};
use crate::attack::spells::{
    deploy_pre_troop_spells, detect_army_style, detect_troop_health_bars,
    find_best_troop_cluster, find_spell_slot_idx, has_mid_battle_spell,
    scan_static_heavy_defenses, step_mid_battle_spells, ArmyStyle, HealthBarHit,
    SpellBattleContext, SpellGroup, SpellKind, StaticDefenseTarget,
};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{rand_range, tap};
use crate::helpers::pixels::{draw_line, draw_rect};
use crate::screen::{
    capture_screen, detect_screen_in_context, dismiss_screen_step, dismiss_screen_step_with_image,
    ScreenContext, ScreenStep,
};
use crate::village::scenery::{diamond_center, expand_diamond_tiles, is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use crate::village::townhall::{detect_enemy_th_in_cache, ThMatch};
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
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

    /// Two adjacent flank sides flanking `self` (e.g. TR -> [TL, BR]).
    pub fn adjacent_flanks(self) -> [Self; 2] {
        match self {
            Self::TopLeft => [Self::BottomLeft, Self::TopRight],
            Self::TopRight => [Self::TopLeft, Self::BottomRight],
            Self::BottomLeft => [Self::TopLeft, Self::BottomRight],
            Self::BottomRight => [Self::BottomLeft, Self::TopRight],
        }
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

fn load_smartfarm_building_templates(dir: &Path) -> Vec<(String, Template, u32)> {
    let mut out = Vec::new();
    load_pngs_with_weight(dir, 1, &mut out);
    load_pngs_with_weight(&dir.join("collector"), 1, &mut out);
    load_pngs_with_weight(&dir.join("storage"), 2, &mut out);
    out
}

fn smartfarm_dir_signature(dir: &Path) -> Vec<(String, u64, u128)> {
    let mut sig = Vec::new();
    for (tag, sub) in [("root", dir.to_path_buf()), ("collector", dir.join("collector")), ("storage", dir.join("storage"))] {
        if let Ok(entries) = std::fs::read_dir(&sub) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")) != Some(true) { continue; }
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let meta = entry.metadata().ok();
                let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
                sig.push((format!("{}/{}", tag, name), len, mtime));
            }
        }
    }
    sig.sort();
    sig
}

type SmartFarmCacheEntry = (Vec<(String, u64, u128)>, Arc<Vec<(String, Template, u32)>>);

fn cached_smartfarm_building_templates(dir: &Path) -> Arc<Vec<(String, Template, u32)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, SmartFarmCacheEntry>>> = OnceLock::new();
    let sig = smartfarm_dir_signature(dir);
    let key = dir.to_path_buf();
    let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = lock.lock() {
        if let Some((old_sig, tmpls)) = guard.get(&key) {
            if *old_sig == sig { return Arc::clone(tmpls); }
        }
        let loaded = Arc::new(load_smartfarm_building_templates(dir));
        guard.insert(key, (sig, Arc::clone(&loaded)));
        return loaded;
    }
    Arc::new(load_smartfarm_building_templates(dir))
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

struct SmartFarmPlan {
    scenery: String,
    raw_diamond: (i32, i32, i32, i32),
    small_diamond: (i32, i32, i32, i32),
    sides: Vec<Side4>,
    scores: [u32; 4],
    in_count: u32,
    out_count: u32,
    enemy_th: Option<ThMatch>,
    detected_pts: Vec<(i32, i32, bool, u32)>,
    matched_labels: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SmartFarmInspectReport {
    pub scenery: String,
    pub diamond: (i32, i32, i32, i32),
    pub sides: Vec<Side4>,
    pub scores: [u32; 4],
    pub in_count: u32,
    pub out_count: u32,
    pub enemy_th: Option<ThMatch>,
    pub matched_buildings: Vec<String>,
    pub airdef_hits: Vec<StaticDefenseTarget>,
    pub heavy_defenses: Vec<StaticDefenseTarget>,
}

impl SmartFarmInspectReport {
    pub fn format_summary(&self) -> String {
        let th_str = self.enemy_th.as_ref()
            .map(|t| format!("TH{}@({},{},{:.2})", t.level, t.center.0, t.center.1, t.confidence))
            .unwrap_or_else(|| "none".to_string());
        let sides_str: Vec<&str> = self.sides.iter().map(|s| s.as_str()).collect();
        let ad_str: Vec<String> = self.airdef_hits.iter().map(|d| format!("{}@({},{})", d.label, d.x, d.y)).collect();
        let hd_str: Vec<String> = self.heavy_defenses.iter().map(|d| format!("{}@({},{})", d.label, d.x, d.y)).collect();
        format!(
            "scenery={} diamond={:?} | TH={} | sides={:?} scores(TL={} TR={} BL={} BR={}) In={}/Out={} | buildings({})={:?} | airdef={:?} | freeze={:?}",
            if self.scenery.is_empty() { "?" } else { &self.scenery },
            self.diamond, th_str, sides_str, self.scores[0], self.scores[1], self.scores[2], self.scores[3],
            self.in_count, self.out_count, self.matched_buildings.len(), self.matched_buildings, ad_str, hd_str
        )
    }
}

fn draw_diamond_outline(img: &mut Image, d: (i32, i32, i32, i32), rgba: (u8, u8, u8, u8), thick: i32) {
    let mid_x = (d.0 + d.1) / 2;
    let mid_y = (d.2 + d.3) / 2;
    let top = (mid_x, d.2);
    let right = (d.1, mid_y);
    let bottom = (mid_x, d.3);
    let left = (d.0, mid_y);
    draw_line(img, left, top, rgba, thick);
    draw_line(img, top, right, rgba, thick);
    draw_line(img, right, bottom, rgba, thick);
    draw_line(img, bottom, left, rgba, thick);
}

fn save_smartfarm_debug_overlay(
    screen: &Image,
    plan: &SmartFarmPlan,
    deploy_diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
    extra_markers: &[((i32, i32), (u8, u8, u8, u8))],
) {
    let mut ov = screen.clone();
    // 1. Detected village diamond (cyan), inner 16% diamond (yellow), expanded deploy diamond (light blue)
    draw_diamond_outline(&mut ov, plan.raw_diamond, (0, 220, 255, 255), 2);
    draw_diamond_outline(&mut ov, plan.small_diamond, (255, 230, 60, 255), 1);
    draw_diamond_outline(&mut ov, deploy_diamond, (160, 200, 255, 255), 1);

    // 2. Detected buildings (magenta=TH, orange=storage, red=in-collector, cyan=out-collector)
    for &(px, py, is_in, w) in &plan.detected_pts {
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
    if let Some(ref th) = plan.enemy_th {
        draw_rect(
            &mut ov,
            th.rect.0,
            th.rect.1,
            th.rect.2,
            th.rect.3,
            (255, 0, 255, 255),
            3,
        );
    }

    // 3. Planned deploy lines + exact drop points (bright green)
    for &side in &plan.sides {
        let (start, end) = edge_from_diamond(deploy_diamond, side, 1, bounds);
        draw_line(&mut ov, start, end, (40, 255, 80, 255), 2);
        for (px, py) in interpolate_deploy_points(start, end, 10) {
            draw_rect(&mut ov, px - 3, py - 3, 7, 7, (0, 255, 0, 255), 2);
        }
    }

    // 4. Special hero funnel/solo drop markers
    for &((mx, my), color) in extra_markers {
        draw_rect(&mut ov, mx - 5, my - 5, 11, 11, color, 2);
    }

    let dir = xbemod_common::logs_path("attack_crops");
    let _ = std::fs::create_dir_all(&dir);
    let _ = ov.save(dir.join("smartfarm_debug.png"));
}

/// Analyze enemy village diamond + weighted buildings + single best Enemy TH to choose 1 or 2 adjacent sides.
fn plan_smart_farm_sides(screen: &Image, roi: &AttackRoiConfig) -> SmartFarmPlan {
    let vs = get_village_size_with_scope(screen, ScanScope::AllSceneries);
    let diamond = vs.diamond.unwrap_or((99, 903, 59, 672));
    let small_diamond = inner_diamond(diamond);

    let templates = cached_smartfarm_building_templates(&roi.smartfarm_templates_dir);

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
        let chosen = fallback_adjacent_sides(roi.smartfarm_max_sides);
        return SmartFarmPlan {
            scenery: vs.scenery,
            raw_diamond: diamond,
            small_diamond,
            sides: chosen,
            scores: [0; 4],
            in_count: 0,
            out_count: 0,
            enemy_th: None,
            detected_pts: Vec::new(),
            matched_labels: Vec::new(),
        };
    };

    let mut scores = [0u32; 4]; // TL, TR, BL, BR
    let mut in_count = 0u32;
    let mut out_count = 0u32;
    let mut detected_pts: Vec<(i32, i32, bool, u32)> = Vec::new();
    let mut matched_labels: Vec<String> = Vec::new();

    // 1. Detect single best Enemy TH once using the shared RegionCache
    let enemy_th = detect_enemy_th_in_cache(&cache, diamond, &vs.scenery, roi.smartfarm_min_confidence);
    if let Some(ref th) = enemy_th {
        let (cx, cy) = th.center;
        let is_in = is_inside_diamond(cx, cy, small_diamond);
        if is_in {
            in_count += 1;
        } else {
            out_count += 1;
        }
        let s = classify_side(cx, cy, diamond);
        scores[side_idx(s)] += 4;
        detected_pts.push((cx, cy, is_in, 4));
    }

    // 2. Scan collector/storage/flat SmartFarm templates
    for (name, tmpl, weight) in templates.iter() {
        for m in matcher.find_all_region_cached_nms(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) { continue; }
            let dedup = detected_pts.iter().any(|&(px, py, _, _)| (px - cx).abs() < 12 && (py - cy).abs() < 12);
            if dedup { continue; }
            let is_in = is_inside_diamond(cx, cy, small_diamond);
            if is_in { in_count += 1; } else { out_count += 1; }
            let s = classify_side(cx, cy, diamond);
            scores[side_idx(s)] += *weight;
            detected_pts.push((cx, cy, is_in, *weight));
            matched_labels.push(format!("{}@({},{},{:.2})", name, cx, cy, m.confidence));
        }
    }

    let chosen = choose_sides_from_scores(
        scores,
        in_count,
        out_count,
        roi.smartfarm_inside_pct,
        roi.smartfarm_max_sides,
    );

    let th_desc = enemy_th
        .as_ref()
        .map(|t| format!("TH{}@({},{})[{:.2}]", t.level, t.center.0, t.center.1, t.confidence))
        .unwrap_or_else(|| "none".to_string());

    tracing::info!(
        "SmartFarm: scenery={} diamond={:?} enemy={} scores(TL={} TR={} BL={} BR={}) In={}/Out={} -> pilih sisi {:?}",
        vs.scenery,
        diamond,
        th_desc,
        scores[0],
        scores[1],
        scores[2],
        scores[3],
        in_count,
        out_count,
        chosen.iter().map(|s| s.as_str()).collect::<Vec<_>>()
    );

    SmartFarmPlan {
        scenery: vs.scenery,
        raw_diamond: diamond,
        small_diamond,
        sides: chosen,
        scores,
        in_count,
        out_count,
        enemy_th,
        detected_pts,
        matched_labels,
    }
}

pub fn inspect_smartfarm_plan(screen: &Image, roi: &AttackRoiConfig, save_debug: bool) -> SmartFarmInspectReport {
    let plan = plan_smart_farm_sides(screen, roi);
    let deploy_diamond = expand_diamond_tiles(plan.raw_diamond, 1.5);
    let ad_dir = Path::new("assets").join("templates").join("spells").join("airdef");
    let freeze_dir = Path::new("assets").join("templates").join("spells").join("freeze");
    let airdef_hits = scan_static_heavy_defenses(screen, deploy_diamond, &ad_dir);
    let heavy_defenses = scan_static_heavy_defenses(screen, deploy_diamond, &freeze_dir);
    if save_debug {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = screen.save(dir.join("smartfarm_raw.png"));
        let mut extra = Vec::new();
        let funnel_pt = funnel_corner_point_for_sides(deploy_diamond, &plan.sides, roi.deploy_bounds);
        let (_solo_side, solo_pt) = solo_flank_point(deploy_diamond, &plan.sides, roi.deploy_bounds);
        extra.push((funnel_pt, (255, 215, 0, 255)));
        extra.push((solo_pt, (0, 200, 255, 255)));
        for d in &airdef_hits { extra.push(((d.x, d.y), (120, 180, 255, 255))); }
        for d in &heavy_defenses { extra.push(((d.x, d.y), (255, 80, 160, 255))); }
        save_smartfarm_debug_overlay(screen, &plan, deploy_diamond, roi.deploy_bounds, &extra);
    }
    SmartFarmInspectReport {
        scenery: plan.scenery,
        diamond: plan.raw_diamond,
        sides: plan.sides,
        scores: plan.scores,
        in_count: plan.in_count,
        out_count: plan.out_count,
        enemy_th: plan.enemy_th,
        matched_buildings: plan.matched_labels,
        airdef_hits,
        heavy_defenses,
    }
}

/// Tactical deploy wave priority (lower = deployed first, mirroring AutoIt `$listInfoDeploy`).
#[inline]
fn canonical_unit_stem(name: &str) -> &str {
    name.split('_').next().unwrap_or(name).trim_end_matches('+')
}

fn troop_deploy_priority(name: &str) -> (u8, usize) {
    let name = canonical_unit_stem(name);
    let order: &[(&str, u8)] = &[
        ("Gole", 1),
        ("Golem", 1),
        ("Lava", 1),
        ("LavaHound", 1),
        ("IceH", 1),
        ("IceHound", 1),
        ("IceG", 1),
        ("IceGolem", 1),
        ("Yeti", 1),
        ("SuperYeti", 1),
        ("IceYeti", 1),
        ("WitchGolem", 1),
        ("MeteorGolem", 1),
        ("Giant", 2),
        ("SGiant", 2),
        ("SuperGiant", 2),
        ("RootR", 2),
        ("RootRider", 2),
        ("GSkel", 2),
        ("GiantSkeleton", 2),
        ("GiantThrower", 2),
        ("Mecha", 2),
        ("BattleRam", 2),
        ("ElephantRider", 2),
        ("Kane", 2),
        ("YetiUndertaker", 2),
        ("SQGiwiz", 2),
        ("Drag", 3),
        ("Dragon", 3),
        ("SDrag", 3),
        ("SuperDragon", 3),
        ("AzureDragon", 3),
        ("Ball", 3),
        ("Balloon", 3),
        ("RBall", 3),
        ("RocketBalloon", 3),
        ("LavaLoon", 3),
        ("SkeletonBarrel", 3),
        ("EDrag", 3),
        ("ElectroDragon", 3),
        ("RDrag", 3),
        ("DragR", 3),
        ("DragonRider", 3),
        ("ETitan", 3),
        ("ElectroTitan", 3),
        ("BabyD", 3),
        ("BabyDragon", 3),
        ("InfernoD", 3),
        ("InfernoDragon", 3),
        ("BroomWitch", 3),
        ("Hogs", 3),
        ("HogRider", 3),
        ("SHogs", 3),
        ("SuperHogRider", 3),
        ("RamRider", 3),
        ("HogWizard", 3),
        ("Valk", 3),
        ("Valkyrie", 3),
        ("SValk", 3),
        ("SuperValkyrie", 3),
        ("Bowl", 3),
        ("Bowler", 3),
        ("SBowl", 3),
        ("SuperBowler", 3),
        ("Throwel", 3),
        ("Thrower", 3),
        ("TotemThrower", 3),
        ("Yeeter", 3),
        ("Mine", 3),
        ("Miner", 3),
        ("SuperMiner", 3),
        ("Cookie", 3),
        ("RoyalGhost", 3),
        ("SnakeBarrel", 3),
        ("TheDisarmer", 3),
        ("Wall", 4),
        ("WallBreaker", 4),
        ("SWall", 4),
        ("SuperWallBreaker", 4),
        ("SQWall", 4),
        ("Barb", 5),
        ("Barbarian", 5),
        ("SBarb", 5),
        ("SuperBarbarian", 5),
        ("BarbarianKicker", 5),
        ("PumpkinBarbarian", 5),
        ("SQBarch", 5),
        ("Barcher", 5),
        ("Arch", 5),
        ("Archer", 5),
        ("SArch", 5),
        ("SuperArcher", 5),
        ("Wiza", 5),
        ("Wizard", 5),
        ("SWiza", 5),
        ("SuperWizard", 5),
        ("PWiza", 5),
        ("PartyWizard", 5),
        ("IWiza", 5),
        ("IceWizard", 5),
        ("FireCracker", 5),
        ("Furn", 5),
        ("Furnace", 5),
        ("Mini", 5),
        ("Minion", 5),
        ("SMini", 5),
        ("SuperMinion", 5),
        ("SQMini", 5),
        ("IceMinion", 5),
        ("Witc", 5),
        ("Witch", 5),
        ("SWitc", 5),
        ("SuperWitch", 5),
        ("RuinWitch", 5),
        ("Gobl", 5),
        ("Goblin", 5),
        ("SGobl", 5),
        ("SneakyGoblin", 5),
        ("DebtCollector", 5),
        ("Heal", 6),
        ("Healer", 6),
        ("Druid", 6),
        ("Pekk", 6),
        ("Pekka", 6),
        ("Hunt", 6),
        ("Headhunter", 6),
        ("AppWard", 6),
        ("ApprenticeWarden", 6),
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

/// Deploy-safe edge point interpolation: avoids dumping low-count waves (tanks / wall breakers)
/// on extreme corner vertices by using midpoint cells (`<= 4`) or an inset span (`>= 5`).
pub(crate) fn interpolate_deploy_points(start: (i32, i32), end: (i32, i32), count: usize) -> Vec<(i32, i32)> {
    if count == 0 { return Vec::new(); }
    if count == 1 { return vec![((start.0 + end.0) / 2, (start.1 + end.1) / 2)]; }
    let mut pts = Vec::with_capacity(count);
    for i in 0..count {
        let t = if count <= 4 {
            (i as f32 + 0.5) / count as f32
        } else {
            0.06 + 0.88 * (i as f32 / (count - 1) as f32)
        };
        let x = (start.0 as f32 + (end.0 - start.0) as f32 * t).round() as i32;
        let y = (start.1 as f32 + (end.1 - start.1) as f32 * t).round() as i32;
        pts.push((x, y));
    }
    pts
}

#[derive(Debug, Clone)]
pub(crate) struct DroppedHero {
    pub name: String,
    pub tap_x: i32,
    pub tap_y: i32,
    pub dropped_at: Instant,
    pub activated: bool,
}

static LAST_CARD_DISMISSED_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

fn record_battle_card_dismissed() {
    let lock = LAST_CARD_DISMISSED_AT.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(Instant::now());
    }
}

fn take_recent_battle_card_dismissal(max_age: Duration) -> Option<Instant> {
    let lock = LAST_CARD_DISMISSED_AT.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(ts) = guard.take() {
            if ts.elapsed() <= max_age {
                return Some(ts);
            }
        }
    }
    None
}

fn is_battle_card_victory_variant(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &crate::screen::CoCScreenConfig,
) -> bool {
    let mut any = false;
    for p in &cfg.battle_card_choice_victory {
        if !p.is_calibrated() {
            continue;
        }
        any = true;
        if !analyzer.color_at(img, p.x, p.y, p.color, cfg.tolerance) {
            return false;
        }
    }
    any
}

fn battle_card_choice_calibrated(cfg: &crate::screen::CoCScreenConfig) -> bool {
    cfg.battle_card_choice.iter().any(|p| p.is_calibrated())
        || cfg
            .battle_card_choice_victory
            .iter()
            .any(|p| p.is_calibrated())
}

async fn wait_battle_card_auto_timeout(bot: &mut Bot, max_wait: Duration) -> Result<bool> {
    let analyzer = ColorAnalyzer::new();
    let start = Instant::now();
    tracing::info!(
        "BattleCardChoice: menunggu auto-timeout CoC (maks {}s)...",
        max_wait.as_secs()
    );
    while start.elapsed() < max_wait {
        check_control().await?;
        sleep_control(Duration::from_millis(500)).await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen_in_context(&analyzer, &img, &bot.screen_cfg, ScreenContext::Attack)
            != ScreenStep::BattleCardChoice
        {
            tracing::info!(
                "BattleCardChoice selesai setelah menunggu {:.1}s",
                start.elapsed().as_secs_f32()
            );
            return Ok(true);
        }
    }
    tracing::warn!(
        "BattleCardChoice masih tampil setelah timeout {}s; lanjut monitor",
        max_wait.as_secs()
    );
    Ok(false)
}

async fn dismiss_battle_card_from_image(bot: &mut Bot, img: &Image) -> Result<bool> {
    if !battle_card_choice_calibrated(&bot.screen_cfg) {
        return Ok(false);
    }
    let analyzer = ColorAnalyzer::new();
    if detect_screen_in_context(&analyzer, img, &bot.screen_cfg, ScreenContext::Attack)
        != ScreenStep::BattleCardChoice
    {
        return Ok(false);
    }

    tracing::info!(
        "SmartFarm: BattleCardChoice popup terdeteksi, tunggu animasi masuk 2.4s lalu pilih kartu..."
    );
    sleep_control(Duration::from_millis(2400)).await?;

    let settled = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
        .await
        .unwrap_or_else(|_| img.clone());
    if detect_screen_in_context(&analyzer, &settled, &bot.screen_cfg, ScreenContext::Attack)
        != ScreenStep::BattleCardChoice
    {
        return Ok(true);
    }

    let victory_variant = is_battle_card_victory_variant(&analyzer, &settled, &bot.screen_cfg);
    let mut acted = dismiss_screen_step_with_image(
        &*bot.emulator,
        ScreenStep::BattleCardChoice,
        Some(&settled),
        &bot.screen_cfg,
    )
    .await?;
    if !acted {
        let closed = wait_battle_card_auto_timeout(bot, Duration::from_secs(35)).await?;
        if closed && !victory_variant {
            record_battle_card_dismissed();
        }
        return Ok(closed);
    }

    for attempt in 1u8..=3u8 {
        sleep_control(Duration::from_millis(700)).await?;
        let verify_img =
            capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen_in_context(&analyzer, &verify_img, &bot.screen_cfg, ScreenContext::Attack)
            != ScreenStep::BattleCardChoice
        {
            if !victory_variant {
                record_battle_card_dismissed();
            }
            return Ok(true);
        }
        tracing::info!(
            "SmartFarm: BattleCardChoice masih tampil setelah tap (#{}), ulangi dalam 900ms...",
            attempt
        );
        sleep_control(Duration::from_millis(900)).await?;
        acted = dismiss_screen_step_with_image(
            &*bot.emulator,
            ScreenStep::BattleCardChoice,
            Some(&verify_img),
            &bot.screen_cfg,
        )
        .await?;
        if !acted {
            let closed = wait_battle_card_auto_timeout(bot, Duration::from_secs(35)).await?;
            if closed && !victory_variant {
                record_battle_card_dismissed();
            }
            return Ok(closed);
        }
    }

    // Jika setelah 3x tap masih tampil (misal ke-3 kartu tak bisa diklik / animasi), tunggu auto-timeout CoC
    let closed = wait_battle_card_auto_timeout(bot, Duration::from_secs(35)).await?;
    if closed && !victory_variant {
        record_battle_card_dismissed();
    }
    Ok(closed)
}

async fn dismiss_battle_card_if_present(bot: &mut Bot) -> Result<bool> {
    if !battle_card_choice_calibrated(&bot.screen_cfg) {
        return Ok(false);
    }
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    dismiss_battle_card_from_image(bot, &img).await
}

fn event_flank_candidates(primary_side: Side4, attack_sides: &[Side4]) -> Vec<Side4> {
    if attack_sides.len() <= 1 {
        let base = attack_sides.first().copied().unwrap_or(primary_side);
        return base.adjacent_flanks().to_vec();
    }
    let unused: Vec<Side4> = Side4::all()
        .into_iter()
        .filter(|s| !attack_sides.contains(s))
        .collect();
    if !unused.is_empty() {
        unused
    } else {
        primary_side.adjacent_flanks().to_vec()
    }
}

fn choose_event_flank_points(
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
    primary_side: Side4,
    attack_sides: &[Side4],
    hits: &[HealthBarHit],
    outward_px: i32,
    qty: u32,
    fallback_pick: usize,
) -> (Side4, Vec<(i32, i32)>, bool) {
    let candidates = event_flank_candidates(primary_side, attack_sides);
    let cluster_center = if !hits.is_empty() {
        find_best_troop_cluster(hits, &[], SpellGroup::Boost, 1, bounds)
            .map(|cl| (cl.x, cl.y))
            .or_else(|| {
                let n = hits.len() as i32;
                let sx: i32 = hits.iter().map(|h| h.x).sum();
                let sy: i32 = hits.iter().map(|h| h.y).sum();
                Some((sx / n, sy / n))
            })
    } else {
        None
    };

    let clamp_pt = |x: f32, y: f32| -> (i32, i32) {
        (
            (x.round() as i32).clamp(bounds.0, bounds.1),
            (y.round() as i32).clamp(bounds.2, bounds.3),
        )
    };

    let make_edge_points = |s: (i32, i32), e: (i32, i32), u_center: f32, qty: u32| -> Vec<(i32, i32)> {
        let vx = (e.0 - s.0) as f32;
        let vy = (e.1 - s.1) as f32;
        if qty <= 1 {
            return vec![clamp_pt(s.0 as f32 + vx * u_center, s.1 as f32 + vy * u_center)];
        }
        let drop_n = (qty as usize).clamp(2, 5);
        let u_lo = (u_center - 0.14).max(0.08);
        let u_hi = (u_center + 0.14).min(0.92);
        (0..drop_n)
            .map(|i| {
                let frac = i as f32 / (drop_n - 1) as f32;
                let u = u_lo + (u_hi - u_lo) * frac;
                clamp_pt(s.0 as f32 + vx * u, s.1 as f32 + vy * u)
            })
            .collect()
    };

    if let Some((cx, cy)) = cluster_center {
        let mut best: Option<(Side4, (i32, i32), (i32, i32), f32, i64)> = None;
        for &side in &candidates {
            let (s, e) = edge_from_diamond(diamond, side, outward_px, bounds);
            let vx = (e.0 - s.0) as f32;
            let vy = (e.1 - s.1) as f32;
            let len2 = vx * vx + vy * vy;
            let u = if len2 < 1.0 {
                0.5
            } else {
                (((cx - s.0) as f32 * vx + (cy - s.1) as f32 * vy) / len2).clamp(0.10, 0.90)
            };
            let proj = clamp_pt(s.0 as f32 + vx * u, s.1 as f32 + vy * u);
            let dx = (cx - proj.0) as i64;
            let dy = (cy - proj.1) as i64;
            let dist2 = dx * dx + dy * dy;
            if best.map_or(true, |(_, _, _, _, bd2)| dist2 < bd2) {
                best = Some((side, s, e, u, dist2));
            }
        }
        if let Some((side, s, e, u, _)) = best {
            return (side, make_edge_points(s, e, u, qty), true);
        }
    }

    let side = candidates[fallback_pick % candidates.len()];
    let (s, e) = edge_from_diamond(diamond, side, outward_px, bounds);
    (side, make_edge_points(s, e, 0.50, qty), false)
}

async fn scan_and_deploy_event_grants(
    bot: &mut Bot,
    bar: &mut AttackBar,
    img: &Image,
    spell_ctx: Option<&SpellBattleContext>,
    dropped_heroes: &mut Vec<DroppedHero>,
) -> Result<u32> {
    let updated_indices = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        merge_post_event_bar(img, bar, &ocr, &bot.attack_roi, &bot.attack_assets)
    };
    for dh in dropped_heroes.iter_mut() {
        if let Some(slot) = bar
            .slots
            .iter()
            .find(|s| s.kind == UnitKind::Hero && s.name.eq_ignore_ascii_case(&dh.name))
        {
            dh.tap_x = slot.tap_x;
            dh.tap_y = slot.tap_y;
        }
    }
    if updated_indices.is_empty() {
        let active_summary: Vec<String> = bar
            .slots
            .iter()
            .filter(|s| s.amount > 0)
            .map(|s| format!("{}x{}", s.name, s.amount))
            .collect();
        tracing::info!(
            "SmartFarm (post-event): tidak ada troop/spell baru/bertambah di attack bar (sisa={:?})",
            active_summary
        );
        return Ok(0);
    }

    let bounds = bot.attack_roi.deploy_bounds;
    let (diamond, primary_side, attack_sides) = match spell_ctx {
        Some(sctx) => (sctx.diamond, sctx.primary_side, sctx.sides.clone()),
        None => {
            let cx = (bounds.0 + bounds.1) / 2;
            let cy = (bounds.2 + bounds.3) / 2;
            let rx = ((bounds.1 - bounds.0) / 3).max(80);
            let ry = ((bounds.3 - bounds.2) / 3).max(60);
            (
                (cx - rx, cx + rx, cy - ry, cy + ry),
                Side4::TopLeft,
                vec![Side4::TopLeft],
            )
        }
    };
    let has_deployable_unit = updated_indices.iter().any(|&idx| {
        bar.slots
            .get(idx)
            .is_some_and(|s| s.amount > 0 && s.kind != UnitKind::Spell)
    });
    let hits = if has_deployable_unit {
        detect_troop_health_bars(img, diamond, bounds)
    } else {
        Vec::new()
    };
    let mut fallback_pick = rand_range(0, 1) as usize;
    let mut dummy_card_check = Instant::now();
    let mut deployed_total = 0u32;

    for idx in updated_indices {
        let (kind, name, tap_pos, qty) = match bar.slots.get(idx) {
            Some(s) if s.amount > 0 => (s.kind, s.name.clone(), (s.tap_x, s.tap_y), s.amount),
            _ => continue,
        };
        match kind {
            UnitKind::Spell => {
                tracing::info!(
                    "SmartFarm (post-event): spell baru {} x{} ditambahkan ke bar (siap dipakai step_mid_battle_spells)",
                    name,
                    qty
                );
            }
            UnitKind::Hero => {
                let (flank_side, pts, matched_hits) = choose_event_flank_points(
                    diamond,
                    bounds,
                    primary_side,
                    &attack_sides,
                    &hits,
                    1,
                    1,
                    fallback_pick,
                );
                fallback_pick = fallback_pick.wrapping_add(1);
                let pt = pts[0];
                tracing::info!(
                    "SmartFarm (post-event): deploy Hero baru {} di sisi luar {} ({},{}) [{}]",
                    name,
                    flank_side.as_str(),
                    pt.0,
                    pt.1,
                    if matched_hits { "ikut troop hidup" } else { "tengah sisi" }
                );
                let n = deploy_slot_at_points(
                    bot,
                    &name,
                    tap_pos,
                    &[pt],
                    1,
                    &mut dummy_card_check,
                )
                .await?;
                if n > 0 {
                    bar.slots[idx].amount = 0;
                    deployed_total += n;
                    dropped_heroes.push(DroppedHero {
                        name,
                        tap_x: tap_pos.0,
                        tap_y: tap_pos.1,
                        dropped_at: Instant::now(),
                        activated: false,
                    });
                }
            }
            UnitKind::Troop | UnitKind::ClanCastle | UnitKind::Siege => {
                let (flank_side, pts, matched_hits) = choose_event_flank_points(
                    diamond,
                    bounds,
                    primary_side,
                    &attack_sides,
                    &hits,
                    1,
                    qty,
                    fallback_pick,
                );
                fallback_pick = fallback_pick.wrapping_add(1);
                tracing::info!(
                    "SmartFarm (post-event): deploy {} ({:?}) x{} di sisi luar {} ({} titik) [{}]",
                    name,
                    kind,
                    qty,
                    flank_side.as_str(),
                    pts.len(),
                    if matched_hits { "ikut troop hidup" } else { "tengah sisi" }
                );
                let n = deploy_slot_at_points(
                    bot,
                    &name,
                    tap_pos,
                    &pts,
                    qty,
                    &mut dummy_card_check,
                )
                .await?;
                bar.slots[idx].amount = bar.slots[idx].amount.saturating_sub(n);
                deployed_total += n;
                sleep_control(Duration::from_millis(120)).await?;
            }
        }
    }

    Ok(deployed_total)
}

async fn deploy_slot_at_points(
    bot: &mut Bot,
    slot_name: &str,
    slot_tap: (i32, i32),
    pts: &[(i32, i32)],
    total_amount: u32,
    last_card_check: &mut Instant,
) -> Result<u32> {
    if total_amount == 0 || pts.is_empty() {
        return Ok(0);
    }
    check_control().await?;
    bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
    sleep_control(Duration::from_millis(180)).await?;

    let mut remaining = total_amount;
    let mut deployed = 0u32;
    let drop_n = pts.len();
    let base_taps = (total_amount as usize) / drop_n;
    let extra_taps = (total_amount as usize) % drop_n;

    for (pt_idx, &(px, py)) in pts.iter().enumerate() {
        let taps_here = (base_taps + usize::from(pt_idx < extra_taps)).max(usize::from(drop_n == 1));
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
            if last_card_check.elapsed() >= Duration::from_millis(1500) {
                if dismiss_battle_card_if_present(bot).await? {
                    check_control().await?;
                    bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
                    sleep_control(Duration::from_millis(180)).await?;
                }
                *last_card_check = Instant::now();
            }
            tracing::debug!(
                "  -> {} select ({},{}) -> tap ({},{})",
                slot_name,
                slot_tap.0,
                slot_tap.1,
                jx,
                jy
            );
            bot.emulator.tap(jx, jy).await?;
            remaining -= 1;
            deployed += 1;
            sleep_control(Duration::from_millis(65)).await?;
        }
    }
    Ok(deployed)
}

/// Trim the `avoid_pt` corner end of `(start, end)` by `trim_frac` (e.g. `0.35`) when a funnel
/// hero already cleared that corner, so main troops do not split behind the funnel.
pub fn trim_edge_away_from_point(
    start: (i32, i32),
    end: (i32, i32),
    avoid_pt: (i32, i32),
    trim_frac: f32,
) -> ((i32, i32), (i32, i32)) {
    let f = trim_frac.clamp(0.0, 0.45);
    let d2_s = (start.0 - avoid_pt.0) * (start.0 - avoid_pt.0)
        + (start.1 - avoid_pt.1) * (start.1 - avoid_pt.1);
    let d2_e = (end.0 - avoid_pt.0) * (end.0 - avoid_pt.0)
        + (end.1 - avoid_pt.1) * (end.1 - avoid_pt.1);
    if d2_s <= d2_e {
        let ns = (
            (start.0 as f32 + (end.0 - start.0) as f32 * f).round() as i32,
            (start.1 as f32 + (end.1 - start.1) as f32 * f).round() as i32,
        );
        (ns, end)
    } else {
        let ne = (
            (end.0 as f32 + (start.0 - end.0) as f32 * f).round() as i32,
            (end.1 as f32 + (start.1 - end.1) as f32 * f).round() as i32,
        );
        (start, ne)
    }
}

/// Project `target` onto the outer deploy edge `(start, end)`, clamped to `[0.15, 0.85]`
/// along the segment so cleanup heroes drop on the safe green border behind surviving troops.
pub fn project_point_onto_edge(
    start: (i32, i32),
    end: (i32, i32),
    target: (i32, i32),
) -> (i32, i32) {
    let vx = (end.0 - start.0) as f32;
    let vy = (end.1 - start.1) as f32;
    let len2 = vx * vx + vy * vy;
    if len2 <= 1.0 {
        return start;
    }
    let wx = (target.0 - start.0) as f32;
    let wy = (target.1 - start.1) as f32;
    let t = ((wx * vx + wy * vy) / len2).clamp(0.15, 0.85);
    (
        (start.0 as f32 + vx * t).round() as i32,
        (start.1 as f32 + vy * t).round() as i32,
    )
}

async fn deploy_slot_along_diamond(
    bot: &mut Bot,
    slot_name: &str,
    slot_tap: (i32, i32),
    amount: u32,
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    max_points_per_edge: usize,
    funnel_avoid: Option<(Side4, (i32, i32))>,
    last_card_check: &mut Instant,
    mut dropped_heroes: Option<&mut [DroppedHero]>,
) -> Result<u32> {
    let mut last_hero_check = Instant::now();
    if amount == 0 || sides.is_empty() {
        return Ok(0);
    }

    if last_card_check.elapsed() >= Duration::from_millis(1500) {
        let _ = dismiss_battle_card_if_present(bot).await?;
        *last_card_check = Instant::now();
    }

    check_control().await?;
    bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
    sleep_control(Duration::from_millis(180)).await?;

    let mut remaining = amount;
    let mut deployed = 0u32;

    for (edge_idx, &side) in sides.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        let edges_left = sides.len() - edge_idx;
        let edge_quota = ((remaining as usize) + edges_left - 1) / edges_left;
        let (raw_start, raw_end) = edge_from_diamond(
            diamond,
            side,
            1,
            bot.attack_roi.deploy_bounds,
        );
        let (start, end) = match funnel_avoid {
            Some((avoid_side, avoid_pt)) if avoid_side == side => {
                trim_edge_away_from_point(raw_start, raw_end, avoid_pt, 0.35)
            }
            _ => (raw_start, raw_end),
        };
        let drop_n = edge_quota.min(max_points_per_edge.max(1)).max(1);
        let tap_delay_ms = if amount >= 20 { 38 } else { 65 };
        tracing::debug!("SmartFarm: edge {} {:?} -> {:?} (pts={})", side.as_str(), start, end, drop_n);
        let pts = interpolate_deploy_points(start, end, drop_n);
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
                tracing::debug!("  -> {} select ({},{}) -> tap {} ({},{})", slot_name, slot_tap.0, slot_tap.1, side.as_str(), jx, jy);
                if last_card_check.elapsed() >= Duration::from_millis(1500) {
                    if dismiss_battle_card_if_present(bot).await? {
                        check_control().await?;
                        bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
                        sleep_control(Duration::from_millis(180)).await?;
                    }
                    *last_card_check = Instant::now();
                }
                if let Some(heroes) = dropped_heroes.as_deref_mut() {
                    if last_hero_check.elapsed() >= Duration::from_millis(600) {
                        last_hero_check = Instant::now();
                        if activate_due_hero_abilities(bot, heroes, "SmartFarm Deploy").await {
                            check_control().await?;
                            bot.emulator.tap(slot_tap.0, slot_tap.1).await?;
                            sleep_control(Duration::from_millis(160)).await?;
                        }
                    }
                }
                bot.emulator.tap(jx, jy).await?;
                remaining -= 1;
                deployed += 1;
                sleep_control(Duration::from_millis(tap_delay_ms)).await?;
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
            tracing::debug!("  -> {} select ({},{}) -> tap {} ({},{})", slot_name, slot_tap.0, slot_tap.1, sides[0].as_str(), mid.0, mid.1);
            bot.emulator.tap(mid.0, mid.1).await?;
            deployed += 1;
            sleep_control(Duration::from_millis(55)).await?;
        }
    }

    Ok(deployed)
}

/// Shared 2-pass leftover troop sweep using `refresh_remaining_bar`:
/// - Pass 1: drops remaining troops along `primary_side`
/// - Pass 2: re-reads bar and drops any stragglers on safe left/right corner endpoints of `primary_side`
pub(crate) async fn sweep_leftover_troops(
    bot: &mut Bot,
    bar: &mut AttackBar,
    diamond: (i32, i32, i32, i32),
    primary_side: Side4,
    funnel_avoid: Option<(Side4, (i32, i32))>,
    last_card_check: &mut Instant,
) -> Result<u32> {
    let mut total = 0u32;
    let primary = [primary_side];

    for pass in 1u8..=2u8 {
        sleep_control(Duration::from_millis(if pass == 1 { 800 } else { 500 })).await?;
        let mut img =
            capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if dismiss_battle_card_from_image(bot, &img).await? {
            img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        }

        {
            let ocr = bot.auto_upgrade_ocr.borrow();
            crate::attack::bar::refresh_remaining_bar_with_troop_rescan(&img, bar, &ocr, &bot.attack_roi, true);
        }

        let leftover_indices: Vec<usize> = bar
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == UnitKind::Troop && s.amount > 0)
            .map(|(i, _)| i)
            .collect();
        if leftover_indices.is_empty() {
            break;
        }

        if pass == 1 {
            for idx in leftover_indices {
                let (tap_pos, qty, name) = {
                    let s = &bar.slots[idx];
                    ((s.tap_x, s.tap_y), s.amount, s.name.clone())
                };
                tracing::info!("SmartFarm: leftover pass #1 {} x{} di sisi {}", name, qty, primary_side.as_str());
                let n = deploy_slot_along_diamond(
                    bot,
                    &name,
                    tap_pos,
                    qty,
                    diamond,
                    &primary,
                    4,
                    funnel_avoid,
                    last_card_check,
                    None,
                )
                .await?;
                bar.slots[idx].amount = bar.slots[idx].amount.saturating_sub(n);
                total += n;
                sleep_control(Duration::from_millis(120)).await?;
            }
        } else {
            let safe_outward = (bot.attack_roi.tile_px / 2).max(4);
            let (p_left, p_right) = edge_from_diamond(
                diamond,
                primary_side,
                safe_outward,
                bot.attack_roi.deploy_bounds,
            );
            let safe_corners = [p_left, p_right];
            for idx in leftover_indices {
                let (tap_pos, qty, name) = {
                    let s = &bar.slots[idx];
                    ((s.tap_x, s.tap_y), s.amount, s.name.clone())
                };
                tracing::info!(
                    "SmartFarm: leftover pass #2 {} x{} ke pojok aman {} ({:?}, {:?})",
                    name,
                    qty,
                    primary_side.as_str(),
                    p_left,
                    p_right
                );
                let n = deploy_slot_at_points(
                    bot,
                    &name,
                    tap_pos,
                    &safe_corners,
                    qty,
                    last_card_check,
                )
                .await?;
                bar.slots[idx].amount = bar.slots[idx].amount.saturating_sub(n);
                total += n;
                sleep_control(Duration::from_millis(120)).await?;
            }
        }
    }

    Ok(total)
}

#[derive(Debug, Clone, Default)]
pub struct BattleEboSnapshot {
    pub damage_pct: Option<u8>,
    pub damage_raw: String,
    pub stars: u8,
    pub star_hits: [bool; 3],
    pub storage_hits: [bool; 3],
    pub storage_full: bool,
    pub storage_debug: String,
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
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = raw_sub.save(dir.join("damage_pct.png"));
        let _ = crop.save(dir.join("damage_pct_iso.png"));
    }
    if !ocr.fonts.contains_key(&roi.damage_pct_font) {
        if save_crop {
            tracing::warn!(
                "damage_pct: font '{}' belum terisi di assets/ocr_symbols/{}; nyalakan toggle OCR untuk dump glyph ke Logs/ocr_debug/",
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

fn battle_star_lit(analyzer: &ColorAnalyzer, img: &Image, p: crate::screen::PixelPoint) -> bool {
    if !p.is_calibrated() {
        return false;
    }
    let (w, h) = img.dimensions();
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let px = p.x as i32 + dx;
            let py = p.y as i32 + dy;
            if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                continue;
            }
            let (ux, uy) = (px as u32, py as u32);
            if analyzer.color_at(img, ux, uy, p.color, 45) {
                return true;
            }
            let pix = img.get_pixel(ux, uy);
            if pix[0] >= 205 && pix[1] >= 205 && pix[2] >= 205 {
                return true;
            }
        }
    }
    false
}

fn detect_battle_stars(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> u8 {
    let mut stars = 0u8;
    for (idx, &p) in roi.battle_stars.iter().enumerate() {
        if battle_star_lit(analyzer, img, p) {
            stars = (idx + 1) as u8;
        }
    }
    stars
}

fn reconcile_battle_outcome(
    last_stars: &mut u8,
    last_pct: Option<u8>,
    rh: Option<&ReturnHomeReportLoot>,
    screen_won: Option<bool>,
) -> Option<bool> {
    if let Some(rh_stars) = rh.and_then(|r| r.stars) {
        *last_stars = (*last_stars).max(rh_stars);
    }
    if last_pct == Some(100) {
        *last_stars = 3;
    } else if last_pct.is_some_and(|p| p >= 50) {
        *last_stars = (*last_stars).max(1);
    }

    let rh_won = rh.and_then(|r| {
        if r.bonus.ok || r.stars.unwrap_or(0) >= 1 {
            Some(true)
        } else {
            r.won
        }
    });

    let final_won = if *last_stars >= 1 {
        Some(true)
    } else {
        rh_won.or(screen_won).or(Some(false))
    };

    if final_won == Some(true) && *last_stars == 0 {
        *last_stars = 1;
    }
    final_won
}

fn own_has_dark_storage(analyzer: &ColorAnalyzer, img: &Image) -> bool {
    crate::village::report::VillageConfig::default()
        .has_dark
        .map(|p| p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 25))
        .unwrap_or(true)
}

fn own_storage_is_full_with_dark(
    analyzer: &ColorAnalyzer,
    img: &Image,
    roi: &AttackRoiConfig,
    known_has_dark: Option<bool>,
) -> (bool, bool) {
    let has_dark = known_has_dark.unwrap_or_else(|| own_has_dark_storage(analyzer, img));
    let mut calibrated = 0usize;
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        if idx == 2 && !has_dark {
            continue;
        }
        if !p.is_calibrated() {
            continue;
        }
        calibrated += 1;
        if !analyzer.color_at(img, p.x, p.y, p.color, 20) {
            return (false, has_dark);
        }
    }
    (calibrated > 0, has_dark)
}

fn own_storage_is_full(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> bool {
    own_storage_is_full_with_dark(analyzer, img, roi, None).0
}

fn format_own_storage_debug(
    analyzer: &ColorAnalyzer,
    img: &Image,
    roi: &AttackRoiConfig,
    has_dark: bool,
    cached_has_dark: Option<bool>,
) -> String {
    let labels = ["G", "E", "D"];
    let mut parts = Vec::with_capacity(3);
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        let hit = p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 20);
        let hex = analyzer
            .pixel_color(img, p.x, p.y)
            .map(|c| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "OOB".to_string());
        parts.push(format!("{}{}={}", labels[idx], if hit { "+" } else { "" }, hex));
    }
    let src = if cached_has_dark.is_some() { "main" } else { "battle" };
    format!("{} has_dark={}({})", parts.join(" "), has_dark, src)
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
    for (idx, &p) in roi.battle_stars.iter().enumerate() {
        if battle_star_lit(&analyzer, img, p) {
            star_hits[idx] = true;
            stars = (idx + 1) as u8;
        }
    }

    let has_dark = own_has_dark_storage(&analyzer, img);
    let labels = ["G", "E", "D"];
    let mut storage_hits = [false; 3];
    let mut debug_parts = Vec::new();
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        let hit = p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 20);
        storage_hits[idx] = hit;
        let hex = analyzer
            .pixel_color(img, p.x, p.y)
            .map(|c| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "OOB".to_string());
        debug_parts.push(format!("{}{}={}", labels[idx], if hit { "+" } else { "" }, hex));
    }
    let storage_full = own_storage_is_full(&analyzer, img, roi);
    let storage_debug = format!("{} has_dark={}", debug_parts.join(" "), has_dark);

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
        let dir = xbemod_common::logs_path("attack_crops");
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
        storage_debug,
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
    let heroes: Vec<DroppedHero> = dropped_hero_taps
        .iter()
        .map(|(name, x, y)| DroppedHero {
            name: name.clone(),
            tap_x: *x,
            tap_y: *y,
            dropped_at: started,
            activated: false,
        })
        .collect();
    monitor_battle_with_spells(bot, bar, target_loot, heroes, started, started, None).await
}

/// Shared battle monitoring loop with optional SmartFarm mid-battle spell deployment.
pub(crate) async fn monitor_battle_with_spells(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    mut dropped_heroes: Vec<DroppedHero>,
    started: Instant,
    deploy_started: Instant,
    mut spell_ctx: Option<SpellBattleContext>,
) -> Result<BattleMonitorOutcome> {
    let analyzer = ColorAnalyzer::new();
    let max_battle = Duration::from_secs(bot.attack_roi.max_battle_secs);
    let mut ebo = bot.config.attack.end_battle.clone();
    if ebo.stop_when_storage_full
        && crate::clan_games::is_cg_runtime_active(bot)
        && bot.cg_active_mv_challenge
    {
        ebo.stop_when_storage_full = false;
        tracing::info!(
            "Battle EBO: Clan Games MV challenge active -> ignoring stop_when_storage_full"
        );
    }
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
    let mut event_rescan_at: Option<Instant> =
        take_recent_battle_card_dismissal(Duration::from_secs(45))
            .map(|ts| ts + Duration::from_millis(7500));
    if event_rescan_at.is_some() {
        tracing::info!(
            "Battle monitor: BattleCardChoice ditutup saat deploy, jadwal scan event troop dalam 7.5s..."
        );
    }
    let mut hero_sync_at: Option<Instant> =
        event_rescan_at.map(|_| Instant::now() + Duration::from_millis(1200));

    loop {
        check_control().await?;
        let elapsed = started.elapsed();

        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen_in_context(&analyzer, &img, &bot.screen_cfg, ScreenContext::Attack);

        match step {
            ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose => {
                tracing::info!("Battle selesai ({:?} terdeteksi)", step);
                let is_victory_screen = step == ScreenStep::ReturnHome;
                let any_rh_roi = bot.attack_roi.gain_gold.2 > 0
                    || bot.attack_roi.gain_elixir.2 > 0
                    || bot.attack_roi.win_bonus_gold.2 > 0
                    || bot.attack_roi.win_bonus_elixir.2 > 0;
                let mut rh_opt: Option<ReturnHomeReportLoot> = None;
                if any_rh_roi || is_victory_screen {
                    tracing::info!("ReturnHome terdeteksi ({:?}), tunggu 6s untuk baca loot...", step);
                    sleep_control(Duration::from_secs(6)).await?;
                    let settled = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await.unwrap_or(img);
                    let dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    let rh = read_return_home_loot(&settled, &ocr, &bot.attack_roi, is_victory_screen, dbg);
                    tracing::info!(
                        "ReturnHome OCR: gain={}/{}/{} bonus={}/{}/{} stars={:?} won={:?}",
                        rh.gain.gold, rh.gain.elixir, rh.gain.dark,
                        rh.bonus.gold, rh.bonus.elixir, rh.bonus.dark,
                        rh.stars, rh.won
                    );
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    rh_opt = Some(rh);
                    drop(ocr);
                    bot.save_pending_attack_screenshot(&settled);
                } else {
                    bot.save_pending_attack_screenshot(&img);
                }
                won = reconcile_battle_outcome(&mut last_stars, last_pct, rh_opt.as_ref(), Some(is_victory_screen));
                end_reason = if won == Some(true) { "Victory".to_string() } else { "Defeat".to_string() };
                dismiss_screen_step(&*bot.emulator, step, &bot.screen_cfg).await?;
                break;
            }
            ScreenStep::MainScreen => {
                tracing::info!("Sudah kembali di MainScreen");
                won = if last_stars >= 1 || last_pct.is_some_and(|p| p >= 50) {
                    reconcile_battle_outcome(&mut last_stars, last_pct, None, Some(true))
                } else {
                    None
                };
                end_reason = "MainScreen".to_string();
                break;
            }
            ScreenStep::BattleCardChoice => {
                let is_victory_card =
                    is_battle_card_victory_variant(&analyzer, &img, &bot.screen_cfg);
                if dismiss_battle_card_from_image(bot, &img).await? {
                    let _ = take_recent_battle_card_dismissal(Duration::from_secs(45));
                    if is_victory_card {
                        event_rescan_at = None;
                        tracing::info!(
                            "Battle monitor: BattleCardChoice (victory) selesai, tunggu battle berakhir..."
                        );
                    } else {
                        event_rescan_at = Some(Instant::now() + Duration::from_millis(7500));
                        hero_sync_at = Some(Instant::now() + Duration::from_millis(1200));
                        tracing::info!(
                            "Battle monitor: BattleCardChoice ditutup, jadwal scan event troop dalam 7.5s (non-blocking)..."
                        );
                    }
                    last_loot_change = Instant::now();
                    last_pct_change = Instant::now();
                    continue;
                }
            }
            ScreenStep::AttackPage => {
                if let Some(due_sync) = hero_sync_at {
                    let any_hero_due = dropped_heroes.iter().any(|h| {
                        let d = Duration::from_secs(
                            bot.config.attack.hero_delays.delay_for(&h.name, bot.config.attack.hero_ability_delay_secs),
                        );
                        !h.activated && h.dropped_at.elapsed() >= d
                    });
                    if Instant::now() >= due_sync || any_hero_due {
                        hero_sync_at = None;
                        sync_hero_positions(&img, bar, &bot.attack_roi, &bot.attack_assets);
                        for dh in dropped_heroes.iter_mut() {
                            if let Some(slot) = bar
                                .slots
                                .iter()
                                .find(|s| s.kind == UnitKind::Hero && s.name.eq_ignore_ascii_case(&dh.name))
                            {
                                dh.tap_x = slot.tap_x;
                                dh.tap_y = slot.tap_y;
                            }
                        }
                    }
                }
                activate_due_hero_abilities(bot, &mut dropped_heroes, "Battle").await;

                if let Some(due) = event_rescan_at {
                    if Instant::now() >= due {
                        event_rescan_at = None;
                        tracing::info!("Battle monitor: 7.5s berlalu, scan ulang attack bar untuk event grant...");
                        let deployed_evt = scan_and_deploy_event_grants(
                            bot,
                            bar,
                            &img,
                            spell_ctx.as_ref(),
                            &mut dropped_heroes,
                        )
                        .await?;
                        if deployed_evt > 0 {
                            tracing::info!(
                                "Battle monitor: {} unit event bonus ter-deploy, reset timer EBO.",
                                deployed_evt
                            );
                            last_loot_change = Instant::now();
                            last_pct_change = Instant::now();
                        }
                    }
                }

                let (rem_units, cur_loot, cur_pct) = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
            crate::attack::bar::refresh_remaining_bar_with_troop_rescan(&img, bar, &ocr, &bot.attack_roi, true);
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
                let (storage_full_now, used_has_dark) = if ebo.stop_when_storage_full {
                    own_storage_is_full_with_dark(
                        &analyzer,
                        &img,
                        &bot.attack_roi,
                        bot.has_dark_storage,
                    )
                } else {
                    (false, false)
                };
                let pct_str = cur_pct
                    .map(|p| format!("{}%", p))
                    .unwrap_or_else(|| "-".to_string());
                let full_str = if ebo.stop_when_storage_full {
                    format!(" [FULL={}]", storage_full_now)
                } else {
                    String::new()
                };
                tracing::info!(
                    "EBO ({}): [G] {} [E] {} [DE] {} [%] {} [★] {} (unit={}){}",
                    exit_str,
                    cur_loot.gold,
                    cur_loot.elixir,
                    cur_loot.dark,
                    pct_str,
                    stars,
                    rem_units,
                    full_str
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
                    end_reason = "Loot0".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                    break;
                }
                if ebo.stop_on_one_star && stars >= 1 {
                    tracing::info!("Battle EBO: 1 Star tercapai -> End Battle");
                    end_reason = "1Star".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), Some(true));
                    break;
                }
                if ebo.stop_on_two_stars && stars >= 2 {
                    tracing::info!("Battle EBO: 2 Stars tercapai -> End Battle");
                    end_reason = "2Stars".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), Some(true));
                    break;
                }
                if let Some(p) = cur_pct {
                    if ebo.stop_on_pct_above && p >= ebo.pct_above_min {
                        tracing::info!(
                            "Battle EBO: destruction {}% >= {}% -> End Battle",
                            p,
                            ebo.pct_above_min
                        );
                        end_reason = format!("Pct>={}", p);
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                        gain_loot = rh.gain;
                        bonus_loot = rh.bonus;
                        won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                        break;
                    }
                    if ebo.stop_on_pct_no_change
                        && event_rescan_at.is_none()
                        && last_pct_change.elapsed() >= Duration::from_secs(ebo.pct_no_change_secs.max(3))
                    {
                        tracing::info!(
                            "Battle EBO: destruction {}% tidak berubah {}s -> End Battle",
                            p,
                            ebo.pct_no_change_secs
                        );
                        end_reason = format!("PctStall{}s", ebo.pct_no_change_secs);
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                        gain_loot = rh.gain;
                        bonus_loot = rh.bonus;
                        won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                        break;
                    }
                }
                if storage_full_now {
                    let dbg = format_own_storage_debug(
                        &analyzer,
                        &img,
                        &bot.attack_roi,
                        used_has_dark,
                        bot.has_dark_storage,
                    );
                    tracing::info!("Battle EBO: storage penuh -> End Battle ({})", dbg);
                    end_reason = "Full".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                    break;
                }
                if let Some(ref mut sctx) = spell_ctx {
                    let _ = step_mid_battle_spells(
                        bot,
                        bar,
                        &img,
                        sctx,
                        deploy_started.elapsed(),
                        last_stars,
                        cur_pct,
                        last_loot_change.elapsed(),
                    )
                    .await;
                }

                if ebo.stop_on_no_loot_change
                    && event_rescan_at.is_none()
                    && last_loot_change.elapsed() >= Duration::from_secs(ebo.no_loot_change_secs.max(3))
                {
                    tracing::info!(
                        "Battle EBO: loot tidak berubah selama {}s (sisa {}/{}/{}) -> End Battle",
                        ebo.no_loot_change_secs,
                        cur_loot.gold,
                        cur_loot.elixir,
                        cur_loot.dark
                    );
                    end_reason = format!("NoChg{}s", ebo.no_loot_change_secs);
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                    break;
                }
            }
            other => {
                tracing::debug!("Battle monitor: screen={:?}", other);
            }
        }

        if elapsed >= max_battle {
            tracing::warn!("Battle timeout {}s; keluar ke desa", max_battle.as_secs());
            end_reason = "Timeout".to_string();
            let rh = end_battle_and_return_home_with_report(bot).await?;
            gain_loot = rh.gain;
            bonus_loot = rh.bonus;
            won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
            break;
        }

        let loop_sleep = if spell_ctx.is_some() && has_mid_battle_spell(bar) {
            Duration::from_millis(1000)
        } else {
            Duration::from_secs(2)
        };
        sleep_control(loop_sleep).await?;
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

fn is_funnel_hero(name: &str) -> bool {
    matches!(
        canonical_unit_stem(name).to_ascii_lowercase().as_str(),
        "king" | "barbarianking" | "queen" | "archerqueen"
    )
}

fn is_solo_hero(name: &str) -> bool {
    matches!(
        canonical_unit_stem(name).to_ascii_lowercase().as_str(),
        "duke" | "dragonduke"
    )
}

fn is_cleanup_hero(name: &str) -> bool {
    matches!(
        canonical_unit_stem(name).to_ascii_lowercase().as_str(),
        "champion" | "royalchampion"
    )
}

fn is_air_siege(name: &str) -> bool {
    matches!(
        canonical_unit_stem(name).to_ascii_lowercase().as_str(),
        "battleb" | "battleblimp" | "stones" | "stoneslammer" | "skyw"
    )
}

async fn activate_due_hero_abilities(bot: &Bot, dropped_heroes: &mut [DroppedHero], phase: &str) -> bool {
    let mut any = false;
    for hero in dropped_heroes {
        let hero_delay = Duration::from_secs(
            bot.config.attack.hero_delays.delay_for(&hero.name, bot.config.attack.hero_ability_delay_secs),
        );
        if !hero.activated && hero.dropped_at.elapsed() >= hero_delay {
            tracing::info!("{}: aktivasi ability Hero {} ({}s sejak turun)", phase, hero.name, hero.dropped_at.elapsed().as_secs());
            let _ = tap(&*bot.emulator, hero.tap_x, hero.tap_y).await;
            hero.activated = true;
            any = true;
        }
    }
    any
}

/// Right-hand outer corner point on `side` edge for King/Queen funneling (6% inset from vertex).
pub fn funnel_corner_point(diamond: (i32, i32, i32, i32), side: Side4, bounds: (i32, i32, i32, i32)) -> (i32, i32) {
    let (s, e) = edge_from_diamond(diamond, side, 1, bounds);
    let (right_pt, other_pt) = if e.0 >= s.0 { (e, s) } else { (s, e) };
    let x = (right_pt.0 as f32 + (other_pt.0 - right_pt.0) as f32 * 0.06).round() as i32;
    let y = (right_pt.1 as f32 + (other_pt.1 - right_pt.1) as f32 * 0.06).round() as i32;
    (x.clamp(bounds.0, bounds.1), y.clamp(bounds.2, bounds.3))
}

/// Outer corner on `sides[0]` away from `sides[1]` when attacking 2 adjacent sides (6% inset from vertex).
pub fn funnel_corner_point_for_sides(diamond: (i32, i32, i32, i32), sides: &[Side4], bounds: (i32, i32, i32, i32)) -> (i32, i32) {
    let primary = sides.first().copied().unwrap_or(Side4::TopLeft);
    if sides.len() < 2 { return funnel_corner_point(diamond, primary, bounds); }
    let (s, e) = edge_from_diamond(diamond, primary, 1, bounds);
    let (s2, e2) = edge_from_diamond(diamond, sides[1], 1, bounds);
    let m2 = ((s2.0 + e2.0) / 2, (s2.1 + e2.1) / 2);
    let d2_s = (s.0 - m2.0) * (s.0 - m2.0) + (s.1 - m2.1) * (s.1 - m2.1);
    let d2_e = (e.0 - m2.0) * (e.0 - m2.0) + (e.1 - m2.1) * (e.1 - m2.1);
    let (outer_pt, other_pt) = if d2_s >= d2_e { (s, e) } else { (e, s) };
    let x = (outer_pt.0 as f32 + (other_pt.0 - outer_pt.0) as f32 * 0.06).round() as i32;
    let y = (outer_pt.1 as f32 + (other_pt.1 - outer_pt.1) as f32 * 0.06).round() as i32;
    (x.clamp(bounds.0, bounds.1), y.clamp(bounds.2, bounds.3))
}

/// Choose an untouched corner on another side for solo flank hero (`Duke`).
pub fn solo_flank_point(
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
) -> (Side4, (i32, i32)) {
    let ring = [
        Side4::TopLeft,
        Side4::TopRight,
        Side4::BottomRight,
        Side4::BottomLeft,
    ];
    let primary = sides.first().copied().unwrap_or(Side4::TopLeft);
    let p_idx = ring.iter().position(|&s| s == primary).unwrap_or(0);
    // Prefer an adjacent side not already in `sides`, otherwise opposite corner
    let candidates = [
        ring[(p_idx + 3) % 4],
        ring[(p_idx + 1) % 4],
        ring[(p_idx + 2) % 4],
    ];
    let solo_side = candidates
        .iter()
        .copied()
        .find(|c| !sides.contains(c))
        .unwrap_or(candidates[0]);
    let (s, e) = edge_from_diamond(diamond, solo_side, 1, bounds);
    let pt = (
        (s.0 as f32 + (e.0 - s.0) as f32 * 0.25).round() as i32,
        (s.1 as f32 + (e.1 - s.1) as f32 * 0.25).round() as i32,
    );
    (solo_side, (pt.0.clamp(bounds.0, bounds.1), pt.1.clamp(bounds.2, bounds.3)))
}

/// Tactical variants of the SmartFarm flow.
///
/// `Default` preserves the original SmartFarm behaviour;
/// [`SmartFarmOptions::anger_roots`] is the "Angry Roots" strategy: a single attack side,
/// all Earthquake spells pre-cast on the detected enemy Town Hall, and the Bat spell
/// cast LAST on the Town Hall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartFarmOptions {
    /// Use only the plan's primary attack side (instead of up to 2 adjacent sides).
    pub single_side: bool,
    /// Pre-cast every available Earthquake spell over the detected enemy Town Hall.
    pub quake_on_th: bool,
    /// Cast the Bat spell last (after the cleanup hero), on the enemy Town Hall.
    pub bat_last_on_th: bool,
    /// Label reported in `AttackSummary::strategy` (also used in logs).
    pub label: &'static str,
}

impl Default for SmartFarmOptions {
    fn default() -> Self {
        Self {
            single_side: false,
            quake_on_th: false,
            bat_last_on_th: false,
            label: "SmartFarm",
        }
    }
}

impl SmartFarmOptions {
    /// The "Angry Roots" strategy (single side + TH quakes + final TH Bat spell).
    pub const fn anger_roots() -> Self {
        Self {
            single_side: true,
            quake_on_th: true,
            bat_last_on_th: true,
            label: "AngryRoots",
        }
    }
}

/// (Angry Roots) Pre-cast ALL available Earthquake spells centered on the detected enemy
/// Town Hall, spread along the primary side direction so the AoE doesn't overlap.
/// Falls back to the standard `deploy_pre_troop_spells` behaviour when quakes or the
/// Town Hall are missing.
async fn deploy_th_quakes(
    bot: &Bot,
    bar: &mut AttackBar,
    enemy_th: Option<&ThMatch>,
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    img: &Image,
) -> Result<u32> {
    let bounds = bot.attack_roi.deploy_bounds;
    let eq_idx = match find_spell_slot_idx(bar, SpellKind::Earthquake) {
        Some(i) if bar.slots[i].amount > 0 => i,
        _ => return deploy_pre_troop_spells(bot, bar, img, diamond, sides).await,
    };
    let eq_amt = bar.slots[eq_idx].amount;
    let Some(th) = enemy_th else {
        return deploy_pre_troop_spells(bot, bar, img, diamond, sides).await;
    };

    let side = sides[0];
    let (es, ee) = edge_from_diamond(diamond, side, 1, bounds);
    let dx = (ee.0 - es.0) as f32;
    let dy = (ee.1 - es.1) as f32;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let (ux, uy) = (dx / len, dy / len);
    const SPACING: f32 = 42.0;
    let mid = eq_amt as f32 / 2.0 - 0.5;

    let (tap_x, tap_y) = {
        let s = &bar.slots[eq_idx];
        (s.tap_x, s.tap_y)
    };
    check_control().await?;
    bot.emulator.tap(tap_x, tap_y).await?;
    sleep_control(Duration::from_millis(160)).await?;

    let mut deployed = 0u32;
    for i in 0..eq_amt {
        let off = i as f32 - mid;
        let target = (
            (th.center.0 as f32 + ux * SPACING * off) as i32,
            (th.center.1 as f32 + uy * SPACING * off) as i32,
        );
        let target = (
            target.0.clamp(bounds.0, bounds.1),
            target.1.clamp(bounds.2, bounds.3),
        );
        tracing::info!(
            "AngryRoots: Quake on TH{} ({}/{}) at ({},{}) conf={:.2}",
            th.level,
            i + 1,
            eq_amt,
            target.0,
            target.1,
            th.confidence
        );
        check_control().await?;
        bot.emulator.tap(target.0, target.1).await?;
        bar.slots[eq_idx].amount = bar.slots[eq_idx].amount.saturating_sub(1);
        deployed += 1;
        sleep_control(Duration::from_millis(120)).await?;
    }
    Ok(deployed)
}

/// (Angry Roots) Cast a Bat spell LAST: on the detected enemy Town Hall, falling back to
/// the densest live troop cluster, then to the diamond center.
async fn deploy_bat_last_on_th(
    bot: &mut Bot,
    bar: &mut AttackBar,
    enemy_th: Option<&ThMatch>,
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
    spell_ctx: &mut SpellBattleContext,
) -> Result<()> {
    let Some((b_idx, _)) = bar.slots.iter().enumerate().find(|(_, s)| {
        s.kind == UnitKind::Spell
            && s.amount > 0
            && s.name.to_ascii_lowercase().starts_with("bat")
    }) else {
        return Ok(());
    };

    let target = if let Some(th) = enemy_th {
        tracing::info!(
            "AngryRoots: BatSpell last on TH{} ({},{}) conf={:.2}",
            th.level,
            th.center.0,
            th.center.1,
            th.confidence
        );
        (
            th.center.0.clamp(bounds.0, bounds.1),
            th.center.1.clamp(bounds.2, bounds.3),
        )
    } else {
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await.ok();
        let hits = img
            .as_ref()
            .map(|i| detect_troop_health_bars(i, diamond, bounds))
            .unwrap_or_default();
        if let Some(cl) = find_best_troop_cluster(&hits, &spell_ctx.used_points, SpellGroup::Zap, 1, bounds) {
            tracing::info!(
                "AngryRoots: TH not detected; BatSpell on troop cluster ({},{})",
                cl.x,
                cl.y
            );
            (cl.x, cl.y)
        } else {
            let c = diamond_center(diamond);
            tracing::info!(
                "AngryRoots: BatSpell fallback at diamond center ({},{})",
                c.0,
                c.1
            );
            c
        }
    };

    let (tap_x, tap_y, name) = {
        let s = &bar.slots[b_idx];
        (s.tap_x, s.tap_y, s.name.clone())
    };
    check_control().await?;
    bot.emulator.tap(tap_x, tap_y).await?;
    sleep_control(Duration::from_millis(160)).await?;
    check_control().await?;
    bot.emulator.tap(target.0, target.1).await?;
    sleep_control(Duration::from_millis(120)).await?;
    bar.slots[b_idx].amount = bar.slots[b_idx].amount.saturating_sub(1);
    let now = Instant::now();
    spell_ctx.used_points.push((target.0, target.1, SpellGroup::Zap));
    spell_ctx.last_cast = Some(now);
    tracing::info!("AngryRoots: {name} cast at ({},{})", target.0, target.1);
    Ok(())
}

/// Execute SmartFarm on `AttackPage`, deploy tactical funnel/main/solo/cleanup waves
/// along diamond sides, sweep leftovers (2 passes), monitor battle, and return home cleanly.
pub async fn run_smart_farm(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    run_smart_farm_opts(bot, bar, target_loot, SmartFarmOptions::default()).await
}

/// SmartFarm tactical flow with selectable [`SmartFarmOptions`] variants.
pub(crate) async fn run_smart_farm_opts(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    opts: SmartFarmOptions,
) -> Result<AttackSummary> {
    let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let initial_img =
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let plan = plan_smart_farm_sides(&initial_img, &bot.attack_roi);
    let sides = if opts.single_side {
        vec![plan.sides[0]]
    } else {
        plan.sides.clone()
    };
    let primary_side = sides[0];
    let diamond = expand_diamond_tiles(plan.raw_diamond, 1.5);
    let bounds = bot.attack_roi.deploy_bounds;
    let initial_troops = bar.total_troops();
    let army_style = detect_army_style(bar);

    let funnel_pt = funnel_corner_point_for_sides(diamond, &sides, bounds);
    let (duke_side, duke_pt) = solo_flank_point(diamond, &sides, bounds);

    if save_debug {
        let mut extra = Vec::new();
        if bar.slots.iter().any(|s| s.kind == UnitKind::Hero && is_funnel_hero(&s.name) && s.amount > 0) {
            extra.push((funnel_pt, (255, 215, 0, 255)));
        }
        if bar.slots.iter().any(|s| s.kind == UnitKind::Hero && is_solo_hero(&s.name) && s.amount > 0) {
            extra.push((duke_pt, (0, 200, 255, 255)));
        }
        save_smartfarm_debug_overlay(&initial_img, &plan, diamond, bounds, &extra);
    }

    // Battle clock (`started`) begins at the VERY FIRST tap/drop (not before village scan).
    let mut started: Option<Instant> = None;
    let mut deploy_started: Option<Instant> = None;
    let mut units_deployed = 0u32;
    let mut dropped_heroes: Vec<DroppedHero> = Vec::new();
    let mut last_card_check = Instant::now() - Duration::from_secs(10);

    // 0. Pre-deploy spells (Earthquake wall-break / optional AirDef Lightning)
    let pre_spells = if opts.quake_on_th && army_style != ArmyStyle::Air {
        deploy_th_quakes(bot, bar, plan.enemy_th.as_ref(), diamond, &sides, &initial_img).await?
    } else {
        deploy_pre_troop_spells(bot, bar, &initial_img, diamond, &sides).await?
    };
    if pre_spells > 0 {
        started.get_or_insert_with(Instant::now);
        units_deployed += pre_spells;
    }

    // Classify heroes & sieges for tactical deployment
    let has_normal_troops = bar.slots.iter().any(|s| s.kind == UnitKind::Troop && s.amount > 0);
    let hero_slots: Vec<(usize, String, (i32, i32))> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == UnitKind::Hero && s.amount > 0)
        .map(|(i, s)| (i, s.name.clone(), (s.tap_x, s.tap_y)))
        .collect();

    let enemy_th_pos = plan.enemy_th.as_ref().map(|t| (t.level, t.center.0, t.center.1));
    let mut spell_ctx = SpellBattleContext::new(diamond, &sides, initial_troops)
        .with_enemy_th(enemy_th_pos)
        .with_army_style(army_style)
        .with_initial_scan(&initial_img);

    // 1. Funnel Heroes: King (front) + Queen (right behind at corner) at primary corner,
    //    plus Ground Siege when army is Air (mismatched Siege funnels with King/Queen)
    let mut funnel_heroes: Vec<(usize, String, (i32, i32))> = hero_slots
        .iter()
        .filter(|(_, n, _)| is_funnel_hero(n))
        .cloned()
        .collect();
    // Ensure King drops before Queen even when slot template is named King_2 / King+
    funnel_heroes.sort_by_key(|(_, n, _)| {
        if canonical_unit_stem(n).eq_ignore_ascii_case("king") {
            0u8
        } else {
            1u8
        }
    });

    let mut funnel_deployed = false;
    for (f_idx, (idx, name, tap_pos)) in funnel_heroes.into_iter().enumerate() {
        let pt = if f_idx == 0 {
            funnel_pt
        } else {
            let (s, e) = edge_from_diamond(diamond, primary_side, 1, bounds);
            let mid = ((s.0 + e.0) / 2, (s.1 + e.1) / 2);
            (
                ((funnel_pt.0 * 7 + mid.0) / 8).clamp(bounds.0, bounds.1),
                ((funnel_pt.1 * 7 + mid.1) / 8).clamp(bounds.2, bounds.3),
            )
        };
        tracing::info!(
            "SmartFarm Funnel: deploy Hero {} di pojok {} ({},{})",
            name,
            primary_side.as_str(),
            pt.0,
            pt.1
        );
        let n = deploy_slot_at_points(bot, &name, tap_pos, &[pt], 1, &mut last_card_check).await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            bar.slots[idx].amount = 0;
            units_deployed += n;
            funnel_deployed = true;
            dropped_heroes.push(DroppedHero {
                name,
                tap_x: tap_pos.0,
                tap_y: tap_pos.1,
                dropped_at: now,
                activated: false,
            });
            sleep_control(Duration::from_millis(320)).await?;
        }
    }

    // Mismatched Siege (e.g. Air army + Ground Siege) joins King/Queen funnel
    let mut siege_with_funnel_done = false;
    if funnel_deployed && army_style == ArmyStyle::Air {
        let ground_siege_indices: Vec<usize> = bar
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == UnitKind::Siege && s.amount > 0 && !is_air_siege(&s.name))
            .map(|(i, _)| i)
            .collect();
        for idx in ground_siege_indices {
            let (tap_pos, name) = {
                let s = &bar.slots[idx];
                ((s.tap_x, s.tap_y), s.name.clone())
            };
            tracing::info!(
                "SmartFarm Funnel: deploy Siege darat {} ikut King/Queen di ({},{})",
                name,
                funnel_pt.0,
                funnel_pt.1
            );
            let n = deploy_slot_at_points(bot, &name, tap_pos, &[funnel_pt], 1, &mut last_card_check).await?;
            if n > 0 {
                started.get_or_insert_with(Instant::now);
                bar.slots[idx].amount = 0;
                units_deployed += n;
                siege_with_funnel_done = true;
            }
        }
    }

    // Only avoid the funnel corner with main troops when King/Queen actually deployed there
    let funnel_avoid = if funnel_deployed {
        Some((primary_side, funnel_pt))
    } else {
        None
    };

    if funnel_deployed && has_normal_troops {
        let has_core_push = bar.slots.iter().any(|s| {
            s.kind == UnitKind::Troop
                && s.amount > 0
                && troop_deploy_priority(&s.name).0 == 3
        });
        let funnel_wait_secs: u64 = if has_core_push { 10 } else { 5 };
        tracing::info!(
            "SmartFarm Funnel: tunggu {}s agar King/Queen bersihkan pojok {} sebelum main troop...",
            funnel_wait_secs,
            primary_side.as_str()
        );
        let wait_start = Instant::now();
        while wait_start.elapsed() < Duration::from_secs(funnel_wait_secs) {
            check_control().await?;
            activate_due_hero_abilities(bot, &mut dropped_heroes, "SmartFarm Funnel").await;
            sleep_control(Duration::from_millis(500)).await?;
        }
    }

    // 2. Main normal troops in tactical tank-first order (skipping King/Queen cleared corner if funnelled)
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
            "SmartFarm: deploy {} x{} (tier {}) di {} sisi{}",
            name,
            qty,
            tier,
            sides.len(),
            if funnel_avoid.is_some() { " (skip pojok funnel)" } else { "" }
        );
        let n = deploy_slot_along_diamond(
            bot,
            &name,
            tap_pos,
            qty,
            diamond,
            &sides,
            pts_per_edge,
            funnel_avoid,
            &mut last_card_check,
            Some(&mut dropped_heroes),
        )
        .await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            deploy_started.get_or_insert(now);
            bar.slots[idx].amount = bar.slots[idx].amount.saturating_sub(n);
        }
        units_deployed += n;
        activate_due_hero_abilities(bot, &mut dropped_heroes, "SmartFarm Deploy").await;
        sleep_control(Duration::from_millis(140)).await?;
    }

    // 2b. Deploy Clan Castle / matching Siege with main troops on primary side
    let primary_arr = [primary_side];
    let cc_indices: Vec<usize> = bar
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.kind, UnitKind::ClanCastle | UnitKind::Siege) && s.amount > 0)
        .map(|(i, _)| i)
        .collect();
    for idx in cc_indices {
        let (tap_pos, name, kind) = {
            let s = &bar.slots[idx];
            ((s.tap_x, s.tap_y), s.name.clone(), s.kind)
        };
        let cc_target_sides: Vec<Side4> = if kind == UnitKind::Siege
            && army_style == ArmyStyle::Air
            && !is_air_siege(&name)
            && !siege_with_funnel_done
        {
            tracing::info!("SmartFarm: deploy Siege darat {} di pojok {}", name, primary_side.as_str());
            let n = deploy_slot_at_points(bot, &name, tap_pos, &[funnel_pt], 1, &mut last_card_check).await?;
            if n > 0 {
                let now = Instant::now();
                started.get_or_insert(now);
                deploy_started.get_or_insert(now);
                bar.slots[idx].amount = 0;
                units_deployed += n;
            }
            continue;
        } else {
            primary_arr.to_vec()
        };
        tracing::info!("SmartFarm: deploy {} bareng troop di sisi {}", name, cc_target_sides[0].as_str());
        let n = deploy_slot_along_diamond(
            bot,
            &name,
            tap_pos,
            1,
            diamond,
            &cc_target_sides,
            1,
            funnel_avoid,
            &mut last_card_check,
            Some(&mut dropped_heroes),
        )
        .await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            deploy_started.get_or_insert(now);
            bar.slots[idx].amount = 0;
            units_deployed += n;
        }
    }

    // 2c. Core / Support Heroes (Warden, MinionP, etc.) enter WITH main troops
    let support_heroes: Vec<(usize, String, (i32, i32))> = hero_slots
        .iter()
        .filter(|(_, n, _)| !is_funnel_hero(n) && !is_solo_hero(n) && !is_cleanup_hero(n))
        .cloned()
        .collect();
    for (k, (idx, name, tap_pos)) in support_heroes.into_iter().enumerate() {
        let hero_side = [sides[k % sides.len()]];
        tracing::info!("SmartFarm: deploy Hero {} bareng troop di sisi {}", name, hero_side[0].as_str());
        let n = deploy_slot_along_diamond(
            bot,
            &name,
            tap_pos,
            1,
            diamond,
            &hero_side,
            1,
            funnel_avoid,
            &mut last_card_check,
            Some(&mut dropped_heroes),
        )
        .await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            deploy_started.get_or_insert(now);
            bar.slots[idx].amount = 0;
            units_deployed += n;
            dropped_heroes.push(DroppedHero {
                name,
                tap_x: tap_pos.0,
                tap_y: tap_pos.1,
                dropped_at: now,
                activated: false,
            });
        }
    }

    // 3. Solo Flank Hero (Duke) on untouched corner
    for (idx, name, tap_pos) in hero_slots.iter().filter(|(_, n, _)| is_solo_hero(n)).cloned() {
        tracing::info!(
            "SmartFarm Solo: deploy Hero {} di sisi {} ({},{})",
            name,
            duke_side.as_str(),
            duke_pt.0,
            duke_pt.1
        );
        let n = deploy_slot_at_points(bot, &name, tap_pos, &[duke_pt], 1, &mut last_card_check).await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            deploy_started.get_or_insert(now);
            bar.slots[idx].amount = 0;
            units_deployed += n;
            dropped_heroes.push(DroppedHero {
                name,
                tap_x: tap_pos.0,
                tap_y: tap_pos.1,
                dropped_at: now,
                activated: false,
            });
        }
    }

    activate_due_hero_abilities(bot, &mut dropped_heroes, "SmartFarm Deploy").await;

    // Early mid-battle spell check right after main wave finishes if deploy took >= 4s
    if let Some(ds) = deploy_started {
        if ds.elapsed() >= Duration::from_secs(4) {
            if let Ok(mid_img) = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                let _ = step_mid_battle_spells(
                    bot,
                    bar,
                    &mid_img,
                    &mut spell_ctx,
                    ds.elapsed(),
                    0,
                    None,
                    Duration::ZERO,
                )
                .await;
            }
        }
    }

    // 4. Shared 2-pass leftover sweep (pass 1 primary side, pass 2 safe corner points)
    units_deployed += sweep_leftover_troops(bot, bar, diamond, primary_side, funnel_avoid, &mut last_card_check).await?;
    activate_due_hero_abilities(bot, &mut dropped_heroes, "SmartFarm Leftover").await;

    // 5. Cleanup Hero (Champion) deployed LAST behind surviving troops
    for (idx, name, tap_pos) in hero_slots.iter().filter(|(_, n, _)| is_cleanup_hero(n)).cloned() {
        let rc_pt = {
            let snap = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await;
            if let Ok(ref simg) = snap {
                if let Some(ds) = deploy_started {
                    if ds.elapsed() >= Duration::from_secs(4) {
                        let _ = step_mid_battle_spells(
                            bot,
                            bar,
                            simg,
                            &mut spell_ctx,
                            ds.elapsed(),
                            0,
                            None,
                            Duration::ZERO,
                        )
                        .await;
                    }
                }
                let hits = detect_troop_health_bars(simg, diamond, bounds);
                let (es, ee) = edge_from_diamond(diamond, primary_side, 1, bounds);
                let edge_mid = ((es.0 + ee.0) / 2, (es.1 + ee.1) / 2);
                if let Some(nearest) = hits.iter().min_by_key(|h| {
                    let dx = h.x - edge_mid.0;
                    let dy = h.y - edge_mid.1;
                    dx * dx + dy * dy
                }) {
                    let projected = project_point_onto_edge(es, ee, (nearest.x, nearest.y));
                    (
                        projected.0.clamp(bounds.0, bounds.1),
                        projected.1.clamp(bounds.2, bounds.3),
                    )
                } else {
                    edge_mid
                }
            } else {
                let (es, ee) = edge_from_diamond(diamond, primary_side, 1, bounds);
                ((es.0 + ee.0) / 2, (es.1 + ee.1) / 2)
            }
        };
        tracing::info!(
            "SmartFarm Cleanup: deploy Hero {} paling belakang di sisi {} ({},{})",
            name,
            primary_side.as_str(),
            rc_pt.0,
            rc_pt.1
        );
        let n = deploy_slot_at_points(bot, &name, tap_pos, &[rc_pt], 1, &mut last_card_check).await?;
        if n > 0 {
            let now = Instant::now();
            started.get_or_insert(now);
            deploy_started.get_or_insert(now);
            bar.slots[idx].amount = 0;
            units_deployed += n;
            dropped_heroes.push(DroppedHero {
                name,
                tap_x: tap_pos.0,
                tap_y: tap_pos.1,
                dropped_at: now,
                activated: false,
            });
        }
    }

    // 5b. (Angry Roots) Bat spell LAST: on the enemy Town Hall, or the live troop cluster
    if opts.bat_last_on_th {
        deploy_bat_last_on_th(bot, bar, plan.enemy_th.as_ref(), diamond, bounds, &mut spell_ctx)
            .await?;
    }

    let battle_started = started.unwrap_or_else(Instant::now);
    let spell_deploy_started = deploy_started.unwrap_or(battle_started);

    // 6. Monitor live battle (with SmartFarm mid-battle spell clustering + TH12+ Freeze)
    let outcome = monitor_battle_with_spells(
        bot,
        bar,
        target_loot,
        dropped_heroes,
        battle_started,
        spell_deploy_started,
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
        duration_secs: battle_started.elapsed().as_secs(),
        stars: outcome.stars,
        destruction_pct: outcome.destruction_pct,
        won: outcome.won,
        end_reason: outcome.end_reason,
        strategy: opts.label.to_string(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reconcile_outcome_overrides_stale_zero_stars_when_rh_or_pct_wins() {
        let rh_win = ReturnHomeReportLoot {
            gain: LootInfo { gold: 1_962_000, elixir: 1_713_000, dark: 20_339, ok: true },
            bonus: LootInfo { gold: 300_000, elixir: 300_000, dark: 0, ok: true },
            won: Some(true),
            stars: Some(2),
        };
        let mut stars = 0u8;
        let won = reconcile_battle_outcome(&mut stars, Some(75), Some(&rh_win), None);
        assert_eq!(won, Some(true));
        assert_eq!(stars, 2);

        // Even if ReturnHome wasn't read, 68% destruction is at least 1 star & WIN
        let mut stars_pct = 0u8;
        let won_pct = reconcile_battle_outcome(&mut stars_pct, Some(68), None, None);
        assert_eq!(won_pct, Some(true));
        assert_eq!(stars_pct, 1);

        // 100% destruction is always 3 stars & WIN
        let mut stars_100 = 1u8;
        let won_100 = reconcile_battle_outcome(&mut stars_100, Some(100), None, None);
        assert_eq!(won_100, Some(true));
        assert_eq!(stars_100, 3);
    }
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

    #[test]
    fn funnel_and_solo_points_stay_within_bounds_and_differ() {
        let diamond = (81, 921, 45, 686);
        let bounds = (18, 1062, 58, 588);
        let funnel = funnel_corner_point(diamond, Side4::BottomRight, bounds);
        let (solo_side, solo_pt) = solo_flank_point(diamond, &[Side4::BottomRight], bounds);
        assert_ne!(solo_side, Side4::BottomRight);
        assert!(funnel.0 >= bounds.0 && funnel.0 <= bounds.1 && funnel.1 >= bounds.2 && funnel.1 <= bounds.3);
        assert!(solo_pt.0 >= bounds.0 && solo_pt.0 <= bounds.1 && solo_pt.1 >= bounds.2 && solo_pt.1 <= bounds.3);
        assert_ne!(funnel, solo_pt);
    }

    #[test]
    fn deploy_points_avoid_extreme_corners_for_wall_breakers_and_tanks() {
        let s = (100, 400);
        let e = (500, 100);
        let wb = interpolate_deploy_points(s, e, 2);
        assert_eq!(wb, vec![(200, 325), (400, 175)]);
        let tanks = interpolate_deploy_points(s, e, 3);
        assert_eq!(tanks.len(), 3);
        assert_eq!(tanks[1], (300, 250));
        assert!(tanks[0].0 > s.0 && tanks[2].0 < e.0);
    }

    #[test]
    fn funnel_corner_for_two_adjacent_sides_avoids_shared_vertex() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let pt = funnel_corner_point_for_sides(diamond, &[Side4::TopLeft, Side4::TopRight], bounds);
        assert!(pt.0 < 250 && pt.1 > 220, "expected outer TL corner, got {:?}", pt);
    }

    #[test]
    fn canonical_names_keep_priority_and_hero_roles() {
        assert_eq!(troop_deploy_priority("Giant+"), troop_deploy_priority("Giant"));
        assert_eq!(troop_deploy_priority("Wall_2"), troop_deploy_priority("Wall"));
        assert!(is_funnel_hero("King_2"));
        assert!(is_solo_hero("Duke+"));
        assert!(is_cleanup_hero("Champion_2"));
        assert!(is_air_siege("BattleB_2"));
    }

    #[test]
    fn funnel_corner_sits_near_outer_vertex_and_trim_skips_it() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let corner = funnel_corner_point(diamond, Side4::TopLeft, bounds);
        let (s, e) = edge_from_diamond(diamond, Side4::TopLeft, 1, bounds);
        // Rightmost vertex of TL is `e` (~500, 58); 6% inset keeps King/Queen right near that corner
        assert!(corner.0 > 450 && corner.1 < 90, "expected outer corner near top vertex, got {:?}", corner);
        let (ts, te) = trim_edge_away_from_point(s, e, corner, 0.35);
        assert_eq!(ts, s);
        assert!(te.0 < e.0 - 100 && te.1 > e.1 + 80, "expected trimmed end away from funnel corner, got {:?}", te);
    }

    #[test]
    fn modern_attack_bar_templates_have_expected_tiers() {
        assert!(troop_deploy_priority("IceYeti") < troop_deploy_priority("ElectroTitan"));
        assert!(troop_deploy_priority("RootRider") < troop_deploy_priority("Barcher"));
        assert!(troop_deploy_priority("GiantSkeleton") < troop_deploy_priority("IceMinion"));
        assert!(troop_deploy_priority("LavaLoon").0 == 3);
        assert!(troop_deploy_priority("Throwel").0 == 3);
    }

    #[test]
    fn event_flank_candidates_picks_adjacent_for_single_side_and_unused_for_two_sides() {
        assert_eq!(
            event_flank_candidates(Side4::TopRight, &[Side4::TopRight]),
            vec![Side4::TopLeft, Side4::BottomRight]
        );
        assert_eq!(
            event_flank_candidates(Side4::TopRight, &[Side4::TopRight, Side4::TopLeft]),
            vec![Side4::BottomLeft, Side4::BottomRight]
        );
    }

    #[test]
    fn event_flank_points_follows_living_cluster_on_closest_outer_edge() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let tl_hits = vec![
            HealthBarHit { x: 310, y: 210, damaged: false },
            HealthBarHit { x: 325, y: 220, damaged: true },
        ];
        let (side_tl, pts_tl, matched_tl) = choose_event_flank_points(
            diamond,
            bounds,
            Side4::TopRight,
            &[Side4::TopRight],
            &tl_hits,
            1,
            4,
            0,
        );
        assert!(matched_tl);
        assert_eq!(side_tl, Side4::TopLeft);
        assert!(pts_tl.iter().all(|&(x, y)| x < 500 && y < 360));

        let br_hits = vec![
            HealthBarHit { x: 690, y: 480, damaged: false },
            HealthBarHit { x: 705, y: 490, damaged: false },
        ];
        let (side_br, pts_br, matched_br) = choose_event_flank_points(
            diamond,
            bounds,
            Side4::TopRight,
            &[Side4::TopRight],
            &br_hits,
            1,
            1,
            0,
        );
        assert!(matched_br);
        assert_eq!(side_br, Side4::BottomRight);
        assert_eq!(pts_br.len(), 1);
        assert!(pts_br[0].0 > 500 && pts_br[0].1 > 360);
    }

    #[test]
    fn event_flank_points_falls_back_to_midpoint_when_no_hits_visible() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let (s0, pts0, matched0) = choose_event_flank_points(
            diamond,
            bounds,
            Side4::TopRight,
            &[Side4::TopRight],
            &[],
            1,
            1,
            0,
        );
        assert!(!matched0);
        assert_eq!(s0, Side4::TopLeft);
        let (es, ee) = edge_from_diamond(diamond, Side4::TopLeft, 1, bounds);
        assert_eq!(pts0.len(), 1);
        assert!((pts0[0].0 - (es.0 + ee.0) / 2).abs() <= 1);
        assert!((pts0[0].1 - (es.1 + ee.1) / 2).abs() <= 1);

        let (s1, _, matched1) = choose_event_flank_points(
            diamond,
            bounds,
            Side4::TopRight,
            &[Side4::TopRight],
            &[],
            1,
            1,
            1,
        );
        assert!(!matched1);
        assert_eq!(s1, Side4::BottomRight);
    }
}