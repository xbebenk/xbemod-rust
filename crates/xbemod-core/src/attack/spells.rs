//! SmartFarm spell deployment:
//! - Pre-deploy: Earthquake (4x wall-break via diamond geometry) & Lightning (optional AirDef templates)
//! - Mid-battle: Troop health-bar clustering for Rage / Heal / Haste / Freeze / Poison
//! - Rescue: Emergency 46-49% Lightning zap to push 1-star (50%)

use crate::attack::models::{AttackBar, UnitKind};
use crate::attack::smart_farm::{edge_from_diamond, Side4};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::pixels::draw_rect;
use crate::village::scenery::{diamond_center, is_inside_diamond};
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use xbemod_vision::{Image, Template, TemplateMatcher};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellKind {
    Lightning,
    Earthquake,
    Rage,
    Heal,
    Freeze,
    Poison,
    Haste,
    Jump,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellGroup {
    Boost,
    Heal,
    Control,
    Poison,
    Jump,
    Zap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmyStyle {
    Air,
    Ground,
    Mixed,
}

#[derive(Debug, Clone, Copy)]
pub struct HealthBarHit {
    pub x: i32,
    pub y: i32,
    pub damaged: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TroopCluster {
    pub x: i32,
    pub y: i32,
    pub count: usize,
    pub damaged_count: usize,
}

#[derive(Debug, Clone)]
pub struct StaticDefenseTarget {
    pub x: i32,
    pub y: i32,
    pub label: String,
}

pub struct SpellBattleContext {
    pub diamond: (i32, i32, i32, i32),
    pub primary_side: Side4,
    pub sides: Vec<Side4>,
    pub initial_troops: u32,
    pub enemy_th: Option<(u8, i32, i32)>,
    pub army_style: ArmyStyle,
    pub used_points: Vec<(i32, i32, SpellGroup)>,
    pub freeze_history: Vec<(i32, i32, Instant)>,
    pub heavy_defenses: Vec<StaticDefenseTarget>,
    pub last_cast: Option<Instant>,
    pub group_last_cast: Vec<(SpellGroup, Instant)>,
}

impl SpellBattleContext {
    pub fn new(diamond: (i32, i32, i32, i32), sides: &[Side4], initial_troops: u32) -> Self {
        Self {
            diamond,
            primary_side: sides.first().copied().unwrap_or(Side4::TopLeft),
            sides: sides.to_vec(),
            initial_troops,
            enemy_th: None,
            army_style: ArmyStyle::Mixed,
            used_points: Vec::new(),
            freeze_history: Vec::new(),
            heavy_defenses: Vec::new(),
            last_cast: None,
            group_last_cast: Vec::new(),
        }
    }

    pub fn group_ready(&self, group: SpellGroup, cooldown: Duration) -> bool {
        !self
            .group_last_cast
            .iter()
            .any(|&(g, t)| g == group && t.elapsed() < cooldown)
    }

    pub fn with_enemy_th(mut self, enemy_th: Option<(u8, i32, i32)>) -> Self {
        self.enemy_th = enemy_th;
        self
    }

    pub fn with_army_style(mut self, army_style: ArmyStyle) -> Self {
        self.army_style = army_style;
        self
    }

    pub fn with_initial_scan(mut self, initial_img: &Image) -> Self {
        let freeze_dir = Path::new("assets").join("templates").join("spells").join("freeze");
        self.heavy_defenses = scan_static_heavy_defenses(initial_img, self.diamond, &freeze_dir);
        if !self.heavy_defenses.is_empty() {
            let desc: Vec<String> = self.heavy_defenses.iter().map(|d| format!("{}@({},{})", d.label, d.x, d.y)).collect();
            tracing::info!("SmartFarm Spell: pre-scanned heavy defenses = {:?}", desc);
        }
        self
    }
}

fn canonical_stem(name: &str) -> &str {
    name.split('_').next().unwrap_or(name).trim_end_matches('+')
}

pub fn classify_spell(name: &str) -> SpellKind {
    let s = canonical_stem(name).to_ascii_lowercase();
    match s.as_str() {
        "lspell" | "lightning" | "lightningspell" => SpellKind::Lightning,
        "espell" | "eqspell" | "earthquake" | "earthquakespell" => SpellKind::Earthquake,
        "rspell" | "rage" | "ragespell" => SpellKind::Rage,
        "hspell" | "healspell" | "healingspell" => SpellKind::Heal,
        "fspell" | "freeze" | "freezespell" => SpellKind::Freeze,
        "pspell" | "poison" | "poisonspell" => SpellKind::Poison,
        "haspell" | "haste" | "hastespell" => SpellKind::Haste,
        "jspell" | "jump" | "jumpspell" => SpellKind::Jump,
        _ => SpellKind::Other,
    }
}

fn spell_group(kind: SpellKind) -> SpellGroup {
    match kind {
        SpellKind::Rage | SpellKind::Haste => SpellGroup::Boost,
        SpellKind::Heal => SpellGroup::Heal,
        SpellKind::Freeze => SpellGroup::Control,
        SpellKind::Poison => SpellGroup::Poison,
        SpellKind::Jump => SpellGroup::Jump,
        _ => SpellGroup::Zap,
    }
}

fn is_air_troop(name: &str) -> bool {
    let s = canonical_stem(name).to_ascii_lowercase();
    matches!(
        s.as_str(),
        "ball"
            | "balloon"
            | "rball"
            | "rocketballoon"
            | "babyd"
            | "babydragon"
            | "drag"
            | "dragon"
            | "sdrag"
            | "superdragon"
            | "azuredragon"
            | "edrag"
            | "electrodragon"
            | "rdrag"
            | "infernod"
            | "infernodragon"
            | "lava"
            | "lavahound"
            | "lavaloon"
            | "iceh"
            | "mini"
            | "minion"
            | "smini"
            | "superminion"
            | "sqmini"
            | "iceminion"
            | "broomwitch"
            | "skeletonbarrel"
            | "dragr"
            | "dragonrider"
    )
}

pub fn detect_army_style(bar: &AttackBar) -> ArmyStyle {
    let mut air = 0u32;
    let mut ground = 0u32;
    for slot in &bar.slots {
        if slot.kind != UnitKind::Troop || slot.amount == 0 {
            continue;
        }
        if is_air_troop(&slot.name) {
            air += slot.amount;
        } else {
            ground += slot.amount;
        }
    }
    if air == 0 && ground == 0 {
        ArmyStyle::Mixed
    } else if air > ground {
        ArmyStyle::Air
    } else if ground > air {
        ArmyStyle::Ground
    } else {
        ArmyStyle::Mixed
    }
}

fn lerp_point(a: (i32, i32), b: (i32, i32), t: f32) -> (i32, i32) {
    let x = (a.0 as f32 + (b.0 - a.0) as f32 * t).round() as i32;
    let y = (a.1 as f32 + (b.1 - a.1) as f32 * t).round() as i32;
    (x, y)
}

fn clamp_bounds(pt: (i32, i32), bounds: (i32, i32, i32, i32)) -> (i32, i32) {
    (pt.0.clamp(bounds.0, bounds.1), pt.1.clamp(bounds.2, bounds.3))
}

fn push_toward_center(
    pt: (i32, i32),
    center: (i32, i32),
    dist_px: f32,
    bounds: (i32, i32, i32, i32),
) -> (i32, i32) {
    let dx = (center.0 - pt.0) as f32;
    let dy = (center.1 - pt.1) as f32;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return clamp_bounds(pt, bounds);
    }
    let step = dist_px.min(len);
    let nx = pt.0 as f32 + (dx / len) * step;
    let ny = pt.1 as f32 + (dy / len) * step;
    clamp_bounds((nx.round() as i32, ny.round() as i32), bounds)
}

/// Compute 1 or 2 wall-break Earthquake targets along `side` pushed 22% inward toward diamond center.
pub fn compute_earthquake_targets(
    diamond: (i32, i32, i32, i32),
    side: Side4,
    eq_count: u32,
    bounds: (i32, i32, i32, i32),
) -> Vec<(i32, i32)> {
    compute_earthquake_targets_for_sides(diamond, &[side], eq_count, bounds)
}

/// Compute 1 or 2 wall-break Earthquake targets across 1 or 2 chosen attack sides.
pub fn compute_earthquake_targets_for_sides(
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    eq_count: u32,
    bounds: (i32, i32, i32, i32),
) -> Vec<(i32, i32)> {
    if eq_count < 4 || sides.is_empty() {
        return Vec::new();
    }
    let center = diamond_center(diamond);
    if eq_count >= 8 && sides.len() >= 2 {
        return sides
            .iter()
            .take(2)
            .map(|&side| {
                let (s, e) = edge_from_diamond(diamond, side, 0, bounds);
                let on_edge = lerp_point(s, e, 0.5);
                clamp_bounds(lerp_point(on_edge, center, 0.22), bounds)
            })
            .collect();
    }
    let (s, e) = edge_from_diamond(diamond, sides[0], 0, bounds);
    let ts: &[f32] = if eq_count >= 8 { &[0.33, 0.67] } else { &[0.5] };
    ts.iter()
        .map(|&t| {
            let on_edge = lerp_point(s, e, t);
            clamp_bounds(lerp_point(on_edge, center, 0.22), bounds)
        })
        .collect()
}

pub fn find_spell_slot_idx(bar: &AttackBar, target: SpellKind) -> Option<usize> {
    bar.slots
        .iter()
        .position(|s| s.kind == UnitKind::Spell && s.amount > 0 && classify_spell(&s.name) == target)
}

fn load_templates_in_dir(dir: &Path) -> Vec<(String, Template)> {
    if !xbemod_vision::assets::is_dir(dir) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Ok(mut entries) = xbemod_vision::assets::list_files(dir) {
        entries.sort();
        for p in entries {
            if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")) == Some(true) {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Defense").to_string();
                if let Ok(t) = Template::load(&p) {
                    out.push((stem, t));
                }
            }
        }
    }
    out
}

