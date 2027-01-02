//! Standalone CSV Attack executor & dry-run planner (external diamond edge, no redline).
//!
//! Intentionally keeps its own geometry, 8-slice mapping, and drop planning helpers
//! so SmartFarm code is never disturbed.

use crate::attack::deploy::{sweep_leftover_troops, Side4};
use crate::attack::models::{AttackBar, AttackSlot, AttackSummary, LootInfo, UnitKind};
use crate::attack::monitor::monitor_battle_until_end;
use crate::attack::spells::scan_static_heavy_defenses;
use crate::attack_csv::{parse_u64_range, AttackCsv, CsvStep, DropCommand, MakeCommand};
use crate::bot::Bot;
use crate::control::check_control;
use crate::helpers::click::rand_range;
use crate::screen::{capture_screen, detect_screen_in_context, ScreenContext, ScreenStep};
use xbemod_vision::{ColorAnalyzer, Image};
use crate::village::scenery::ScanScope;
use crate::village::size::get_village_size_with_scope;
use crate::village::townhall::detect_enemy_th_from_image;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// Safe deploy bounds `(min_x, max_x, min_y, max_y)` calibrated specifically for CSV on 1080x760.
/// Kept separate from `AttackRoiConfig::deploy_bounds` so SmartFarm stays untouched.
pub const CSV_DEPLOY_BOUNDS: (i32, i32, i32, i32) = (18, 1062, 58, 635);

/// Half of a standard 44x44 Clash of Clans village (edge midpoint -> village center in tiles).
pub const CSV_HALF_VILLAGE_TILES: f32 = 22.0;

/// Compute zoom-aware perpendicular pixels-per-tile directly from the detected village diamond.
pub fn diamond_tile_px(diamond: (i32, i32, i32, i32)) -> f32 {
    let half_w = ((diamond.1 - diamond.0) as f32 * 0.5).abs().max(1.0);
    let half_h = ((diamond.3 - diamond.2) as f32 * 0.5).abs().max(1.0);
    let dist_edge_to_center = 0.5 * (half_w * half_w + half_h * half_h).sqrt();
    (dist_edge_to_center / CSV_HALF_VILLAGE_TILES).max(1.0)
}

/// Half-width/height of the E-Drag pixel scan ROI (`160x160` centered on drop point).
pub const EDRAG_ROI_HALF: i32 = 80;

/// Maximum pixel shift radius allowed from the planned CSV Rage drop point.
pub const EDRAG_MAX_SHIFT_PX: i32 = 60;

/// Local density window radius used to locate the heaviest E-Drag pack.
pub const EDRAG_CLUSTER_WIN_R: i32 = 32;

/// Candidate grid step inside the 60px shift circle.
pub const EDRAG_GRID_STEP: i32 = 8;

/// Per-channel RGB tolerance for E-Drag electric-cyan pixels.
pub const EDRAG_COLOR_TOL: i32 = 28;

/// Minimum matched pixel density in a `r=32` window to shift (wing tip=164, pack>=286..630).
pub const EDRAG_MIN_PEAK_HITS: usize = 250;

/// Core electric-cyan RGB palette for Electro Dragon wings/body (`78FFFF`, `4BCBFF`, `328DFF`).
pub const EDRAG_CYAN_PALETTE: [(u8, u8, u8); 3] = [
    (0x78, 0xFF, 0xFF),
    (0x4B, 0xCB, 0xFF),
    (0x32, 0x8D, 0xFF),
];

/// Result of scanning E-Drag electric-cyan pixels in a `160x160` ROI around a Rage drop point.
#[derive(Debug, Clone)]
pub struct EdragClusterProbe {
    pub origin: (i32, i32),
    pub target: (i32, i32),
    pub shifted: bool,
    pub shift_px: f32,
    pub roi: (i32, i32, i32, i32),
    pub total_hits: usize,
    pub peak_hits: usize,
    pub hit_points: Vec<(i32, i32)>,
    pub reason: &'static str,
}

/// Return true if a CSV troop/spell token maps to `RageSpell`.
pub fn is_rage_spell_name(troop_name: &str) -> bool {
    let low = troop_name.trim().to_ascii_lowercase();
    if low == "rspell" || low == "rage" || low == "ragespell" {
        return true;
    }
    unit_aliases(troop_name)
        .iter()
        .any(|alias| alias.eq_ignore_ascii_case("RageSpell"))
}

/// Scan a `160x160` ROI (`x-80, y-80, 160, 160`) around `origin` for E-Drag cyan pixels
/// and return the densest forward/lateral cluster center within `60px` radius (clamped to `bounds`).
/// Backward shifts moving away from `diamond` center are forbidden.
pub fn find_edrag_rage_cluster(
    img: &Image,
    origin: (i32, i32),
    diamond: (i32, i32, i32, i32),
    bounds: (i32, i32, i32, i32),
) -> EdragClusterProbe {
    let (iw, ih) = img.dimensions();
    let max_ix = iw.saturating_sub(1) as i32;
    let max_iy = ih.saturating_sub(1) as i32;

    let x0 = (origin.0 - EDRAG_ROI_HALF).clamp(0, max_ix);
    let y0 = (origin.1 - EDRAG_ROI_HALF).clamp(0, max_iy);
    let x1 = (origin.0 + EDRAG_ROI_HALF - 1).clamp(0, max_ix);
    let y1 = (origin.1 + EDRAG_ROI_HALF - 1).clamp(0, max_iy);
    let roi = (x0, y0, (x1 - x0 + 1).max(0), (y1 - y0 + 1).max(0));

    let mut hit_points: Vec<(i32, i32)> = Vec::new();
    if x1 >= x0 && y1 >= y0 {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = img.get_pixel(x as u32, y as u32);
                let r = p[0] as i32;
                let g = p[1] as i32;
                let b = p[2] as i32;
                let matched = EDRAG_CYAN_PALETTE.iter().any(|&(pr, pg, pb)| {
                    (r - pr as i32).abs() <= EDRAG_COLOR_TOL
                        && (g - pg as i32).abs() <= EDRAG_COLOR_TOL
                        && (b - pb as i32).abs() <= EDRAG_COLOR_TOL
                });
                if matched {
                    hit_points.push((x, y));
                }
            }
        }
    }

    let total_hits = hit_points.len();
    if total_hits == 0 {
        return EdragClusterProbe {
            origin,
            target: origin,
            shifted: false,
            shift_px: 0.0,
            roi,
            total_hits: 0,
            peak_hits: 0,
            hit_points,
            reason: "skip_no_hits",
        };
    }

    let center_x = (diamond.0 + diamond.1) as f32 * 0.5;
    let center_y = (diamond.2 + diamond.3) as f32 * 0.5;
    let to_cx = center_x - origin.0 as f32;
    let to_cy = center_y - origin.1 as f32;
    let is_forward_or_lateral = |px: i32, py: i32| -> bool {
        let sx = (px - origin.0) as f32;
        let sy = (py - origin.1) as f32;
        sx * to_cx + sy * to_cy >= 0.0
    };

    let max_shift_sq = EDRAG_MAX_SHIFT_PX * EDRAG_MAX_SHIFT_PX;
    let win_r_sq = EDRAG_CLUSTER_WIN_R * EDRAG_CLUSTER_WIN_R;
    let mut best_score = 0usize;
    let mut best_center = origin;

    let mut gy = origin.1 - EDRAG_MAX_SHIFT_PX;
    while gy <= origin.1 + EDRAG_MAX_SHIFT_PX {
        let mut gx = origin.0 - EDRAG_MAX_SHIFT_PX;
        while gx <= origin.0 + EDRAG_MAX_SHIFT_PX {
            let dx0 = gx - origin.0;
            let dy0 = gy - origin.1;
            if dx0 * dx0 + dy0 * dy0 <= max_shift_sq
                && gx >= bounds.0
                && gx <= bounds.1
                && gy >= bounds.2
                && gy <= bounds.3
                && is_forward_or_lateral(gx, gy)
            {
                let mut score = 0usize;
                let mut sx = 0i64;
                let mut sy = 0i64;
                for &(hx, hy) in &hit_points {
                    let dx = hx - gx;
                    let dy = hy - gy;
                    if dx * dx + dy * dy <= win_r_sq {
                        score += 1;
                        sx += hx as i64;
                        sy += hy as i64;
                    }
                }
                if score > best_score {
                    best_score = score;
                    let cent = (
                        (sx as f32 / score as f32).round() as i32,
                        (sy as f32 / score as f32).round() as i32,
                    );
                    best_center = if is_forward_or_lateral(cent.0, cent.1) {
                        cent
                    } else {
                        (gx, gy)
                    };
                }
            }
            gx += EDRAG_GRID_STEP;
        }
        gy += EDRAG_GRID_STEP;
    }

    if best_score < EDRAG_MIN_PEAK_HITS {
        return EdragClusterProbe {
            origin,
            target: origin,
            shifted: false,
            shift_px: 0.0,
            roi,
            total_hits,
            peak_hits: best_score,
            hit_points,
            reason: "skip_low_edrag_density",
        };
    }

    // Clamp final target inside both 60px shift circle and CSV_DEPLOY_BOUNDS.
    let dx = (best_center.0 - origin.0) as f32;
    let dy = (best_center.1 - origin.1) as f32;
    let dist = (dx * dx + dy * dy).sqrt();
    let clamped_circle = if dist > EDRAG_MAX_SHIFT_PX as f32 && dist > 0.0 {
        let scale = EDRAG_MAX_SHIFT_PX as f32 / dist;
        (
            (origin.0 as f32 + dx * scale).round() as i32,
            (origin.1 as f32 + dy * scale).round() as i32,
        )
    } else {
        best_center
    };
    let clamped_bounds = (
        clamped_circle.0.clamp(bounds.0, bounds.1),
        clamped_circle.1.clamp(bounds.2, bounds.3),
    );
    let target = if is_forward_or_lateral(clamped_bounds.0, clamped_bounds.1) {
        clamped_bounds
    } else {
        origin
    };
    let final_dx = (target.0 - origin.0) as f32;
    let final_dy = (target.1 - origin.1) as f32;
    let shift_px = (final_dx * final_dx + final_dy * final_dy).sqrt();
    let shifted = target != origin;

    EdragClusterProbe {
        origin,
        target,
        shifted,
        shift_px,
        roi,
        total_hits,
        peak_hits: best_score,
        hit_points,
        reason: if shifted {
            "ok_shifted"
        } else {
            "ok_already_centered"
        },
    }
}

