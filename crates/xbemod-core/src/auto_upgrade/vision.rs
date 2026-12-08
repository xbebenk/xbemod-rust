//! Vision helpers untuk auto-upgrade: deteksi baris upgrade, OCR nama & biaya.

use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate,
    UpgradeCategory, UpgradeScore, UpgradeSession,
};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use anyhow::Result;
use std::path::Path;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{Image, ScreenCapture, SymbolOcr, TemplateMatcher};

/// Offset Y untuk crop nama (relatif top-left corner tile).
const NAME_CROP_OFFSET_Y: i32 = 8;
/// Maksimum iterasi blackout deteksi corner.
const MAX_CORNER_ITERATIONS: usize = 15;
/// Band horizontal yang dibersihkan per match (±px).
const CORNER_BLACKOUT_BAND: i32 = 25;
/// Confidence minimum deteksi corner.
const CORNER_MIN_CONFIDENCE: f32 = 0.85;

/// Hasil deteksi baris upgrade.
#[derive(Debug, Clone)]
pub struct UpgradeRow {
    pub anchor_y: i32,
    pub name: String,
    pub resource: ResourceType,
    pub cost: u32,
    pub click_x: i32,
    pub click_y: i32,
}

#[inline]
fn rect_in_bounds(screen: &Image, x: i32, y: i32, w: u32, h: u32) -> bool {
    x >= 0
        && y >= 0
        && (x as u32).saturating_add(w) <= screen.width()
        && (y as u32).saturating_add(h) <= screen.height()
}

/// Parse angka ASCII dari hasil OCR tanpa alokasi String.
#[inline]
fn parse_digits_u32(s: &str) -> u32 {
    let mut val = 0u32;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            val = val.saturating_mul(10).saturating_add((b - b'0') as u32);
        }
    }
    val
}