fn dir_png_sig(dir: &Path) -> Option<Vec<(String, u64, u128)>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut sig = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")) != Some(true) { continue; }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let meta = entry.metadata().ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
        sig.push((name, len, mtime));
    }
    sig.sort();
    Some(sig)
}

type NamedTmplCacheEntry = (Option<Vec<(String, u64, u128)>>, Arc<Vec<(String, Template)>>);

fn cached_templates_in_dir(dir: &Path) -> Arc<Vec<(String, Template)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, NamedTmplCacheEntry>>> = OnceLock::new();
    let sig = dir_png_sig(dir);
    let key = dir.to_path_buf();
    let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = lock.lock() {
        if let Some((old_sig, tmpls)) = guard.get(&key) {
            if *old_sig == sig { return Arc::clone(tmpls); }
        }
        let loaded = Arc::new(load_templates_in_dir(dir));
        guard.insert(key, (sig, Arc::clone(&loaded)));
        return loaded;
    }
    Arc::new(load_templates_in_dir(dir))
}

pub fn scan_static_heavy_defenses(
    img: &Image,
    diamond: (i32, i32, i32, i32),
    dir: &Path,
) -> Vec<StaticDefenseTarget> {
    let templates = cached_templates_in_dir(dir);
    if templates.is_empty() { return Vec::new(); }
    let matcher = TemplateMatcher { min_confidence: 0.78, scales: vec![1.0], ..Default::default() };
    let region = (diamond.0.max(0), diamond.2.max(0), diamond.1.min(img.width() as i32), diamond.3.min(img.height() as i32));
    let Some(cache) = TemplateMatcher::prepare_region_cache(img, region) else { return Vec::new(); };
    let mut hits: Vec<(StaticDefenseTarget, f32)> = Vec::new();
    for (stem, tmpl) in templates.iter() {
        for m in matcher.find_all_region_cached_nms(&cache, tmpl) {
            let (dx, dy) = m.center();
            if !is_inside_diamond(dx, dy, diamond) { continue; }
            if let Some(existing) = hits.iter_mut().find(|(h, _)| (h.x - dx).abs() < 30 && (h.y - dy).abs() < 30) {
                if m.confidence > existing.1 {
                    *existing = (StaticDefenseTarget { x: dx, y: dy, label: stem.clone() }, m.confidence);
                }
                continue;
            }
            hits.push((StaticDefenseTarget { x: dx, y: dy, label: stem.clone() }, m.confidence));
        }
    }
    hits.into_iter().map(|(t, _)| t).collect()
}

pub fn usable_lightning_for_ad(total_lightning: u32, smart_zap: bool) -> u32 {
    total_lightning.saturating_sub(u32::from(smart_zap))
}

/// Pre-deploy spells before main troops enter:
/// - Ground/Mixed with >=4 EQ: 4x EQ per target along primary attack side
/// - Air with >=3 Lightning & optional templates in `assets/templates/spells/airdef`: zap nearest ADs
pub async fn deploy_pre_troop_spells(
    bot: &Bot,
    bar: &mut AttackBar,
    initial_img: &Image,
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
) -> Result<u32> {
    if sides.is_empty() {
        return Ok(0);
    }
    let style = detect_army_style(bar);
    let primary_side = sides[0];
    let bounds = bot.attack_roi.deploy_bounds;
    let mut deployed = 0u32;

    // 1. 4x Earthquake wall-break for Ground / Mixed armies
    if style != ArmyStyle::Air {
        if let Some(eq_idx) = find_spell_slot_idx(bar, SpellKind::Earthquake) {
            let eq_amt = bar.slots[eq_idx].amount;
            let targets = compute_earthquake_targets_for_sides(diamond, sides, eq_amt, bounds);
            if !targets.is_empty() {
                let (tap_x, tap_y, name) = {
                    let s = &bar.slots[eq_idx];
                    (s.tap_x, s.tap_y, s.name.clone())
                };
                check_control().await?;
                bot.emulator.tap(tap_x, tap_y).await?;
                sleep_control(Duration::from_millis(160)).await?;
                for (t_idx, (tx, ty)) in targets.iter().enumerate() {
                    if bar.slots[eq_idx].amount < 4 {
                        break;
                    }
                    tracing::info!(
                        "SmartFarm Spell: 4x {} (#{}) di sisi {} ({},{})",
                        name,
                        t_idx + 1,
                        primary_side.as_str(),
                        tx,
                        ty
                    );
                    for _ in 0..4 {
                        check_control().await?;
                        bot.emulator.tap(*tx, *ty).await?;
                        bar.slots[eq_idx].amount = bar.slots[eq_idx].amount.saturating_sub(1);
                        deployed += 1;
                        sleep_control(Duration::from_millis(120)).await?;
                    }
                }
            }
        }
    }

    // 2. Lightning on Air Defense (when Air army & templates exist in assets/templates/spells/airdef)
    if style == ArmyStyle::Air {
        if let Some(l_idx) = find_spell_slot_idx(bar, SpellKind::Lightning) {
            let ad_dir = Path::new("assets").join("templates").join("spells").join("airdef");
            let templates = cached_templates_in_dir(&ad_dir);
            let l_amt = bar.slots[l_idx].amount;
            let usable_l = usable_lightning_for_ad(l_amt, bot.config.attack.smart_zap);
            let max_ads = (usable_l / 3) as usize;
            if max_ads == 0 && l_amt >= 3 && bot.config.attack.smart_zap {
                tracing::info!("SmartFarm Spell: simpan 1 Lightning untuk SmartZap rescue (total={}), lewati pre-deploy AirDef", l_amt);
            }
            if !templates.is_empty() && max_ads > 0 {
                let matcher = TemplateMatcher { min_confidence: 0.78, scales: vec![1.0], ..Default::default() };
                let region = (diamond.0.max(0), diamond.2.max(0), diamond.1.min(initial_img.width() as i32), diamond.3.min(initial_img.height() as i32));
                let mut hits: Vec<(i32, i32, f32)> = Vec::new();
                if let Some(cache) = TemplateMatcher::prepare_region_cache(initial_img, region) {
                    for (_stem, tmpl) in templates.iter() {
                        for m in matcher.find_all_region_cached_nms(&cache, tmpl) {
                            let (cx, cy) = m.center();
                            if !is_inside_diamond(cx, cy, diamond) { continue; }
                            if let Some(existing) = hits.iter_mut().find(|&&mut (px, py, _)| (px - cx).abs() < 30 && (py - cy).abs() < 30) {
                                if m.confidence > existing.2 {
                                    *existing = (cx, cy, m.confidence);
                                }
                                continue;
                            }
                            hits.push((cx, cy, m.confidence));
                        }
                    }
                }
                if !hits.is_empty() {
                    let edge_mids: Vec<(i32, i32)> = sides.iter().map(|&s| {
                        let (es, ee) = edge_from_diamond(diamond, s, 0, bounds);
                        lerp_point(es, ee, 0.5)
                    }).collect();
                    hits.sort_by_key(|&(x, y, _)| {
                        edge_mids.iter().map(|&(mx, my)| (x - mx) * (x - mx) + (y - my) * (y - my)).min().unwrap_or(i32::MAX)
                    });
                    let (tap_x, tap_y, name) = {
                        let s = &bar.slots[l_idx];
                        (s.tap_x, s.tap_y, s.name.clone())
                    };
                    check_control().await?;
                    bot.emulator.tap(tap_x, tap_y).await?;
                    sleep_control(Duration::from_millis(160)).await?;

                    for (ad_i, (ax, ay, conf)) in hits.into_iter().take(max_ads).enumerate() {
                        if bar.slots[l_idx].amount < 3 {
                            break;
                        }
                        let (zx, zy) = clamp_bounds((ax, ay), bounds);
                        tracing::info!(
                            "SmartFarm Spell: 3x {} ke AirDef #{} ({},{}) conf={:.2}",
                            name,
                            ad_i + 1,
                            zx,
                            zy,
                            conf
                        );
                        for _ in 0..3 {
                            check_control().await?;
                            bot.emulator.tap(zx, zy).await?;
                            bar.slots[l_idx].amount = bar.slots[l_idx].amount.saturating_sub(1);
                            deployed += 1;
                            sleep_control(Duration::from_millis(140)).await?;
                        }
                    }
                }
            }
        }
    }

    Ok(deployed)
}