/// Draw ROI (`160x160`), `60px` shift circle, matched cyan pixels, origin cross,
/// shift arrow, and adjusted target cross onto a debug overlay image.
pub fn draw_edrag_rage_probe_overlay(
    overlay: &mut Image,
    label: &str,
    probe: &EdragClusterProbe,
) {
    let (iw, ih) = overlay.dimensions();
    for &(hx, hy) in &probe.hit_points {
        if hx >= 0 && hy >= 0 && (hx as u32) < iw && (hy as u32) < ih {
            overlay.put_pixel(hx as u32, hy as u32, image::Rgba([255, 0, 255, 255]));
        }
    }

    let (rx, ry, rw, rh) = probe.roi;
    if rw > 0 && rh > 0 {
        crate::helpers::pixels::draw_rect(
            overlay,
            rx,
            ry,
            rw as u32,
            rh as u32,
            (255, 220, 0, 255),
            2,
        );
    }

    // 60px radius circle approximation (36 segments)
    let segments = 36usize;
    let mut prev: Option<(i32, i32)> = None;
    for s in 0..=segments {
        let ang = (s as f32 / segments as f32) * std::f32::consts::TAU;
        let cx = probe.origin.0 + (EDRAG_MAX_SHIFT_PX as f32 * ang.cos()).round() as i32;
        let cy = probe.origin.1 + (EDRAG_MAX_SHIFT_PX as f32 * ang.sin()).round() as i32;
        if let Some(p0) = prev {
            crate::helpers::pixels::draw_line(overlay, p0, (cx, cy), (255, 220, 0, 200), 1);
        }
        prev = Some((cx, cy));
    }

    // Origin cross (cyan)
    let (ox, oy) = probe.origin;
    crate::helpers::pixels::draw_line(overlay, (ox - 7, oy), (ox + 7, oy), (0, 255, 255, 255), 2);
    crate::helpers::pixels::draw_line(overlay, (ox, oy - 7), (ox, oy + 7), (0, 255, 255, 255), 2);

    // Target marker & arrow
    let (tx, ty) = probe.target;
    if probe.shifted {
        crate::helpers::pixels::draw_line(overlay, (ox, oy), (tx, ty), (0, 255, 255, 255), 2);
        crate::helpers::pixels::draw_line(
            overlay,
            (tx - 9, ty - 9),
            (tx + 9, ty + 9),
            (40, 255, 80, 255),
            2,
        );
        crate::helpers::pixels::draw_line(
            overlay,
            (tx - 9, ty + 9),
            (tx + 9, ty - 9),
            (40, 255, 80, 255),
            2,
        );
    } else {
        crate::helpers::pixels::draw_rect(
            overlay,
            tx - 7,
            ty - 7,
            15,
            15,
            (255, 165, 0, 255),
            2,
        );
    }

    let tag = format!(
        "{}:pk={} sh={:.0}",
        label, probe.peak_hits, probe.shift_px
    );
    let lx = (rx + 4).clamp(4, 930);
    let ly = (ry - 11).clamp(32, 740);
    crate::helpers::pixels::draw_text_5x7(overlay, lx + 1, ly + 1, &tag, 1, (0, 0, 0, 255));
    let txt_col = if probe.shifted {
        (40, 255, 80, 255)
    } else {
        (255, 200, 80, 255)
    };
    crate::helpers::pixels::draw_text_5x7(overlay, lx, ly, &tag, 1, txt_col);
}

/// Eight half-edges around the village diamond (matches AutoIt `Slice8` / `ParseAttackCSV` table).
///
/// Each variant splits one of the 4 outer edges at its midpoint:
/// - `UP` = upper half (closer to Top/Left/Right corner above the midpoint)
/// - `DOWN` = lower half (closer to Bottom/Left/Right corner below the midpoint)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slice8 {
    TopLeftUp,
    TopLeftDown,
    TopRightUp,
    TopRightDown,
    BottomLeftUp,
    BottomLeftDown,
    BottomRightUp,
    BottomRightDown,
}

impl Slice8 {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeftUp => "TOP-LEFT-UP",
            Self::TopLeftDown => "TOP-LEFT-DOWN",
            Self::TopRightUp => "TOP-RIGHT-UP",
            Self::TopRightDown => "TOP-RIGHT-DOWN",
            Self::BottomLeftUp => "BOTTOM-LEFT-UP",
            Self::BottomLeftDown => "BOTTOM-LEFT-DOWN",
            Self::BottomRightUp => "BOTTOM-RIGHT-UP",
            Self::BottomRightDown => "BOTTOM-RIGHT-DOWN",
        }
    }

    pub fn parent_edge(self) -> Side4 {
        match self {
            Self::TopLeftUp | Self::TopLeftDown => Side4::TopLeft,
            Self::TopRightUp | Self::TopRightDown => Side4::TopRight,
            Self::BottomLeftUp | Self::BottomLeftDown => Side4::BottomLeft,
            Self::BottomRightUp | Self::BottomRightDown => Side4::BottomRight,
        }
    }

    /// Returns `(ext_corner, edge_midpoint)` on the given `diamond = (left, right, top, bottom)`.
    /// `EXT-INT` runs `ext_corner -> edge_midpoint`; `INT-EXT` runs `edge_midpoint -> ext_corner`.
    pub fn ext_int_segment(self, diamond: (i32, i32, i32, i32)) -> ((f32, f32), (f32, f32)) {
        let (left, right, top, bottom) = (
            diamond.0 as f32,
            diamond.1 as f32,
            diamond.2 as f32,
            diamond.3 as f32,
        );
        let mid_x = (left + right) * 0.5;
        let mid_y = (top + bottom) * 0.5;

        let t = (mid_x, top);
        let b = (mid_x, bottom);
        let l = (left, mid_y);
        let r = (right, mid_y);

        let m_tl = ((l.0 + t.0) * 0.5, (l.1 + t.1) * 0.5);
        let m_tr = ((t.0 + r.0) * 0.5, (t.1 + r.1) * 0.5);
        let m_bl = ((l.0 + b.0) * 0.5, (l.1 + b.1) * 0.5);
        let m_br = ((r.0 + b.0) * 0.5, (r.1 + b.1) * 0.5);

        match self {
            Self::TopLeftUp => (t, m_tl),
            Self::TopLeftDown => (l, m_tl),
            Self::TopRightUp => (t, m_tr),
            Self::TopRightDown => (r, m_tr),
            Self::BottomLeftUp => (l, m_bl),
            Self::BottomLeftDown => (b, m_bl),
            Self::BottomRightUp => (r, m_br),
            Self::BottomRightDown => (b, m_br),
        }
    }
}

/// Result of planning a single `MAKE` directive.
#[derive(Debug, Clone)]
pub struct PlannedVector {
    pub line_no: usize,
    pub vector: String,
    pub side_raw: String,
    pub slice8: Option<Slice8>,
    pub add_tiles: i32,
    pub versus: String,
    pub target_building: Option<String>,
    pub points: Vec<(i32, i32)>,
    pub skip_reason: Option<String>,
}

/// Detected enemy buildings used by targeted `MAKE ... BUILDING` CSV directives.
#[derive(Debug, Clone, Default)]
pub struct CsvBuildingCatalog {
    pub townhall: Option<(i32, i32, String)>,
    pub eagles: Vec<(i32, i32, String)>,
    pub infernos: Vec<(i32, i32, String)>,
    pub monoliths: Vec<(i32, i32, String)>,
    pub airdefenses: Vec<(i32, i32, String)>,
}

/// Full dry-run preview of a CSV attack script on a concrete diamond/bounds.
#[derive(Debug, Clone)]
pub struct CsvDryRunPlan {
    pub main_side: Side4,
    pub forced_side_raw: String,
    pub diamond: (i32, i32, i32, i32),
    pub deploy_bounds: (i32, i32, i32, i32),
    pub tile_px: f32,
    pub vectors: Vec<PlannedVector>,
    pub ok_count: usize,
    pub skipped_count: usize,
}

/// Map a pixel `(px, py)` inside `diamond` to its exact isometric 8-slice octant.
pub fn point_slice8(px: i32, py: i32, diamond: (i32, i32, i32, i32)) -> Slice8 {
    let cx = (diamond.0 + diamond.1) as f32 * 0.5;
    let cy = (diamond.2 + diamond.3) as f32 * 0.5;
    let hw = ((diamond.1 - diamond.0) as f32 * 0.5).abs().max(1.0);
    let hh = ((diamond.3 - diamond.2) as f32 * 0.5).abs().max(1.0);
    let dx = (px as f32 - cx) / hw;
    let dy = (py as f32 - cy) / hh;
    let u = dx + dy;
    let v = dx - dy;

    if u.abs() >= v.abs() {
        if u <= 0.0 {
            if v >= 0.0 {
                Slice8::TopLeftUp
            } else {
                Slice8::TopLeftDown
            }
        } else if v >= 0.0 {
            Slice8::BottomRightUp
        } else {
            Slice8::BottomRightDown
        }
    } else if v >= 0.0 {
        if u <= 0.0 {
            Slice8::TopRightUp
        } else {
            Slice8::TopRightDown
        }
    } else if u <= 0.0 {
        Slice8::BottomLeftUp
    } else {
        Slice8::BottomLeftDown
    }
}

/// Scan only the enemy building categories referenced by `csv.make` (reuses existing read-only detectors).
pub fn scan_csv_target_buildings(
    screen: &Image,
    diamond: (i32, i32, i32, i32),
    csv: &AttackCsv,
) -> CsvBuildingCatalog {
    let mut need_th = false;
    let mut need_ad = false;
    let mut need_freeze = false;
    for m in &csv.make {
        let Some(b) = &m.target_building else {
            continue;
        };
        match b.trim().to_ascii_uppercase().as_str() {
            "TOWNHALL" | "TH" => need_th = true,
            "AIRDEFENSE" | "AD" => need_ad = true,
            "EAGLE" | "INFERNO" | "MONOLITH" => need_freeze = true,
            _ => {}
        }
    }

    let mut cat = CsvBuildingCatalog::default();
    if !need_th && !need_ad && !need_freeze {
        return cat;
    }

    if need_th {
        if let Some(th) = detect_enemy_th_from_image(screen, Some(diamond), false) {
            cat.townhall = Some((
                th.center.0,
                th.center.1,
                format!("TH{}(conf={:.2})", th.level, th.confidence),
            ));
        }
    }
    if need_ad {
        let ad_dir = Path::new("assets").join("templates").join("spells").join("airdef");
        for d in scan_static_heavy_defenses(screen, diamond, &ad_dir) {
            cat.airdefenses.push((d.x, d.y, d.label));
        }
    }
    if need_freeze {
        let freeze_dir = Path::new("assets").join("templates").join("spells").join("freeze");
        for d in scan_static_heavy_defenses(screen, diamond, &freeze_dir) {
            let low = d.label.to_ascii_lowercase();
            if low.starts_with("eagle") {
                cat.eagles.push((d.x, d.y, d.label));
            } else if low.starts_with("inferno") {
                cat.infernos.push((d.x, d.y, d.label));
            } else if low.starts_with("monolith") {
                cat.monoliths.push((d.x, d.y, d.label));
            }
        }
    }

    tracing::info!(
        "CSV Buildings: TH={:?} EAGLE={} INFERNO={} MONOLITH={} AIRDEF={}",
        cat.townhall.as_ref().map(|(x, y, l)| format!("{}@({},{})", l, x, y)),
        cat.eagles.len(),
        cat.infernos.len(),
        cat.monoliths.len(),
        cat.airdefenses.len()
    );
    cat
}

