//! Clan Capital battle execution: Super Miner single-point deploy (glowing white-border /
//! orange-stripe outer zone detector) + healthbar-guided Frost Spell tracking.

use super::roi::{asset_paths, CapitalRoiConfig};
use crate::attack::bar::{scan_attack_bar, AttackBarAssets};
use crate::attack::models::{AttackBar, AttackSlot, UnitKind};
use crate::attack::roi::AttackRoiConfig;
use crate::attack::spells::{detect_troop_health_bars, HealthBarHit};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{rand_range, tap_rect_random};
use crate::helpers::pixels::{draw_line, draw_rect, draw_text_5x7, grab_screen};
use super::scenery::{center_capital_camera, CAPITAL_REF_DIAMOND};
use crate::screen::{detect_screen, is_attack_page_capital, is_capital_raid_map, is_next_raid_capital, is_return_map_capital, ScreenStep};
use crate::village::scenery::{diamond_center, is_inside_diamond};
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, Template};

// Dynamic diamond now comes from `super::scenery::measure_capital_scenery`.
// Restrict X to <= 720 so outer right cliff pine trees (~780..960) are NEVER detected as false health bars!
pub const CAPITAL_HP_SCAN_BOUNDS: (i32, i32, i32, i32) = (35, 720, 120, 615);

/// Load Capital attack bar templates (`assets/templates/capital/attack_bar`) plus shared `AmountX.png`.
pub fn load_capital_attack_assets() -> AttackBarAssets {
    let dir = Path::new(asset_paths::ATTACK_BAR_DIR);
    let mut assets = AttackBarAssets::load(dir);
    if assets.amount_x.is_empty() {
        let ax_path = Path::new(asset_paths::AMOUNT_X_FALLBACK);
        if xbemod_vision::assets::exists(ax_path) {
            if let Ok(t) = Template::load(ax_path) {
                assets.amount_x.push(("AmountX".to_string(), t));
            }
        }
    }
    assets
}

/// Ensure `"coc-troopcount"` is loaded so `scan_attack_bar` can read `x10` / `x2` quantities.
pub fn ensure_capital_troopcount_font(bot: &Bot) {
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    if !ocr.fonts.contains_key("coc-troopcount") {
        let dir = Path::new("assets").join("ocr_symbols").join("coc-troopcount");
        if xbemod_vision::assets::is_dir(&dir) {
            let _ = ocr.load_font("coc-troopcount", &dir);
        }
    }
}

/// Scan the Capital Attack Bar using `assets/templates/capital/attack_bar`.
pub fn scan_capital_attack_bar(
    bot: &Bot,
    screen: &Image,
    assets: &AttackBarAssets,
) -> AttackBar {
    ensure_capital_troopcount_font(bot);
    let atk_roi = AttackRoiConfig::default();
    let ocr = bot.auto_upgrade_ocr.borrow();
    scan_attack_bar(screen, &ocr, &atk_roi, assets, false)
}

fn find_slot_by_name<'a>(bar: &'a AttackBar, needle: &str, kind: Option<UnitKind>) -> Option<&'a AttackSlot> {
    let lower = needle.to_ascii_lowercase();
    bar.slots.iter().find(|s| {
        s.amount > 0
            && s.name.to_ascii_lowercase().contains(&lower)
            && kind.map_or(true, |k| s.kind == k)
    })
}

/// Check the 2 constant HUD pixels of `AttackPageCapital` (`(29,121)=#AA0CD3` & `(1044,99)=#92B3CC`),
/// which stay visible even after the red button changes from `Surrender` to `End Battle`.
pub fn is_capital_battle_hud_visible(
    analyzer: &ColorAnalyzer,
    img: &Image,
    _cfg: &crate::screen::CoCScreenConfig,
) -> bool {
    let px0 = crate::screen::PixelPoint::rgb(29, 121, 0xAA, 0x0C, 0xD3);
    let px1 = crate::screen::PixelPoint::rgb(1044, 99, 0x92, 0xB3, 0xCC);
    analyzer.color_at(img, px0.x, px0.y, px0.color, 35)
        && analyzer.color_at(img, px1.x, px1.y, px1.color, 35)
}

/// Detect Super Miner green healthbars strictly inside the live Capital `diamond`, excluding HUD corners.
pub fn detect_capital_troop_health_bars(img: &Image, diamond: (i32, i32, i32, i32)) -> Vec<HealthBarHit> {
    detect_troop_health_bars(img, diamond, CAPITAL_HP_SCAN_BOUNDS)
        .into_iter()
        .filter(|h| {
            let in_top_left_hud = h.x < 215 && h.y < 195;
            let in_bot_right_hud = h.x > 790 && h.y > 535;
            let in_bot_left_surrender = h.x < 155 && h.y > 565;
            !in_top_left_hud && !in_bot_right_hud && !in_bot_left_surrender
        })
        .collect()
}

fn is_in_capital_hud(x: i32, y: i32) -> bool {
    if y < 145 || y > 612 || x < 45 || x > 920 {
        return true;
    }
    if x < 215 && y < 205 {
        return true;
    }
    if x < 165 && y > 555 {
        return true;
    }
    if x > 785 && y > 535 {
        return true;
    }
    false
}

fn draw_diamond_overlay(ov: &mut Image, diamond: (i32, i32, i32, i32)) {
    let (l, r, t, b) = diamond;
    let cx = (l + r) / 2;
    let cy = (t + b) / 2;
    let col = (255, 0, 255, 255);
    draw_line(ov, (l, cy), (cx, t), col, 2);
    draw_line(ov, (cx, t), (r, cy), col, 2);
    draw_line(ov, (r, cy), (cx, b), col, 2);
    draw_line(ov, (cx, b), (l, cy), col, 2);
}
/// HUD exclusion mask dedicated to density scanning (x=60..=980, y=65..=635,
/// without altering `is_in_capital_hud` used for troop deploy).
fn is_in_capital_density_hud(x: i32, y: i32) -> bool {
    if y < 65 || y > 635 || x < 60 || x > 980 {
        return true;
    }
    if x < 215 && y < 205 {
        return true;
    }
    if x > 790 && y < 135 {
        return true;
    }
    if x < 165 && y > 555 {
        return true;
    }
    if x > 785 && y > 535 {
        return true;
    }
    false
}
fn is_water_pixel(p: [u8; 4]) -> bool {
    p[2] >= 120 && p[2] > p[1].saturating_add(15) && p[2] > p[0].saturating_add(30)
}

fn is_frost_glow_pixel(p: [u8; 4]) -> bool {
    p[2] >= 215 && p[1] >= 205 && p[2] > p[0].saturating_add(28)
}

fn has_nearby_frost_glow(img: &Image, cx: i32, cy: i32, half: i32) -> bool {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let mut hits = 0usize;
    for dy in (-half..=half).step_by(4) {
        let py = cy + dy;
        if py < 0 || py >= ih { continue; }
        for dx in (-half..=half).step_by(4) {
            let px = cx + dx;
            if px < 0 || px >= iw { continue; }
            if is_frost_glow_pixel(img.get_pixel(px as u32, py as u32).0) {
                hits += 1;
                if hits >= 4 {
                    return true;
                }
            }
        }
    }
    false
}


fn is_pale_highlighted_grass_pixel(p: [u8; 4]) -> bool {
    if is_frost_glow_pixel(p) || is_water_pixel(p) {
        return false;
    }
    // Glowing pale-green Clan Capital deployable strip (probed on Wizard Valley:
    // deploy strip R=120..175 G=154..237 B=90..128 vs normal/outer grass B=62..82).
    p[0] >= 115
        && p[1] >= 150
        && p[2] >= 88
        && p[1] >= p[0].saturating_add(12)
        && p[1] >= p[2].saturating_add(20)
}


fn push_unique_candidate(out: &mut Vec<(i32, i32)>, pt: (i32, i32), min_dist: i32) {
    if is_in_capital_hud(pt.0, pt.1) {
        return;
    }
    if !out
        .iter()
        .any(|&(cx, cy)| (cx - pt.0).abs() < min_dist && (cy - pt.1).abs() < min_dist)
    {
        out.push(pt);
    }
}

/// Find ranked single-point deploy candidates from one frame by scanning from outer edge inward
/// toward `(490, 340)` looking for:
/// 1) Glowing **white inner border line** bordering grass (step slightly outward onto deployable grass)
/// 2) **Orange outer stripe** (step slightly inward onto deployable grass)
/// 3) Broad **pale highlighted grass** meadows (like Goblin Mines bottom-right deploy strip).
pub fn find_capital_deploy_candidates(img: &Image) -> Vec<(i32, i32)> {
    find_capital_deploy_candidates_in_diamond(img, CAPITAL_REF_DIAMOND)
}

/// Find ranked single-point deploy candidates inside the live Capital `diamond`.
pub const CAPITAL_DEPLOY_RAY_ANGLES_DEG: [f32; 16] = [
    42.0, 58.0, 74.0, 92.0, 112.0, 26.0, 130.0, 10.0, 150.0, 350.0, 175.0, 205.0, 235.0, 265.0,
    295.0, 325.0,
];
pub const CAPITAL_DEPLOY_RAY_MAX_R: i32 = 420;
pub const CAPITAL_DEPLOY_RAY_MIN_R: i32 = 90;
pub const CAPITAL_DEPLOY_PATCH_HALF: i32 = 10; // 21x21 step 2 -> 121 samples
pub const CAPITAL_DEPLOY_MIN_PALE: usize = 25;
pub const CAPITAL_DEPLOY_MAX_BLD: usize = 2;
pub const CAPITAL_DEPLOY_MIN_DIST_PX: i32 = 36;

#[derive(Debug, Clone, Copy)]
pub struct DeployCandidateTrace {
    pub x: i32,
    pub y: i32,
    pub deg: f32,
    pub radius: i32,
    pub pale: usize,
    pub total: usize,
    pub water: usize,
    pub bld: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct DeployRayTrace {
    pub deg: f32,
    pub outer_pt: (i32, i32),
    pub inner_pt: (i32, i32),
    pub best: Option<DeployCandidateTrace>,
}

#[derive(Debug, Clone)]
pub struct DeployPlanTrace {
    pub center: (i32, i32),
    pub rays: Vec<DeployRayTrace>,
    pub candidates: Vec<DeployCandidateTrace>,
}

/// Sample a `21x21` (step 2 -> up to 121 pixels) patch around `(cx, cy)` for glowing
/// pale-green deployable meadow pixels vs water and warm building/wall pixels.
fn sample_deploy_strip_patch(img: &Image, cx: i32, cy: i32) -> (usize, usize, usize, usize) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let mut total = 0usize;
    let mut pale = 0usize;
    let mut water = 0usize;
    let mut bld = 0usize;