/// Deteksi semua baris upgrade dari anchor corner.
pub async fn find_upgrade_rows(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    ocr: &mut SymbolOcr,
    session: &mut UpgradeSession,
    config: &AutoUpgradeConfig,
    gold: u64,
    elixir: u64,
    _dark: u64,
) -> Result<(Vec<UpgradeCandidate>, Option<(ResourceType, u64)>)> {
    emulator.take_screenshot(screenshot_path).await?;
    let screen = capture.capture(None).await?;

    let corner = match assets.menu.as_ref() {
        Some(t) => t,
        None => {
            tracing::warn!("find_upgrade_rows: corner template tidak dimuat");
            return Ok((Vec::new(), None));
        }
    };

    // Clamp ROI pencarian corner ke batas layar
    let cx0 = roi.corner_search.0.max(0);
    let cy0 = roi.corner_search.1.max(0);
    let cx1 = roi.corner_search.2.min(screen.width() as i32);
    let cy1 = roi.corner_search.3.min(screen.height() as i32);
    if cx1 <= cx0 || cy1 <= cy0 {
        return Ok((Vec::new(), None));
    }

    let crop_w = (cx1 - cx0) as u32;
    let crop_h = (cy1 - cy0) as u32;

    // Crop hanya strip ROI pencarian corner (jauh lebih ringan daripada clone seluruh layar)
    let mut working_strip =
        image::imageops::crop_imm(&screen, cx0 as u32, cy0 as u32, crop_w, crop_h).to_image();

    let corner_matcher = TemplateMatcher {
        min_confidence: CORNER_MIN_CONFIDENCE,
        scales: vec![1.0],
        ..Default::default()
    };
    let badge_matcher = TemplateMatcher {
        min_confidence: 0.80,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut corners = Vec::with_capacity(MAX_CORNER_ITERATIONS);
    let strip_stride = (crop_w as usize) * 4;

    // Iterative blackout di dalam strip ROI
    for _ in 0..MAX_CORNER_ITERATIONS {
        if let Some(mut m) = corner_matcher
            .find_all_region(&working_strip, corner, (0, 0, crop_w as i32, crop_h as i32))
            .into_iter()
            .max_by(|a, b| {
                a.confidence
                    .partial_cmp(&b.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            let local_y = m.y;
            let mh = m.h as i32;

            // Kembalikan ke koordinat layar penuh
            m.x += cx0;
            m.y += cy0;
            corners.push(m);

            // Blackout band horizontal langsung di buffer (zero allocation)
            let band_y0 = (local_y - CORNER_BLACKOUT_BAND).max(0) as usize;
            let band_y1 = (local_y + mh + CORNER_BLACKOUT_BAND).min(crop_h as i32) as usize;
            let raw = working_strip.as_mut();
            for row_y in band_y0..band_y1 {
                let start = row_y * strip_stride;
                raw[start..start + strip_stride].fill(0);
            }
        } else {
            break;
        }
    }

    // Urut ascending by y (top to bottom)
    corners.sort_by_key(|m| m.y);
    tracing::info!("find_upgrade_rows: terdeteksi {} corner anchors", corners.len());

    let mut rows: Vec<UpgradeRow> = Vec::with_capacity(corners.len());
    let mut last_resource_cost: Option<(ResourceType, u64)> = None;

    for (idx, m) in corners.iter().enumerate() {
        // 1. Gear badge check
        if !session.gear_up_done {
            if let Some(gear) = &assets.gear_badge {
                let (gx, gy_off, gw, gh) = roi.gear_badge;
                let gy = m.y + gy_off;
                if rect_in_bounds(&screen, gx, gy, gw, gh)
                    && badge_matcher
                        .find_best_region(&screen, gear, (gx, gy, gx + gw as i32, gy + gh as i32))
                        .is_some()
                {
                    tracing::info!("Gear badge terdeteksi di baris y={}, skip & do_gear_up", m.y);
                    session.gear_up_done = true;
                    continue;
                }
            }
        }

        // 2. New badge check
        if let Some(new_badge) = &assets.new_badge {
            let (nx, ny_off, nw, nh) = roi.new_badge;
            let ny = m.y + ny_off;
            if rect_in_bounds(&screen, nx, ny, nw, nh)
                && badge_matcher
                    .find_best_region(&screen, new_badge, (nx, ny, nx + nw as i32, ny + nh as i32))
                    .is_some()
            {
                tracing::info!("New badge terdeteksi di baris y={}", m.y);
                session.found_new_upgrade = true;
                continue;
            }
        }

        // 3. OCR Nama Upgrade
        let crop_y = m.y + NAME_CROP_OFFSET_Y;
        let (ncx, _ncy, ncw, nch) = roi.name_crop;
        if !rect_in_bounds(&screen, ncx, crop_y, ncw, nch) {
            tracing::warn!("Crop nama di luar batas layar di y={}", m.y);
            continue;
        }

        let name_crop =
            image::imageops::crop_imm(&screen, ncx as u32, crop_y as u32, ncw, nch).to_image();
        let name_res = match ocr.recognize(&name_crop, "coc-upgrademenu-name") {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("OCR nama gagal di y={}: {}", m.y, e);
                continue;
            }
        };

        let mut name = name_res.text.trim().to_string();
        // Strip trailing "xN" / "XN" (pastikan ada digit setelah 'x')
        if let Some(idx) = name.rfind(['x', 'X']) {
            let digits = &name[idx + 1..];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                name.truncate(idx);
                let trimmed_len = name.trim_end().len();
                name.truncate(trimmed_len);
            }
        }
        if name.contains("Wall") {
            name.clear();
            name.push_str("Wall");
        }
        if name.is_empty() {
            continue;
        }

        // 4. OCR Resource Type & Cost (relative to m.y)
        let (resource, cost) = read_resource_cost(&screen, m.y, roi, ocr, assets, idx)?;

        // 5. Skip jika cost 0 atau ignored
        if cost == 0 {
            continue;
        }
        if crate::auto_upgrade::scoring::check_ignore_upgrade(&name, config) {
            tracing::debug!("Upgrade '{}' di-ignore", name);
            continue;
        }

        // 6. Compute click point (relative to m.y)
        let (rx_off, ry_off) = roi.row_click;
        rows.push(UpgradeRow {
            anchor_y: m.y,
            name,
            resource,
            cost,
            click_x: rx_off,
            click_y: m.y + ry_off,
        });

        last_resource_cost = Some((resource, cost as u64));
    }

    // Build candidates
    let mut candidates: Vec<UpgradeCandidate> = rows
        .into_iter()
        .map(|r| UpgradeCandidate {
            resource: r.resource,
            click_x: r.click_x,
            click_y: r.click_y,
            anchor_y: r.anchor_y,
            name: r.name,
            cost: r.cost,
            score: UpgradeScore::Value(1),
            category: UpgradeCategory::Common,
        })
        .collect();

    // Score candidates
    crate::auto_upgrade::scoring::score_candidates(&mut candidates, gold, elixir, config);

    // Filter Disabled & sort desc score
    candidates.retain(|c| c.score != UpgradeScore::Disabled);
    candidates.sort_by(|a, b| b.score.cmp(&a.score));

    tracing::info!("find_upgrade_rows: {} kandidat valid", candidates.len());
    Ok((candidates, last_resource_cost))
}

/// Baca tipe resource & cost dari baris upgrade (relative to m.y).
/// Menggunakan TemplateMatcher pada assets.resources untuk deteksi ikon resource,
/// lalu OCR angka biaya di region cost.
fn read_resource_cost(
    screen: &Image,
    anchor_y: i32,
    roi: &AutoUpgradeRoiConfig,
    ocr: &mut SymbolOcr,
    assets: &AutoUpgradeAssets,
    row_idx: usize,
) -> Result<(ResourceType, u32)> {
    // Region pencarian ikon resource (absolute coordinates)
    let icon_x0 = 1040;
    let icon_y0 = anchor_y + 27;
    let icon_x1 = 1070;
    let icon_y1 = anchor_y + 56;

    if icon_y1 > screen.height() as i32 || icon_x1 > screen.width() as i32 {
        return Ok((ResourceType::Unknown, 0));
    }

    let icon_matcher = TemplateMatcher {
        min_confidence: 0.72,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut best_resource = ResourceType::Unknown;
    let mut best_confidence = 0.0;

    // Match all resource icons
    for (res_type, template) in &assets.resources {
        if let Some(m) = icon_matcher.find_best_region(
            screen,
            template,
            (icon_x0, icon_y0, icon_x1, icon_y1),
        ) {
            if m.confidence > best_confidence {
                best_confidence = m.confidence;
                best_resource = *res_type;
            }
        }
    }

    // Save debug icon crop
    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    if icon_y0 >= 0 && icon_x0 >= 0 && icon_y1 <= screen.height() as i32 && icon_x1 <= screen.width() as i32 {
        let icon_crop = image::imageops::crop_imm(screen, icon_x0 as u32, icon_y0 as u32, (icon_x1 - icon_x0) as u32, (icon_y1 - icon_y0) as u32).to_image();
        let _ = icon_crop.save(dbg_dir.join(format!("row_{}_icon.png", row_idx)));
    }

    if best_resource == ResourceType::Unknown {
        return Ok((ResourceType::Unknown, 0));
    }

    // OCR cost menggunakan offset dari roi.resource_cost
    let cost_region = match best_resource {
        ResourceType::Gold => &roi.resource_cost.gold_cost,
        ResourceType::Elixir => &roi.resource_cost.elixir_cost,
        ResourceType::DarkElixir => &roi.resource_cost.dark_cost,
        _ => return Ok((best_resource, 0)),
    };

    let (ccx, ccy, ccw, cch) = *cost_region;
    let cost_y = anchor_y + ccy;
    let cost_x = ccx;

    if cost_y < 0 || cost_x < 0 || cost_y + cch as i32 > screen.height() as i32 || cost_x + ccw as i32 > screen.width() as i32 {
        return Ok((best_resource, 0));
    }

    let cost_crop = image::imageops::crop_imm(screen, cost_x as u32, cost_y as u32, ccw, cch).to_image();

    // Save debug cost crop
    let _ = cost_crop.save(dbg_dir.join(format!("row_{}_cost.png", row_idx)));

    if let Ok(res) = ocr.recognize(&cost_crop, "coc-upgrademenu-cost") {
        let cost = parse_digits_u32(&res.text);
        return Ok((best_resource, cost));
    }

    Ok((best_resource, 0))
}