fn pick_building_target_points(
    bldg: &str,
    slice8: Slice8,
    cmd: &MakeCommand,
    diamond: (i32, i32, i32, i32),
    tile_px: f32,
    bounds: (i32, i32, i32, i32),
    catalog: &CsvBuildingCatalog,
) -> std::result::Result<Vec<(i32, i32)>, String> {
    let key = bldg.trim().to_ascii_uppercase();
    let owned_th;
    let candidates: &[(i32, i32, String)] = match key.as_str() {
        "TOWNHALL" | "TH" => {
            owned_th = catalog.townhall.iter().cloned().collect::<Vec<_>>();
            &owned_th
        }
        "EAGLE" => &catalog.eagles,
        "INFERNO" => &catalog.infernos,
        "MONOLITH" => &catalog.monoliths,
        "AIRDEFENSE" | "AD" => &catalog.airdefenses,
        _ => return Err(format!("building_target_unsupported:{}", bldg)),
    };

    if candidates.is_empty() {
        return Err(format!("building_not_found:{}", key));
    }

    let (ext_pt, int_pt) = slice8.ext_int_segment(diamond);
    let smx = (ext_pt.0 + int_pt.0) * 0.5;
    let smy = (ext_pt.1 + int_pt.1) * 0.5;
    let dist2 = |x: i32, y: i32| {
        let dx = x as f32 - smx;
        let dy = y as f32 - smy;
        dx * dx + dy * dy
    };

    let is_singleton = matches!(key.as_str(), "TOWNHALL" | "TH" | "EAGLE" | "MONOLITH");
    let chosen = if is_singleton && candidates.len() == 1 {
        &candidates[0]
    } else {
        let mut octant_hits: Vec<&(i32, i32, String)> = candidates
            .iter()
            .filter(|(x, y, _)| point_slice8(*x, *y, diamond) == slice8)
            .collect();
        if octant_hits.is_empty() {
            octant_hits = candidates
                .iter()
                .filter(|(x, y, _)| point_slice8(*x, *y, diamond).parent_edge() == slice8.parent_edge())
                .collect();
        }
        if octant_hits.is_empty() {
            return Err(format!("building_not_on_side:{}:{}", key, slice8.as_str()));
        }
        octant_hits.sort_by(|a, b| {
            dist2(a.0, a.1)
                .partial_cmp(&dist2(b.0, b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        octant_hits[0]
    };

    let (nx, ny) = isometric_outward_normal(slice8.parent_edge(), diamond);
    let shift = cmd.add_tiles as f32 * tile_px;
    let bx = (chosen.0 as f32 + nx * shift)
        .round()
        .clamp(bounds.0 as f32, bounds.1 as f32) as i32;
    let by = (chosen.1 as f32 + ny * shift)
        .round()
        .clamp(bounds.2 as f32, bounds.3 as f32) as i32;

    if cmd.drop_points == 5 {
        let ring = [(bx, by), (bx - 12, by), (bx + 12, by), (bx, by - 12), (bx, by + 12)];
        return Ok(ring
            .into_iter()
            .map(|(x, y)| (x.clamp(bounds.0, bounds.1), y.clamp(bounds.2, bounds.3)))
            .collect());
    }
    Ok(vec![(bx, by)])
}

/// Deterministic helper for `resolve_main_side` (unit tests & reproducible previews).
pub fn resolve_main_side_deterministic(forced_side: &str, pick_second: bool, quad_idx: u8) -> Side4 {
    let s = forced_side.trim().to_ascii_uppercase();
    match s.as_str() {
        "TOP-LEFT" | "LEFT-TOP" | "TL" => Side4::TopLeft,
        "TOP-RIGHT" | "RIGHT-TOP" | "TR" => Side4::TopRight,
        "BOTTOM-LEFT" | "LEFT-BOTTOM" | "BL" => Side4::BottomLeft,
        "BOTTOM-RIGHT" | "RIGHT-BOTTOM" | "BR" => Side4::BottomRight,
        "TOP-RAND" => {
            if pick_second {
                Side4::TopRight
            } else {
                Side4::TopLeft
            }
        }
        "BOTTOM-RAND" => {
            if pick_second {
                Side4::BottomRight
            } else {
                Side4::BottomLeft
            }
        }
        "LEFT-RAND" => {
            if pick_second {
                Side4::BottomLeft
            } else {
                Side4::TopLeft
            }
        }
        "RIGHT-RAND" => {
            if pick_second {
                Side4::BottomRight
            } else {
                Side4::TopRight
            }
        }
        "RANDOM" => match quad_idx % 4 {
            0 => Side4::TopLeft,
            1 => Side4::TopRight,
            2 => Side4::BottomLeft,
            _ => Side4::BottomRight,
        },
        _ => Side4::TopLeft,
    }
}

/// Resolve CSV `SIDE` forced keyword (`TOP-LEFT`, `TOP-RIGHT`, `BOTTOM-LEFT`, `BOTTOM-RIGHT`,
/// `TOP-RAND`, `BOTTOM-RAND`, `LEFT-RAND`, `RIGHT-RAND`, `RANDOM`).
pub fn resolve_main_side(forced_side: &str) -> Side4 {
    let pick_second = rand_range(0, 1) == 1;
    let quad_idx = rand_range(0, 3).max(0) as u8;
    resolve_main_side_deterministic(forced_side, pick_second, quad_idx)
}

/// Resolve CSV `MAKE` side string relative to `main_side` using the exact AutoIt 8-slice table
/// (`ParseAttackCSV.au3 L824-861`).
pub fn resolve_csv_slice8(main_side: Side4, side_str: &str) -> Option<Slice8> {
    let s = side_str.trim().to_ascii_uppercase();

    // Direct absolute slice overrides if explicitly written in custom CSVs
    match s.as_str() {
        "TOP-LEFT-UP" | "TL-UP" => return Some(Slice8::TopLeftUp),
        "TOP-LEFT-DOWN" | "TL-DOWN" => return Some(Slice8::TopLeftDown),
        "TOP-RIGHT-UP" | "TR-UP" => return Some(Slice8::TopRightUp),
        "TOP-RIGHT-DOWN" | "TR-DOWN" => return Some(Slice8::TopRightDown),
        "BOTTOM-LEFT-UP" | "BL-UP" => return Some(Slice8::BottomLeftUp),
        "BOTTOM-LEFT-DOWN" | "BL-DOWN" => return Some(Slice8::BottomLeftDown),
        "BOTTOM-RIGHT-UP" | "BR-UP" => return Some(Slice8::BottomRightUp),
        "BOTTOM-RIGHT-DOWN" | "BR-DOWN" => return Some(Slice8::BottomRightDown),
        "RANDOM" => {
            let pick = rand_range(0, 7).max(0) as usize;
            return Some([
                Slice8::TopLeftUp,
                Slice8::TopLeftDown,
                Slice8::TopRightUp,
                Slice8::TopRightDown,
                Slice8::BottomLeftUp,
                Slice8::BottomLeftDown,
                Slice8::BottomRightUp,
                Slice8::BottomRightDown,
            ][pick]);
        }
        _ => {}
    }

    let out = match main_side {
        Side4::TopLeft => match s.as_str() {
            "FRONT-LEFT" => Slice8::TopLeftUp,
            "FRONT-RIGHT" => Slice8::TopLeftDown,
            "RIGHT-FRONT" => Slice8::BottomLeftUp,
            "RIGHT-BACK" => Slice8::BottomLeftDown,
            "LEFT-FRONT" => Slice8::TopRightUp,
            "LEFT-BACK" => Slice8::TopRightDown,
            "BACK-LEFT" => Slice8::BottomRightUp,
            "BACK-RIGHT" => Slice8::BottomRightDown,
            _ => return None,
        },
        Side4::TopRight => match s.as_str() {
            "FRONT-LEFT" => Slice8::TopRightDown,
            "FRONT-RIGHT" => Slice8::TopRightUp,
            "RIGHT-FRONT" => Slice8::TopLeftUp,
            "RIGHT-BACK" => Slice8::TopLeftDown,
            "LEFT-FRONT" => Slice8::BottomRightUp,
            "LEFT-BACK" => Slice8::BottomRightDown,
            "BACK-LEFT" => Slice8::BottomLeftDown,
            "BACK-RIGHT" => Slice8::BottomLeftUp,
            _ => return None,
        },
        Side4::BottomLeft => match s.as_str() {
            "FRONT-LEFT" => Slice8::BottomLeftUp,
            "FRONT-RIGHT" => Slice8::BottomLeftDown,
            "RIGHT-FRONT" => Slice8::BottomRightDown,
            "RIGHT-BACK" => Slice8::BottomRightUp,
            "LEFT-FRONT" => Slice8::TopLeftDown,
            "LEFT-BACK" => Slice8::TopLeftUp,
            "BACK-LEFT" => Slice8::TopRightUp,
            "BACK-RIGHT" => Slice8::TopRightDown,
            _ => return None,
        },
        Side4::BottomRight => match s.as_str() {
            "FRONT-LEFT" => Slice8::BottomRightDown,
            "FRONT-RIGHT" => Slice8::BottomRightUp,
            "RIGHT-FRONT" => Slice8::TopRightDown,
            "RIGHT-BACK" => Slice8::TopRightUp,
            "LEFT-FRONT" => Slice8::BottomLeftDown,
            "LEFT-BACK" => Slice8::BottomLeftUp,
            "BACK-LEFT" => Slice8::TopLeftDown,
            "BACK-RIGHT" => Slice8::TopLeftUp,
            _ => return None,
        },
    };
    Some(out)
}

/// Normalized outward normal for an isometric diamond edge (`+` outward, `-` inward toward center).
fn isometric_outward_normal(side: Side4, diamond: (i32, i32, i32, i32)) -> (f32, f32) {
    let half_w = ((diamond.1 - diamond.0) as f32 * 0.5).abs().max(1.0);
    let half_h = ((diamond.3 - diamond.2) as f32 * 0.5).abs().max(1.0);
    let (sx, sy) = match side {
        Side4::TopLeft => (-half_w, -half_h),
        Side4::TopRight => (half_w, -half_h),
        Side4::BottomLeft => (-half_w, half_h),
        Side4::BottomRight => (half_w, half_h),
    };
    let len = (sx * sx + sy * sy).sqrt().max(1e-6);
    (sx / len, sy / len)
}

/// Liang-Barsky segment clipping against `(min_x, max_x, min_y, max_y)`.
fn clip_segment_to_bounds(
    a: (f32, f32),
    b: (f32, f32),
    bounds: (i32, i32, i32, i32),
) -> Option<((f32, f32), (f32, f32))> {
    let (min_x, max_x, min_y, max_y) = (
        bounds.0 as f32,
        bounds.1 as f32,
        bounds.2 as f32,
        bounds.3 as f32,
    );
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;

    for (p, q) in [
        (-dx, a.0 - min_x),
        (dx, max_x - a.0),
        (-dy, a.1 - min_y),
        (dy, max_y - a.1),
    ] {
        if p.abs() < 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }

    Some(((a.0 + t0 * dx, a.1 + t0 * dy), (a.0 + t1 * dx, a.1 + t1 * dy)))
}

fn interpolate_f32(a: (f32, f32), b: (f32, f32), count: usize) -> Vec<(i32, i32)> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![(((a.0 + b.0) * 0.5).round() as i32, ((a.1 + b.1) * 0.5).round() as i32)];
    }
    let denom = (count - 1) as f32;
    (0..count)
        .map(|i| {
            let t = i as f32 / denom;
            (
                (a.0 + (b.0 - a.0) * t).round() as i32,
                (a.1 + (b.1 - a.1) * t).round() as i32,
            )
        })
        .collect()
}

/// Build a `MAKE` vector directly from the external village diamond edge (no redline).
///
/// Positive `add_tiles` pushes outward from the edge; negative `add_tiles` pushes inward
/// toward the village center (for Spell drops).
pub fn build_make_vector_with_buildings(
    cmd: &MakeCommand,
    diamond: (i32, i32, i32, i32),
    main_side: Side4,
    tile_px_override: Option<f32>,
    bounds: (i32, i32, i32, i32),
    apply_jitter: bool,
    buildings: Option<&CsvBuildingCatalog>,
) -> std::result::Result<(Slice8, Vec<(i32, i32)>), String> {
    let Some(slice8) = resolve_csv_slice8(main_side, &cmd.side) else {
        return Err(format!("unknown_side:{}", cmd.side));
    };
    let tile_px = tile_px_override
        .unwrap_or_else(|| diamond_tile_px(diamond))
        .max(1.0);

    if let Some(bldg) = &cmd.target_building {
        let Some(cat) = buildings else {
            return Err(format!("building_target_unsupported:{}", bldg));
        };
        let pts = pick_building_target_points(
            bldg, slice8, cmd, diamond, tile_px, bounds, cat,
        )?;
        return Ok((slice8, pts));
    }
    let (ext_pt, int_pt) = slice8.ext_int_segment(diamond);
    let (nx, ny) = isometric_outward_normal(slice8.parent_edge(), diamond);
    let shift = cmd.add_tiles as f32 * tile_px;

    let shifted_ext = (ext_pt.0 + nx * shift, ext_pt.1 + ny * shift);
    let shifted_int = (int_pt.0 + nx * shift, int_pt.1 + ny * shift);

    let v = cmd.versus.trim().to_ascii_uppercase();
    let (ordered_a, ordered_b) = if v == "INT-EXT" {
        (shifted_int, shifted_ext)
    } else {
        (shifted_ext, shifted_int)
    };

    let (p0, p1) = clip_segment_to_bounds(ordered_a, ordered_b, bounds).unwrap_or((
        (
            ordered_a.0.clamp(bounds.0 as f32, bounds.1 as f32),
            ordered_a.1.clamp(bounds.2 as f32, bounds.3 as f32),
        ),
        (
            ordered_b.0.clamp(bounds.0 as f32, bounds.1 as f32),
            ordered_b.1.clamp(bounds.2 as f32, bounds.3 as f32),
        ),
    ));

    let count = cmd.drop_points.max(1) as usize;
    let mut pts = interpolate_f32(p0, p1, count);

    if apply_jitter {
        let rx = cmd.random_x as i32;
        let ry = cmd.random_y as i32;
        for pt in &mut pts {
            if rx > 0 {
                pt.0 += rand_range(-rx, rx);
            }
            if ry > 0 {
                pt.1 += rand_range(-ry, ry);
            }
            pt.0 = pt.0.clamp(bounds.0, bounds.1);
            pt.1 = pt.1.clamp(bounds.2, bounds.3);
        }
    } else {
        for pt in &mut pts {
            pt.0 = pt.0.clamp(bounds.0, bounds.1);
            pt.1 = pt.1.clamp(bounds.2, bounds.3);
        }
    }

    Ok((slice8, pts))
}

/// Build a `MAKE` vector without building detection (skips `target_building` lines).
pub fn build_make_vector(
    cmd: &MakeCommand,
    diamond: (i32, i32, i32, i32),
    main_side: Side4,
    tile_px_override: Option<f32>,
    bounds: (i32, i32, i32, i32),
    apply_jitter: bool,
) -> std::result::Result<(Slice8, Vec<(i32, i32)>), String> {
    build_make_vector_with_buildings(
        cmd,
        diamond,
        main_side,
        tile_px_override,
        bounds,
        apply_jitter,
        None,
    )
}

/// Build a deterministic dry-run plan for all `MAKE` lines in `csv` (with optional building catalog).
pub fn plan_csv_dry_run_with_buildings(
    csv: &AttackCsv,
    diamond: (i32, i32, i32, i32),
    main_side: Side4,
    tile_px_override: Option<f32>,
    deploy_bounds: (i32, i32, i32, i32),
    buildings: Option<&CsvBuildingCatalog>,
) -> CsvDryRunPlan {
    let tile_px = tile_px_override
        .unwrap_or_else(|| diamond_tile_px(diamond))
        .max(1.0);
    let mut vectors = Vec::with_capacity(csv.make.len());
    let mut ok_count = 0usize;
    let mut skipped_count = 0usize;

    for cmd in &csv.make {
        match build_make_vector_with_buildings(
            cmd,
            diamond,
            main_side,
            Some(tile_px),
            deploy_bounds,
            false,
            buildings,
        ) {
            Ok((slice8, pts)) => {
                ok_count += 1;
                vectors.push(PlannedVector {
                    line_no: cmd.line_no,
                    vector: cmd.vector.clone(),
                    side_raw: cmd.side.clone(),
                    slice8: Some(slice8),
                    add_tiles: cmd.add_tiles,
                    versus: cmd.versus.clone(),
                    target_building: cmd.target_building.clone(),
                    points: pts,
                    skip_reason: None,
                });
            }
            Err(reason) => {
                skipped_count += 1;
                vectors.push(PlannedVector {
                    line_no: cmd.line_no,
                    vector: cmd.vector.clone(),
                    side_raw: cmd.side.clone(),
                    slice8: None,
                    add_tiles: cmd.add_tiles,
                    versus: cmd.versus.clone(),
                    target_building: cmd.target_building.clone(),
                    points: Vec::new(),
                    skip_reason: Some(reason),
                });
            }
        }
    }

    CsvDryRunPlan {
        main_side,
        forced_side_raw: csv.side.forced_side.clone(),
        diamond,
        deploy_bounds,
        tile_px,
        vectors,
        ok_count,
        skipped_count,
    }
}

/// Build a deterministic dry-run plan for all `MAKE` lines in `csv` (no building scan).
pub fn plan_csv_dry_run(
    csv: &AttackCsv,
    diamond: (i32, i32, i32, i32),
    main_side: Side4,
    tile_px_override: Option<f32>,
    deploy_bounds: (i32, i32, i32, i32),
) -> CsvDryRunPlan {
    plan_csv_dry_run_with_buildings(
        csv,
        diamond,
        main_side,
        tile_px_override,
        deploy_bounds,
        None,
    )
}

/// Parse delay string like `"50-70"` or `"200"` into milliseconds.
pub fn parse_delay_ms(spec: &str) -> u64 {
    let (lo, hi) = parse_u64_range(spec);
    if lo == hi {
        lo
    } else {
        rand_range(lo.min(i32::MAX as u64) as i32, hi.min(i32::MAX as u64) as i32).max(0) as u64
    }
}

/// Parse quantity string like `"8"` or `"4-8"` (minimum 1).
pub fn parse_qty(spec: &str) -> u32 {
    let (lo, hi) = parse_u64_range(spec);
    let lo = lo.max(1).min(u32::MAX as u64) as u32;
    let hi = hi.max(lo as u64).min(u32::MAX as u64) as u32;
    if lo == hi {
        lo
    } else {
        rand_range(lo as i32, hi as i32).max(1) as u32
    }
}

/// Distribute `total_qty` evenly across `num_indices` (AutoIt `qtyxpoint` + `extraunit`).
pub fn split_qty_across_indices(total_qty: u32, num_indices: usize) -> Vec<u32> {
    if num_indices == 0 {
        return Vec::new();
    }
    let n = num_indices as u32;
    let base = total_qty / n;
    let extra = (total_qty % n) as usize;
    (0..num_indices)
        .map(|i| base + if i < extra { 1 } else { 0 })
        .collect()
}

/// Parse 1-based point index specification (`"1"`, `"1-5"`, `"1,3,5"`, `"0"` = all).
pub fn parse_indices(spec: &str, max_len: usize) -> Vec<usize> {
    if max_len == 0 {
        return Vec::new();
    }
    let s = spec.trim();
    if s.is_empty() || s == "0" {
        return (0..max_len).collect();
    }
    let mut out = Vec::new();
    for part in s.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            let start = a.trim().parse::<usize>().unwrap_or(1).max(1);
            let end = b.trim().parse::<usize>().unwrap_or(start).min(max_len);
            if start <= end {
                for idx in start..=end {
                    out.push(idx - 1);
                }
            }
        } else if let Ok(v) = p.parse::<usize>() {
            if v >= 1 && v <= max_len {
                out.push(v - 1);
            }
        }
    }
    out
}