    for dy in (-CAPITAL_DEPLOY_PATCH_HALF..=CAPITAL_DEPLOY_PATCH_HALF).step_by(2) {
        let py = cy + dy;
        if py < 0 || py >= ih {
            continue;
        }
        for dx in (-CAPITAL_DEPLOY_PATCH_HALF..=CAPITAL_DEPLOY_PATCH_HALF).step_by(2) {
            let px = cx + dx;
            if px < 0 || px >= iw {
                continue;
            }
            let p = img.get_pixel(px as u32, py as u32).0;
            total += 1;
            if is_water_pixel(p) {
                water += 1;
            } else if is_pale_highlighted_grass_pixel(p) {
                pale += 1;
            } else if p[0] >= 145 && p[0] > p[1].saturating_add(20) && p[2] < 110 {
                bld += 1;
            }
        }
    }
    (total, pale, water, bld)
}

/// Pure dynamic Clan Capital deploy planner (zero hardcoded points, zero orange/meadow hacks):
/// scans all 16 pizza-slice rays (`r=90..420`, step `10px`) inside `diamond` & outside HUD,
/// picks the densest glowing pale-green deploy strip patch (`water=0`, `bld<=2`, `pale>=25/121`)
/// per ray, sorts highest `pale` first, and deduplicates points closer than `36px`.
pub fn trace_capital_deploy_candidates(
    img: &Image,
    diamond: (i32, i32, i32, i32),
) -> DeployPlanTrace {
    let center = diamond_center(diamond);
    let mut rays: Vec<DeployRayTrace> = Vec::with_capacity(CAPITAL_DEPLOY_RAY_ANGLES_DEG.len());
    let mut raw_hits: Vec<DeployCandidateTrace> = Vec::new();

    for deg in CAPITAL_DEPLOY_RAY_ANGLES_DEG {
        let rad = deg.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let outer_pt = (
            center.0 + (CAPITAL_DEPLOY_RAY_MAX_R as f32 * cos_a) as i32,
            center.1 + (CAPITAL_DEPLOY_RAY_MAX_R as f32 * sin_a) as i32,
        );
        let inner_pt = (
            center.0 + (CAPITAL_DEPLOY_RAY_MIN_R as f32 * cos_a) as i32,
            center.1 + (CAPITAL_DEPLOY_RAY_MIN_R as f32 * sin_a) as i32,
        );

        let mut best: Option<DeployCandidateTrace> = None;
        let mut r = CAPITAL_DEPLOY_RAY_MIN_R;
        while r <= CAPITAL_DEPLOY_RAY_MAX_R {
            let x = center.0 + (r as f32 * cos_a) as i32;
            let y = center.1 + (r as f32 * sin_a) as i32;
            if !is_in_capital_hud(x, y)
                && is_inside_diamond(x, y, diamond)
                && !has_nearby_frost_glow(img, x, y, 24)
            {
                let (total, pale, water, bld) = sample_deploy_strip_patch(img, x, y);
                if total > 0
                    && water == 0
                    && bld <= CAPITAL_DEPLOY_MAX_BLD
                    && pale >= CAPITAL_DEPLOY_MIN_PALE
                    && best.as_ref().map_or(true, |b| pale > b.pale)
                {
                    best = Some(DeployCandidateTrace {
                        x,
                        y,
                        deg,
                        radius: r,
                        pale,
                        total,
                        water,
                        bld,
                    });
                }
            }
            r += 10;
        }

        if let Some(b) = best {
            raw_hits.push(b);
        }
        rays.push(DeployRayTrace {
            deg,
            outer_pt,
            inner_pt,
            best,
        });
    }

    raw_hits.sort_by(|a, b| b.pale.cmp(&a.pale).then_with(|| a.bld.cmp(&b.bld)));
    let min_sq = (CAPITAL_DEPLOY_MIN_DIST_PX as i64) * (CAPITAL_DEPLOY_MIN_DIST_PX as i64);
    let mut candidates: Vec<DeployCandidateTrace> = Vec::new();
    for hit in raw_hits {
        if candidates.iter().any(|c| {
            let dx = (c.x - hit.x) as i64;
            let dy = (c.y - hit.y) as i64;
            dx * dx + dy * dy < min_sq
        }) {
            continue;
        }
        candidates.push(hit);
    }

    DeployPlanTrace {
        center,
        rays,
        candidates,
    }
}

pub fn find_capital_deploy_candidates_in_diamond(img: &Image, diamond: (i32, i32, i32, i32)) -> Vec<(i32, i32)> {
    trace_capital_deploy_candidates(img, diamond)
        .candidates
        .into_iter()
        .map(|c| (c.x, c.y))
        .collect()
}

/// Render diamond, center crosshair, all 16 pizza-slice rays (r=90..420), and numbered
/// dynamic pale-green deploy candidates with score legend.
pub fn render_deploy_plan_overlay(
    img: &Image,
    diamond: (i32, i32, i32, i32),
    plan: &DeployPlanTrace,
) -> Image {
    let mut ov = img.clone();
    let iw = ov.width() as i32;
    let ih = ov.height() as i32;

    // 1. Diamond polygon (magenta)
    draw_diamond_overlay(&mut ov, diamond);

    // 2. 16 pizza-slice rays from center -> outer_pt (r=420) with r=90 inner tick & angle label
    for ray in &plan.rays {
        let ray_col = if ray.best.is_some() {
            (0, 255, 110, 255)
        } else {
            (0, 190, 220, 255)
        };
        crate::helpers::pixels::draw_line(&mut ov, plan.center, ray.outer_pt, ray_col, 1);
        crate::helpers::pixels::draw_rect(
            &mut ov,
            ray.inner_pt.0 - 2,
            ray.inner_pt.1 - 2,
            5,
            5,
            (255, 255, 255, 255),
            1,
        );
        let rad = ray.deg.to_radians();
        let lx = (plan.center.0 + (365.0 * rad.cos()) as i32).clamp(6, iw - 28);
        let ly = (plan.center.1 + (365.0 * rad.sin()) as i32).clamp(50, ih - 135);
        let deg_lbl = format!("{}", ray.deg as i32);
        crate::helpers::pixels::draw_filled_rect_alpha(
            &mut ov,
            lx - 2,
            ly - 2,
            (deg_lbl.len() as u32) * 6 + 3,
            11,
            (0, 0, 0, 175),
        );
        crate::helpers::pixels::draw_text_5x7(&mut ov, lx, ly, &deg_lbl, 1, ray_col);
    }

    // 3. Center crosshair & label
    let (cx, cy) = plan.center;
    crate::helpers::pixels::draw_line(&mut ov, (cx - 18, cy), (cx + 18, cy), (255, 255, 255, 255), 3);
    crate::helpers::pixels::draw_line(&mut ov, (cx, cy - 18), (cx, cy + 18), (255, 255, 255, 255), 3);
    crate::helpers::pixels::draw_line(&mut ov, (cx - 14, cy), (cx + 14, cy), (255, 40, 40, 255), 2);
    crate::helpers::pixels::draw_line(&mut ov, (cx, cy - 14), (cx, cy + 14), (255, 40, 40, 255), 2);
    let clbl = format!("C({},{})", cx, cy);
    crate::helpers::pixels::draw_filled_rect_alpha(
        &mut ov,
        cx + 8,
        cy - 18,
        (clbl.len() as u32) * 6 + 4,
        11,
        (0, 0, 0, 200),
    );
    crate::helpers::pixels::draw_text_5x7(&mut ov, cx + 10, cy - 16, &clbl, 1, (255, 255, 255, 255));

    // 4. Numbered dynamic candidates (all green = pure pale-strip detection)
    for (i, c) in plan.candidates.iter().enumerate() {
        let col = (0, 255, 80, 255);
        crate::helpers::pixels::draw_rect(
            &mut ov,
            c.x - CAPITAL_DEPLOY_PATCH_HALF,
            c.y - CAPITAL_DEPLOY_PATCH_HALF,
            (CAPITAL_DEPLOY_PATCH_HALF * 2 + 1) as u32,
            (CAPITAL_DEPLOY_PATCH_HALF * 2 + 1) as u32,
            (0, 0, 0, 255),
            2,
        );
        crate::helpers::pixels::draw_rect(
            &mut ov,
            c.x - CAPITAL_DEPLOY_PATCH_HALF + 1,
            c.y - CAPITAL_DEPLOY_PATCH_HALF + 1,
            (CAPITAL_DEPLOY_PATCH_HALF * 2 - 1) as u32,
            (CAPITAL_DEPLOY_PATCH_HALF * 2 - 1) as u32,
            col,
            2,
        );
        let num = format!("{}", i + 1);
        let tw = (num.len() as u32) * 12;
        let tx = (c.x - (tw as i32) / 2).clamp(2, iw - tw as i32 - 2);
        let ty = (c.y - 28).clamp(50, ih - 20);
        crate::helpers::pixels::draw_filled_rect_alpha(&mut ov, tx - 2, ty - 2, tw + 4, 18, (0, 0, 0, 215));
        crate::helpers::pixels::draw_text_5x7(&mut ov, tx, ty, &num, 2, col);
    }

    // 5. Compact legend bar
    let legend = format!(
        "DYNAMIC DEPLOY TOTAL={} (0 HARDCODE) | MIN_PALE={} MAX_BLD={} | 16 RAYS R={}..{}",
        plan.candidates.len(),
        CAPITAL_DEPLOY_MIN_PALE,
        CAPITAL_DEPLOY_MAX_BLD,
        CAPITAL_DEPLOY_RAY_MIN_R,
        CAPITAL_DEPLOY_RAY_MAX_R
    );
    crate::helpers::pixels::draw_filled_rect_alpha(&mut ov, 10, 50, (legend.len() as u32) * 6 + 10, 14, (0, 0, 0, 210));
    crate::helpers::pixels::draw_text_5x7(&mut ov, 15, 53, &legend, 1, (0, 255, 110, 255));
    ov
}

/// Merge glowing deploy candidates across up to `frames` captures (`200ms` apart) so pulsed
/// white borders are caught cleanly at peak brightness.
pub async fn find_capital_deploy_candidates_multiframe(
    bot: &mut Bot,
    initial_screen: &Image,
    diamond: (i32, i32, i32, i32),
    extra_frames: usize,
) -> Result<Vec<(i32, i32)>> {
    let mut merged = find_capital_deploy_candidates_in_diamond(initial_screen, diamond);
    for _ in 0..extra_frames {
        sleep_control(Duration::from_millis(200)).await?;
        let f = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        for pt in find_capital_deploy_candidates_in_diamond(&f, diamond) {
            push_unique_candidate(&mut merged, pt, 42);
        }
    }
    Ok(merged)
}