#[inline]
fn is_hp_green(p: &image::Rgba<u8>) -> bool {
    p[1] >= 155 && p[1] >= p[0].saturating_add(35) && p[1] >= p[2].saturating_add(45)
}

#[inline]
fn is_enemy_hp_red(p: &image::Rgba<u8>) -> bool {
    p[0] >= 165 && p[0] >= p[1].saturating_add(55) && p[0] >= p[2].saturating_add(40)
}

#[inline]
fn is_dark_outline(p: &image::Rgba<u8>) -> bool {
    p[0].max(p[1]).max(p[2]) <= 95
}

#[inline]
fn is_missing_hp_fill(p: &image::Rgba<u8>) -> bool {
    let mx = p[0].max(p[1]).max(p[2]);
    mx < 80 || (p[0] > p[1].saturating_add(25) && mx < 165)
}

/// Detect active troop health bars inside `diamond` (filtering out green grass via dark top/bottom borders).
pub fn detect_troop_health_bars(
    img: &Image,
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
) -> Vec<HealthBarHit> {
    let (iw, ih) = img.dimensions();
    let x0 = diamond.0.max(bounds.0).max(2) as u32;
    let x1 = diamond.1.min(bounds.1).min(iw as i32 - 3) as u32;
    let y0 = diamond.2.max(bounds.2).max(3) as u32;
    let y1 = diamond.3.min(bounds.3).min(ih as i32 - 4) as u32;
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }

    let mut raw_hits: Vec<HealthBarHit> = Vec::new();

    for y in y0..=y1 {
        let mut x = x0;
        while x <= x1 {
            if !is_hp_green(img.get_pixel(x, y)) {
                x += 1;
                continue;
            }
            let run_start = x;
            while x <= x1 && is_hp_green(img.get_pixel(x, y)) {
                x += 1;
            }
            let run_len = x - run_start;
            if !(4..=28).contains(&run_len) {
                continue;
            }

            let cx = (run_start + run_len / 2) as i32;
            let cy = y as i32;
            if !is_inside_diamond(cx, cy, diamond) {
                continue;
            }

            // Require dark frame above AND below the green strip (rejects scenery grass/bushes).
            let mut top_dark = 0u32;
            let mut bot_dark = 0u32;
            for gx in run_start..x {
                if is_dark_outline(img.get_pixel(gx, y - 1))
                    || is_dark_outline(img.get_pixel(gx, y - 2))
                {
                    top_dark += 1;
                }
                if is_dark_outline(img.get_pixel(gx, y + 1))
                    || is_dark_outline(img.get_pixel(gx, y + 2))
                    || is_dark_outline(img.get_pixel(gx, y + 3))
                {
                    bot_dark += 1;
                }
            }
            if top_dark * 2 < run_len || bot_dark * 2 < run_len {
                continue;
            }

            // Check right side of the bar for missing-HP (red/dark) fill inside dark outline.
            let scan_right = (run_start + 26).min(x1);
            let mut damaged = false;
            if scan_right > x + 2 {
                let mut missing_px = 0u32;
                for rx in x..scan_right {
                    let mid = img.get_pixel(rx, y);
                    let framed = (is_dark_outline(img.get_pixel(rx, y - 1))
                        || is_dark_outline(img.get_pixel(rx, y - 2)))
                        && (is_dark_outline(img.get_pixel(rx, y + 1))
                            || is_dark_outline(img.get_pixel(rx, y + 2))
                            || is_dark_outline(img.get_pixel(rx, y + 3)));
                    if framed && is_missing_hp_fill(mid) {
                        missing_px += 1;
                    }
                }
                if missing_px >= 3 {
                    damaged = true;
                }
            }

            raw_hits.push(HealthBarHit {
                x: cx,
                y: cy,
                damaged,
            });
        }
    }

    // Deduplicate multi-row detections of the same health bar.
    let mut deduped: Vec<HealthBarHit> = Vec::with_capacity(raw_hits.len());
    for h in raw_hits {
        if let Some(existing) = deduped
            .iter_mut()
            .find(|e| (e.x - h.x).abs() <= 14 && (e.y - h.y).abs() <= 7)
        {
            existing.damaged = existing.damaged || h.damaged;
        } else {
            deduped.push(h);
        }
    }
    deduped
}

/// Detect defending enemy Hero / Clan Castle red health bars inside diamond.
pub fn detect_enemy_health_bars(
    img: &Image,
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
) -> Vec<(i32, i32)> {
    let (iw, ih) = img.dimensions();
    let x0 = diamond.0.max(bounds.0).max(2) as u32;
    let x1 = diamond.1.min(bounds.1).min(iw as i32 - 3) as u32;
    let y0 = diamond.2.max(bounds.2).max(3) as u32;
    let y1 = diamond.3.min(bounds.3).min(ih as i32 - 4) as u32;
    if x1 <= x0 || y1 <= y0 { return Vec::new(); }
    let mut raw: Vec<(i32, i32)> = Vec::new();
    for y in y0..=y1 {
        let mut x = x0;
        while x <= x1 {
            if !is_enemy_hp_red(img.get_pixel(x, y)) { x += 1; continue; }
            let run_start = x;
            while x <= x1 && is_enemy_hp_red(img.get_pixel(x, y)) { x += 1; }
            let run_len = x - run_start;
            if !(4..=28).contains(&run_len) { continue; }
            let cx = (run_start + run_len / 2) as i32;
            let cy = y as i32;
            if !is_inside_diamond(cx, cy, diamond) { continue; }
            let (mut top_dark, mut bot_dark) = (0u32, 0u32);
            for gx in run_start..x {
                if is_dark_outline(img.get_pixel(gx, y - 1)) || is_dark_outline(img.get_pixel(gx, y - 2)) { top_dark += 1; }
                if is_dark_outline(img.get_pixel(gx, y + 1)) || is_dark_outline(img.get_pixel(gx, y + 2)) || is_dark_outline(img.get_pixel(gx, y + 3)) { bot_dark += 1; }
            }
            if top_dark * 2 >= run_len && bot_dark * 2 >= run_len { raw.push((cx, cy)); }
        }
    }
    let mut deduped: Vec<(i32, i32)> = Vec::with_capacity(raw.len());
    for (cx, cy) in raw {
        if !deduped.iter().any(|&(ex, ey)| (ex - cx).abs() <= 14 && (ey - cy).abs() <= 7) { deduped.push((cx, cy)); }
    }
    deduped
}

/// Find the densest troop cluster (radius 80px) not overlapping used_points for group.
pub fn find_best_troop_cluster(
    hits: &[HealthBarHit],
    used_points: &[(i32, i32, SpellGroup)],
    group: SpellGroup,
    min_bars: usize,
    bounds: (i32, i32, i32, i32),
) -> Option<TroopCluster> {
    find_best_troop_cluster_with_center(hits, used_points, group, min_bars, bounds, None)
}

fn find_best_troop_cluster_with_center(
    hits: &[HealthBarHit],
    used_points: &[(i32, i32, SpellGroup)],
    group: SpellGroup,
    min_bars: usize,
    bounds: (i32, i32, i32, i32),
    prefer_center: Option<(i32, i32)>,
) -> Option<TroopCluster> {
    find_best_troop_cluster_with_lane(
        hits,
        used_points,
        group,
        min_bars,
        bounds,
        prefer_center,
        None,
    )
}

