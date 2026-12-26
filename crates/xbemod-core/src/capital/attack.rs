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
use crate::helpers::pixels::{draw_rect, grab_screen};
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

fn is_white_deploy_line_pixel(p: [u8; 4]) -> bool {
    if is_frost_glow_pixel(p) {
        return false;
    }
    let min_c = p[0].min(p[1]).min(p[2]);
    let max_c = p[0].max(p[1]).max(p[2]);
    min_c >= 212 && max_c.saturating_sub(min_c) <= 42
}

fn is_orange_outer_stripe_pixel(p: [u8; 4]) -> bool {
    p[0] >= 200 && p[1] >= 115 && p[1] <= 200 && p[2] <= 95 && p[0] > p[1].saturating_add(25)
}

fn is_deploy_grass_pixel(p: [u8; 4]) -> bool {
    // Normal or glowing milky-green deployable grass.
    p[1] >= 105 && p[1] >= p[0].saturating_add(6) && p[1] >= p[2].saturating_add(8)
}

fn is_pale_highlighted_grass_pixel(p: [u8; 4]) -> bool {
    if is_frost_glow_pixel(p) {
        return false;
    }
    // Glowing pale green/lavender-white grass seen on Clan Capital deployable zone.
    p[1] >= 155 && p[0] >= 128 && p[2] >= 115 && p[1] >= p[0].saturating_sub(15)
}