/// Parse vector selector (`"A"`, `"M-N"`, `"A,C,E"`).
pub fn parse_vector_keys(spec: &str) -> Vec<String> {
    let s = spec.trim().to_ascii_uppercase();
    if s.is_empty() {
        return Vec::new();
    }
    if s.contains(',') {
        return s
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
    }
    if let Some((a, b)) = s.split_once('-') {
        let ta = a.trim();
        let tb = b.trim();
        if ta.len() == 1 && tb.len() == 1 {
            let c1 = ta.chars().next().unwrap();
            let c2 = tb.chars().next().unwrap();
            if c1.is_ascii_alphabetic() && c2.is_ascii_alphabetic() && c1 <= c2 {
                return (c1..=c2).map(|c| c.to_string()).collect();
            }
        }
        return vec![ta.to_string(), tb.to_string()];
    }
    vec![s]
}

/// Complete alias table matching real template stems in `assets/templates/attack_bar/`.
pub fn unit_aliases(name: &str) -> &'static [&'static str] {
    match name.trim().to_ascii_lowercase().as_str() {
        // Normal Elixir / Dark troops
        "barb" | "barbarian" => &["Barbarian"],
        "arch" | "archer" => &["Archer"],
        "giant" => &["Giant"],
        "gobl" | "goblin" => &["Goblin"],
        "wall" | "wallbreaker" => &["WallBreaker"],
        "ball" | "balloon" => &["Balloon"],
        "wiza" | "wizard" => &["Wizard"],
        "heal" | "healer" => &["Healer"],
        "drag" | "dragon" => &["Dragon"],
        "pekk" | "pekka" => &["Pekka"],
        "babyd" | "babydragon" => &["BabyDragon"],
        "mine" | "miner" => &["Miner"],
        "edrag" | "electrodragon" => &["ElectroDragon"],
        "yeti" => &["Yeti"],
        "rdrag" | "dragr" | "dragonrider" => &["DragonRider"],
        "etitan" | "electrotitan" => &["ElectroTitan"],
        "rootr" | "rootrider" => &["RootRider"],
        "thrower" | "throwel" => &["Thrower"],
        "meteorgolem" | "mgolem" => &["MeteorGolem"],
        "druid" => &["Druid"],
        "mini" | "minion" => &["Minion"],
        "hogs" | "hogrider" => &["HogRider"],
        "valk" | "valkyrie" => &["Valkyrie"],
        "gole" | "golem" => &["Golem"],
        "witc" | "witch" => &["Witch"],
        "lava" | "lavahound" => &["LavaHound"],
        "bowl" | "bowler" => &["Bowler"],
        "iceg" | "icegolem" => &["IceGolem"],
        "hunt" | "headhunter" => &["Headhunter"],
        "appward" | "apprenticewarden" => &["ApprenticeWarden"],
        "furn" | "furnace" => &["Furnace"],
        // Super troops
        "sbarb" | "superbarb" | "superbarbarian" => &["SuperBarbarian"],
        "sarch" | "superarch" | "superarcher" => &["SuperArcher"],
        "sgiant" | "supergiant" => &["SuperGiant"],
        "sgob" | "sgobl" | "sneakygob" | "sneakygoblin" => &["SneakyGoblin"],
        "swall" | "swallb" | "superwall" | "superwallbreaker" => &["SuperWallBreaker"],
        "rball" | "rockb" | "rocketball" | "rocketballoon" => &["RocketBalloon"],
        "swiza" | "superwiz" | "superwizard" => &["SuperWizard"],
        "sdrag" | "superdrag" | "superdragon" => &["SuperDragon"],
        "idrag" | "infdrag" | "infernodragon" => &["InfernoDragon"],
        "smini" | "superminion" => &["SuperMinion"],
        "svalk" | "supervalk" | "supervalkyrie" => &["SuperValkyrie"],
        "switc" | "superwitch" => &["SuperWitch"],
        "ihound" | "icehound" => &["IceHound"],
        "sbowl" | "superbowl" | "superbowler" => &["SuperBowler"],
        "sminer" | "smin" | "superminer" => &["SuperMiner"],
        "shog" | "shogr" | "superhog" | "superhogrider" => &["SuperHogRider"],
        "syeti" | "superyeti" => &["SuperYeti"],
        // Spells
        "lspell" | "lightning" | "lightningspell" => &["LightningSpell"],
        "hspell" | "healspell" | "healingspell" => &["HealSpell"],
        "rspell" | "rage" | "ragespell" => &["RageSpell"],
        "jspell" | "jump" | "jumpspell" => &["JumpSpell"],
        "fspell" | "freeze" | "freezespell" => &["FreezeSpell"],
        "cspell" | "clone" | "clonespell" => &["CloneSpell"],
        "ispell" | "invis" | "invisibility" | "invisibilityspell" => &["InvisibilitySpell"],
        "rclspell" | "recall" | "recallspell" => &["RecallSpell"],
        "revspell" | "revive" | "revivespell" => &["ReviveSpell"],
        "pspell" | "poison" | "poisonspell" => &["PoisonSpell"],
        "espell" | "earthquake" | "earthquakespell" => &["EarthquakeSpell"],
        "haspell" | "haste" | "hastespell" => &["HasteSpell"],
        "skspell" | "skeleton" | "skeletonspell" => &["SkeletonSpell"],
        "bspell" | "bat" | "batspell" => &["BatSpell"],
        "ogspell" | "overgrowth" | "overgrowthspell" => &["OverGrowthSpell"],
        "ibspell" | "iceblock" | "iceblockspell" => &["IceBlockSpell"],
        "tspell" | "totem" | "totemspell" => &["TotemSpell"],
        // Heroes
        "king" | "barbarianking" => &["BarbarianKing"],
        "queen" | "archerqueen" => &["ArcherQueen"],
        "warden" | "grandwarden" => &["GrandWarden"],
        "champion" | "royalchampion" => &["RoyalChampion"],
        "minionp" | "prince" | "minionprince" => &["MinionPrince"],
        "duke" | "dragonduke" => &["DragonDuke"],
        // Sieges & Clan Castle
        "wallw" | "wallwrecker" => &["WallWrecker"],
        "battleb" | "battleblimp" => &["BattleBlimp"],
        "stones" | "stoneslammer" => &["StoneSlammer"],
        "siegeb" | "siegebarracks" => &["SiegeBarracks"],
        "logl" | "loglauncher" => &["LogLauncher"],
        "flamef" | "flameflinger" => &["FlameFlinger"],
        "battled" | "battledrill" => &["BattleDrill"],
        "troopl" | "trooplauncher" => &["TroopLauncher"],
        "castle" | "clancastle" | "cc" => &[
            "ClanCastle",
            "WallWrecker",
            "BattleBlimp",
            "StoneSlammer",
            "SiegeBarracks",
            "LogLauncher",
            "FlameFlinger",
            "BattleDrill",
            "TroopLauncher",
        ],
        _ => &[],
    }
}