fn find_best_troop_cluster_with_lane(
    hits: &[HealthBarHit],
    used_points: &[(i32, i32, SpellGroup)],
    group: SpellGroup,
    min_bars: usize,
    bounds: (i32, i32, i32, i32),
    prefer_center: Option<(i32, i32)>,
    boost_lane: Option<((i32, i32, i32, i32), &[Side4])>,
) -> Option<TroopCluster> {
    if hits.len() < min_bars {
        return None;
    }
    let cluster_r2: i32 = if group == SpellGroup::Boost {
        105 * 105
    } else {
        80 * 80
    };
    const MIN_SPACING2: i32 = 85 * 85;

    let mut best: Option<(TroopCluster, i32)> = None;
    for anchor in hits {
        let mut sum_x = 0i32;
        let mut sum_y = 0i32;
        let mut count = 0usize;
        let mut damaged_count = 0usize;

        for h in hits {
            let dx = h.x - anchor.x;
            let dy = h.y - anchor.y;
            if dx * dx + dy * dy <= cluster_r2 {
                sum_x += h.x;
                sum_y += h.y;
                count += 1;
                if h.damaged {
                    damaged_count += 1;
                }
            }
        }
        if count < min_bars {
            continue;
        }
        let cx = (sum_x / count as i32).clamp(bounds.0, bounds.1);
        let cy = (sum_y / count as i32).clamp(bounds.2, bounds.3);

        let too_close = used_points.iter().any(|&(ux, uy, ug)| {
            if ug != group {
                return false;
            }
            let dx = ux - cx;
            let dy = uy - cy;
            dx * dx + dy * dy < MIN_SPACING2
        });
        if too_close {
            continue;
        }
        if group == SpellGroup::Boost {
            if let Some((diamond, sides)) = boost_lane {
                if is_behind_prior_boost((cx, cy), used_points, diamond, sides, bounds) {
                    continue;
                }
            }
        }

        let undamaged_count = count.saturating_sub(damaged_count);
        let score = if let Some((tx, ty)) = prefer_center {
            let dist = (((cx - tx) as f32).hypot((cy - ty) as f32)).round() as i32;
            // Utamakan gerombolan troop terbanyak; jarak ke center hanya tie-breaker halus.
            (count as i32) * 400 + (undamaged_count as i32) * 60 - (dist / 3)
        } else {
            (count as i32) * 250 + damaged_count as i32
        };
        let better = best.map_or(true, |(b, bscore)| {
            score > bscore || (score == bscore && damaged_count > b.damaged_count)
        });
        if better {
            best = Some((
                TroopCluster {
                    x: cx,
                    y: cy,
                    count,
                    damaged_count,
                },
                score,
            ));
        }
    }
    best.map(|(c, _)| c)
}

fn is_in_attack_corridor_range(
    pt: (i32, i32),
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
    min_t: f32,
    max_t: f32,
    max_perp: f32,
) -> bool {
    if sides.is_empty() {
        return true;
    }
    let center = diamond_center(diamond);
    for &side in sides {
        let (es, ee) = edge_from_diamond(diamond, side, 0, bounds);
        let mid = lerp_point(es, ee, 0.5);
        let vx = (center.0 - mid.0) as f32;
        let vy = (center.1 - mid.1) as f32;
        let len2 = vx * vx + vy * vy;
        if len2 < 1.0 {
            continue;
        }
        let len = len2.sqrt();
        let px = (pt.0 - mid.0) as f32;
        let py = (pt.1 - mid.1) as f32;
        let t = (px * vx + py * vy) / len2;
        let perp = (px * (-vy) + py * vx).abs() / len;
        if (min_t..=max_t).contains(&t) && perp <= max_perp {
            return true;
        }
    }
    false
}

fn is_in_attack_corridor_with_limits(
    pt: (i32, i32),
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
    max_t: f32,
    max_perp: f32,
) -> bool {
    is_in_attack_corridor_range(pt, diamond, sides, bounds, 0.05, max_t, max_perp)
}

#[cfg(test)]
fn is_in_attack_corridor(
    pt: (i32, i32),
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
) -> bool {
    let max_perp = if sides.len() >= 2 { 145.0 } else { 190.0 };
    is_in_attack_corridor_with_limits(pt, diamond, sides, bounds, 0.90, max_perp)
}

fn boost_lane_projection(
    pt: (i32, i32),
    diamond: (i32, i32, i32, i32),
    side: Side4,
    bounds: (i32, i32, i32, i32),
) -> Option<(f32, f32, f32)> {
    let center = diamond_center(diamond);
    let (es, ee) = edge_from_diamond(diamond, side, 0, bounds);
    let mid = lerp_point(es, ee, 0.5);
    let vx = (center.0 - mid.0) as f32;
    let vy = (center.1 - mid.1) as f32;
    let len2 = vx * vx + vy * vy;
    if len2 < 1.0 {
        return None;
    }
    let len = len2.sqrt();
    let px = (pt.0 - mid.0) as f32;
    let py = (pt.1 - mid.1) as f32;
    let t = (px * vx + py * vy) / len2;
    let signed_perp = (px * (-vy) + py * vx) / len;
    let tc = t.clamp(0.0, 1.15);
    let proj_x = mid.0 as f32 + vx * tc;
    let proj_y = mid.1 as f32 + vy * tc;
    let seg_dist = ((pt.0 as f32 - proj_x).powi(2) + (pt.1 as f32 - proj_y).powi(2)).sqrt();
    Some((t, signed_perp, seg_dist))
}

fn owner_boost_lane(
    pt: (i32, i32),
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
) -> Option<(usize, f32, f32)> {
    let mut best: Option<(usize, f32, f32, f32)> = None;
    for (idx, &side) in sides.iter().enumerate() {
        if let Some((t, signed_perp, seg_dist)) = boost_lane_projection(pt, diamond, side, bounds) {
            if t < -0.05 {
                continue;
            }
            let better = best.map_or(true, |(_, _, _, best_d)| seg_dist < best_d);
            if better {
                best = Some((idx, t, signed_perp, seg_dist));
            }
        }
    }
    best.map(|(idx, t, perp, _)| (idx, t, perp))
}

fn is_behind_prior_boost(
    pt: (i32, i32),
    used_points: &[(i32, i32, SpellGroup)],
    diamond: (i32, i32, i32, i32),
    sides: &[Side4],
    bounds: (i32, i32, i32, i32),
) -> bool {
    if sides.is_empty() {
        return false;
    }
    let Some((cand_lane, cand_t, cand_perp)) = owner_boost_lane(pt, diamond, sides, bounds) else {
        return false;
    };
    used_points.iter().any(|&(ux, uy, ug)| {
        if ug != SpellGroup::Boost {
            return false;
        }
        let Some((prev_lane, prev_t, prev_perp)) = owner_boost_lane((ux, uy), diamond, sides, bounds) else {
            return false;
        };
        prev_lane == cand_lane
            && (cand_perp - prev_perp).abs() <= 165.0
            && cand_t < prev_t + 0.04
    })
}

fn fallback_boost_target(
    ctx: &SpellBattleContext,
    bounds: (i32, i32, i32, i32),
) -> Option<(i32, i32)> {
    const MIN_SPACING2: i32 = 85 * 85;
    let center = diamond_center(ctx.diamond);
    let sides: Vec<Side4> = if ctx.sides.is_empty() {
        vec![ctx.primary_side]
    } else {
        ctx.sides.clone()
    };
    for depth in [0.38_f32, 0.56_f32, 0.76_f32, 0.92_f32] {
        for &side in &sides {
            let (es, ee) = edge_from_diamond(ctx.diamond, side, 0, bounds);
            let edge_mid = lerp_point(es, ee, 0.5);
            let pt = clamp_bounds(lerp_point(edge_mid, center, depth), bounds);
            if is_behind_prior_boost(pt, &ctx.used_points, ctx.diamond, &sides, bounds) {
                continue;
            }
            let too_close = ctx.used_points.iter().any(|&(ux, uy, ug)| {
                if ug != SpellGroup::Boost {
                    return false;
                }
                let dx = ux - pt.0;
                let dy = uy - pt.1;
                dx * dx + dy * dy < MIN_SPACING2
            });
            if !too_close {
                return Some(pt);
            }
        }
    }
    None
}

pub fn has_mid_battle_spell(bar: &AttackBar) -> bool {
    bar.slots.iter().any(|s| {
        s.kind == UnitKind::Spell
            && s.amount > 0
            && matches!(
                classify_spell(&s.name),
                SpellKind::Rage
                    | SpellKind::Heal
                    | SpellKind::Haste
                    | SpellKind::Freeze
                    | SpellKind::Poison
                    | SpellKind::Jump
                    | SpellKind::Lightning
            )
    })
}

async fn cast_spell_at(
    bot: &Bot,
    bar: &mut AttackBar,
    slot_idx: usize,
    kind: SpellKind,
    target: (i32, i32),
    ctx: &mut SpellBattleContext,
    hits: &[HealthBarHit],
    elapsed_secs: u64,
    save_debug: bool,
    img: &Image,
) -> Result<()> {
    let (tap_x, tap_y, name) = {
        let s = &bar.slots[slot_idx];
        (s.tap_x, s.tap_y, s.name.clone())
    };
    tracing::info!(
        "SmartFarm Spell ({}s): cast {} ({:?}) ke ({},{})",
        elapsed_secs,
        name,
        kind,
        target.0,
        target.1
    );

    check_control().await?;
    bot.emulator.tap(tap_x, tap_y).await?;
    sleep_control(Duration::from_millis(140)).await?;
    check_control().await?;
    bot.emulator.tap(target.0, target.1).await?;
    sleep_control(Duration::from_millis(100)).await?;

    bar.slots[slot_idx].amount = bar.slots[slot_idx].amount.saturating_sub(1);
    let grp = spell_group(kind);
    let now = Instant::now();
    ctx.used_points.push((target.0, target.1, grp));
    ctx.last_cast = Some(now);
    if let Some(entry) = ctx.group_last_cast.iter_mut().find(|(g, _)| *g == grp) {
        entry.1 = now;
    } else {
        ctx.group_last_cast.push((grp, now));
    }

    if save_debug {
        let mut ov = img.clone();
        for h in hits {
            let c = if h.damaged { (255, 80, 80, 255) } else { (0, 255, 100, 255) };
            draw_rect(&mut ov, h.x - 2, h.y - 2, 5, 5, c, 1);
        }
        draw_rect(&mut ov, target.0 - 12, target.1 - 12, 24, 24, (255, 215, 0, 255), 2);
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ov.save(dir.join(format!("spell_cast_{}s.png", elapsed_secs)));
    }

    Ok(())
}