/// Predict the next Frost Spell cast coordinate `(tx, ty, cluster_center)` by finding the densest
/// uncovered Super Miner healthbar cluster and leading ahead along its movement vector.
pub fn predict_frost_target(
    bars: &[HealthBarHit],
    deploy_origin: (i32, i32),
    prev_cluster: Option<(i32, i32)>,
    frost_history: &[(i32, i32)],
    roi: &CapitalRoiConfig,
) -> Option<(i32, i32, (i32, i32))> {
    if bars.is_empty() {
        return None;
    }

    let min_sp_sq = (roi.frost_min_spacing_px as i64) * (roi.frost_min_spacing_px as i64);
    let radius_sq = 95i64 * 95i64;

    let pick_cluster = |enforce_spacing: bool| -> Option<(i32, i32, usize)> {
        let mut best: Option<(i32, i32, usize)> = None;
        for h in bars {
            if enforce_spacing
                && frost_history.iter().any(|&(fx, fy)| {
                    let dx = (h.x - fx) as i64;
                    let dy = (h.y - fy) as i64;
                    dx * dx + dy * dy < min_sp_sq
                })
            {
                continue;
            }
            let mut sum_x = 0i64;
            let mut sum_y = 0i64;
            let mut cnt = 0usize;
            for o in bars {
                let dx = (o.x - h.x) as i64;
                let dy = (o.y - h.y) as i64;
                if dx * dx + dy * dy <= radius_sq {
                    sum_x += o.x as i64;
                    sum_y += o.y as i64;
                    cnt += 1;
                }
            }
            if cnt > 0 && best.as_ref().map_or(true, |b| cnt > b.2) {
                best = Some(((sum_x / cnt as i64) as i32, (sum_y / cnt as i64) as i32, cnt));
            }
        }
        best
    };

    let (cx, cy, _) = pick_cluster(true).or_else(|| pick_cluster(false))?;

    let ref_pt = prev_cluster.unwrap_or(deploy_origin);
    let mut vx = (cx - ref_pt.0) as f32;
    let mut vy = (cy - ref_pt.1) as f32;
    let dist = (vx * vx + vy * vy).sqrt();
    if dist < 16.0 {
        vx = (cx - deploy_origin.0) as f32;
        vy = (cy - deploy_origin.1) as f32;
    }
    let mag = (vx * vx + vy * vy).sqrt();
    let (ux, uy) = if mag >= 12.0 {
        (vx / mag, vy / mag)
    } else {
        let cx_v = (500 - cx) as f32;
        let cy_v = (340 - cy) as f32;
        let cm = (cx_v * cx_v + cy_v * cy_v).sqrt().max(1.0);
        (cx_v / cm, cy_v / cm)
    };

    let lead = roi.frost_lead_px as f32;
    let tx = (cx + (ux * lead).round() as i32).clamp(80, 1000);
    let ty = (cy + (uy * lead).round() as i32).clamp(135, 575);
    Some((tx, ty, (cx, cy)))
}

/// Scan defending enemy Hero / Clan Castle / heavy defense purple/red healthbars within `bounds`.
pub fn detect_capital_enemy_bars(img: &Image, diamond: (i32, i32, i32, i32)) -> Vec<(i32, i32)> {
    crate::attack::spells::detect_enemy_health_bars(img, diamond, CAPITAL_HP_SCAN_BOUNDS)
        .into_iter()
        .filter(|&(x, y)| x <= 730 && y >= 140 && y <= 600)
        .collect()
}

/// Pure density-based Frost targeting (independent of troop healthbars):
/// - Rejects cells that are frozen, `< 120px` from any detected frozen cell (Frost diameter 120px),
///   `< 120px` from any prior cast in `frost_history`, or overlapping water.
/// - Picks the remaining cell with the highest `brown_count` across the diamond.
pub const FROST_RADIUS_PX: i64 = 60;
pub const FROST_DIAMETER_PX: i64 = 120;

/// Sum `brown_count` of all non-frozen cells within `radius_px` of `(cx, cy)`.
pub fn cluster_brown_score(cells: &[FrostDensityCell], cx: i32, cy: i32, radius_px: i64) -> usize {
    let r_sq = radius_px * radius_px;
    cells
        .iter()
        .filter(|c| {
            !c.frozen && {
                let dx = (c.x - cx) as i64;
                let dy = (c.y - cy) as i64;
                dx * dx + dy * dy <= r_sq
            }
        })
        .map(|c| c.brown_count)
        .sum()
}

/// Pick best Frost target cell using `FROST_RADIUS_PX` (60px) cluster score.
/// Pass 1 avoids any overlap (`< 120px` from frozen cells or `frost_history`).
/// Pass 2 (fallback) allows overlap when no separated cluster remains.
/// Returns `(cell, cluster_score, used_overlap_fallback)`.
pub const FROST_DEPLOY_DIST_SCALE_PX: f32 = 300.0;
pub const FROST_MIN_DEPLOY_DIST_PX: i64 = 120;
pub const FROST_MIN_CELL_RATIO: f32 = 0.05;

fn pick_frost_density_target_inner(
    _img: &Image,
    cells: &[FrostDensityCell],
    frost_history: &[(i32, i32)],
    deploy_origin: Option<(i32, i32)>,
) -> Option<(FrostDensityCell, usize, f32, bool)> {
    let min_frost_dist_sq = FROST_DIAMETER_PX * FROST_DIAMETER_PX;
    let min_deploy_dist_sq = FROST_MIN_DEPLOY_DIST_PX * FROST_MIN_DEPLOY_DIST_PX;
    let is_near_frozen = |cx: i32, cy: i32| -> bool {
        cells.iter().any(|c| {
            c.frozen && {
                let dx = (cx - c.x) as i64;
                let dy = (cy - c.y) as i64;
                dx * dx + dy * dy < min_frost_dist_sq
            }
        })
    };
    let is_near_history = |cx: i32, cy: i32| -> bool {
        frost_history.iter().any(|&(fx, fy)| {
            let dx = (cx - fx) as i64;
            let dy = (cy - fy) as i64;
            dx * dx + dy * dy < min_frost_dist_sq
        })
    };
    let is_near_deploy = |cx: i32, cy: i32| -> bool {
        match deploy_origin {
            Some((ox, oy)) => {
                let dx = (cx - ox) as i64;
                let dy = (cy - oy) as i64;
                dx * dx + dy * dy < min_deploy_dist_sq
            }
            None => false,
        }
    };
    let rank_of = |c: &FrostDensityCell, score: usize| -> f32 {
        match deploy_origin {
            Some((ox, oy)) => {
                let dx = (c.x - ox) as f32;
                let dy = (c.y - oy) as f32;
                let dist = (dx * dx + dy * dy).sqrt();
                (score as f32) / (1.0 + dist / FROST_DEPLOY_DIST_SCALE_PX)
            }
            None => score as f32,
        }
    };
    let best_pass = |allow_overlap: bool, allow_near_deploy: bool, min_ratio: f32| -> Option<(FrostDensityCell, usize, f32)> {
        cells
            .iter()
            .copied()
            .filter(|c| {
                !c.frozen
                    && c.brown_ratio >= min_ratio
                    && (allow_overlap || (!is_near_frozen(c.x, c.y) && !is_near_history(c.x, c.y)))
                    && (allow_near_deploy || !is_near_deploy(c.x, c.y))
            })
            .map(|c| {
                let score = cluster_brown_score(cells, c.x, c.y, FROST_RADIUS_PX);
                let rank = rank_of(&c, score);
                (c, score, rank)
            })
            .filter(|&(_, score, _)| score > 0)
            .max_by(|&(ca, sa, ra), &(cb, sb, rb)| {
                ra.total_cmp(&rb)
                    .then_with(|| (sa, ca.brown_count).cmp(&(sb, cb.brown_count)))
            })
    };

    // Pass 1: separated (>=120px Frost), outside deploy zone (>=120px), real building cell (>=5%)
    if let Some((c, score, rank)) = best_pass(false, false, FROST_MIN_CELL_RATIO) {
        return Some((c, score, rank, false));
    }
    // Pass 2: separated (>=120px Frost), outside deploy zone (>=120px), any positive score
    if let Some((c, score, rank)) = best_pass(false, false, 0.0) {
        return Some((c, score, rank, false));
    }
    // Pass 3: map saturated fallback - allow Frost overlap / near deploy if still non-frozen
    best_pass(true, true, 0.0).map(|(c, score, rank)| (c, score, rank, true))
}