fn sample_zone_patch(img: &Image, cx: i32, cy: i32, half: i32) -> (usize, usize, usize, usize, usize, usize) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let mut total = 0usize;
    let mut grass = 0usize;
    let mut pale_grass = 0usize;
    let mut water = 0usize;
    let mut white_line = 0usize;
    let mut orange_stripe = 0usize;

    for dy in (-half..=half).step_by(2) {
        let py = cy + dy;
        if py < 0 || py >= ih {
            continue;
        }
        for dx in (-half..=half).step_by(2) {
            let px = cx + dx;
            if px < 0 || px >= iw {
                continue;
            }
            let p = img.get_pixel(px as u32, py as u32).0;
            total += 1;
            if is_water_pixel(p) {
                water += 1;
            } else if is_white_deploy_line_pixel(p) {
                white_line += 1;
            } else if is_orange_outer_stripe_pixel(p) {
                orange_stripe += 1;
            } else if is_pale_highlighted_grass_pixel(p) {
                pale_grass += 1;
                grass += 1;
            } else if is_deploy_grass_pixel(p) {
                grass += 1;
            }
        }
    }
    (total, grass, pale_grass, water, white_line, orange_stripe)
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
pub fn find_capital_deploy_candidates_in_diamond(img: &Image, diamond: (i32, i32, i32, i32)) -> Vec<(i32, i32)> {
    let center = diamond_center(diamond);
    // Prioritize bottom-right & bottom edges, then right/left/top.
    let angles_deg: [f32; 16] = [
        42.0, 58.0, 74.0, 92.0, 112.0, 26.0, 130.0, 10.0, 150.0, 350.0, 175.0, 205.0, 235.0, 265.0,
        295.0, 325.0,
    ];
    let mut white_edge_pts: Vec<(i32, i32)> = Vec::new();
    let mut pale_pts: Vec<(i32, i32)> = Vec::new();
    let mut orange_pts: Vec<(i32, i32)> = Vec::new();

    for deg in angles_deg {
        let rad = deg.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();

        let mut last_pale: Option<(i32, i32)> = None;
        let mut last_grass: Option<(i32, i32)> = None;
        let mut passed_orange = false;

        let mut r = 430i32;
        while r >= 90 {
            let x = center.0 + (r as f32 * cos_a) as i32;
            let y = center.1 + (r as f32 * sin_a) as i32;
            if is_in_capital_hud(x, y) || !is_inside_diamond(x, y, diamond) || has_nearby_frost_glow(img, x, y, 28) {
                r -= 10;
                continue;
            }
            let (tot, grass, pale, water, white_line, orange_stripe) = sample_zone_patch(img, x, y, 8);
            if tot == 0 {
                r -= 10;
                continue;
            }

            if orange_stripe >= 4 && !passed_orange {
                passed_orange = true;
                let ix = center.0 + ((r - 28).max(90) as f32 * cos_a) as i32;
                let iy = center.1 + ((r - 28).max(90) as f32 * sin_a) as i32;
                let (_, _, _, iw_cnt, _, _) = sample_zone_patch(img, ix, iy, 6);
                if iw_cnt == 0 {
                    push_unique_candidate(&mut orange_pts, (ix, iy), 42);
                }
            }

            if white_line >= 4 && grass >= 6 && water == 0 {
                // Step ~18px outward from the glowing white boundary onto the deployable side.
                let ox = center.0 + ((r + 18) as f32 * cos_a) as i32;
                let oy = center.1 + ((r + 18) as f32 * sin_a) as i32;
                let (otot, ograss, _, owater, _, _) = sample_zone_patch(img, ox, oy, 8);
                if otot > 0 && owater == 0 && ograss * 2 >= otot {
                    push_unique_candidate(&mut white_edge_pts, (ox, oy), 42);
                    break;
                }
                if let Some(lp) = last_pale.or(last_grass) {
                    push_unique_candidate(&mut white_edge_pts, lp, 42);
                    break;
                }
            }

            if water == 0 && pale * 3 >= tot {
                last_pale = Some((x, y));
                last_grass = Some((x, y));
            } else if water == 0 && grass * 2 >= tot {
                last_grass = Some((x, y));
            }
            r -= 10;
        }

        if let Some(lp) = last_pale {
            push_unique_candidate(&mut pale_pts, lp, 42);
        }
    }

    let mut out: Vec<(i32, i32)> = Vec::new();
    for pt in white_edge_pts.into_iter().chain(pale_pts).chain(orange_pts) {
        push_unique_candidate(&mut out, pt, 42);
    }

    // Inner meadow grid for dense lavender/pale deploy islands (like Capital Peak center patch).
    let mut meadow_hits: Vec<(i32, i32, usize)> = Vec::new();
    for my in (390..=540).step_by(22) {
        for mx in (390..=570).step_by(22) {
            if is_in_capital_hud(mx, my) || has_nearby_frost_glow(img, mx, my, 22) {
                continue;
            }
            let (tot, grass, pale, water, _, _) = sample_zone_patch(img, mx, my, 10);
            if water == 0 && (pale * 2 >= tot || (pale >= 6 && grass * 3 >= tot * 2)) {
                meadow_hits.push((mx, my, pale));
            }
        }
    }
    meadow_hits.sort_by(|a, b| b.2.cmp(&a.2));
    let mut prioritized: Vec<(i32, i32)> = Vec::new();
    for (mx, my, _) in meadow_hits {
        push_unique_candidate(&mut prioritized, (mx, my), 36);
    }

    // Capital Peak center meadow & district corridor fallbacks
    for pt in [
        (480, 470),
        (510, 490),
        (450, 440),
        (650, 445),
        (585, 505),
        (495, 565),
        (390, 585),
        (715, 415),
        (295, 575),
    ] {
        let (_, _, _, water, _, _) = sample_zone_patch(img, pt.0, pt.1, 6);
        if water == 0 && !has_nearby_frost_glow(img, pt.0, pt.1, 22) {
            push_unique_candidate(&mut prioritized, pt, 36);
        }
    }

    for pt in out {
        push_unique_candidate(&mut prioritized, pt, 36);
    }

    prioritized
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

    // If an enemy defense/hero bar is active in front of Super Miners (within 160px), freeze that defense directly!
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
        dist_sq <= 165 * 165 && not_covered
    });

    if let Some((ex, ey)) = nearby_enemy {
        tx = ex;
        ty = ey;
    }

    // Never cast Frost within 135px of any existing Frost cast
    let is_too_close = frost_history.iter().any(|&(fx, fy)| {
        let dx = (tx - fx) as i64;
        let dy = (ty - fy) as i64;
        dx * dx + dy * dy < 135 * 135
    });
    if is_too_close {
        // Shift target along district axis (toward center 490, 340) by 140px
        let (dcx, dcy) = diamond_center(diamond);
        let vx = (dcx - tx) as f32;
        let vy = (dcy - ty) as f32;
        let mag = (vx * vx + vy * vy).sqrt().max(1.0);
        tx = (tx as f32 + (vx / mag) * 140.0).round() as i32;
        ty = (ty as f32 + (vy / mag) * 140.0).round() as i32;
    }

    if !is_inside_diamond(tx, ty, diamond) {
        let (dcx, dcy) = diamond_center(diamond);
        tx = (cl.0 + dcx) / 2;
        ty = (cl.1 + dcy) / 2;
    }
    Some((tx.clamp(80, 920), ty.clamp(135, 575), cl))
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
    let deploy_finished_at = Instant::now();
    sleep_control(Duration::from_millis(2500)).await?;

    // Track healthbars & cast Frost / Lightning Spells near Super Miner movement.
    // Track remaining counts locally so card selection scaling never falsely zeroes them out.
    let mut prev_cluster: Option<(i32, i32)> = Some(deploy_origin);
    let mut frost_history: Vec<(i32, i32)> = Vec::new();
    let mut last_frost_at: Option<Instant> = None;
    let mut last_lightning_at: Option<Instant> = None;
    let mut frosts_cast = 0u32;
    let mut lightnings_cast = 0u32;
    let mut saved_frost_probe = false;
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

        if need_frost || need_lightning {
            let bars = detect_capital_troop_health_bars(&frame, diamond);
            if poll_tick == 1 || poll_tick % 10 == 0 || !bars.is_empty() {
                tracing::info!(
                    "Capital Battle [tick {}]: frost_rem={} lightning_rem={} HPBars={}",
                    poll_tick,
                    frost_remaining,
                    lightning_remaining,
                    bars.len()
                );
            }
            if !saved_frost_probe {
                if let Some(dir) = dump_dir {
                    let _ = std::fs::create_dir_all(dir);
                    let mut ov = frame.clone();
                    for b in &bars {
                        draw_rect(&mut ov, b.x - 8, b.y - 4, 16, 8, (0, 255, 0, 255), 1);
                    }
                    let _ = ov.save(dir.join("frost_scan_01.png"));
                    saved_frost_probe = true;
                }
            }

            if need_frost {
                if let Some(fs) = &frost_slot_init {
                    if let Some((fx, fy, cluster_pt)) = predict_frost_target_safe(
                        &frame,
                        &bars,
                        deploy_origin,
                        prev_cluster,
                        &frost_history,
                        roi,
                        diamond,
                        deploy_finished_at.elapsed().as_secs_f32(),
                    ) {
                        tracing::info!(
                            "Capital Battle: Frost #{} (rem={}) cluster=({},{}) prev={:?} -> cast lead target ({},{}) [bars={}]",
                            frosts_cast + 1,
                            frost_remaining,
                            cluster_pt.0,
                            cluster_pt.1,
                            prev_cluster,
                            fx,
                            fy,
                            bars.len()
                        );
                        if let Some(dir) = dump_dir {
                            let _ = std::fs::create_dir_all(dir);
                            let mut ov = frame.clone();
                            for b in &bars {
                                draw_rect(&mut ov, b.x - 8, b.y - 4, 16, 8, (0, 255, 0, 255), 1);
                            }
                            draw_rect(&mut ov, cluster_pt.0 - 10, cluster_pt.1 - 10, 20, 20, (255, 220, 0, 255), 2);
                            draw_rect(&mut ov, fx - 14, fy - 14, 28, 28, (0, 220, 255, 255), 3);
                            let _ = ov.save(dir.join(format!("frost_cast_{:02}.png", frosts_cast + 1)));
                        }

                        bot.emulator.tap(fs.tap_x, fs.tap_y).await?;
                        sleep_control(Duration::from_millis(140)).await?;
                        tap_with_jitter(bot, fx, fy, 4).await?;
                        frost_history.push((fx, fy));
                        prev_cluster = Some(cluster_pt);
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
                    let enemy_bars = detect_capital_enemy_bars(&frame, diamond);
                    if let Some((lx, ly)) = pick_lightning_target(
                        &enemy_bars,
                        &bars,
                        diamond,
                        CAPITAL_LIGHTNING_MAX_DIST_PX,
                    ) {
                        tracing::info!(
                            "Capital Battle: Lightning #{} (rem={}) -> enemy bar ({},{}) [troop_bars={} enemy_bars={}]",
                            lightnings_cast + 1,
                            lightning_remaining,
                            lx,
                            ly,
                            bars.len(),
                            enemy_bars.len()
                        );
                        if let Some(dir) = dump_dir {
                            let _ = std::fs::create_dir_all(dir);
                            let mut ov = frame.clone();
                            for b in &bars {
                                draw_rect(&mut ov, b.x - 8, b.y - 4, 16, 8, (0, 255, 0, 255), 1);
                            }
                            for &(ex, ey) in &enemy_bars {
                                draw_rect(&mut ov, ex - 6, ey - 3, 12, 6, (255, 80, 80, 255), 1);
                            }
                            draw_rect(&mut ov, lx - 14, ly - 14, 28, 28, (255, 255, 0, 255), 3);
                            let _ = ov.save(dir.join(format!("lightning_cast_{:02}.png", lightnings_cast + 1)));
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
}