#[inline]
fn is_inferno_core(p: &image::Rgba<u8>) -> bool {
    let [r, g, b, _] = p.0;
    r >= 242 && g >= 205 && b <= 170 && r >= b.saturating_add(70)
}

#[inline]
fn is_inferno_halo(p: &image::Rgba<u8>) -> bool {
    let [r, g, b, _] = p.0;
    r >= 210 && (65..=170).contains(&g) && b <= 65 && r >= g.saturating_add(50)
}

fn count_inferno_fire_pixels(img: &Image, cx: i32, cy: i32, half_win: i32, step: u32) -> (usize, usize) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 {
        return (0, 0);
    }
    let x0 = (cx - half_win).max(0) as u32;
    let x1 = (cx + half_win).min(iw as i32 - 1) as u32;
    let y0 = (cy - half_win).max(0) as u32;
    let y1 = (cy + half_win).min(ih as i32 - 1) as u32;
    let (mut core, mut halo) = (0usize, 0usize);
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let px = img.get_pixel(x, y);
            if is_inferno_core(px) {
                core += 1;
            } else if is_inferno_halo(px) {
                halo += 1;
            }
            x += step;
        }
        y += step;
    }
    (core, halo)
}

/// True when an Inferno Tower near `(cx, cy)` shows active yellow-white beam core + orange-red fire halo.
pub fn has_active_inferno_fire_near(img: &Image, cx: i32, cy: i32) -> bool {
    let (core, halo) = count_inferno_fire_pixels(img, cx, cy, 18, 2);
    core >= 2 && halo >= 5
}

/// Detect an actively firing Inferno Tower beam inside `diamond` near threatened troops.
pub fn detect_active_inferno_fire_target(
    img: &Image,
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
    hits: &[HealthBarHit],
    freeze_history: &[(i32, i32, Instant)],
) -> Option<(i32, i32, usize, i32)> {
    const FREEZE_R2: i32 = 150 * 150;
    const MAX_FREEZES_PER_STATIC: usize = 2;
    if hits.is_empty() {
        return None;
    }
    let (iw, ih) = img.dimensions();
    let x0 = diamond.0.max(bounds.0).max(16) as u32;
    let x1 = diamond.1.min(bounds.1).min(iw as i32 - 17) as u32;
    let y0 = diamond.2.max(bounds.2).max(16) as u32;
    let y1 = diamond.3.min(bounds.3).min(ih as i32 - 17) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let mut best: Option<(i32, i32, usize, i32, usize)> = None;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let px = img.get_pixel(x, y);
            if is_inferno_core(px) || is_inferno_halo(px) {
                let cx = x as i32;
                let cy = y as i32;
                if is_inside_diamond(cx, cy, diamond) {
                    let (core, halo) = count_inferno_fire_pixels(img, cx, cy, 14, 2);
                    if core >= 3 && halo >= 10 {
                        let count_near = freeze_history
                            .iter()
                            .filter(|&&(ux, uy, _)| (ux - cx).abs() < 65 && (uy - cy).abs() < 65)
                            .count();
                        let recently_frozen = freeze_history.iter().any(|&(ux, uy, t)| {
                            (ux - cx).abs() < 65
                                && (uy - cy).abs() < 65
                                && t.elapsed() < Duration::from_secs(7)
                        });
                        if count_near < MAX_FREEZES_PER_STATIC && !recently_frozen {
                            if let Some((near_troops, _, min_d2)) =
                                eval_threat_near_point(cx, cy, hits, FREEZE_R2)
                            {
                                let fire_score = near_troops * 100 + (core + halo).min(80);
                                let replace = match best {
                                    None => true,
                                    Some((_, _, _, best_d2, best_score)) => {
                                        fire_score > best_score
                                            || (fire_score == best_score && min_d2 < best_d2)
                                    }
                                };
                                if replace {
                                    best = Some((cx, cy, near_troops, min_d2, fire_score));
                                }
                            }
                        }
                    }
                }
            }
            x += 6;
        }
        y += 6;
    }

    best.map(|(fx, fy, near_troops, min_d2, _)| (fx, fy, near_troops, min_d2))
}

fn eval_threat_near_point(tx: i32, ty: i32, hits: &[HealthBarHit], max_r2: i32) -> Option<(usize, usize, i32)> {
    let (mut near_troops, mut near_damaged, mut min_d2) = (0usize, 0usize, i32::MAX);
    for h in hits {
        let d2 = (h.x - tx) * (h.x - tx) + (h.y - ty) * (h.y - ty);
        if d2 <= max_r2 {
            near_troops += 1;
            if h.damaged { near_damaged += 1; }
            if d2 < min_d2 { min_d2 = d2; }
        }
    }
    if near_damaged >= 1 || near_troops >= 2 { Some((near_troops, near_damaged, min_d2)) } else { None }
}

/// Evaluate & cast up to 2 complementary mid-battle spells across different groups
/// (Freeze + Rage/Heal, etc.) while conserving spells when no troops remain on the field.
pub async fn step_mid_battle_spells(
    bot: &Bot,
    bar: &mut AttackBar,
    img: &Image,
    ctx: &mut SpellBattleContext,
    elapsed: Duration,
    stars: u8,
    cur_pct: Option<u8>,
    no_loot_change_elapsed: Duration,
) -> Result<bool> {
    if elapsed < Duration::from_secs(4) || !has_mid_battle_spell(bar) {
        return Ok(false);
    }
    if ctx
        .last_cast
        .map_or(false, |t| t.elapsed() < Duration::from_millis(250))
    {
        return Ok(false);
    }

    let bounds = bot.attack_roi.deploy_bounds;
    let hits = detect_troop_health_bars(img, ctx.diamond, bounds);
    tracing::debug!("SmartFarm Spell ({}s): detected {} troop HP bars", elapsed.as_secs(), hits.len());

    let mut cast_groups: Vec<SpellGroup> = Vec::with_capacity(3);
    for pass in 0..3 {
        if pass > 0 {
            sleep_control(Duration::from_millis(80)).await?;
        }
        match try_cast_one_mid_battle_spell(
            bot,
            bar,
            img,
            ctx,
            &hits,
            &cast_groups,
            elapsed,
            stars,
            cur_pct,
            no_loot_change_elapsed,
        )
        .await?
        {
            Some(grp) => cast_groups.push(grp),
            None => break,
        }
    }
    Ok(!cast_groups.is_empty())
}