/// Log honest diagnostics explaining why each top building candidate was kept or skipped,
/// including building cells (>= 5%) rejected solely for falling outside `diamond`.
fn log_frost_eval_summary(
    img: &Image,
    cells: &[FrostDensityCell],
    frost_history: &[(i32, i32)],
    deploy_origin: (i32, i32),
    diamond: (i32, i32, i32, i32),
    picked: (FrostDensityCell, usize, f32, bool),
) {
    let min_frost_sq = FROST_DIAMETER_PX * FROST_DIAMETER_PX;
    let min_deploy_sq = FROST_MIN_DEPLOY_DIST_PX * FROST_MIN_DEPLOY_DIST_PX;
    let is_near_frozen = |cx: i32, cy: i32| -> bool {
        cells.iter().any(|c| {
            c.frozen && {
                let dx = (cx - c.x) as i64;
                let dy = (cy - c.y) as i64;
                dx * dx + dy * dy < min_frost_sq
            }
        })
    };
    let is_near_history = |cx: i32, cy: i32| -> bool {
        frost_history.iter().any(|&(fx, fy)| {
            let dx = (cx - fx) as i64;
            let dy = (cy - fy) as i64;
            dx * dx + dy * dy < min_frost_sq
        })
    };
    let is_near_deploy = |cx: i32, cy: i32| -> bool {
        let dx = (cx - deploy_origin.0) as i64;
        let dy = (cy - deploy_origin.1) as i64;
        dx * dx + dy * dy < min_deploy_sq
    };

    let mut n_frozen = 0usize;
    let mut n_low_ratio = 0usize;
    let mut n_near_frost = 0usize;
    let mut n_near_deploy = 0usize;
    let mut n_ok = 0usize;

    let mut top_cells: Vec<(FrostDensityCell, usize, f32, f32, &'static str)> = Vec::new();
    for c in cells.iter().copied() {
        if c.frozen {
            n_frozen += 1;
            continue;
        }
        if c.brown_count == 0 {
            continue;
        }
        let ddx = (c.x - deploy_origin.0) as f32;
        let ddy = (c.y - deploy_origin.1) as f32;
        let dist = (ddx * ddx + ddy * ddy).sqrt();
        let score = cluster_brown_score(cells, c.x, c.y, FROST_RADIUS_PX);
        let rank = (score as f32) / (1.0 + dist / FROST_DEPLOY_DIST_SCALE_PX);
        let status = if is_near_frozen(c.x, c.y) || is_near_history(c.x, c.y) {
            n_near_frost += 1;
            "SKIP_NEAR_FROST_<120PX"
        } else if is_near_deploy(c.x, c.y) {
            n_near_deploy += 1;
            "SKIP_NEAR_DEPLOY_<120PX"
        } else if c.brown_ratio < FROST_MIN_CELL_RATIO {
            n_low_ratio += 1;
            "SKIP_LOW_RATIO_<5%"
        } else {
            n_ok += 1;
            "OK"
        };
        top_cells.push((c, score, rank, dist, status));
    }

    // Count & sample building cells (>= 5%) inside HUD bounds but outside `diamond`
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let mut outside_hits: Vec<(i32, i32, f32, usize)> = Vec::new();
    let mut y = 65i32;
    while y <= 635 {
        let mut x = 60i32;
        while x <= 980 {
            if !is_in_capital_density_hud(x, y) && !is_inside_diamond(x, y, diamond) {
                let mut total = 0usize;
                let mut score = 0usize;
                let mut py = (y - 24).max(65);
                let py_end = (y + 24).min(635).min(ih - 1);
                while py <= py_end {
                    let mut px = (x - 24).max(60);
                    let px_end = (x + 24).min(980).min(iw - 1);
                    while px <= px_end {
                        let p = img.get_pixel(px as u32, py as u32).0;
                        total += 1;
                        if !is_strong_frost_pixel(p) {
                            score += building_pixel_score(p);
                        }
                        px += 2;
                    }
                    py += 2;
                }
                if total > 0 {
                    let ratio = score as f32 / total as f32;
                    if ratio >= FROST_MIN_CELL_RATIO {
                        outside_hits.push((x, y, ratio, score));
                    }
                }
            }
            x += 34;
        }
        y += 34;
    }
    outside_hits.sort_by(|a, b| b.3.cmp(&a.3));

    tracing::info!(
        "Frost Eval: diamond={:?} deploy=({},{}) cells={} | frozen={} near_frost={} near_deploy={} low_ratio(<5%)={} ok={} outside_diamond(>=5%)={}",
        diamond,
        deploy_origin.0,
        deploy_origin.1,
        cells.len(),
        n_frozen,
        n_near_frost,
        n_near_deploy,
        n_low_ratio,
        n_ok,
        outside_hits.len()
    );

    if !outside_hits.is_empty() {
        let preview: Vec<String> = outside_hits
            .iter()
            .take(5)
            .map(|&(ox, oy, r, sc)| format!("({},{}) score={} ({:.1}%)", ox, oy, sc, r * 100.0))
            .collect();
        tracing::info!("Frost Eval OUTSIDE_DIAMOND (top {}): {}", preview.len(), preview.join(", "));
    }

    top_cells.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (i, &(c, score, rank, dist, status)) in top_cells.iter().take(8).enumerate() {
        tracing::info!(
            "Frost Eval Cand #{}: ({},{}) status={} rank={:.1} cluster_score={} cell_score={} ({:.1}%) dist={:.0}px",
            i + 1,
            c.x,
            c.y,
            status,
            rank,
            score,
            c.brown_count,
            c.brown_ratio * 100.0,
            dist
        );
    }

    let (best, p_score, p_rank, overlap_fb) = picked;
    let pass_name = if overlap_fb {
        "PASS3_OVERLAP_FALLBACK"
    } else if best.brown_ratio >= FROST_MIN_CELL_RATIO {
        "PASS1_NORMAL"
    } else {
        "PASS2_LOW_RATIO_FALLBACK"
    };
    tracing::info!(
        "Frost Eval PICK: ({},{}) via {} rank={:.1} score={} cell_score={} ({:.1}%)",
        best.x,
        best.y,
        pass_name,
        p_rank,
        p_score,
        best.brown_count,
        best.brown_ratio * 100.0
    );
}

/// Pick best Frost target ranked by `cluster_score / (1.0 + dist_to_deploy / 300.0)`.
/// Returns `(cell, cluster_score, rank_score, used_overlap_fallback)`.
pub fn pick_frost_density_target_near_deploy(
    img: &Image,
    cells: &[FrostDensityCell],
    frost_history: &[(i32, i32)],
    deploy_origin: (i32, i32),
) -> Option<(FrostDensityCell, usize, f32, bool)> {
    pick_frost_density_target_inner(img, cells, frost_history, Some(deploy_origin))
}

pub fn pick_frost_density_target_with_score(
    img: &Image,
    cells: &[FrostDensityCell],
    frost_history: &[(i32, i32)],
) -> Option<(FrostDensityCell, usize, bool)> {
    pick_frost_density_target_inner(img, cells, frost_history, None)
        .map(|(c, score, _, overlap)| (c, score, overlap))
}

pub fn pick_frost_density_target_from_cells(
    img: &Image,
    cells: &[FrostDensityCell],
    frost_history: &[(i32, i32)],
) -> Option<FrostDensityCell> {
    pick_frost_density_target_with_score(img, cells, frost_history).map(|(c, _, _)| c)
}

/// Convenience wrapper running `score_frost_density_grid` then `pick_frost_density_target_from_cells`.
pub fn pick_frost_density_target(
    img: &Image,
    frost_history: &[(i32, i32)],
    diamond: (i32, i32, i32, i32),
) -> Option<FrostDensityCell> {
    let (cells, _) = score_frost_density_grid(img, diamond);
    pick_frost_density_target_from_cells(img, &cells, frost_history)
}

/// Smart Frost targeting:
/// 1) Filter out lone healthbar outliers (>260px away in first 8s) & reject pine tree region (x > 720).
/// 2) Prefer active enemy defense/hero bars within 160px of the Super Miner cluster.
/// 3) Otherwise lead ahead along movement vector, strictly enforcing minimum 140px spacing from prior Frost casts.
pub fn predict_frost_target_safe(
    img: &Image,
    bars: &[HealthBarHit],
    deploy_origin: (i32, i32),
    prev_cluster: Option<(i32, i32)>,
    frost_history: &[(i32, i32)],
    roi: &CapitalRoiConfig,
    diamond: (i32, i32, i32, i32),
    elapsed_since_deploy_secs: f32,
) -> Option<(i32, i32, (i32, i32))> {
    let usable: Vec<HealthBarHit> = bars
        .iter()
        .copied()
        .filter(|h| {
            if h.x > 720 || !is_inside_diamond(h.x, h.y, diamond) {
                return false;
            }
            if elapsed_since_deploy_secs <= 8.0 && bars.len() == 1 {
                let dx = (h.x - deploy_origin.0) as f32;
                let dy = (h.y - deploy_origin.1) as f32;
                if (dx * dx + dy * dy).sqrt() > 260.0 {
                    return false;
                }
            }
            true
        })
        .collect();

    let (mut tx, mut ty, cl) = predict_frost_target(&usable, deploy_origin, prev_cluster, frost_history, roi)?;
    let (cells, _) = score_frost_density_grid(img, diamond);
    let is_near_frozen_cell = |cx: i32, cy: i32, radius_px: i64| -> bool {
        let r_sq = radius_px * radius_px;
        cells.iter().any(|c| {
            c.frozen && {
                let dx = (cx - c.x) as i64;
                let dy = (cy - c.y) as i64;
                dx * dx + dy * dy <= r_sq
            }
        })
    };

    // If an unfrozen enemy defense/hero bar is active in front of Super Miners (within 165px), freeze it directly.
    let min_spacing_sq = 140i64 * 140i64;
    let enemy_bars = detect_capital_enemy_bars(img, diamond);
    let nearby_enemy = enemy_bars.into_iter().find(|&(ex, ey)| {
        let dx = (ex - cl.0) as i64;
        let dy = (ey - cl.1) as i64;
        let dist_sq = dx * dx + dy * dy;
        let not_covered = frost_history.iter().all(|&(fx, fy)| {
            let fdx = (ex - fx) as i64;
            let fdy = (ey - fy) as i64;
            fdx * fdx + fdy * fdy >= min_spacing_sq
        });
        dist_sq <= 165 * 165
            && not_covered
            && !is_patch_frozen(img, ex, ey)
            && !is_near_frozen_cell(ex, ey, 120)
    });

    if let Some((ex, ey)) = nearby_enemy {
        tx = ex;
        ty = ey;
    }

    // Clamp inside diamond BEFORE spacing/frozen checks so clamped fallback `(cl + dcx)/2`
    // cannot bypass frozen-zone and spacing protection.
    if !is_inside_diamond(tx, ty, diamond) {
        let (dcx, dcy) = diamond_center(diamond);
        tx = (cl.0 + dcx) / 2;
        ty = (cl.1 + dcy) / 2;
    }

    // Never cast Frost within 135px of any prior cast, over water, or within 120px of any frozen cell (2x 60px radius).
    let is_too_close = frost_history.iter().any(|&(fx, fy)| {
        let dx = (tx - fx) as i64;
        let dy = (ty - fy) as i64;
        dx * dx + dy * dy < 135 * 135
    });
    if is_too_close
        || is_patch_frozen(img, tx, ty)
        || is_near_frozen_cell(tx, ty, 120)
        || is_patch_water(img, tx, ty)
    {
        let not_near_history = |cx: i32, cy: i32| -> bool {
            frost_history.iter().all(|&(fx, fy)| {
                let dx = (cx - fx) as i64;
                let dy = (cy - fy) as i64;
                dx * dx + dy * dy >= 135 * 135
            })
        };
        let pick_best = |max_dist_sq: Option<i64>| -> Option<FrostDensityCell> {
            cells
                .iter()
                .copied()
                .filter(|c| {
                    !c.frozen
                        && !is_near_frozen_cell(c.x, c.y, 120)
                        && c.brown_count > 0
                            && not_near_history(c.x, c.y)
                        && max_dist_sq.map_or(true, |lim| {
                            let dx = (c.x - cl.0) as i64;
                            let dy = (c.y - cl.1) as i64;
                            dx * dx + dy * dy <= lim
                        })
                })
                .max_by(|a, b| {
                    a.brown_count.cmp(&b.brown_count).then_with(|| {
                        let da = (a.x - cl.0) as i64 * (a.x - cl.0) as i64
                            + (a.y - cl.1) as i64 * (a.y - cl.1) as i64;
                        let db = (b.x - cl.0) as i64 * (b.x - cl.0) as i64
                            + (b.y - cl.1) as i64 * (b.y - cl.1) as i64;
                        db.cmp(&da)
                    })
                })
        };

        if let Some(best_cell) = pick_best(Some(260 * 260)).or_else(|| pick_best(None)) {
            tx = best_cell.x;
            ty = best_cell.y;
        } else if is_too_close {
            // Shift target along district axis toward diamond center by 140px
            let (dcx, dcy) = diamond_center(diamond);
            let vx = (dcx - tx) as f32;
            let vy = (dcy - ty) as f32;
            let mag = (vx * vx + vy * vy).sqrt().max(1.0);
            tx = (tx as f32 + (vx / mag) * 140.0).round() as i32;
            ty = (ty as f32 + (vy / mag) * 140.0).round() as i32;
        }
    }

    if !is_inside_diamond(tx, ty, diamond) {
        let (dcx, dcy) = diamond_center(diamond);
        tx = (cl.0 + dcx) / 2;
        ty = (cl.1 + dcy) / 2;
    }
    Some((tx.clamp(80, 920), ty.clamp(135, 575), cl))
}

/// One sampled grid cell for diagnostic Frost target density (brown buildings vs active frost glow).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrostDensityCell {
    pub x: i32,
    pub y: i32,
    pub total: usize,
    pub brown_count: usize,
    pub frost_count: usize,
    pub brown_ratio: f32,
    pub frost_ratio: f32,
    pub frozen: bool,
}

/// Bright icy-cyan pixel of an active Frost Spell aura, stricter than `is_frost_glow_pixel`
/// so pale grey cliffs (`~184,189,212` / `max 201,207,231`) and thin rivers are not flagged as frozen.
pub fn is_strong_frost_pixel(p: [u8; 4]) -> bool {
    let (r, g, b) = (p[0], p[1], p[2]);
    b >= 225 && g >= 215 && b > r.saturating_add(38) && g > r.saturating_add(24)
}