fn find_slot_pos(bar: &AttackBar, troop_name: &str) -> Option<usize> {
    let target = troop_name.trim();
    if let Some(pos) = bar
        .slots
        .iter()
        .position(|s| s.amount > 0 && s.name.eq_ignore_ascii_case(target))
    {
        return Some(pos);
    }
    let aliases = unit_aliases(target);
    bar.slots.iter().position(|s| {
        s.amount > 0 && aliases.iter().any(|a| s.name.eq_ignore_ascii_case(a))
    })
}

/// Single planned tap within a `DROP` directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedDropTap {
    pub pt_idx: usize,
    pub vkey: String,
    pub x: i32,
    pub y: i32,
    /// True on the last tap of the last vector for a non-final index (`delay_change` applies).
    pub change_after: bool,
}

/// Flatten a `DROP` command into its exact symmetrical tap order (outer = `index`, inner = `vector`).
pub fn build_drop_tap_schedule(
    vec_keys: &[String],
    vectors: &HashMap<String, Vec<(i32, i32)>>,
    index_spec: &str,
    total_qty_per_vec: u32,
) -> Vec<PlannedDropTap> {
    let max_len = vec_keys
        .iter()
        .filter_map(|k| vectors.get(k).map(|v| v.len()))
        .max()
        .unwrap_or(0);
    let indices = parse_indices(index_spec, max_len);
    if indices.is_empty() {
        return Vec::new();
    }
    let qty_plan = split_qty_across_indices(total_qty_per_vec, indices.len());
    let mut out = Vec::new();

    for (i_pos, &pt_idx) in indices.iter().enumerate() {
        let is_last_index = i_pos + 1 == indices.len();
        let qty_at_idx = qty_plan[i_pos];
        if qty_at_idx == 0 {
            continue;
        }
        let mut last_idx_in_round: Option<usize> = None;
        for vkey in vec_keys {
            let Some(pts) = vectors.get(vkey) else {
                continue;
            };
            let Some(&(px, py)) = pts.get(pt_idx) else {
                continue;
            };
            for _ in 0..qty_at_idx {
                out.push(PlannedDropTap {
                    pt_idx,
                    vkey: vkey.clone(),
                    x: px,
                    y: py,
                    change_after: false,
                });
                last_idx_in_round = Some(out.len() - 1);
            }
        }
        if !is_last_index {
            if let Some(pos) = last_idx_in_round {
                out[pos].change_after = true;
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
struct ScheduledHero {
    name: String,
    tap_x: i32,
    tap_y: i32,
    dropped_at: Instant,
    activate_at: Instant,
    activated: bool,
}

/// Reusable cooperative Hero ability scheduler.
///
/// Wakes sleeps right at each hero's exact `activate_at` deadline, resets `last_selected_slot`
/// whenever a hero ability steals AttackBar focus, shifts deadlines across Pause durations,
/// and stays 100% safe on Stop without detached background tasks.
#[derive(Debug, Clone, Default)]
pub struct HeroAbilityScheduler {
    heroes: Vec<ScheduledHero>,
}

impl HeroAbilityScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a dropped hero once (no duplicate timers for the same hero name).
    pub fn register_if_hero(&mut self, slot: &AttackSlot, delay_secs: u64) {
        if slot.kind != UnitKind::Hero || self.heroes.iter().any(|h| h.name == slot.name) {
            return;
        }
        let now = Instant::now();
        self.heroes.push(ScheduledHero {
            name: slot.name.clone(),
            tap_x: slot.tap_x,
            tap_y: slot.tap_y,
            dropped_at: now,
            activate_at: now + Duration::from_secs(delay_secs),
            activated: false,
        });
    }

    /// Shift pending deadlines forward when the bot was paused.
    pub fn shift_for_pause(&mut self, paused: Duration) {
        if paused.is_zero() {
            return;
        }
        for h in &mut self.heroes {
            if !h.activated {
                h.dropped_at += paused;
                h.activate_at += paused;
            }
        }
    }

    /// Earliest pending hero ability deadline, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.heroes
            .iter()
            .filter(|h| !h.activated)
            .map(|h| h.activate_at)
            .min()
    }

    /// Tap any hero abilities whose deadline has arrived, resetting `last_selected_slot = None`.
    pub async fn activate_due(
        &mut self,
        bot: &Bot,
        phase: &str,
        last_selected_slot: &mut Option<usize>,
    ) -> bool {
        let now = Instant::now();
        let mut any_tapped = false;
        for h in &mut self.heroes {
            if !h.activated && now >= h.activate_at {
                let elapsed_ms = now.saturating_duration_since(h.dropped_at).as_millis();
                tracing::info!(
                    "CSV {}: activating Hero {} ability ({:.1}s since deploy)",
                    phase,
                    h.name,
                    elapsed_ms as f32 / 1000.0
                );
                let _ = bot.emulator.tap(h.tap_x, h.tap_y).await;
                h.activated = true;
                any_tapped = true;
            }
        }
        if any_tapped {
            *last_selected_slot = None;
        }
        any_tapped
    }

    /// Return unactivated hero taps to hand off cleanly to `monitor_battle_until_end`.
    pub fn remaining_unactivated(&self) -> Vec<(String, i32, i32)> {
        self.heroes
            .iter()
            .filter(|h| !h.activated)
            .map(|h| (h.name.clone(), h.tap_x, h.tap_y))
            .collect()
    }
}

/// Sleep for `total` while firing due hero abilities right on their millisecond deadlines
/// and honoring cooperative Pause/Stop (`check_control`).
pub async fn sleep_with_heroes(
    bot: &Bot,
    total: Duration,
    phase: &str,
    heroes: &mut HeroAbilityScheduler,
    last_selected_slot: &mut Option<usize>,
) -> Result<Duration> {
    let mut paused_total = check_control().await?;
    heroes.shift_for_pause(paused_total);
    heroes.activate_due(bot, phase, last_selected_slot).await;

    if total.is_zero() {
        return Ok(paused_total);
    }

    let mut deadline = Instant::now() + total + paused_total;
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let mut target = deadline;
        if let Some(hero_at) = heroes.next_deadline() {
            if hero_at < target {
                target = hero_at;
            }
        }
        let slice = target
            .saturating_duration_since(now)
            .min(Duration::from_millis(100));
        if !slice.is_zero() {
            tokio::time::sleep(slice).await;
        }
        let paused = check_control().await?;
        if !paused.is_zero() {
            paused_total += paused;
            deadline += paused;
            heroes.shift_for_pause(paused);
        }
        heroes.activate_due(bot, phase, last_selected_slot).await;
    }
    Ok(paused_total)
}

/// Sleep until `Instant::now() + total_ms` (accurate even with screen capture overhead),
/// firing due hero abilities on exact deadlines and checking every ~1s for early battle end.
async fn sleep_csv_checking_end(
    bot: &mut Bot,
    total_ms: u64,
    label: &str,
    heroes: &mut HeroAbilityScheduler,
    last_selected_slot: &mut Option<usize>,
) -> Result<bool> {
    if total_ms == 0 {
        return Ok(false);
    }
    let mut deadline = Instant::now() + Duration::from_millis(total_ms);
    let analyzer = ColorAnalyzer::new();
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        let chunk = rem.min(Duration::from_millis(1000));
        let paused = sleep_with_heroes(bot, chunk, label, heroes, last_selected_slot).await?;
        deadline += paused;

        if total_ms > 1000
            && deadline.saturating_duration_since(Instant::now()) >= Duration::from_millis(400)
        {
            if let Ok(img) =
                capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await
            {
                let step = detect_screen_in_context(
                    &analyzer,
                    &img,
                    &bot.screen_cfg,
                    ScreenContext::Attack,
                );
                if matches!(step, ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose | ScreenStep::Problem) {
                    tracing::info!(
                        "CSV {}: battle ended early ({:?}) with {}ms remaining",
                        label,
                        step,
                        deadline.saturating_duration_since(Instant::now()).as_millis()
                    );
                    return Ok(true);
                }
            }
            heroes.activate_due(bot, label, last_selected_slot).await;
        }
    }
    Ok(false)
}