async fn try_cast_one_mid_battle_spell(
    bot: &Bot,
    bar: &mut AttackBar,
    img: &Image,
    ctx: &mut SpellBattleContext,
    hits: &[HealthBarHit],
    blocked_groups: &[SpellGroup],
    elapsed: Duration,
    stars: u8,
    cur_pct: Option<u8>,
    no_loot_change_elapsed: Duration,
) -> Result<Option<SpellGroup>> {
    let bounds = bot.attack_roi.deploy_bounds;
    let center = diamond_center(ctx.diamond);
    let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let min_bars = if ctx.initial_troops <= 12 { 1 } else { 2 };
    let same_group_cd = Duration::from_millis(1800);
    let group_ok = |grp: SpellGroup| !blocked_groups.contains(&grp) && ctx.group_ready(grp, same_group_cd);

    let tile_px = bot.attack_roi.tile_px.max(14) as f32;
    let boost_sides: Vec<Side4> = if ctx.sides.is_empty() { vec![ctx.primary_side] } else { ctx.sides.clone() };
    let boost_max_perp = if boost_sides.len() >= 2 { 135.0 } else { 185.0 };

    // 1. Freeze active threats FIRST (Weaponized TH12+ & pre-scanned Heavy Defenses, max 2x/target)
    if group_ok(SpellGroup::Control) && elapsed >= Duration::from_secs(5) && !hits.is_empty() {
        if let Some(f_idx) = find_spell_slot_idx(bar, SpellKind::Freeze) {
            const TH_FREEZE_R2: i32 = 120 * 120;
            const HD_FREEZE_R2: i32 = 145 * 145;
            const MAX_FREEZES_PER_STATIC: usize = 2;
            let mut candidates: Vec<(i32, i32, usize, i32, String)> = Vec::new();
            if let Some((th_lvl, tx, ty)) = ctx.enemy_th {
                if th_lvl >= 12 {
                    let count_near = ctx.freeze_history.iter().filter(|&&(ux, uy, _)| (ux - tx).abs() < 65 && (uy - ty).abs() < 65).count();
                    let recently_frozen = ctx.freeze_history.iter().any(|&(ux, uy, t)| {
                        (ux - tx).abs() < 65 && (uy - ty).abs() < 65 && t.elapsed() < Duration::from_secs(7)
                    });
                    if count_near < MAX_FREEZES_PER_STATIC && !recently_frozen {
                        if let Some((near_troops, _, min_d2)) = eval_threat_near_point(tx, ty, hits, TH_FREEZE_R2) {
                            candidates.push((tx, ty, near_troops + 1, min_d2, format!("WeaponizedTH{}", th_lvl)));
                        }
                    }
                }
            }
            for hd in &ctx.heavy_defenses {
                let count_near = ctx.freeze_history.iter().filter(|&&(ux, uy, _)| (ux - hd.x).abs() < 65 && (uy - hd.y).abs() < 65).count();
                let recently_frozen = ctx.freeze_history.iter().any(|&(ux, uy, t)| {
                    (ux - hd.x).abs() < 65 && (uy - hd.y).abs() < 65 && t.elapsed() < Duration::from_secs(7)
                });
                if count_near < MAX_FREEZES_PER_STATIC && !recently_frozen {
                    if let Some((near_troops, _, min_d2)) = eval_threat_near_point(hd.x, hd.y, hits, HD_FREEZE_R2) {
                        let fire_bonus = if hd.label.to_ascii_lowercase().contains("inferno")
                            && has_active_inferno_fire_near(img, hd.x, hd.y)
                        {
                            2
                        } else {
                            0
                        };
                        candidates.push((hd.x, hd.y, near_troops + fire_bonus, min_d2, hd.label.clone()));
                    }
                }
            }
            if let Some((fx, fy, _, _, label)) = candidates.into_iter().max_by(|a, b| a.2.cmp(&b.2).then_with(|| b.3.cmp(&a.3))) {
                let target = clamp_bounds((fx, fy), bounds);
                tracing::info!("SmartFarm Spell: Freeze {} di ({},{})", label, target.0, target.1);
                cast_spell_at(bot, bar, f_idx, SpellKind::Freeze, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                ctx.freeze_history.push((target.0, target.1, Instant::now()));
                return Ok(Some(SpellGroup::Control));
            }
            if let Some((fx, fy, _, _)) = detect_active_inferno_fire_target(
                img,
                ctx.diamond,
                bounds,
                hits,
                &ctx.freeze_history,
            ) {
                let target = clamp_bounds((fx, fy), bounds);
                tracing::info!("SmartFarm Spell: Freeze Inferno aktif (api/beam) di ({},{})", target.0, target.1);
                cast_spell_at(bot, bar, f_idx, SpellKind::Freeze, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                ctx.freeze_history.push((target.0, target.1, Instant::now()));
                return Ok(Some(SpellGroup::Control));
            }
            if elapsed >= Duration::from_secs(9) {
                let corridor_hits: Vec<HealthBarHit> = hits.iter().copied().filter(|h| {
                    is_in_attack_corridor_with_limits((h.x, h.y), ctx.diamond, &boost_sides, bounds, 0.88, boost_max_perp)
                }).collect();
                if let Some(cl) = find_best_troop_cluster_with_center(&corridor_hits, &ctx.used_points, SpellGroup::Control, min_bars, bounds, Some(center)) {
                    if cl.damaged_count >= 2 {
                        let target = push_toward_center((cl.x, cl.y), center, tile_px * 1.8, bounds);
                        let recently_frozen = ctx.freeze_history.iter().any(|&(ux, uy, t)| {
                            (ux - target.0).abs() < 75 && (uy - target.1).abs() < 75 && t.elapsed() < Duration::from_secs(7)
                        });
                        if !recently_frozen {
                            tracing::info!("SmartFarm Spell: Freeze fallback di depan cluster terluka ({},{})", target.0, target.1);
                            cast_spell_at(bot, bar, f_idx, SpellKind::Freeze, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                            ctx.freeze_history.push((target.0, target.1, Instant::now()));
                            return Ok(Some(SpellGroup::Control));
                        }
                    }
                }
            }
        }
    }

    // 2. Heal when corridor cluster (or fallback >=10s) has damaged troops, led slightly toward center
    if group_ok(SpellGroup::Heal) && !hits.is_empty() {
        if let Some(h_idx) = find_spell_slot_idx(bar, SpellKind::Heal) {
            let heal_hits: Vec<HealthBarHit> = hits.iter().copied().filter(|h| {
                is_in_attack_corridor_range((h.x, h.y), ctx.diamond, &boost_sides, bounds, 0.12, 0.90, boost_max_perp)
            }).collect();
            let cl_opt = find_best_troop_cluster(&heal_hits, &ctx.used_points, SpellGroup::Heal, min_bars, bounds)
                .filter(|cl| cl.damaged_count >= 1)
                .or_else(|| {
                    (elapsed >= Duration::from_secs(10))
                        .then(|| find_best_troop_cluster(hits, &ctx.used_points, SpellGroup::Heal, min_bars, bounds))
                        .flatten()
                        .filter(|cl| cl.damaged_count >= 1)
                });
            if let Some(cl) = cl_opt {
                let target = push_toward_center((cl.x, cl.y), center, tile_px * 0.8, bounds);
                cast_spell_at(bot, bar, h_idx, SpellKind::Heal, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                return Ok(Some(SpellGroup::Heal));
            }
        }
    }

    let has_prior_boost = ctx
        .used_points
        .iter()
        .any(|&(_, _, ug)| ug == SpellGroup::Boost);
    let boost_lead_px = if elapsed < Duration::from_secs(12) {
        tile_px * 1.15
    } else {
        tile_px * 0.65
    };
    let boost_min_t = if elapsed < Duration::from_secs(10) { 0.12 } else { 0.16 };
    let boost_max_t = if has_prior_boost {
        1.08
    } else if elapsed < Duration::from_secs(14) {
        0.64
    } else {
        0.78
    };
    let boost_hits: Vec<HealthBarHit> = hits.iter().copied().filter(|h| {
        is_in_attack_corridor_range((h.x, h.y), ctx.diamond, &boost_sides, bounds, boost_min_t, boost_max_t, boost_max_perp)
    }).collect();

    // 3. Jump spell for Ground / Mixed armies advancing into walls (only while troops are alive)
    if group_ok(SpellGroup::Jump) && !hits.is_empty() && ctx.army_style != ArmyStyle::Air && elapsed >= Duration::from_secs(6) {
        if let Some(j_idx) = find_spell_slot_idx(bar, SpellKind::Jump) {
            const JUMP_SPACE2: i32 = 110 * 110;
            let jump_hits: Vec<HealthBarHit> = hits.iter().copied().filter(|h| {
                is_in_attack_corridor_with_limits((h.x, h.y), ctx.diamond, &boost_sides, bounds, 0.68, boost_max_perp)
            }).collect();
            let candidate = find_best_troop_cluster_with_center(&jump_hits, &ctx.used_points, SpellGroup::Jump, min_bars, bounds, Some(center))
                .map(|cl| push_toward_center((cl.x, cl.y), center, tile_px * 2.5, bounds))
                .or_else(|| (elapsed >= Duration::from_secs(10)).then(|| {
                    let (es, ee) = edge_from_diamond(ctx.diamond, ctx.primary_side, 0, bounds);
                    clamp_bounds(lerp_point(lerp_point(es, ee, 0.5), center, 0.30), bounds)
                }));
            if let Some(target) = candidate {
                let too_close = ctx.used_points.iter().any(|&(ux, uy, ug)| {
                    ug == SpellGroup::Jump && (ux - target.0) * (ux - target.0) + (uy - target.1) * (uy - target.1) < JUMP_SPACE2
                });
                if !too_close {
                    cast_spell_at(bot, bar, j_idx, SpellKind::Jump, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                    return Ok(Some(SpellGroup::Jump));
                }
            }
        }
    }

    // 4. Rage or Haste: main-pack cluster -> single bar (>=7s, or >=11s after prior boost) -> geometric path (>=14s)
    if group_ok(SpellGroup::Boost) && !hits.is_empty() {
        let single_bar_wait = if has_prior_boost {
            Duration::from_secs(11)
        } else {
            Duration::from_secs(7)
        };
        let boost_lane = Some((ctx.diamond, boost_sides.as_slice()));
        for kind in [SpellKind::Rage, SpellKind::Haste] {
            if let Some(s_idx) = find_spell_slot_idx(bar, kind) {
                let target_opt = if let Some(cl) = find_best_troop_cluster_with_lane(&boost_hits, &ctx.used_points, SpellGroup::Boost, min_bars, bounds, Some(center), boost_lane) {
                    Some(push_toward_center((cl.x, cl.y), center, boost_lead_px, bounds))
                } else if elapsed >= single_bar_wait {
                    let inner_hits: Vec<HealthBarHit> = boost_hits.iter().copied().filter(|h| {
                        is_in_attack_corridor_range((h.x, h.y), ctx.diamond, &boost_sides, bounds, 0.18, boost_max_t, boost_max_perp)
                    }).collect();
                    if let Some(cl) = find_best_troop_cluster_with_lane(&inner_hits, &ctx.used_points, SpellGroup::Boost, 1, bounds, Some(center), boost_lane) {
                        Some(push_toward_center((cl.x, cl.y), center, boost_lead_px, bounds))
                    } else if (bar.total_troops() == 0 && elapsed >= Duration::from_secs(14)) || elapsed >= Duration::from_secs(16) {
                        let fb = fallback_boost_target(ctx, bounds);
                        if let Some(pt) = fb {
                            tracing::info!("SmartFarm Spell ({}s): fallback {} ke ({},{}) (HP bar hits={})", elapsed.as_secs(), bar.slots[s_idx].name, pt.0, pt.1, hits.len());
                        }
                        fb
                    } else { None }
                } else { None };
                if let Some(target) = target_opt {
                    cast_spell_at(bot, bar, s_idx, kind, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                    return Ok(Some(SpellGroup::Boost));
                }
            }
        }
    }

    // 5. Poison: prefer detected enemy red HP bars (Hero / defending CC) near our troops, or heavy-damage fallback >=12s
    if group_ok(SpellGroup::Poison) && elapsed >= Duration::from_secs(6) && !hits.is_empty() {
        if let Some(p_idx) = find_spell_slot_idx(bar, SpellKind::Poison) {
            const POISON_SPACE2: i32 = 85 * 85;
            let enemy_bars = detect_enemy_health_bars(img, ctx.diamond, bounds);
            let mut poison_target: Option<(i32, i32)> = None;
            for &(ex, ey) in &enemy_bars {
                let near_ally = hits.iter().any(|h| (h.x - ex) * (h.x - ex) + (h.y - ey) * (h.y - ey) <= 135 * 135);
                let used_near = ctx.used_points.iter().any(|&(ux, uy, ug)| ug == SpellGroup::Poison && (ux - ex) * (ux - ex) + (uy - ey) * (uy - ey) < POISON_SPACE2);
                if near_ally && !used_near {
                    poison_target = Some(clamp_bounds((ex, ey), bounds));
                    break;
                }
            }
            if poison_target.is_none() && elapsed >= Duration::from_secs(12) {
                if let Some(cl) = find_best_troop_cluster(&boost_hits, &ctx.used_points, SpellGroup::Poison, min_bars, bounds) {
                    if cl.damaged_count >= 3 {
                        poison_target = Some(push_toward_center((cl.x, cl.y), center, tile_px, bounds));
                    }
                }
            }
            if let Some(target) = poison_target {
                cast_spell_at(bot, bar, p_idx, SpellKind::Poison, target, ctx, hits, elapsed.as_secs(), save_debug, img).await?;
                return Ok(Some(SpellGroup::Poison));
            }
        }
    }

    // 6. Emergency 46-49% Lightning rescue (if 0 stars & loot stagnant >= 6s or no troops left)
    if group_ok(SpellGroup::Zap) && bot.config.attack.smart_zap && stars == 0 {
        if let Some(pct) = cur_pct {
            if (46..=49).contains(&pct) {
                if let Some(l_idx) = find_spell_slot_idx(bar, SpellKind::Lightning) {
                    let no_troops = bar.total_troops() == 0;
                    if no_loot_change_elapsed >= Duration::from_secs(6)
                        || (no_troops && elapsed >= Duration::from_secs(20))
                    {
                        let target = if let Some(cl) = find_best_troop_cluster(
                            hits,
                            &ctx.used_points,
                            SpellGroup::Zap,
                            1,
                            bounds,
                        ) {
                            push_toward_center((cl.x, cl.y), center, 25.0, bounds)
                        } else if let Some((_, tx, ty)) = ctx.enemy_th {
                            clamp_bounds((tx, ty), bounds)
                        } else if let Some(hd) = ctx.heavy_defenses.first() {
                            clamp_bounds((hd.x, hd.y), bounds)
                        } else {
                            let (es, ee) = edge_from_diamond(ctx.diamond, ctx.primary_side, 0, bounds);
                            clamp_bounds(lerp_point(lerp_point(es, ee, 0.5), center, 0.55), bounds)
                        };
                        tracing::info!(
                            "SmartFarm Spell: Emergency Zap di {}% (0 star) ke ({},{})",
                            pct,
                            target.0,
                            target.1
                        );
                        cast_spell_at(
                            bot,
                            bar,
                            l_idx,
                            SpellKind::Lightning,
                            target,
                            ctx,
                            hits,
                            elapsed.as_secs(),
                            save_debug,
                            img,
                        )
                        .await?;
                        return Ok(Some(SpellGroup::Zap));
                    }
                }
            }
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::models::AttackSlot;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    #[test]
    fn classify_spell_names() {
        assert_eq!(classify_spell("LSpell"), SpellKind::Lightning);
        assert_eq!(classify_spell("RSpell_2"), SpellKind::Rage);
        assert_eq!(classify_spell("FSpell+"), SpellKind::Freeze);
        assert_eq!(classify_spell("PSpell"), SpellKind::Poison);
        assert_eq!(classify_spell("HSpell"), SpellKind::Heal);
        assert_eq!(classify_spell("ESpell"), SpellKind::Earthquake);
    }

    #[test]
    fn detect_army_style_air_vs_ground() {
        let mk = |name: &str, amount: u32| AttackSlot {
            slot_index: 0,
            name: name.to_string(),
            kind: UnitKind::Troop,
            amount,
            tap_x: 0,
            tap_y: 0,
            ocr_x: 0,
            ocr_y: 0,
            header_pixel: None,
        };
        let air_bar = AttackBar {
            slots: vec![mk("Ball", 12), mk("EDrag", 6)],
        };
        assert_eq!(detect_army_style(&air_bar), ArmyStyle::Air);

        let ground_bar = AttackBar {
            slots: vec![mk("Giant", 10), mk("Wiza", 12)],
        };
        assert_eq!(detect_army_style(&ground_bar), ArmyStyle::Ground);
    }

    #[test]
    fn earthquake_targets_count_and_bounds() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let t1 = compute_earthquake_targets(diamond, Side4::TopLeft, 4, bounds);
        assert_eq!(t1.len(), 1);
        assert!(is_inside_diamond(t1[0].0, t1[0].1, diamond));

        let t2 = compute_earthquake_targets(diamond, Side4::TopLeft, 8, bounds);
        assert_eq!(t2.len(), 2);
        assert!(is_inside_diamond(t2[0].0, t2[0].1, diamond));
        assert!(is_inside_diamond(t2[1].0, t2[1].1, diamond));
    }

    #[test]
    fn health_bar_detector_ignores_grass_and_clusters_bars() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([60, 120, 40, 255]));

        // Solid bright green grass patch (no dark top/bottom borders) -> must be ignored
        for y in 200..220 {
            for x in 300..320 {
                img.put_pixel(x, y, Rgba([90, 210, 40, 255]));
            }
        }

        // Draw 3 bordered troop health bars near (500, 350)
        for (bx, by, damaged) in [(480u32, 340u32, false), (505, 355, true), (520, 345, true)] {
            for x in bx..(bx + 18) {
                img.put_pixel(x, by - 1, Rgba([15, 15, 15, 255]));
                img.put_pixel(x, by + 2, Rgba([15, 15, 15, 255]));
                let px = if damaged && x >= bx + 10 {
                    Rgba([110, 25, 25, 255])
                } else {
                    Rgba([88, 208, 32, 255])
                };
                img.put_pixel(x, by, px);
                img.put_pixel(x, by + 1, px);
            }
        }

        let hits = detect_troop_health_bars(&img, diamond, bounds);
        assert_eq!(hits.len(), 3);
        let cluster = find_best_troop_cluster(&hits, &[], SpellGroup::Boost, 3, bounds).unwrap();
        assert_eq!(cluster.count, 3);
        assert_eq!(cluster.damaged_count, 2);
    }

    #[test]
    fn fallback_boost_spreads_across_sides_and_depths() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let mut ctx = SpellBattleContext::new(diamond, &[Side4::TopLeft, Side4::BottomLeft], 24);
        let p1 = fallback_boost_target(&ctx, bounds).unwrap();
        ctx.used_points.push((p1.0, p1.1, SpellGroup::Boost));
        let p2 = fallback_boost_target(&ctx, bounds).unwrap();
        assert_ne!(p1, p2);
        assert!(p2.0 >= bounds.0 && p2.0 <= bounds.1 && p2.1 >= bounds.2 && p2.1 <= bounds.3);
    }

    #[test]
    fn boost_cluster_prefers_inner_troops_near_center() {
        let bounds = (18, 1062, 58, 588);
        let center = (500, 360);
        let hits = vec![
            HealthBarHit { x: 200, y: 200, damaged: false },
            HealthBarHit { x: 215, y: 210, damaged: false },
            HealthBarHit { x: 460, y: 330, damaged: false },
            HealthBarHit { x: 475, y: 340, damaged: false },
        ];
        let cl = find_best_troop_cluster_with_center(
            &hits,
            &[],
            SpellGroup::Boost,
            2,
            bounds,
            Some(center),
        )
        .unwrap();
        assert!(cl.x > 400);
    }

    #[test]
    fn boost_cluster_prioritizes_larger_main_pack_over_lone_lead_pair() {
        let bounds = (18, 1062, 58, 588);
        let center = (500, 360);
        let hits = vec![
            // Gerombolan utama (3 unit, meski sudah kena hit) lebih belakang
            HealthBarHit { x: 250, y: 230, damaged: true },
            HealthBarHit { x: 265, y: 240, damaged: true },
            HealthBarHit { x: 275, y: 250, damaged: true },
            // 2 unit nyelonong di depan dekat center
            HealthBarHit { x: 460, y: 335, damaged: false },
            HealthBarHit { x: 472, y: 342, damaged: false },
        ];
        let cl = find_best_troop_cluster_with_center(
            &hits,
            &[],
            SpellGroup::Boost,
            2,
            bounds,
            Some(center),
        )
        .unwrap();
        assert!(cl.x < 350, "expected main pack around x~263, got {}", cl.x);
    }

    #[test]
    fn earthquake_splits_across_two_sides_when_8_plus() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let pts = compute_earthquake_targets_for_sides(
            diamond,
            &[Side4::TopLeft, Side4::TopRight],
            8,
            bounds,
        );
        assert_eq!(pts.len(), 2);
        assert!(pts[0].0 < 501);
        assert!(pts[1].0 > 501);
    }

    #[test]
    fn attack_corridor_rejects_opposite_quadrant() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let sides = [Side4::TopLeft];
        // Valid point advancing from TL toward center
        assert!(is_in_attack_corridor((380, 280), diamond, &sides, bounds));
        // Points in BR / TR far side must be rejected
        assert!(!is_in_attack_corridor((537, 434), diamond, &sides, bounds));
        assert!(!is_in_attack_corridor((678, 310), diamond, &sides, bounds));
    }

    #[test]
    fn usable_lightning_for_ad_respects_smart_zap_reserve() {
        assert_eq!(usable_lightning_for_ad(3, true), 2);
        assert_eq!(usable_lightning_for_ad(3, true) / 3, 0);
        assert_eq!(usable_lightning_for_ad(4, true) / 3, 1);
        assert_eq!(usable_lightning_for_ad(6, false) / 3, 2);
    }

    #[test]
    fn enemy_red_health_bar_detector_ignores_green_and_finds_red() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([60, 120, 40, 255]));
        for x in 420u32..438u32 {
            img.put_pixel(x, 299, Rgba([15, 15, 15, 255]));
            img.put_pixel(x, 302, Rgba([15, 15, 15, 255]));
            img.put_pixel(x, 300, Rgba([88, 208, 32, 255]));
            img.put_pixel(x, 301, Rgba([88, 208, 32, 255]));
        }
        for x in 500u32..518u32 {
            img.put_pixel(x, 349, Rgba([15, 15, 15, 255]));
            img.put_pixel(x, 352, Rgba([15, 15, 15, 255]));
            img.put_pixel(x, 350, Rgba([220, 45, 50, 255]));
            img.put_pixel(x, 351, Rgba([220, 45, 50, 255]));
        }
        let enemy_bars = detect_enemy_health_bars(&img, diamond, bounds);
        assert_eq!(enemy_bars.len(), 1);
        assert!((enemy_bars[0].0 - 509).abs() <= 2);
        assert!((enemy_bars[0].1 - 350).abs() <= 2);
    }

    #[test]
    fn threat_eval_requires_damaged_or_multiple_troops() {
        let hits = vec![HealthBarHit { x: 400, y: 300, damaged: false }];
        assert!(eval_threat_near_point(430, 320, &hits, 150 * 150).is_none());
        let dmg_hits = vec![HealthBarHit { x: 400, y: 300, damaged: true }];
        assert!(eval_threat_near_point(430, 320, &dmg_hits, 150 * 150).is_some());
        let pair_hits = vec![
            HealthBarHit { x: 400, y: 300, damaged: false },
            HealthBarHit { x: 420, y: 310, damaged: false },
        ];
        assert!(eval_threat_near_point(430, 320, &pair_hits, 150 * 150).is_some());
    }

    #[test]
    fn inferno_fire_detector_finds_active_beam_and_ignores_lightning_or_grass() {
        let diamond = (100, 900, 60, 660);
        let bounds = (18, 1062, 58, 588);
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([60, 120, 40, 255]));

        // Bright cyan-blue Lightning bolt around (300, 250) -> must be ignored
        for y in 236u32..=264u32 {
            for x in 296u32..=304u32 {
                img.put_pixel(x, y, Rgba([160, 235, 255, 255]));
            }
        }
        assert!(!has_active_inferno_fire_near(&img, 300, 250));

        // Active Inferno beam head around (520, 340): orange-red halo + yellow-white core
        for y in 330u32..=350u32 {
            for x in 510u32..=530u32 {
                img.put_pixel(x, y, Rgba([240, 110, 25, 255]));
            }
        }
        for y in 336u32..=344u32 {
            for x in 516u32..=524u32 {
                img.put_pixel(x, y, Rgba([255, 235, 110, 255]));
            }
        }
        assert!(has_active_inferno_fire_near(&img, 520, 340));

        let hits = vec![
            HealthBarHit { x: 290, y: 260, damaged: true },
            HealthBarHit { x: 470, y: 360, damaged: true },
        ];
        let found = detect_active_inferno_fire_target(&img, diamond, bounds, &hits, &[]).unwrap();
        assert!((found.0 - 520).abs() <= 16);
        assert!((found.1 - 340).abs() <= 16);

        let history = vec![(found.0, found.1, Instant::now())];
        assert!(detect_active_inferno_fire_target(&img, diamond, bounds, &hits, &history).is_none());
    }

    #[test]
    fn modern_air_troops_and_group_cooldown_work() {
        assert!(is_air_troop("AzureDragon"));
        assert!(is_air_troop("LavaLoon"));
        assert!(is_air_troop("IceMinion"));
        assert!(is_air_troop("BroomWitch"));
        assert!(is_air_troop("SkeletonBarrel"));
        let mut ctx = SpellBattleContext::new((100, 900, 60, 660), &[Side4::TopLeft], 20);
        assert!(ctx.group_ready(SpellGroup::Control, Duration::from_secs(2)));
        ctx.group_last_cast.push((SpellGroup::Control, Instant::now()));
        assert!(!ctx.group_ready(SpellGroup::Control, Duration::from_secs(2)));
        assert!(ctx.group_ready(SpellGroup::Boost, Duration::from_secs(2)));
    }

    #[test]
    fn second_boost_places_ahead_of_first_boost_not_on_trailing_troops() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let center = diamond_center(diamond);
        let sides = [Side4::TopLeft];
        // Rage #1 already cast around t ~ 0.45 along TopLeft
        let used_points = vec![(390, 280, SpellGroup::Boost)];
        let hits = vec![
            // Trailing troops >85px behind Rage #1
            HealthBarHit { x: 315, y: 224, damaged: true },
            HealthBarHit { x: 325, y: 232, damaged: true },
            HealthBarHit { x: 335, y: 240, damaged: true },
            // Advancing troops in the core ahead of Rage #1
            HealthBarHit { x: 470, y: 342, damaged: false },
            HealthBarHit { x: 485, y: 353, damaged: false },
        ];
        let boost_hits: Vec<HealthBarHit> = hits
            .into_iter()
            .filter(|h| is_in_attack_corridor_range((h.x, h.y), diamond, &sides, bounds, 0.12, 1.08, 185.0))
            .collect();
        let cl = find_best_troop_cluster_with_lane(
            &boost_hits,
            &used_points,
            SpellGroup::Boost,
            2,
            bounds,
            Some(center),
            Some((diamond, &sides)),
        )
        .expect("should select forward core pack for 2nd boost");
        assert!(cl.x > 420, "expected forward core pack, got ({},{})", cl.x, cl.y);
    }

    #[test]
    fn second_boost_allows_other_side_in_multi_side_attack() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let center = diamond_center(diamond);
        let sides = [Side4::TopLeft, Side4::TopRight];
        let used_points = vec![(390, 280, SpellGroup::Boost)];
        let hits = vec![
            HealthBarHit { x: 615, y: 275, damaged: false },
            HealthBarHit { x: 628, y: 285, damaged: false },
        ];
        let cl = find_best_troop_cluster_with_lane(
            &hits,
            &used_points,
            SpellGroup::Boost,
            2,
            bounds,
            Some(center),
            Some((diamond, &sides)),
        )
        .expect("should allow boost on TopRight even if TopLeft had prior boost");
        assert!(cl.x > 550);
    }
}