/// Reference RGB palettes sampled directly from Clan Capital buildings.
pub const BUILDING_RED_PALETTE: [[u8; 3]; 3] = [
    [0xFF, 0x7D, 0x6B],
    [0xA5, 0x30, 0x31],
    [0xF8, 0x59, 0x51],
];
pub const BUILDING_GOLD_PALETTE: [[u8; 3]; 3] = [
    [0xE9, 0xCA, 0x20],
    [0xE9, 0xB5, 0x24],
    [0xF7, 0xB2, 0x21],
];
pub const BUILDING_BROWN_PALETTE: [[u8; 3]; 3] = [
    [0x97, 0x59, 0x3C],
    [0xC5, 0x50, 0x30],
    [0x4A, 0x20, 0x10],
];

pub const BUILDING_RED_TOL_SQ: i32 = 35 * 35;
pub const BUILDING_GOLD_TOL_SQ: i32 = 35 * 35;
pub const BUILDING_BROWN_TOL_SQ: i32 = 25 * 25;

fn is_near_rgb_palette(p: [u8; 4], palette: &[[u8; 3]], max_dist_sq: i32) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    palette.iter().any(|c| {
        let dr = r - c[0] as i32;
        let dg = g - c[1] as i32;
        let db = b - c[2] as i32;
        dr * dr + dg * dg + db * db <= max_dist_sq
    })
}

/// Weighted building pixel score prioritizing heavy defenses -> max-level gold -> brown base:
/// - Red (`#FF7D6B`, `#A53031`, `#F85951`, tol=35) -> `3`
/// - Gold (`#E9CA20`, `#E9B524`, `#F7B221`, tol=35) -> `2`
/// - Brown (`#97593C`, `#C55030`, `#4A2010`, tol=25) -> `1`
/// - Frost / water / non-building -> `0`
pub fn building_pixel_score(p: [u8; 4]) -> usize {
    if is_strong_frost_pixel(p) || is_water_pixel(p) {
        return 0;
    }
    if is_near_rgb_palette(p, &BUILDING_RED_PALETTE, BUILDING_RED_TOL_SQ) {
        3
    } else if is_near_rgb_palette(p, &BUILDING_GOLD_PALETTE, BUILDING_GOLD_TOL_SQ) {
        2
    } else if is_near_rgb_palette(p, &BUILDING_BROWN_PALETTE, BUILDING_BROWN_TOL_SQ) {
        1
    } else {
        0
    }
}

/// True if `p` matches any building reference palette (red, gold, or brown).
pub fn is_building_brown_pixel(p: [u8; 4]) -> bool {
    building_pixel_score(p) > 0
}

/// Score a grid inside `diamond` for brown building density while flagging already-frozen cells.
/// Returns `(all_cells, top_non_frozen_picks)` with `>= 95px` spacing between picks.
pub fn score_frost_density_grid(
    img: &Image,
    diamond: (i32, i32, i32, i32),
) -> (Vec<FrostDensityCell>, Vec<FrostDensityCell>) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let step = 34i32;
    let half = 24i32;
    let mut cells: Vec<FrostDensityCell> = Vec::new();

    let mut y = 65i32;
    while y <= 635 {
        let mut x = 60i32;
        while x <= 980 {
            if !is_in_capital_density_hud(x, y) && is_inside_diamond(x, y, diamond) {
                let mut total = 0usize;
                let mut brown_count = 0usize;
                let mut frost_count = 0usize;
                let mut py = (y - half).max(65);
                let py_end = (y + half).min(635).min(ih - 1);
                while py <= py_end {
                    let mut px = (x - half).max(60);
                    let px_end = (x + half).min(980).min(iw - 1);
                    while px <= px_end {
                        let p = img.get_pixel(px as u32, py as u32).0;
                        total += 1;
                        if is_strong_frost_pixel(p) {
                            frost_count += 1;
                        } else {
                            brown_count += building_pixel_score(p);
                        }
                        px += 2;
                    }
                    py += 2;
                }
                if total > 0 {
                    let brown_ratio = brown_count as f32 / total as f32;
                    let frost_ratio = frost_count as f32 / total as f32;
                    let frozen = frost_count >= 28 || frost_ratio >= 0.05;
                    cells.push(FrostDensityCell {
                        x,
                        y,
                        total,
                        brown_count,
                        frost_count,
                        brown_ratio,
                        frost_ratio,
                        frozen,
                    });
                }
            }
            x += step;
        }
        y += step;
    }

    let mut ranked: Vec<FrostDensityCell> = cells
        .iter()
        .copied()
        .filter(|c| !c.frozen)
        .collect();
    ranked.sort_by(|a, b| b.brown_count.cmp(&a.brown_count));
    let mut top_picks: Vec<FrostDensityCell> = Vec::new();
    let min_dist_sq = 95i64 * 95i64;
    for c in ranked {
        if c.brown_count == 0 {
            break;
        }
        let too_close = top_picks.iter().any(|p| {
            let dx = (c.x - p.x) as i64;
            let dy = (c.y - p.y) as i64;
            dx * dx + dy * dy < min_dist_sq
        });
        if !too_close {
            top_picks.push(c);
            if top_picks.len() >= 5 {
                break;
            }
        }
    }
    (cells, top_picks)
}

fn sample_patch_frost_and_water(img: &Image, cx: i32, cy: i32) -> (usize, usize, usize) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let half = 24i32;
    let mut total = 0usize;
    let mut frost_count = 0usize;
    let mut water_count = 0usize;
    let mut py = (cy - half).max(0);
    let py_end = (cy + half).min(ih - 1);
    while py <= py_end {
        let mut px = (cx - half).max(0);
        let px_end = (cx + half).min(iw - 1);
        while px <= px_end {
            let p = img.get_pixel(px as u32, py as u32).0;
            total += 1;
            if is_strong_frost_pixel(p) {
                frost_count += 1;
            } else if is_water_pixel(p) {
                water_count += 1;
            }
            px += 2;
        }
        py += 2;
    }
    (total, frost_count, water_count)
}

/// True if the 48x48 patch around `(cx, cy)` is already covered by an active Frost aura.
pub fn is_patch_frozen(img: &Image, cx: i32, cy: i32) -> bool {
    let (total, frost_count, _) = sample_patch_frost_and_water(img, cx, cy);
    total > 0 && (frost_count >= 28 || (frost_count as f32 / total as f32) >= 0.05)
}

/// True if the 48x48 patch around `(cx, cy)` overlaps river/pond water (e.g., bridges).
pub fn is_patch_water(img: &Image, cx: i32, cy: i32) -> bool {
    let (_, _, water_count) = sample_patch_frost_and_water(img, cx, cy);
    water_count >= 12
}

/// Draw diagnostic overlay of frozen cells (cyan), brown density cells (yellow/green), and Top 5 picks.
pub fn draw_frost_density_overlay(
    ov: &mut Image,
    cells: &[FrostDensityCell],
    top_picks: &[FrostDensityCell],
) {
    for c in cells {
        if c.frozen {
            draw_rect(ov, c.x - 13, c.y - 13, 26, 26, (0, 210, 255, 255), 1);
            draw_text_5x7(ov, c.x - 3, c.y - 3, "F", 1, (0, 210, 255, 255));
        } else if c.brown_ratio >= 0.05 {
            draw_rect(ov, c.x - 13, c.y - 13, 26, 26, (40, 220, 80, 255), 1);
        } else if c.brown_ratio >= 0.05 {
            draw_rect(ov, c.x - 13, c.y - 13, 26, 26, (255, 200, 40, 255), 1);
        }
    }
    for (i, p) in top_picks.iter().enumerate() {
        draw_rect(ov, p.x - 20, p.y - 20, 40, 40, (0, 255, 110, 255), 3);
        let lbl = format!("#{} {}%", i + 1, (p.brown_ratio * 100.0).round() as u32);
        draw_text_5x7(ov, (p.x - 18).max(2), (p.y - 30).max(2), &lbl, 1, (0, 255, 110, 255));
    }
}

pub const CAPITAL_LIGHTNING_MAX_DIST_PX: i32 = 220;
pub const CAPITAL_LIGHTNING_COOLDOWN_MS: u64 = 1200;

/// Pick the nearest enemy defense/hero healthbar within `max_dist_px` of the visible Super Miner healthbar cluster.
pub fn pick_lightning_target(
    enemy_bars: &[(i32, i32)],
    troop_bars: &[HealthBarHit],
    diamond: (i32, i32, i32, i32),
    max_dist_px: i32,
) -> Option<(i32, i32)> {
    if enemy_bars.is_empty() || troop_bars.is_empty() {
        return None;
    }
    let sx: i64 = troop_bars.iter().map(|h| h.x as i64).sum();
    let sy: i64 = troop_bars.iter().map(|h| h.y as i64).sum();
    let n = troop_bars.len() as i64;
    let cx = (sx / n) as i32;
    let cy = (sy / n) as i32;
    let max_d_sq = (max_dist_px as i64) * (max_dist_px as i64);

    enemy_bars
        .iter()
        .copied()
        .filter(|&(ex, ey)| is_inside_diamond(ex, ey, diamond))
        .map(|(ex, ey)| {
            let dx = (ex - cx) as i64;
            let dy = (ey - cy) as i64;
            ((ex, ey), dx * dx + dy * dy)
        })
        .filter(|&(_, d_sq)| d_sq <= max_d_sq)
        .min_by_key(|&(_, d_sq)| d_sq)
        .map(|(pt, _)| pt)
}

/// Summary of running a single Clan Capital District battle.
#[derive(Debug, Clone)]
pub struct CapitalBattleOutcome {
    pub executed: bool,
    pub super_miners_deployed: u32,
    pub frosts_cast: u32,
    pub deploy_point: Option<(i32, i32)>,
    pub returned_to_raid_map: bool,
    pub elapsed_secs: f32,
    pub note: String,
}

async fn tap_with_jitter(bot: &Bot, x: i32, y: i32, jitter: i32) -> Result<()> {
    check_control().await?;
    let tx = (x + rand_range(-jitter, jitter)).clamp(40, 1040);
    let ty = (y + rand_range(-jitter, jitter)).clamp(120, 620);
    bot.emulator.tap(tx, ty).await?;
    Ok(())
}

