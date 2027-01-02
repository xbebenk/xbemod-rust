//! SmartFarm deployment (collector-side scoring, inner/outer diamond, tank-first waves)
//! and live battle monitor.

use crate::attack::bar::merge_post_event_bar;
pub use crate::attack::deploy::{
    edge_from_diamond, project_point_onto_edge, trim_edge_away_from_point, Side4,
};
use crate::attack::deploy::{
    activate_due_hero_abilities, deploy_slot_along_diamond, deploy_slot_at_points,
    interpolate_deploy_points, sweep_leftover_troops, DroppedHero,
};
use crate::attack::models::{AttackBar, AttackSummary, LootInfo, UnitKind};
use crate::attack::monitor::monitor_battle_with_spells;
use crate::attack::roi::AttackRoiConfig;
use crate::attack::spells::{
    deploy_pre_troop_spells, detect_army_style, detect_troop_health_bars,
    find_best_troop_cluster, scan_static_heavy_defenses,
    step_mid_battle_spells, ArmyStyle, HealthBarHit, SpellBattleContext, SpellGroup,
    StaticDefenseTarget,
};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::rand_range;
use crate::helpers::pixels::{draw_line, draw_rect};
use crate::screen::capture_screen;
use crate::village::scenery::{expand_diamond_tiles, is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use crate::village::townhall::{detect_enemy_th_in_cache, ThMatch};
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use xbemod_vision::{Image, Template, TemplateMatcher};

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
    let diamond = match vs.diamond {
        Some(d) if vs.is_measured() => d,
        other => {
            let fallback = other.unwrap_or((99, 903, 59, 672));
            tracing::warn!(
                "smart_farm: village size unmeasured (scenery={}, tree='{}'), using fallback diamond {:?}",
                vs.scenery,
                vs.tree.template,
                fallback
            );
            fallback
        }
    };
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
        "SmartFarm: scenery={} diamond={:?} enemy={} scores(TL={} TR={} BL={} BR={}) In={}/Out={} -> picked side {:?}",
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

pub(crate) async fn scan_and_deploy_event_grants(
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
            "SmartFarm (post-event): no new/increased troop/spell in attack bar (left={:?})",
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
                    "SmartFarm (post-event): new spell {} x{} added to bar (ready for step_mid_battle_spells)",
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
                    "SmartFarm (post-event): deploying new Hero {} on outer side {} ({},{}) [{}]",
                    name,
                    flank_side.as_str(),
                    pt.0,
                    pt.1,
                    if matched_hits { "following live troops" } else { "side center" }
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
                    "SmartFarm (post-event): deploying {} ({:?}) x{} on outer side {} ({} points) [{}]",
                    name,
                    kind,
                    qty,
                    flank_side.as_str(),
                    pts.len(),
                    if matched_hits { "following live troops" } else { "side center" }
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

/// Execute SmartFarm on `AttackPage`, deploy tactical funnel/main/solo/cleanup waves
/// along diamond sides, sweep leftovers (2 passes), monitor battle, and return home cleanly.
pub async fn run_smart_farm(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let initial_img =
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let plan = plan_smart_farm_sides(&initial_img, &bot.attack_roi);
    let sides = plan.sides.clone();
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
    let pre_spells = deploy_pre_troop_spells(bot, bar, &initial_img, diamond, &sides).await?;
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
            "SmartFarm Funnel: deploying Hero {} at corner {} ({},{})",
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
                "SmartFarm Funnel: deploying ground Siege {} following King/Queen at ({},{})",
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
            "SmartFarm Funnel: waiting {}s for King/Queen to clear corner {} before main troops...",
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
            "SmartFarm: deploying {} x{} (tier {}) on {} side{}",
            name,
            qty,
            tier,
            sides.len(),
            if funnel_avoid.is_some() { " (skipping funnel corner)" } else { "" }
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
            tracing::info!("SmartFarm: deploying ground Siege {} at corner {}", name, primary_side.as_str());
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
        tracing::info!("SmartFarm: deploying {} with troops on side {}", name, cc_target_sides[0].as_str());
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
        tracing::info!("SmartFarm: deploying Hero {} with troops on side {}", name, hero_side[0].as_str());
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
            "SmartFarm Solo: deploying Hero {} on side {} ({},{})",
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
            "SmartFarm Cleanup: deploying Hero {} last on side {} ({},{})",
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