/// Execute a `DROP` schedule draining across all matching slots (e.g. own + CC `LightningSpell`).
async fn execute_drop_multi_slot(
    bot: &mut Bot,
    cmd: &DropCommand,
    vec_keys: &[String],
    vectors: &HashMap<String, Vec<(i32, i32)>>,
    diamond: (i32, i32, i32, i32),
    bar: &mut AttackBar,
    fixed_slot_pos: Option<usize>,
    total_qty: u32,
    last_selected_slot: &mut Option<usize>,
    heroes: &mut HeroAbilityScheduler,
    rage_seq: &mut u32,
    save_rage_overlays: bool,
) -> Result<(u32, bool)> {
    let schedule = build_drop_tap_schedule(vec_keys, vectors, &cmd.index, total_qty);
    if schedule.is_empty() {
        tracing::debug!(
            "CSV DROP line {}: skip_reason=no_valid_taps vector='{}' index='{}' qty={}",
            cmd.line_no,
            cmd.vector,
            cmd.index,
            total_qty
        );
        return Ok((0, false));
    }

    let mut active_pos = match fixed_slot_pos {
        Some(p) if bar.slots.get(p).map_or(false, |s| s.amount > 0) => p,
        _ => match find_slot_pos(bar, &cmd.troop_name) {
            Some(p) => p,
            None => {
                tracing::debug!(
                    "CSV DROP line {}: skip_reason=troop_unavailable '{}'",
                    cmd.line_no,
                    cmd.troop_name
                );
                return Ok((0, false));
            }
        },
    };

    let mut deployed = 0u32;
    let mut slot_switches = 0u32;
    let mut exhausted = false;
    let mut primary_name = bar.slots[active_pos].name.clone();
    let adjust_edrag_rage = is_rage_spell_name(&cmd.troop_name) && cmd.target_building.is_none();

    for tap in &schedule {
        if bar.slots[active_pos].amount == 0 {
            if fixed_slot_pos.is_some() {
                exhausted = true;
                break;
            }
            let Some(next_pos) = find_slot_pos(bar, &cmd.troop_name) else {
                exhausted = true;
                break;
            };
            tracing::info!(
                "CSV DROP line {}: slot_switch {}[{}] empty -> {}[{}] (x{})",
                cmd.line_no,
                bar.slots[active_pos].name,
                bar.slots[active_pos].slot_index,
                bar.slots[next_pos].name,
                bar.slots[next_pos].slot_index,
                bar.slots[next_pos].amount
            );
            active_pos = next_pos;
            slot_switches += 1;
            primary_name = bar.slots[active_pos].name.clone();
        }

        let slot_idx = bar.slots[active_pos].slot_index;
        let tap_x = bar.slots[active_pos].tap_x;
        let tap_y = bar.slots[active_pos].tap_y;
        let phase = format!("DROP#{}", cmd.line_no);
        if *last_selected_slot != Some(slot_idx) {
            check_control().await?;
            bot.emulator.tap(tap_x, tap_y).await?;
            *last_selected_slot = Some(slot_idx);
            let select_ms = parse_delay_ms(&cmd.delay_change).max(50);
            sleep_with_heroes(
                bot,
                Duration::from_millis(select_ms),
                &phase,
                heroes,
                last_selected_slot,
            )
            .await?;
            // Hero ability may have fired during select sleep and reset last_selected_slot
            if *last_selected_slot != Some(slot_idx) {
                check_control().await?;
                bot.emulator.tap(tap_x, tap_y).await?;
                *last_selected_slot = Some(slot_idx);
            }
        }

        if adjust_edrag_rage {
            let screen =
                capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let probe =
                find_edrag_rage_cluster(&screen, (tap.x, tap.y), diamond, CSV_DEPLOY_BOUNDS);
            *rage_seq += 1;
            let seq_id = *rage_seq;
            let (drop_x, drop_y) = probe.target;

            tracing::info!(
                "CSV RAGE #{}: line={} vec='{}' slot={} origin={:?} target={:?} shifted={} shift={:.1}px total_hits={} peak_hits={} reason={}",
                seq_id,
                cmd.line_no,
                tap.vkey,
                primary_name,
                probe.origin,
                probe.target,
                probe.shifted,
                probe.shift_px,
                probe.total_hits,
                probe.peak_hits,
                probe.reason
            );

            check_control().await?;
            bot.emulator.tap(drop_x, drop_y).await?;

            if save_rage_overlays {
                let mut overlay = screen;
                let tag = format!("R{}-{}", seq_id, tap.vkey);
                draw_edrag_rage_probe_overlay(&mut overlay, &tag, &probe);
                let header = format!(
                    "CSV Rage {} | {}{} | ({},{})->({},{}) | pk={} sh={:.0}px ({})",
                    seq_id,
                    tap.vkey,
                    tap.pt_idx + 1,
                    probe.origin.0,
                    probe.origin.1,
                    probe.target.0,
                    probe.target.1,
                    probe.peak_hits,
                    probe.shift_px,
                    probe.reason
                );
                for hy in 6..30 {
                    crate::helpers::pixels::draw_line(
                        &mut overlay,
                        (8, hy),
                        (1070, hy),
                        (0, 0, 0, 255),
                        1,
                    );
                }
                crate::helpers::pixels::draw_text_5x7(
                    &mut overlay,
                    14,
                    11,
                    &header,
                    2,
                    (255, 255, 255, 255),
                );
                let dbg_dir = xbemod_common::logs_path("attack_crops");
                let out_path = dbg_dir.join(format!("csv_rage_{}.png", seq_id));
                tokio::task::spawn_blocking(move || {
                    let _ = std::fs::create_dir_all(&dbg_dir);
                    if let Err(e) = overlay.save(&out_path) {
                        tracing::warn!(
                            "CSV RAGE #{}: failed saving {}: {}",
                            seq_id,
                            out_path.display(),
                            e
                        );
                    }
                });
            }
        } else {
            check_control().await?;
            bot.emulator.tap(tap.x, tap.y).await?;
        }
        bar.slots[active_pos].amount -= 1;
        deployed += 1;
        if bar.slots[active_pos].kind == UnitKind::Hero {
            let delay_secs = bot.config.attack.hero_delays.delay_for(
                &bar.slots[active_pos].name,
                bot.config.attack.hero_ability_delay_secs,
            );
            heroes.register_if_hero(&bar.slots[active_pos], delay_secs);
        }

        let drop_ms = parse_delay_ms(&cmd.delay_drop);
        if drop_ms > 0 {
            sleep_with_heroes(
                bot,
                Duration::from_millis(drop_ms),
                &phase,
                heroes,
                last_selected_slot,
            )
            .await?;
        }
        if tap.change_after {
            let change_ms = parse_delay_ms(&cmd.delay_change);
            if change_ms > 0 {
                sleep_with_heroes(
                    bot,
                    Duration::from_millis(change_ms),
                    &phase,
                    heroes,
                    last_selected_slot,
                )
                .await?;
            }
        }
    }

    let sleep_after_ms = parse_delay_ms(&cmd.sleep_after);
    let ended = sleep_csv_checking_end(
        bot,
        sleep_after_ms,
        &format!("DROP#{}", cmd.line_no),
        heroes,
        last_selected_slot,
    )
    .await?;

    tracing::info!(
        "CSV DROP line {}: {} x{}/{} on vectors={:?} index='{}' switches={} exhausted={} (cur_slot_left={})",
        cmd.line_no,
        primary_name,
        deployed,
        schedule.len(),
        vec_keys,
        cmd.index,
        slot_switches,
        exhausted,
        bar.slots[active_pos].amount
    );
    Ok((deployed, ended))
}