/// Execute one Clan Capital District battle on `AttackPageCapital`.
pub async fn run_capital_single_battle(
    bot: &mut Bot,
    roi: &CapitalRoiConfig,
    assets: &AttackBarAssets,
    dump_dir: Option<&Path>,
) -> Result<CapitalBattleOutcome> {
    let started = Instant::now();
    let analyzer = ColorAnalyzer::new();
    let atk_roi = AttackRoiConfig::default();

    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let enter_deadline = Instant::now() + Duration::from_secs(28);
    while !is_attack_page_capital(&analyzer, &screen, &bot.screen_cfg)
        && !is_capital_battle_hud_visible(&analyzer, &screen, &bot.screen_cfg)
        && Instant::now() < enter_deadline
    {
        if detect_screen(&analyzer, &screen, &bot.screen_cfg) == ScreenStep::ConfirmAttackWindow {
            let crops_dir = dump_dir
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| xbemod_common::logs_path("capital_crops"));
            let shot_path = crops_dir.join("capital_gold_almost_full.png");
            let saved_path = if std::fs::create_dir_all(&crops_dir).is_ok()
                && screen.save(&shot_path).is_ok()
            {
                Some(shot_path)
            } else {
                None
            };
            tracing::warn!(
                "Capital Battle: ConfirmAttackWindow (Capital Gold almost full) terdeteksi | saved={:?} -> tap Cancel {:?}",
                saved_path,
                bot.screen_cfg.confirm_attack_close
            );
            tap_rect_random(&*bot.emulator, bot.screen_cfg.confirm_attack_close).await?;
            sleep_control(Duration::from_millis(800)).await?;
            return Ok(CapitalBattleOutcome {
                executed: false,
                super_miners_deployed: 0,
                frosts_cast: 0,
                deploy_point: None,
                returned_to_raid_map: false,
                elapsed_secs: started.elapsed().as_secs_f32(),
                note: "storage_almost_full".to_string(),
            });
        }
        sleep_control(Duration::from_millis(300)).await?;
        screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    }

    if !is_attack_page_capital(&analyzer, &screen, &bot.screen_cfg)
        && !is_capital_battle_hud_visible(&analyzer, &screen, &bot.screen_cfg)
    {
        return Ok(CapitalBattleOutcome {
            executed: false,
            super_miners_deployed: 0,
            frosts_cast: 0,
            deploy_point: None,
            returned_to_raid_map: false,
            elapsed_secs: started.elapsed().as_secs_f32(),
            note: "not_on_attack_page_capital".to_string(),
        });
    }

    let _ = atk_roi;
    let bar = scan_capital_attack_bar(bot, &screen, assets);
    let Some(sm_slot) = find_slot_by_name(&bar, "superminer", Some(UnitKind::Troop)).cloned() else {
        return Ok(CapitalBattleOutcome {
            executed: false,
            super_miners_deployed: 0,
            frosts_cast: 0,
            deploy_point: None,
            returned_to_raid_map: false,
            elapsed_secs: started.elapsed().as_secs_f32(),
            note: "no_super_miner_in_attack_bar".to_string(),
        });
    };
    let battleram_slot_init = find_slot_by_name(&bar, "battleram", Some(UnitKind::Troop)).cloned();
    let frost_slot_init = find_slot_by_name(&bar, "frost", Some(UnitKind::Spell)).cloned();
    let graveyard_slot_init = find_slot_by_name(&bar, "graveyard", Some(UnitKind::Spell)).cloned();
    let lightning_slot_init = find_slot_by_name(&bar, "lightning", Some(UnitKind::Spell)).cloned();
    let battleram_remaining = battleram_slot_init.as_ref().map(|s| s.amount).unwrap_or(0);
    let mut frost_remaining = frost_slot_init.as_ref().map(|s| s.amount).unwrap_or(0);
    let graveyard_remaining = graveyard_slot_init.as_ref().map(|s| s.amount).unwrap_or(0);
    let mut lightning_remaining = lightning_slot_init.as_ref().map(|s| s.amount).unwrap_or(0);
    let initial_sm_count = sm_slot.amount;
    tracing::info!(
        "Capital Battle: awal bar SuperMiner=x{}@({},{}) BattleRamp=x{} FrostSpell=x{} GraveyardSpell=x{} LightningSpell=x{}",
        initial_sm_count,
        sm_slot.tap_x,
        sm_slot.tap_y,
        battleram_remaining,
        frost_remaining,
        graveyard_remaining,
        lightning_remaining
    );

    // Center camera on `pillar_693_543.png` (no zoom-out) & compute dynamic Capital diamond.
    let (centered_screen, scenery_res) = center_capital_camera(bot, 35, 3).await?;
    let diamond = scenery_res.diamond;
    tracing::info!(
        "Capital Battle: scenery measured={} zoom={:.3} diamond={:?}",
        scenery_res.measured,
        scenery_res.zoom,
        diamond
    );

    // Select SuperMiner FIRST so the deployable white border pulses brightly, then scan 3 frames.
    bot.emulator.tap(sm_slot.tap_x, sm_slot.tap_y).await?;
    sleep_control(Duration::from_millis(180)).await?;
    let candidates = find_capital_deploy_candidates_multiframe(bot, &centered_screen, diamond, 2).await?;
    if candidates.is_empty() {
        return Ok(CapitalBattleOutcome {
            executed: false,
            super_miners_deployed: 0,
            frosts_cast: 0,
            deploy_point: None,
            returned_to_raid_map: false,
            elapsed_secs: started.elapsed().as_secs_f32(),
            note: "no_deploy_candidates".to_string(),
        });
    }

    if let Some(dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
        let mut ov = screen.clone();
        for (i, &(cx, cy)) in candidates.iter().enumerate() {
            let col = if i == 0 { (0, 255, 0, 255) } else { (255, 220, 0, 255) };
            draw_rect(&mut ov, cx - 8, cy - 8, 16, 16, col, 2);
        }
        draw_diamond_overlay(&mut ov, diamond);
        let _ = ov.save(dir.join("capital_deploy_candidates.png"));
    }

    // Keep SuperMiner SELECTED the whole time during 1-tap verification so NO adjacent card
    // (like FrostSpell) ever expands over SuperMiner's "x10" badge!
    // Measure white-pixel XOR diff directly on SuperMiner's settled selected badge region.
    let badge_rect = (
        (sm_slot.tap_x - 35).max(0) as u32,
        620u32,
        95u32.min(screen.width().saturating_sub((sm_slot.tap_x - 35).max(0) as u32)),
        60u32.min(screen.height().saturating_sub(620)),
    );
    let badge_diff = |a: &Image, b: &Image| -> usize {
        let mut changed = 0usize;
        for y in badge_rect.1..(badge_rect.1 + badge_rect.3) {
            for x in badge_rect.0..(badge_rect.0 + badge_rect.2) {
                let pa = a.get_pixel(x, y).0;
                let pb = b.get_pixel(x, y).0;
                let wa = pa[0].min(pa[1]).min(pa[2]) >= 210;
                let wb = pb[0].min(pb[1]).min(pb[2]) >= 210;
                if wa != wb {
                    changed += 1;
                }
            }
        }
        changed
    };

    // Capture settled baseline while SuperMiner is selected (after brief settle).
    sleep_control(Duration::from_millis(260)).await?;
    let mut ref_selected = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if let Some(dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
        let c = image::imageops::crop_imm(&ref_selected, badge_rect.0, badge_rect.1, badge_rect.2, badge_rect.3).to_image();
        let _ = c.save(dir.join("sm_badge_before.png"));
    }

    let mut confirmed_pt: Option<(i32, i32)> = None;
    let mut deployed_count = 0u32;

    for (idx, &(cx, cy)) in candidates.iter().enumerate() {
        tap_with_jitter(bot, cx, cy, 3).await?;
        sleep_control(Duration::from_millis(260)).await?;

        let post = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let diff_px = badge_diff(&ref_selected, &post);
        if diff_px >= 25 || initial_sm_count == 1 {
            confirmed_pt = Some((cx, cy));
            deployed_count += 1;
            let expected_rem = initial_sm_count.saturating_sub(1);
            tracing::info!(
                "Capital Battle: deploy point terkonfirmasi di ({},{}) kandidat #{} (badge_diff={}px >= 25) -> dump sisa {} SuperMiner!",
                cx,
                cy,
                idx + 1,
                diff_px,
                expected_rem
            );
            if let Some(dir) = dump_dir {
                let c = image::imageops::crop_imm(&post, badge_rect.0, badge_rect.1, badge_rect.2, badge_rect.3).to_image();
                let _ = c.save(dir.join("sm_badge_after.png"));
            }
            for _ in 0..expected_rem {
                tap_with_jitter(bot, cx, cy, 4).await?;
                deployed_count += 1;
                sleep_control(Duration::from_millis(90)).await?;
            }
            break;
        } else {
            tracing::warn!(
                "Capital Battle: kandidat #{} ({},{}) BLOCKED (badge_diff={}px < 25), pindah kandidat berikutnya",
                idx + 1,
                cx,
                cy,
                diff_px
            );
            ref_selected = post;
        }
    }

    let Some(deploy_origin) = confirmed_pt else {
        return Ok(CapitalBattleOutcome {
            executed: false,
            super_miners_deployed: 0,
            frosts_cast: 0,
            deploy_point: None,
            returned_to_raid_map: false,
            elapsed_secs: started.elapsed().as_secs_f32(),
            note: "all_deploy_candidates_rejected".to_string(),
        });
    };

    let mut battlerams_cast = 0u32;
    if battleram_remaining > 0 {
        if let Some(br) = &battleram_slot_init {
            tracing::info!(
                "Capital Battle: deploy {} BattleRamp di start point SuperMiner ({},{})",
                battleram_remaining,
                deploy_origin.0,
                deploy_origin.1
            );
            bot.emulator.tap(br.tap_x, br.tap_y).await?;
            sleep_control(Duration::from_millis(140)).await?;
            for _ in 0..battleram_remaining {
                tap_with_jitter(bot, deploy_origin.0, deploy_origin.1, 6).await?;
                battlerams_cast += 1;
                sleep_control(Duration::from_millis(110)).await?;
            }
        }
    }

    let mut graveyards_cast = 0u32;
    if graveyard_remaining > 0 {
        if let Some(gs) = &graveyard_slot_init {
            tracing::info!(
                "Capital Battle: deploy {} GraveyardSpell di start point SuperMiner ({},{})",
                graveyard_remaining,
                deploy_origin.0,
                deploy_origin.1
            );
            bot.emulator.tap(gs.tap_x, gs.tap_y).await?;
            sleep_control(Duration::from_millis(140)).await?;
            for _ in 0..graveyard_remaining {
                tap_with_jitter(bot, deploy_origin.0, deploy_origin.1, 6).await?;
                graveyards_cast += 1;
                sleep_control(Duration::from_millis(140)).await?;
            }
        }
    }

    tracing::info!(
        "Capital Battle: {} SuperMiner dideploy keroyokan di ({},{}); BattleRamp={} Graveyard={} Frost={} Lightning={} | tunggu 2.5s sebelum tracking healthbar & spell",
        deployed_count,
        deploy_origin.0,
        deploy_origin.1,
        battlerams_cast,
        graveyards_cast,
        frost_remaining,
        lightning_remaining
    );
    sleep_control(Duration::from_millis(2500)).await?;

    // Track healthbars & cast Frost / Lightning Spells near Super Miner movement.
    // Track remaining counts locally so card selection scaling never falsely zeroes them out.
    let mut frost_history: Vec<(i32, i32)> = Vec::new();
    let mut last_frost_at: Option<Instant> = None;
    let mut last_lightning_at: Option<Instant> = None;
    let mut frosts_cast = 0u32;
    let mut lightnings_cast = 0u32;
    let mut poll_tick = 0u32;
    let frost_cooldown = Duration::from_millis(roi.frost_cooldown_ms);
    let lightning_cooldown = Duration::from_millis(CAPITAL_LIGHTNING_COOLDOWN_MS);
    let battle_deadline = Instant::now() + Duration::from_secs(roi.capital_max_battle_secs);

    while Instant::now() < battle_deadline {
        check_control().await?;
        let frame = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;

        if is_next_raid_capital(&analyzer, &frame, &bot.screen_cfg) {
            tracing::info!("Capital Battle: NextRaidCapital terdeteksi -> tap random (460, 650, 160, 55)");
            tap_rect_random(&*bot.emulator, (460, 650, 160, 55)).await?;
            sleep_control(Duration::from_millis(1500)).await?;
            continue;
        }
        if is_return_map_capital(&analyzer, &frame, &bot.screen_cfg)
            || is_next_raid_capital(&analyzer, &frame, &bot.screen_cfg)
            || is_capital_raid_map(&analyzer, &frame, &bot.screen_cfg)
        {
            tracing::info!("Capital Battle: battle selesai (ReturnMapCapital / NextRaidCapital / CapitalRaidMap terdeteksi)");
            break;
        }

        if !is_capital_battle_hud_visible(&analyzer, &frame, &bot.screen_cfg)
            && !is_attack_page_capital(&analyzer, &frame, &bot.screen_cfg)
        {
            sleep_control(Duration::from_millis(450)).await?;
            continue;
        }

        poll_tick += 1;
        let frost_cd_ok = last_frost_at
            .map(|t| t.elapsed() >= frost_cooldown)
            .unwrap_or(true);
        let lightning_cd_ok = last_lightning_at
            .map(|t| t.elapsed() >= lightning_cooldown)
            .unwrap_or(true);
        let need_frost = frost_remaining > 0 && frost_cd_ok && frost_slot_init.is_some();
        let need_lightning = lightning_remaining > 0 && lightning_cd_ok && lightning_slot_init.is_some();

        if need_frost {
            if let Some(fs) = &frost_slot_init {
                let (d_cells, d_top) = score_frost_density_grid(&frame, diamond);
                let frozen_count = d_cells.iter().filter(|c| c.frozen).count();
                if poll_tick == 1 || poll_tick % 10 == 0 {
                    tracing::info!(
                        "Capital Battle [tick {}]: frost_rem={} lightning_rem={} frozen_cells={} (density-only)",
                        poll_tick,
                        frost_remaining,
                        lightning_remaining,
                        frozen_count
                    );
                }
                if let Some((best, cluster_score, rank_score, overlap_fb)) = pick_frost_density_target_near_deploy(&frame, &d_cells, &frost_history, deploy_origin) {
                    log_frost_eval_summary(
                        &frame,
                        &d_cells,
                        &frost_history,
                        deploy_origin,
                        diamond,
                        (best, cluster_score, rank_score, overlap_fb),
                    );
                    let (fx, fy) = (best.x, best.y);
                    let ddx = (fx - deploy_origin.0) as f32;
                    let ddy = (fy - deploy_origin.1) as f32;
                    let deploy_dist = (ddx * ddx + ddy * ddy).sqrt();
                    tracing::info!(
                        "Capital Battle: Frost #{} (rem={}) cluster target ({},{}) rank={:.1} score={} dist={:.0}px deploy=({},{}) cell_score={} ({:.1}%) overlap={} frozen_cells={}",
                        frosts_cast + 1,
                        frost_remaining,
                        fx,
                        fy,
                        rank_score,
                        cluster_score,
                        deploy_dist,
                        deploy_origin.0,
                        deploy_origin.1,
                        best.brown_count,
                        best.brown_ratio * 100.0,
                        overlap_fb,
                        frozen_count
                    );
                    if let Some(dir) = dump_dir {
                        let _ = std::fs::create_dir_all(dir);
                        let idx = frosts_cast + 1;
                        let _ = frame.save(dir.join(format!("frost_cast_{:02}_raw.png", idx)));
                        let mut ov = frame.clone();
                        draw_diamond_overlay(&mut ov, diamond);
                        draw_frost_density_overlay(&mut ov, &d_cells, &d_top);
                        draw_rect(&mut ov, fx - 14, fy - 14, 28, 28, (0, 220, 255, 255), 3);
                        let _ = ov.save(dir.join(format!("frost_cast_{:02}.png", idx)));
                    }

                    bot.emulator.tap(fs.tap_x, fs.tap_y).await?;
                    sleep_control(Duration::from_millis(140)).await?;
                    tap_with_jitter(bot, fx, fy, 4).await?;
                    frost_history.push((fx, fy));
                    last_frost_at = Some(Instant::now());
                    frost_remaining = frost_remaining.saturating_sub(1);
                    frosts_cast += 1;
                    sleep_control(Duration::from_millis(300)).await?;
                    continue;
                }
            }
        }

        if need_lightning {
            if let Some(ls) = &lightning_slot_init {
                let (d_cells, d_top) = score_frost_density_grid(&frame, diamond);
                if let Some(best) = d_cells
                    .iter()
                    .copied()
                    .filter(|c| c.brown_count > 0)
                    .max_by_key(|c| c.brown_count)
                {
                    let (lx, ly) = (best.x, best.y);
                    tracing::info!(
                        "Capital Battle: Lightning #{} (rem={}) density target ({},{}) brown={} ({:.1}%)",
                        lightnings_cast + 1,
                        lightning_remaining,
                        lx,
                        ly,
                        best.brown_count,
                        best.brown_ratio * 100.0
                    );
                    if let Some(dir) = dump_dir {
                        let _ = std::fs::create_dir_all(dir);
                        let idx = lightnings_cast + 1;
                        let _ = frame.save(dir.join(format!("lightning_cast_{:02}_raw.png", idx)));
                        let mut ov = frame.clone();
                        draw_diamond_overlay(&mut ov, diamond);
                        draw_frost_density_overlay(&mut ov, &d_cells, &d_top);
                        draw_rect(&mut ov, lx - 14, ly - 14, 28, 28, (255, 255, 0, 255), 3);
                        let _ = ov.save(dir.join(format!("lightning_cast_{:02}.png", idx)));
                    }

                    bot.emulator.tap(ls.tap_x, ls.tap_y).await?;
                    sleep_control(Duration::from_millis(140)).await?;
                    tap_with_jitter(bot, lx, ly, 4).await?;
                    last_lightning_at = Some(Instant::now());
                    lightning_remaining = lightning_remaining.saturating_sub(1);
                    lightnings_cast += 1;
                    sleep_control(Duration::from_millis(300)).await?;
                    continue;
                }
            }
        }

        sleep_control(Duration::from_millis(450)).await?;
    }

    // Wait for ReturnMapCapital and tap back to CapitalRaidMap
    let mut returned_to_raid_map = false;
    let ret_deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < ret_deadline {
        check_control().await?;
        let frame = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if is_capital_raid_map(&analyzer, &frame, &bot.screen_cfg) {
            returned_to_raid_map = true;
            break;
        }
        if is_next_raid_capital(&analyzer, &frame, &bot.screen_cfg) {
            tracing::info!("Capital Battle: NextRaidCapital terdeteksi -> tap random (460, 650, 160, 55)");
            tap_rect_random(&*bot.emulator, (460, 650, 160, 55)).await?;
            sleep_control(Duration::from_millis(1500)).await?;
            continue;
        }
        if is_return_map_capital(&analyzer, &frame, &bot.screen_cfg) {
            tracing::info!("Capital Battle: ReturnMapCapital terdeteksi -> tap random {:?}", roi.return_map_capital_rect);
            tap_rect_random(&*bot.emulator, roi.return_map_capital_rect).await?;
            sleep_control(Duration::from_millis(1500)).await?;
            if super::wait_for_capital_raid_map(bot, Duration::from_secs(8))
                .await?
                .is_some()
            {
                returned_to_raid_map = true;
            }
            break;
        }
        sleep_control(Duration::from_millis(400)).await?;
    }

    Ok(CapitalBattleOutcome {
        executed: true,
        super_miners_deployed: deployed_count,
        frosts_cast,
        deploy_point: Some(deploy_origin),
        returned_to_raid_map,
        elapsed_secs: started.elapsed().as_secs_f32(),
        note: format!("ok br={} gy={} zap={}", battlerams_cast, graveyards_cast, lightnings_cast),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predict_frost_leads_ahead_along_movement_vector() {
        let roi = CapitalRoiConfig::default();
        let bars = vec![
            HealthBarHit { x: 655, y: 280, damaged: false },
            HealthBarHit { x: 665, y: 282, damaged: false },
        ];
        let (fx, fy, _) = predict_frost_target(&bars, (700, 520), Some((700, 520)), &[], &roi)
            .expect("should predict frost target");
        assert!(fx < 660, "expected lead left (fx={}) < 660", fx);
        assert!(fy < 280, "expected lead up (fy={}) < 280", fy);
    }

    #[test]
    fn pick_lightning_target_selects_nearest_enemy_near_troop_cluster() {
        let diamond = CAPITAL_REF_DIAMOND;
        let troops = vec![
            HealthBarHit { x: 500, y: 360, damaged: false },
            HealthBarHit { x: 520, y: 360, damaged: false },
        ];
        // No troop bars -> wait for Super Miner to surface
        assert_eq!(pick_lightning_target(&[(530, 350)], &[], diamond, 220), None);
        // Picks nearest inside 220px
        let enemies = vec![(690, 360), (545, 345), (200, 360)];
        assert_eq!(
            pick_lightning_target(&enemies, &troops, diamond, 220),
            Some((545, 345))
        );
        // Ignores enemy beyond max_dist_px
        assert_eq!(
            pick_lightning_target(&[(200, 360)], &troops, diamond, 220),
            None
        );
    }

    #[test]
    fn frost_density_grid_skips_frozen_cells_and_picks_brown_clusters() {
        use image::Rgba;
        let mut img = Image::from_pixel(1080, 760, Rgba([110, 165, 70, 255]));
        // Frozen cyan-white patch around (350, 340) even with brown pixels nearby
        for y in 310..370 {
            for x in 320..380 {
                img.put_pixel(x, y, Rgba([190, 235, 255, 255]));
            }
        }
        // Pale grey cliff rock around (460, 340) must NOT trigger frozen
        for y in 310..370 {
            for x in 430..490 {
                img.put_pixel(x, y, Rgba([201, 207, 231, 255]));
            }
        }
        // Dense warm-brown building cluster around (560, 360)
        for y in 330..390 {
            for x in 530..590 {
                img.put_pixel(x, y, Rgba([0x97, 0x59, 0x3C, 255]));
            }
        }
        let (cells, top) = score_frost_density_grid(&img, CAPITAL_REF_DIAMOND);
        assert!(cells.iter().any(|c| c.frozen && (c.x - 350).abs() <= 34 && (c.y - 340).abs() <= 34));
        assert!(!cells.iter().any(|c| c.frozen && (c.x - 460).abs() <= 15 && (c.y - 340).abs() <= 15));
        let best = top.first().expect("should pick brown cluster");
        assert!(!best.frozen);
        assert!((best.x - 560).abs() <= 34 && (best.y - 360).abs() <= 34);
    }

    #[test]
    fn predict_frost_target_safe_skips_frozen_zone_and_picks_brown_cluster() {
        use image::Rgba;
        let roi = CapitalRoiConfig::default();
        let mut img = Image::from_pixel(1080, 760, Rgba([110, 165, 70, 255]));
        // Frozen zone covering the default lead ahead of (420, 420)
        for y in 310..420 {
            for x in 320..420 {
                img.put_pixel(x, y, Rgba([180, 230, 255, 255]));
            }
        }
        // Unfrozen brown building cluster nearby at (560, 390) (>120px clear of frozen aura)
        for y in 355..425 {
            for x in 525..595 {
                img.put_pixel(x, y, Rgba([0x97, 0x59, 0x3C, 255]));
            }
        }
        let bars = vec![HealthBarHit { x: 420, y: 420, damaged: false }];
        let (tx, ty, _) = predict_frost_target_safe(
            &img,
            &bars,
            (500, 500),
            Some((480, 480)),
            &[],
            &roi,
            CAPITAL_REF_DIAMOND,
            5.0,
        )
        .expect("should pick unfrozen brown cluster");
        assert!(!is_patch_frozen(&img, tx, ty));
        assert!((tx - 560).abs() <= 40 && (ty - 390).abs() <= 40, "got ({},{})", tx, ty);
    }

    #[test]
    fn predict_frost_target_safe_filters_clamped_fallback_near_frozen_and_history() {
        use image::Rgba;
        let roi = CapitalRoiConfig::default();
        let diamond = (-55, 830, 46, 685);
        let mut img = Image::from_pixel(1080, 760, Rgba([110, 165, 70, 255]));
        // Frozen zone around (475, 315) so clamped midpoint (511, 306) falls inside 120px clearance
        for y in 275..355 {
            for x in 435..505 {
                img.put_pixel(x, y, Rgba([180, 230, 255, 255]));
            }
        }
        // Unfrozen brown building cluster at (200, 430)
        for y in 395..465 {
            for x in 165..235 {
                img.put_pixel(x, y, Rgba([0x97, 0x59, 0x3C, 255]));
            }
        }
        // Lead from (635, 247) points upward out of diamond, which clamps to (511, 306)
        let bars = vec![HealthBarHit { x: 635, y: 247, damaged: false }];
        let (tx, ty, _) = predict_frost_target_safe(
            &img,
            &bars,
            (544, 522),
            Some((635, 269)),
            &[(511, 317)],
            &roi,
            diamond,
            10.0,
        )
        .expect("should jump to unfrozen brown cluster");
        let dist_sq_hist = (tx - 511) * (tx - 511) + (ty - 317) * (ty - 317);
        assert!(dist_sq_hist >= 135 * 135, "clamped fallback ({},{}) reused!", tx, ty);
        assert!((tx - 200).abs() <= 40 && (ty - 430).abs() <= 40, "got ({},{})", tx, ty);
    }

    #[test]
    fn test_pick_frost_density_target_rejects_within_120px_of_frozen_or_history() {
        let img = image::RgbaImage::from_pixel(1080, 760, image::Rgba([95, 165, 70, 255]));
        let cells = vec![
            FrostDensityCell { x: 400, y: 300, total: 100, brown_count: 0, frost_count: 40, brown_ratio: 0.0, frost_ratio: 0.4, frozen: true },
            FrostDensityCell { x: 500, y: 300, total: 100, brown_count: 80, frost_count: 0, brown_ratio: 0.8, frost_ratio: 0.0, frozen: false },
            FrostDensityCell { x: 220, y: 420, total: 100, brown_count: 35, frost_count: 0, brown_ratio: 0.35, frost_ratio: 0.0, frozen: false },
            FrostDensityCell { x: 100, y: 350, total: 100, brown_count: 25, frost_count: 0, brown_ratio: 0.25, frost_ratio: 0.0, frozen: false },
        ];
        let pick1 = pick_frost_density_target_from_cells(&img, &cells, &[]).expect("pick1");
        assert_eq!((pick1.x, pick1.y), (220, 420));
        let pick2 = pick_frost_density_target_from_cells(&img, &cells, &[(220, 420)]).expect("pick2");
        assert_eq!((pick2.x, pick2.y), (100, 350));
    }

    #[test]
    fn test_frost_cluster_score_prefers_group_over_single_cell_and_falls_back_to_overlap() {
        let img = image::RgbaImage::from_pixel(1080, 760, image::Rgba([95, 165, 70, 255]));
        let cells = vec![
            // Lone high-brown cell at top-left
            FrostDensityCell { x: 280, y: 170, total: 100, brown_count: 50, frost_count: 0, brown_ratio: 0.50, frost_ratio: 0.0, frozen: false },
            // Dense cluster of 3 adjacent cells (total 75 within 60px radius)
            FrostDensityCell { x: 200, y: 340, total: 100, brown_count: 26, frost_count: 0, brown_ratio: 0.26, frost_ratio: 0.0, frozen: false },
            FrostDensityCell { x: 234, y: 340, total: 100, brown_count: 25, frost_count: 0, brown_ratio: 0.25, frost_ratio: 0.0, frozen: false },
            FrostDensityCell { x: 200, y: 374, total: 100, brown_count: 25, frost_count: 0, brown_ratio: 0.25, frost_ratio: 0.0, frozen: false },
        ];
        let (pick, score, overlap) = pick_frost_density_target_with_score(&img, &cells, &[]).expect("cluster pick");
        assert_eq!((pick.x, pick.y), (200, 340));
        assert_eq!(score, 76);
        assert!(!overlap);

        // When all non-frozen cells are < 120px from a frozen cell, fallback allows overlap
        let crowded = vec![
            FrostDensityCell { x: 400, y: 300, total: 100, brown_count: 0, frost_count: 40, brown_ratio: 0.0, frost_ratio: 0.4, frozen: true },
            FrostDensityCell { x: 480, y: 300, total: 100, brown_count: 20, frost_count: 0, brown_ratio: 0.20, frost_ratio: 0.0, frozen: false },
        ];
        let (fb_pick, fb_score, fb_overlap) = pick_frost_density_target_with_score(&img, &crowded, &[]).expect("overlap fallback");
        assert_eq!((fb_pick.x, fb_pick.y), (480, 300));
        assert_eq!(fb_score, 20);
        assert!(fb_overlap);
    }

    #[test]
    fn test_building_pixel_score_priority_red_gold_brown() {
        assert_eq!(building_pixel_score([0xFF, 0x7D, 0x6B, 255]), 3);
        assert_eq!(building_pixel_score([0xA5, 0x30, 0x31, 255]), 3);
        assert_eq!(building_pixel_score([0xF8, 0x59, 0x51, 255]), 3);
        assert_eq!(building_pixel_score([0xE9, 0xCA, 0x20, 255]), 2);
        assert_eq!(building_pixel_score([0xE9, 0xB5, 0x24, 255]), 2);
        assert_eq!(building_pixel_score([0xF7, 0xB2, 0x21, 255]), 2);
        assert_eq!(building_pixel_score([0x97, 0x59, 0x3C, 255]), 1);
        assert_eq!(building_pixel_score([0xC5, 0x50, 0x30, 255]), 1);
        assert_eq!(building_pixel_score([0x4A, 0x20, 0x10, 255]), 1);
        // Non-building grass, grey cliff, and bright frost glow
        assert_eq!(building_pixel_score([95, 165, 70, 255]), 0);
        assert_eq!(building_pixel_score([190, 195, 210, 255]), 0);
        assert_eq!(building_pixel_score([140, 235, 255, 255]), 0);
    }

    #[test]
    fn test_frost_rank_balances_cluster_score_and_deploy_distance() {
        let img = image::RgbaImage::from_pixel(1080, 760, image::Rgba([95, 165, 70, 255]));
        let cells = vec![
            // Far cell: higher raw score (100), distance 600px -> rank = 100 / 3.0 = 33.3
            FrostDensityCell { x: 200, y: 300, total: 100, brown_count: 100, frost_count: 0, brown_ratio: 1.0, frost_ratio: 0.0, frozen: false },
            // Near cell outside 120px deploy exclusion: score 70, distance 150px -> rank = 70 / 1.5 = 46.7
            FrostDensityCell { x: 650, y: 300, total: 100, brown_count: 70, frost_count: 0, brown_ratio: 0.7, frost_ratio: 0.0, frozen: false },
        ];
        let (p1, s1, r1, ov1) = pick_frost_density_target_near_deploy(&img, &cells, &[], (800, 300)).expect("near pick");
        assert_eq!((p1.x, p1.y), (650, 300));
        assert_eq!(s1, 70);
        assert!(r1 > 46.0);
        assert!(!ov1);

        // After freezing the near cluster, next Frost jumps to the far cluster without overlap
        let (p2, s2, _, ov2) = pick_frost_density_target_near_deploy(&img, &cells, &[(650, 300)], (800, 300)).expect("far pick");
        assert_eq!((p2.x, p2.y), (200, 300));
        assert_eq!(s2, 100);
        assert!(!ov2);
    }

    #[test]
    fn test_frost_excludes_120px_around_deploy_and_low_ratio_debris() {
        let img = image::RgbaImage::from_pixel(1080, 760, image::Rgba([95, 165, 70, 255]));
        let deploy = (460, 410);
        let cells = vec![
            // Low-ratio debris right next to deploy (< 120px & < 5%)
            FrostDensityCell { x: 470, y: 410, total: 100, brown_count: 2, frost_count: 0, brown_ratio: 0.02, frost_ratio: 0.0, frozen: false },
            // High-ratio building still too close to deploy (40px < 120px)
            FrostDensityCell { x: 500, y: 410, total: 100, brown_count: 30, frost_count: 0, brown_ratio: 0.30, frost_ratio: 0.0, frozen: false },
            // Real building outside 120px deploy zone (180px)
            FrostDensityCell { x: 640, y: 410, total: 100, brown_count: 18, frost_count: 0, brown_ratio: 0.18, frost_ratio: 0.0, frozen: false },
        ];
        let (p1, _, _, ov1) = pick_frost_density_target_near_deploy(&img, &cells, &[], deploy).expect("pass1 pick");
        assert_eq!((p1.x, p1.y), (640, 410));
        assert!(!ov1);

        // Pass 2: even when all cells are < 5%, still respects >= 120px from deploy
        let sparse = vec![
            FrostDensityCell { x: 480, y: 410, total: 100, brown_count: 4, frost_count: 0, brown_ratio: 0.04, frost_ratio: 0.0, frozen: false },
            FrostDensityCell { x: 640, y: 410, total: 100, brown_count: 3, frost_count: 0, brown_ratio: 0.03, frost_ratio: 0.0, frozen: false },
        ];
        let (p2, _, _, ov2) = pick_frost_density_target_near_deploy(&img, &sparse, &[], deploy).expect("pass2 pick");
        assert_eq!((p2.x, p2.y), (640, 410));
        assert!(!ov2);
    }
}