async fn execute_drop(
    bot: &mut Bot,
    cmd: &DropCommand,
    vectors: &HashMap<String, Vec<(i32, i32)>>,
    diamond: (i32, i32, i32, i32),
    bar: &mut AttackBar,
    last_selected_slot: &mut Option<usize>,
    heroes: &mut HeroAbilityScheduler,
    rage_seq: &mut u32,
    save_rage_overlays: bool,
) -> Result<(u32, bool)> {
    let vec_keys = parse_vector_keys(&cmd.vector);
    if vec_keys.is_empty() {
        tracing::warn!(
            "CSV DROP line {}: skip_reason=empty_vector '{}'",
            cmd.line_no,
            cmd.vector
        );
        return Ok((0, false));
    }

    if !vec_keys.iter().any(|k| vectors.contains_key(k)) {
        tracing::debug!(
            "CSV DROP line {}: skip_reason=all_vectors_missing {:?} troop='{}'",
            cmd.line_no,
            vec_keys,
            cmd.troop_name
        );
        return Ok((0, false));
    }

    let total_qty = parse_qty(&cmd.qty_spec);
    execute_drop_multi_slot(
        bot,
        cmd,
        &vec_keys,
        vectors,
        diamond,
        bar,
        None,
        total_qty,
        last_selected_slot,
        heroes,
        rage_seq,
        save_rage_overlays,
    )
    .await
}

fn clear_old_csv_rage_overlays() {
    let dbg_dir = xbemod_common::logs_path("attack_crops");
    let Ok(entries) = std::fs::read_dir(&dbg_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix("csv_rage_") {
            if let Some(num) = rest.strip_suffix(".png") {
                if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

/// Execute a parsed CSV attack script (`MAKE`, `DROP`, `WAIT`) + universal leftover sweep then monitor battle until ReturnHome.
pub async fn run_csv_attack(
    bot: &mut Bot,
    csv: &AttackCsv,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    let save_rage_overlays = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    run_csv_attack_with_debug(bot, csv, bar, target_loot, save_rage_overlays).await
}

/// Execute a parsed CSV attack script with explicit control over per-Rage overlay saving (`Logs/attack_crops/csv_rage_*.png`).
pub async fn run_csv_attack_with_debug(
    bot: &mut Bot,
    csv: &AttackCsv,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    save_rage_overlays: bool,
) -> Result<AttackSummary> {
    let started = Instant::now();
    if save_rage_overlays {
        clear_old_csv_rage_overlays();
    }
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let vs = get_village_size_with_scope(&img, ScanScope::AllSceneries);
    let diamond = vs.diamond.unwrap_or((99, 903, 59, 672));
    let main_side = resolve_main_side(&csv.side.forced_side);
    let buildings = scan_csv_target_buildings(&img, diamond, csv);

    tracing::info!(
        "CSV Attack: scenery={} diamond={:?} forced='{}' main_side={} steps={} ignored_legacy={} warnings={}",
        vs.scenery,
        diamond,
        csv.side.forced_side,
        main_side.as_str(),
        csv.steps.len(),
        csv.ignored_legacy_lines,
        csv.parse_warnings.len()
    );

    let mut vectors: HashMap<String, Vec<(i32, i32)>> = HashMap::new();
    let mut last_selected_slot: Option<usize> = None;
    let mut heroes = HeroAbilityScheduler::new();
    let mut units_deployed = 0u32;
    let mut rage_seq = 0u32;
    let mut battle_ended_early = false;
    let mut last_card_check = Instant::now();

    for step in &csv.steps {
        check_control().await?;
        match step {
            CsvStep::Make(cmd) => {
                match build_make_vector_with_buildings(
                    cmd,
                    diamond,
                    main_side,
                    None,
                    CSV_DEPLOY_BOUNDS,
                    true,
                    Some(&buildings),
                ) {
                    Ok((slice8, pts)) => {
                        tracing::debug!(
                            "CSV MAKE line {} '{}': side={} -> {} pts={} add_tiles={} versus={} first={:?} last={:?}",
                            cmd.line_no,
                            cmd.vector,
                            cmd.side,
                            slice8.as_str(),
                            pts.len(),
                            cmd.add_tiles,
                            cmd.versus,
                            pts.first(),
                            pts.last()
                        );
                        vectors.insert(cmd.vector.clone(), pts);
                    }
                    Err(reason) => {
                        tracing::debug!(
                            "CSV MAKE line {} '{}': skip_reason={}",
                            cmd.line_no,
                            cmd.vector,
                            reason
                        );
                    }
                }
            }
            CsvStep::Drop(cmd) => {
                let (dep, ended) = execute_drop(
                    bot,
                    cmd,
                    &vectors,
                    diamond,
                    bar,
                    &mut last_selected_slot,
                    &mut heroes,
                    &mut rage_seq,
                    save_rage_overlays,
                )
                .await?;
                units_deployed += dep;
                if ended {
                    battle_ended_early = true;
                    break;
                }
            }
            CsvStep::Wait(cmd) => {
                let wait_ms = parse_delay_ms(&cmd.ms_spec);
                if wait_ms > 0 {
                    tracing::info!(
                        "CSV WAIT line {}: {}ms (spec='{}', break_cond={:?})",
                        cmd.line_no,
                        wait_ms,
                        cmd.ms_spec,
                        cmd.break_cond
                    );
                    if sleep_csv_checking_end(
                        bot,
                        wait_ms,
                        &format!("WAIT#{}", cmd.line_no),
                        &mut heroes,
                        &mut last_selected_slot,
                    )
                    .await?
                    {
                        battle_ended_early = true;
                        break;
                    }
                }
            }
        }
        heroes
            .activate_due(bot, "CSV step", &mut last_selected_slot)
            .await;
    }

    if !battle_ended_early {
        let swept = sweep_leftover_troops(
            bot,
            bar,
            diamond,
            main_side,
            None,
            &mut last_card_check,
        )
        .await?;
        if swept > 0 {
            units_deployed += swept;
            last_selected_slot = None;
        }
        heroes
            .activate_due(bot, "CSV Leftover", &mut last_selected_slot)
            .await;
    }

    let remaining_hero_taps = heroes.remaining_unactivated();
    let outcome =
        monitor_battle_until_end(bot, bar, target_loot, &remaining_hero_taps, started).await?;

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
        strategy: "CSV".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack_csv::parse_attack_csv_str;

    #[test]
    fn resolve_main_side_supports_top_rand() {
        assert_eq!(
            resolve_main_side_deterministic("TOP-RAND", false, 0),
            Side4::TopLeft
        );
        assert_eq!(
            resolve_main_side_deterministic("TOP-RAND", true, 0),
            Side4::TopRight
        );
        assert_eq!(
            resolve_main_side_deterministic("BOTTOM-RIGHT", false, 0),
            Side4::BottomRight
        );
    }

    #[test]
    fn slice8_matches_autoit_top_left_table() {
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "FRONT-LEFT"),
            Some(Slice8::TopLeftUp)
        );
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "FRONT-RIGHT"),
            Some(Slice8::TopLeftDown)
        );
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "LEFT-FRONT"),
            Some(Slice8::TopRightUp)
        );
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "RIGHT-FRONT"),
            Some(Slice8::BottomLeftUp)
        );
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "BACK-LEFT"),
            Some(Slice8::BottomRightUp)
        );
        assert_eq!(
            resolve_csv_slice8(Side4::TopLeft, "BACK-RIGHT"),
            Some(Slice8::BottomRightDown)
        );
    }

    #[test]
    fn negative_add_tiles_moves_inward_toward_center() {
        let diamond = (99, 903, 59, 672);
        let bounds = (18, 1062, 58, 588);
        let cx = (diamond.0 + diamond.1) as f32 * 0.5;
        let cy = (diamond.2 + diamond.3) as f32 * 0.5;
        let dist_center = |p: (i32, i32)| ((p.0 as f32 - cx).powi(2) + (p.1 as f32 - cy).powi(2)).sqrt();

        let mk = |tiles: i32| MakeCommand {
            line_no: 1,
            vector: "O".to_string(),
            side: "FRONT-LEFT".to_string(),
            drop_points: 5,
            add_tiles: tiles,
            versus: "INT-EXT".to_string(),
            random_x: 0,
            random_y: 0,
            target_building: None,
        };

        let (_, on_edge) = build_make_vector(&mk(0), diamond, Side4::TopLeft, None, CSV_DEPLOY_BOUNDS, false).unwrap();
        let (_, outward) = build_make_vector(&mk(2), diamond, Side4::TopLeft, None, CSV_DEPLOY_BOUNDS, false).unwrap();
        let (_, inward) = build_make_vector(&mk(-12), diamond, Side4::TopLeft, None, CSV_DEPLOY_BOUNDS, false).unwrap();

        assert!(dist_center(outward[0]) > dist_center(on_edge[0]));
        assert!(dist_center(inward[0]) < dist_center(on_edge[0]));
        for pt in inward.iter().chain(outward.iter()) {
            assert!(pt.1 <= bounds.3);
            assert!(pt.1 >= bounds.2);
        }
    }

    #[test]
    fn parse_indices_and_split_qty() {
        assert_eq!(parse_indices("1-3", 5), vec![0, 1, 2]);
        assert_eq!(parse_indices("2,4", 5), vec![1, 3]);
        assert_eq!(parse_indices("0", 3), vec![0, 1, 2]);
        assert_eq!(split_qty_across_indices(8, 4), vec![2, 2, 2, 2]);
        assert_eq!(split_qty_across_indices(10, 4), vec![3, 3, 2, 2]);
    }

    #[test]
    fn parse_vector_keys_supports_ranges_and_lists() {
        assert_eq!(parse_vector_keys("M-N"), vec!["M", "N"]);
        assert_eq!(parse_vector_keys("A,C,E"), vec!["A", "C", "E"]);
        assert_eq!(parse_vector_keys("Q"), vec!["Q"]);
    }

    #[test]
    fn aliases_cover_common_csv_short_names() {
        assert_eq!(unit_aliases("SBarb"), &["SuperBarbarian"]);
        assert_eq!(unit_aliases("SkSpell"), &["SkeletonSpell"]);
        assert_eq!(unit_aliases("ESpell"), &["EarthquakeSpell"]);
        assert_eq!(unit_aliases("StoneS"), &["StoneSlammer"]);
        assert_eq!(unit_aliases("BattleB"), &["BattleBlimp"]);
        assert_eq!(unit_aliases("FlameF"), &["FlameFlinger"]);
        assert_eq!(unit_aliases("Duke"), &["DragonDuke"]);
        assert_eq!(unit_aliases("MinionP"), &["MinionPrince"]);
    }

    #[test]
    fn dry_run_skips_building_targets_honestly() {
        let csv = parse_attack_csv_str(
            "SIDE|0|0|0|0|0|0|0|TOP-LEFT|\n\
             MAKE|Q|FRONT-LEFT|10|1|EXT-INT|0|0||\n\
             MAKE|B|RIGHT-FRONT|1|0|IGNORE|0|0|EAGLE|\n",
        )
        .unwrap();
        let plan = plan_csv_dry_run(&csv, (99, 903, 59, 672), Side4::TopLeft, None, CSV_DEPLOY_BOUNDS);
        assert_eq!(plan.ok_count, 1);
        assert_eq!(plan.skipped_count, 1);
        assert_eq!(
            plan.vectors[1].skip_reason.as_deref(),
            Some("building_target_unsupported:EAGLE")
        );
    }

    #[test]
    fn drop_schedule_is_symmetrical_per_index() {
        let mut vectors = HashMap::new();
        vectors.insert("M".to_string(), vec![(10, 10), (20, 20), (30, 30)]);
        vectors.insert("N".to_string(), vec![(110, 10), (120, 20), (130, 30)]);
        let sched = build_drop_tap_schedule(&["M".to_string(), "N".to_string()], &vectors, "1-2", 4);
        assert_eq!(sched.len(), 8);
        let order: Vec<(&str, usize, bool)> = sched
            .iter()
            .map(|t| (t.vkey.as_str(), t.pt_idx, t.change_after))
            .collect();
        assert_eq!(
            order,
            vec![
                ("M", 0, false),
                ("M", 0, false),
                ("N", 0, false),
                ("N", 0, true),
                ("M", 1, false),
                ("M", 1, false),
                ("N", 1, false),
                ("N", 1, false),
            ]
        );
    }

    #[test]
    fn find_slot_pos_skips_empty_duplicate_slots() {
        let mk = |idx: usize, name: &str, kind: UnitKind, amt: u32| AttackSlot {
            slot_index: idx,
            name: name.to_string(),
            kind,
            amount: amt,
            tap_x: 0,
            tap_y: 0,
            ocr_x: 0,
            ocr_y: 0,
            header_pixel: None,
        };
        let bar = AttackBar {
            slots: vec![
                mk(2, "ClanCastle", UnitKind::ClanCastle, 0),
                mk(3, "ClanCastle", UnitKind::ClanCastle, 1),
                mk(8, "LightningSpell", UnitKind::Spell, 0),
                mk(11, "LightningSpell", UnitKind::Spell, 3),
            ],
        };
        assert_eq!(find_slot_pos(&bar, "Castle"), Some(1));
        assert_eq!(find_slot_pos(&bar, "LSpell"), Some(3));
    }

    #[test]
    fn point_slice8_covers_all_8_octants() {
        let d = (100, 900, 60, 660);
        assert_eq!(point_slice8(420, 150, d), Slice8::TopLeftUp);
        assert_eq!(point_slice8(200, 320, d), Slice8::TopLeftDown);
        assert_eq!(point_slice8(580, 150, d), Slice8::TopRightUp);
        assert_eq!(point_slice8(800, 320, d), Slice8::TopRightDown);
        assert_eq!(point_slice8(800, 400, d), Slice8::BottomRightUp);
        assert_eq!(point_slice8(580, 580, d), Slice8::BottomRightDown);
        assert_eq!(point_slice8(200, 400, d), Slice8::BottomLeftUp);
        assert_eq!(point_slice8(420, 580, d), Slice8::BottomLeftDown);
    }

    #[test]
    fn building_target_resolves_unique_and_side_filtered_defenses() {
        let csv = parse_attack_csv_str(
            "SIDE|0|0|0|0|0|0|0|TOP-LEFT|\n\
             MAKE|P|FRONT-LEFT|1|0|IGNORE|0|0|TOWNHALL|\n\
             MAKE|B|RIGHT-FRONT|1|0|IGNORE|0|0|EAGLE|\n\
             MAKE|E|FRONT-LEFT|1|0|IGNORE|0|0|AIRDEFENSE|\n\
             MAKE|I|BACK-LEFT|1|0|IGNORE|0|0|AIRDEFENSE|\n\
             MAKE|X|FRONT-LEFT|1|0|IGNORE|0|0|XBOW|\n",
        )
        .unwrap();
        let cat = CsvBuildingCatalog {
            townhall: Some((520, 370, "TH16".to_string())),
            eagles: vec![(600, 300, "Eagle_6".to_string())],
            infernos: vec![],
            monoliths: vec![],
            airdefenses: vec![
                (420, 160, "AirDef_14".to_string()),
            ],
        };
        let plan = plan_csv_dry_run_with_buildings(
            &csv,
            (100, 900, 60, 660),
            Side4::TopLeft,
            None,
            CSV_DEPLOY_BOUNDS,
            Some(&cat),
        );
        assert_eq!(plan.ok_count, 3);
        assert_eq!(plan.skipped_count, 2);
        assert_eq!(plan.vectors[0].points, vec![(520, 370)]);
        assert_eq!(plan.vectors[1].points, vec![(600, 300)]);
        assert_eq!(plan.vectors[2].points, vec![(420, 160)]);
        assert_eq!(
            plan.vectors[3].skip_reason.as_deref(),
            Some("building_not_on_side:AIRDEFENSE:BOTTOM-RIGHT-UP")
        );
        assert_eq!(
            plan.vectors[4].skip_reason.as_deref(),
            Some("building_target_unsupported:XBOW")
        );
    }

    #[test]
    fn hero_scheduler_orders_deadlines_and_shifts_pause() {
        let mk_hero = |idx: usize, name: &str| AttackSlot {
            slot_index: idx,
            name: name.to_string(),
            kind: UnitKind::Hero,
            amount: 1,
            tap_x: 300 + idx as i32 * 50,
            tap_y: 690,
            ocr_x: 0,
            ocr_y: 0,
            header_pixel: None,
        };
        let mut sched = HeroAbilityScheduler::new();
        sched.register_if_hero(&mk_hero(4, "ArcherQueen"), 12);
        sched.register_if_hero(&mk_hero(6, "GrandWarden"), 8);
        sched.register_if_hero(&mk_hero(4, "ArcherQueen"), 12); // duplicate ignored
        assert_eq!(sched.remaining_unactivated().len(), 2);

        let before = sched.next_deadline().unwrap();
        sched.shift_for_pause(Duration::from_secs(5));
        let after = sched.next_deadline().unwrap();
        assert_eq!(after.duration_since(before), Duration::from_secs(5));
    }

    #[test]
    fn edrag_rage_cluster_shifts_to_dense_cyan_pack_and_forbids_backward_shift() {
        let diamond = (100, 900, 60, 660); // center=(500, 360)
        let mut img = Image::from_pixel(1080, 760, image::Rgba([60, 120, 40, 255]));
        // Dense 24x24 (576 px >= 250) forward of origin (400, 260) toward center (500, 360)
        for y in 284..308 {
            for x in 424..448 {
                img.put_pixel(x, y, image::Rgba([0x4B, 0xCB, 0xFF, 255]));
            }
        }
        let probe = find_edrag_rage_cluster(&img, (400, 260), diamond, CSV_DEPLOY_BOUNDS);
        assert!(probe.shifted);
        assert_eq!(probe.reason, "ok_shifted");
        assert!(probe.peak_hits >= EDRAG_MIN_PEAK_HITS);
        assert!(probe.shift_px <= EDRAG_MAX_SHIFT_PX as f32 + 0.5);
        assert!((probe.target.0 - 436).abs() <= 4);
        assert!((probe.target.1 - 296).abs() <= 4);

        // Dense 24x24 BEHIND origin (200, 200) away from center (500, 360) -> must NOT shift backward
        let mut img_back = Image::from_pixel(1080, 760, image::Rgba([60, 120, 40, 255]));
        for y in 154..178 {
            for x in 154..178 {
                img_back.put_pixel(x, y, image::Rgba([0x4B, 0xCB, 0xFF, 255]));
            }
        }
        let back_probe = find_edrag_rage_cluster(&img_back, (200, 200), diamond, CSV_DEPLOY_BOUNDS);
        assert!(!back_probe.shifted);
        assert_eq!(back_probe.target, (200, 200));
        assert_eq!(back_probe.reason, "skip_low_edrag_density");

        // Sparse 6x6 patch (36 px < 250) forward should NOT shift
        let mut img_sparse = Image::from_pixel(1080, 760, image::Rgba([60, 120, 40, 255]));
        for y in 217..223 {
            for x in 217..223 {
                img_sparse.put_pixel(x, y, image::Rgba([0x78, 0xFF, 0xFF, 255]));
            }
        }
        let sparse = find_edrag_rage_cluster(&img_sparse, (200, 200), diamond, CSV_DEPLOY_BOUNDS);
        assert!(!sparse.shifted);
        assert_eq!(sparse.target, (200, 200));
        assert_eq!(sparse.reason, "skip_low_edrag_density");
    }
}