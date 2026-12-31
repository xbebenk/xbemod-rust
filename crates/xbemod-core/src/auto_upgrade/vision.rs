//! Vision helpers untuk auto-upgrade: deteksi baris upgrade, OCR nama & biaya.

use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, OreBalance, OreCost, ResourceType, UpgradeCandidate, UpgradeCategory,
    UpgradeScore, UpgradeSection, UpgradeSession, UpgradeTab,
};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use anyhow::Result;
use image::{imageops::FilterType, Rgba};
use std::path::Path;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{Image, ImageBuf, ScreenCapture, SymbolOcr, Template, TemplateMatcher};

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

/// Cek apakah baris pada `anchor_y` memiliki badge `New` (`menu/new*.png`).
pub fn detect_new_badge_at_row(
    screen: &Image,
    anchor_y: i32,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Option<(usize, xbemod_vision::Match)> {
    if assets.new_badges.is_empty() {
        return None;
    }
    let badge_matcher = TemplateMatcher {
        min_confidence: 0.80,
        scales: vec![1.0],
        ..Default::default()
    };
    let (nx, ny_off, nw, nh) = roi.new_badge;
    let x0 = nx.max(0);
    let y0 = (anchor_y + ny_off).max(0);
    let x1 = (nx + nw as i32).min(screen.width() as i32);
    let y1 = (anchor_y + ny_off + nh as i32).min(screen.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    assets.new_badges.iter().enumerate().find_map(|(bi, tpl)| {
        badge_matcher
            .find_best_region(screen, tpl, (x0, y0, x1, y1))
            .map(|bm| (bi, bm))
    })
}

/// Deteksi semua baris upgrade dari anchor corner (default: hormati seluruh daftar ignore).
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
    dark: u64,
) -> Result<(Vec<UpgradeCandidate>, Option<(ResourceType, u64)>)> {
    find_upgrade_rows_with_mode(
        emulator,
        capture,
        screenshot_path,
        assets,
        roi,
        ocr,
        session,
        config,
        gold,
        elixir,
        dark,
        false,
    )
    .await
}

/// Deteksi semua baris upgrade dari anchor corner; bila `allow_ignored_low_cost == true`,
/// bangunan murah (`<= LOW_COST_MAX_COST`) di `ignored_upgrades` tetap diizinkan (kecuali hard-ignore).
pub async fn find_upgrade_rows_with_mode(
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
    allow_ignored_low_cost: bool,
) -> Result<(Vec<UpgradeCandidate>, Option<(ResourceType, u64)>)> {
    emulator.take_screenshot(screenshot_path).await?;
    let screen = capture.capture(None).await?;

    let corner = match assets.menu.as_ref() {
        Some(t) => t,
        None => {
            tracing::warn!("find_upgrade_rows: corner template not loaded");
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
    tracing::info!("find_upgrade_rows: detected {} corner anchors", corners.len());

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
                    tracing::info!("Gear badge detected at row y={}, skip & do_gear_up", m.y);
                    session.gear_up_done = true;
                    continue;
                }
            }
        }

        // 2. New badge check (mendukung semua template menu/new*.png)
        if let Some((idx_badge, bm)) = detect_new_badge_at_row(&screen, m.y, assets, roi) {
            tracing::info!(
                "New badge #{} detected at row y={} (x={}, y={}, conf={:.2}), skip",
                idx_badge,
                m.y,
                bm.x,
                bm.y,
                bm.confidence
            );
            session.found_new_upgrade = true;
            continue;
        }

        // 3. OCR Nama Upgrade
        let crop_y = m.y + NAME_CROP_OFFSET_Y;
        let (ncx, _ncy, ncw, nch) = roi.name_crop;
        if !rect_in_bounds(&screen, ncx, crop_y, ncw, nch) {
            tracing::warn!("Name crop out of screen bounds at y={}", m.y);
            continue;
        }

        let name_crop =
            image::imageops::crop_imm(&screen, ncx as u32, crop_y as u32, ncw, nch).to_image();
        let name_res = match ocr.recognize(&name_crop, "coc-upgrademenu-name") {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Name OCR failed at y={}: {}", m.y, e);
                continue;
            }
        };

        let mut name = strip_building_count_suffix(name_res.text.trim());
        if is_wall_building_name(&name) {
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
        let is_soft_ignored = crate::auto_upgrade::scoring::check_ignore_upgrade(&name, config);
        if is_soft_ignored {
            let bypass_for_low_cost = allow_ignored_low_cost
                && cost <= crate::auto_upgrade::scoring::LOW_COST_MAX_COST
                && !crate::auto_upgrade::scoring::check_hard_ignore_upgrade(&name, config);
            if !bypass_for_low_cost {
                tracing::debug!("Upgrade '{}' ignored", name);
                continue;
            }
            tracing::info!(
                "Low cost mode: allowing '{}' (cost={}) despite ignore list",
                name,
                cost
            );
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
            section: UpgradeSection::Normal,
            ore_cost: None,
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
pub(crate) fn read_resource_cost(
    screen: &Image,
    anchor_y: i32,
    roi: &AutoUpgradeRoiConfig,
    ocr: &mut SymbolOcr,
    assets: &AutoUpgradeAssets,
    row_idx: usize,
) -> Result<(ResourceType, u32)> {
    // Region pencarian ikon resource (absolute coordinates)
    let icon_x0 = 1038;
    let icon_y0 = anchor_y + 25;
    let icon_x1 = 1070;
    let icon_y1 = anchor_y + 58;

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
    let dbg_dir = xbemod_common::logs_path("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    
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

/// Baris `Wall` hasil scan di Builder Menu tab `Buildings`.
#[derive(Debug, Clone)]
pub struct WallRow {
    pub anchor_y: i32,
    pub resource: ResourceType,
    pub cost: u32,
    pub click_x: i32,
    pub click_y: i32,
}

/// Scan semua baris `Wall` di tab `Buildings` pada screenshot saat ini,
/// sekaligus kembalikan `(resource, cost)` baris terbawah untuk deteksi akhir scroll (`same_cost`).
pub fn scan_wall_rows(
    screen: &Image,
    roi: &AutoUpgradeRoiConfig,
    ocr: &mut SymbolOcr,
    assets: &AutoUpgradeAssets,
) -> Result<(Vec<WallRow>, Option<(ResourceType, u64)>)> {
    let Some(corner) = assets.menu.as_ref() else {
        return Ok((Vec::new(), None));
    };

    let cx0 = roi.corner_search.0.max(0);
    let cy0 = roi.corner_search.1.max(0);
    let cx1 = roi.corner_search.2.min(screen.width() as i32);
    let cy1 = roi.corner_search.3.min(screen.height() as i32);
    if cx1 <= cx0 || cy1 <= cy0 {
        return Ok((Vec::new(), None));
    }

    let crop_w = (cx1 - cx0) as u32;
    let crop_h = (cy1 - cy0) as u32;
    let mut working_strip =
        image::imageops::crop_imm(screen, cx0 as u32, cy0 as u32, crop_w, crop_h).to_image();

    let corner_matcher = TemplateMatcher {
        min_confidence: CORNER_MIN_CONFIDENCE,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut corners = Vec::with_capacity(MAX_CORNER_ITERATIONS);
    let strip_stride = (crop_w as usize) * 4;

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
            m.x += cx0;
            m.y += cy0;
            corners.push(m);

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

    corners.sort_by_key(|m| m.y);
    let mut walls = Vec::new();
    let mut bottom_cost: Option<(ResourceType, u64)> = None;

    for (idx, m) in corners.iter().enumerate() {
        let Some(name_read) = read_card_name_with_meta(
            screen,
            m.y,
            UpgradeTab::Buildings,
            UpgradeSection::Normal,
            roi,
            ocr,
            "coc-upgrademenu-name",
        ) else {
            continue;
        };

        let (resource, cost) = read_resource_cost(screen, m.y, roi, ocr, assets, idx)?;
        if cost == 0 {
            continue;
        }
        bottom_cost = Some((resource, cost as u64));

        let clean_name = strip_building_count_suffix(name_read.text.trim());
        if is_wall_building_name(&clean_name) {
            let (rx_off, ry_off) = roi.row_click;
            walls.push(WallRow {
                anchor_y: m.y,
                resource,
                cost,
                click_x: rx_off,
                click_y: m.y + ry_off,
            });
        }
    }

    Ok((walls, bottom_cost))
}

/// Cek apakah nama baris mengacu pada `Wall` dengan toleransi kebingungan OCR `I`/`l`.
pub fn is_wall_building_name(raw: &str) -> bool {
    let norm: String = raw
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c.to_ascii_lowercase() {
            'l' | 'i' => 'l',
            other => other,
        })
        .collect();
    norm.contains("wall")
}

/// Bersihkan akhiran `"x2"`, `"x 2"`, `"xl5"`, `"x?5"`, atau trailing `'x'` artefak OCR di tab Buildings.
pub fn strip_building_count_suffix(raw: &str) -> String {
    let mut name = raw.trim().to_string();
    if let Some(idx) = name.rfind(['x', 'X']) {
        let rest = name[idx + 1..].trim();
        let is_count = idx >= 3
            && (rest.is_empty()
                || rest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'l' | b'I' | b'O' | b'o' | b'?')));
        if is_count {
            name.truncate(idx);
            let trimmed_len = name.trim_end().len();
            name.truncate(trimmed_len);
        }
    }
    name
}

/// Filter hanya piksel teks HUD putih netral untuk `coc-ms` di HUD kiri yang bergeser.
fn isolate_white_hud_text(img: &ImageBuf) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    for (px, py, p) in img.enumerate_pixels() {
        let (r, g, b) = (p[0], p[1], p[2]);
        if r >= 210 && g >= 210 && b >= 200 {
            out.put_pixel(px, py, *p);
        }
    }
    out
}

fn ocr_shifted_hud_u64(ocr: &SymbolOcr, screen: &Image, rect: (i32, i32, u32, u32)) -> Option<u64> {
    let (x, y, w, h) = rect;
    if !rect_in_bounds(screen, x, y, w, h) || !ocr.fonts.contains_key("coc-ms") {
        return None;
    }
    let crop = image::imageops::crop_imm(screen, x as u32, y as u32, w, h).to_image();
    let white = isolate_white_hud_text(&crop);
    let res = ocr.recognize(&white, "coc-ms").ok()?;
    let d: String = res.text.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.is_empty() {
        return None;
    }
    d.parse::<u64>().ok()
}

/// Cek apakah HUD kiri (saat Builder Menu terbuka) punya bar Dark Elixir.
pub fn drawer_hud_has_dark(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (hx, hy) = roi.drawer_has_dark_pixel;
    if hx < 0 || hy < 0 || (hx as u32) >= screen.width() || (hy as u32) >= screen.height() {
        return false;
    }
    let p = screen.get_pixel(hx as u32, hy as u32);
    // Dark Elixir bottle / background bar berwarna gelap keunguan (kontras jauh dari latar village terang)
    let dr = (p[0] as i32 - 0x3E).abs();
    let dg = (p[1] as i32 - 0x31).abs();
    let db = (p[2] as i32 - 0x3B).abs();
    (dr <= 25 && dg <= 25 && db <= 25) || (p[0] < 75 && p[1] < 65 && p[2] < 80)
}

/// Baca stok Gold, Elixir, Dark Elixir langsung dari HUD kiri saat Builder Menu terbuka (Tab 1/2/4).
pub fn read_drawer_resources(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
    has_dark_hint: Option<bool>,
) -> Option<(u64, u64, u64)> {
    let gold = ocr_shifted_hud_u64(ocr, screen, roi.drawer_gold_hud)?;
    let elixir = ocr_shifted_hud_u64(ocr, screen, roi.drawer_elixir_hud)?;
    let has_dark = has_dark_hint.unwrap_or_else(|| drawer_hud_has_dark(screen, roi));
    let dark = if has_dark {
        ocr_shifted_hud_u64(ocr, screen, roi.drawer_dark_hud).unwrap_or(0)
    } else {
        0
    };
    Some((gold, elixir, dark))
}

/// Baca stok Shiny, Glowy, Starry Ore dari HUD kiri saat tab Blacksmith terbuka (Tab 3).
pub fn read_drawer_ores(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
) -> Option<OreBalance> {
    let shiny = ocr_shifted_hud_u64(ocr, screen, roi.drawer_shiny_hud)?;
    let glowy = ocr_shifted_hud_u64(ocr, screen, roi.drawer_glowy_hud).unwrap_or(0);
    let starry = ocr_shifted_hud_u64(ocr, screen, roi.drawer_starry_hud).unwrap_or(0);
    Some(OreBalance {
        shiny: shiny.min(u32::MAX as u64) as u32,
        glowy: glowy.min(u32::MAX as u64) as u32,
        starry: starry.min(u32::MAX as u64) as u32,
    })
}

/// Baca teks judul header Builder Menu di bagian atas kanan.
pub fn read_drawer_header_text(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
) -> Option<String> {
    let (hx, hy, hw, hh) = roi.drawer_header_title;
    if !rect_in_bounds(screen, hx, hy, hw, hh) || !ocr.fonts.contains_key("coc-upgrademenu-name") {
        return None;
    }
    let crop = image::imageops::crop_imm(screen, hx as u32, hy as u32, hw, hh).to_image();
    let res = ocr.recognize(&crop, "coc-upgrademenu-name").ok()?;
    let trimmed = res.text.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Klasifikasikan judul header Builder Menu menjadi `UpgradeTab`.
pub fn classify_drawer_header(header_text: &str) -> Option<UpgradeTab> {
    let norm: String = header_text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.contains("equipment") {
        Some(UpgradeTab::Blacksmith)
    } else if norm.contains("pets") || norm.contains("heropet") {
        Some(UpgradeTab::PetHouse)
    } else if norm.contains("army") || norm.contains("upgrades") {
        Some(UpgradeTab::Laboratory)
    } else if norm.contains("buildings") || norm.contains("heroes") {
        Some(UpgradeTab::Buildings)
    } else {
        None
    }
}

/// Deteksi tab mana yang sedang aktif di Builder Menu (murni template matching header
/// di `roi.drawer_header_title`, tanpa OCR dan tanpa fallback kecerahan tab bawah).
pub fn detect_active_drawer_tab(
    screen: &Image,
    assets: Option<&AutoUpgradeAssets>,
    _ocr: Option<&SymbolOcr>,
    roi: &AutoUpgradeRoiConfig,
) -> Option<UpgradeTab> {
    let assets = assets?;
    let (hx, hy, hw, hh) = roi.drawer_header_title;
    if !rect_in_bounds(screen, hx, hy, hw, hh) {
        return None;
    }
    let region = (hx, hy, hx + hw as i32, hy + hh as i32);
    let matcher = TemplateMatcher {
        min_confidence: 0.85,
        scales: vec![1.0],
        ..Default::default()
    };
    let candidates: [(UpgradeTab, Option<&Template>); 4] = [
        (UpgradeTab::Buildings, assets.tab_buildings.as_ref()),
        (UpgradeTab::Laboratory, assets.tab_lab.as_ref()),
        (UpgradeTab::Blacksmith, assets.tab_blacksmith.as_ref()),
        (UpgradeTab::PetHouse, assets.tab_pet_house.as_ref()),
    ];
    let mut best: Option<(UpgradeTab, f32)> = None;
    for (tab, opt) in candidates {
        if let Some(t) = opt {
            if let Some(m) = matcher.find_best_region(screen, t, region) {
                if best.map_or(true, |(_, c)| m.confidence > c) {
                    best = Some((tab, m.confidence));
                }
            }
        }
    }
    best.map(|(tab, _)| tab)
}
/// Guard Anti-Goblin untuk Lab & Pet House: cek apakah baris teratas punya progress bar hijau aktif.
pub fn has_active_top_progress_bar(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let is_bar_green = |p: &Rgba<u8>| -> bool {
        let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
        let near_84cd3d = (r - 0x84).abs() <= 32 && (g - 0xCD).abs() <= 32 && (b - 0x3D).abs() <= 35;
        let bright_green = g >= 160 && g >= r + 35 && g >= b + 80;
        near_84cd3d || bright_green
    };
    // 1. Cek tepat di ujung kiri progress bar atas (669, 76 = #84CD3D), aman walau baru 1%
    if rect_in_bounds(screen, 668, 75, 5, 3) {
        let mut tip_hits = 0u32;
        for y in 75u32..=77u32 {
            for x in 668u32..=672u32 {
                if is_bar_green(screen.get_pixel(x, y)) {
                    tip_hits += 1;
                }
            }
        }
        if tip_hits >= 4 {
            return true;
        }
    }
    // 2. Fallback scan area region bar atas
    let (rx, ry, rw, rh) = roi.top_progress_bar_region;
    if !rect_in_bounds(screen, rx, ry, rw, rh) || rw == 0 || rh == 0 {
        return false;
    }
    let mut green = 0u32;
    let total = rw * rh;
    for dy in 0..rh {
        for dx in 0..rw {
            if is_bar_green(screen.get_pixel((rx as u32) + dx, (ry as u32) + dy)) {
                green += 1;
            }
        }
    }
    green * 8 >= total
}

#[derive(Debug, Clone)]
pub struct DrawerBand {
    pub y0: i32,
    pub y1: i32,
    pub is_card: bool,
}

/// Segmentasi baris kartu & section header di dalam daftar Builder Menu (`y = 66..664`).
pub fn segment_drawer_bands(screen: &Image, roi: &AutoUpgradeRoiConfig) -> Vec<DrawerBand> {
    let (bx0, by0, bx1, by1) = roi.drawer_list_bounds;
    let x0 = bx0.max(0);
    let y0 = by0.max(0);
    let x1 = bx1.min(screen.width() as i32);
    let y1 = by1.min(screen.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    let sx0 = (x0 + 115).min(x1 - 1);
    let sx1 = (x1 - 36).max(sx0 + 1);

    let mut row_tan_pct = Vec::with_capacity((y1 - y0) as usize);

    for y in y0..y1 {
        let mut tan_cnt = 0u32;
        let mut samples = 0u32;
        let mut x = sx0;
        while x < sx1 {
            let p = screen.get_pixel(x as u32, y as u32);
            let is_card_tan = p[0] >= 130 && p[1] >= 98 && p[2] >= 70 && p[0] >= p[2];
            if is_card_tan {
                tan_cnt += 1;
            }
            samples += 1;
            x += 4;
        }
        let pct = if samples > 0 { (tan_cnt * 100) / samples } else { 0 };
        row_tan_pct.push(pct);
    }

    // 1. Ekstrak segmen kartu (tan_pct >= 25%, tinggi >= 44px)
    let mut cards = Vec::new();
    let mut in_card = false;
    let mut cur_start = 0usize;
    for i in 0..row_tan_pct.len() {
        let card_row = row_tan_pct[i] >= 25;
        if card_row && !in_card {
            in_card = true;
            cur_start = i;
        } else if !card_row && in_card {
            in_card = false;
            let h = i - cur_start;
            if h >= 44 {
                cards.push(DrawerBand {
                    y0: y0 + cur_start as i32,
                    y1: y0 + i as i32,
                    is_card: true,
                });
            }
        }
    }
    if in_card {
        let h = row_tan_pct.len() - cur_start;
        if h >= 44 {
            cards.push(DrawerBand {
                y0: y0 + cur_start as i32,
                y1: y1,
                is_card: true,
            });
        }
    }

    // 2. Celah >= 18px sebelum kartu pertama atau di antara dua kartu adalah Section Header
    let mut headers = Vec::new();
    let mut prev_y = y0;
    for c in &cards {
        if c.y0 - prev_y >= 18 {
            headers.push(DrawerBand {
                y0: prev_y,
                y1: c.y0,
                is_card: false,
            });
        }
        prev_y = c.y1;
    }

    let mut bands = cards;
    bands.extend(headers);
    bands.sort_by_key(|b| b.y0);
    bands
}

pub fn classify_section_header(
    screen: &Image,
    y0: i32,
    y1: i32,
    assets: &AutoUpgradeAssets,
    ocr: &SymbolOcr,
) -> Option<UpgradeSection> {
    let ry0 = (y0 - 2).max(0);
    let ry1 = (y1 + 2).min(screen.height() as i32);
    if ry1 > ry0 {
        let region = (720, ry0, 1020, ry1);
        let matcher = TemplateMatcher {
            min_confidence: 0.80,
            scales: vec![1.0],
            ..Default::default()
        };
        let tmpls: [(UpgradeSection, Option<&Template>); 6] = [
            (UpgradeSection::Suggested, assets.sec_suggested.as_ref()),
            (UpgradeSection::Other, assets.sec_other.as_ref()),
            (UpgradeSection::Equipped, assets.sec_equipped.as_ref()),
            (UpgradeSection::Unequipped, assets.sec_unequipped.as_ref()),
            (UpgradeSection::Assigned, assets.sec_assigned.as_ref()),
            (UpgradeSection::Unassigned, assets.sec_unassigned.as_ref()),
        ];
        let mut best: Option<(UpgradeSection, f32)> = None;
        for (sec, opt) in tmpls {
            if let Some(t) = opt {
                let (tw, th) = t.image.dimensions();
                if tw <= 300 && th <= (ry1 - ry0) as u32 {
                    if let Some(m) = matcher.find_best_region(screen, t, region) {
                        if best.map_or(true, |(_, c)| m.confidence > c) {
                            best = Some((sec, m.confidence));
                        }
                    }
                }
            }
        }
        if let Some((sec, _)) = best {
            return Some(sec);
        }
    }

    let h = (y1 - y0).max(1) as u32;
    let (cx, cw) = (750, 240u32);
    if !rect_in_bounds(screen, cx, y0, cw, h) {
        return None;
    }
    let crop = image::imageops::crop_imm(screen, cx as u32, y0 as u32, cw, h).to_image();
    let res = ocr.recognize(&crop, "coc-upgrademenu-name").ok()?;
    tracing::debug!("section header y={}..{}: ocr={:?}", y0, y1, res.text);
    let norm: String = res
        .text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.contains("suggested") {
        Some(UpgradeSection::Suggested)
    } else if norm.contains("other") {
        Some(UpgradeSection::Other)
    } else if norm.contains("unequipped") {
        Some(UpgradeSection::Unequipped)
    } else if norm.contains("equipped") {
        Some(UpgradeSection::Equipped)
    } else if norm.contains("unassigned") {
        Some(UpgradeSection::Unassigned)
    } else if norm.contains("assigned") {
        Some(UpgradeSection::Assigned)
    } else {
        None
    }
}

/// Deteksi corner anchor kartu (`menu/upgrade_icon.png`) dengan metode blackout identik tab Buildings.
pub fn find_card_corner_anchors(
    screen: &Image,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Vec<i32> {
    let Some(corner) = assets.menu.as_ref() else {
        return Vec::new();
    };
    let cx0 = roi.corner_search.0.max(0);
    let cy0 = roi.corner_search.1.max(0);
    let cx1 = roi.corner_search.2.min(screen.width() as i32);
    let cy1 = roi.corner_search.3.min(screen.height() as i32);
    if cx1 <= cx0 || cy1 <= cy0 {
        return Vec::new();
    }
    let crop_w = (cx1 - cx0) as u32;
    let crop_h = (cy1 - cy0) as u32;
    let mut working_strip =
        image::imageops::crop_imm(screen, cx0 as u32, cy0 as u32, crop_w, crop_h).to_image();

    let corner_matcher = TemplateMatcher {
        min_confidence: CORNER_MIN_CONFIDENCE,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut anchors = Vec::with_capacity(MAX_CORNER_ITERATIONS * 2);
    let strip_stride = (crop_w as usize) * 4;
    let check_x = 850u32.min(screen.width().saturating_sub(1));

    for _ in 0..(MAX_CORNER_ITERATIONS * 2) {
        if let Some(m) = corner_matcher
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
            let ay = m.y + cy0;

            // Cek geometri kartu SEBELUM blackout ±25 agar ghost anchor di tengah kartu tidak merusak kartu asli di atasnya
            let above_ok = if ay >= 2 {
                let p = screen.get_pixel(check_x, (ay - 2) as u32);
                p[0] < 112 && p[1] < 92
            } else {
                true
            };
            let inside_ok = if ((ay + 6) as u32) < screen.height() {
                let p = screen.get_pixel(check_x, (ay + 6) as u32);
                p[0] >= 135 && p[1] >= 100 && p[2] >= 70
            } else {
                false
            };

            let raw = working_strip.as_mut();
            if above_ok && inside_ok {
                anchors.push(ay);
                let band_y0 = (local_y - CORNER_BLACKOUT_BAND).max(0) as usize;
                let band_y1 = (local_y + mh + CORNER_BLACKOUT_BAND).min(crop_h as i32) as usize;
                for row_y in band_y0..band_y1 {
                    let start = row_y * strip_stride;
                    raw[start..start + strip_stride].fill(0);
                }
            } else {
                // Ghost match: cukup blackout tinggi corner saja supaya tidak memotong kartu asli
                let band_y0 = local_y.max(0) as usize;
                let band_y1 = (local_y + mh).min(crop_h as i32) as usize;
                for row_y in band_y0..band_y1 {
                    let start = row_y * strip_stride;
                    raw[start..start + strip_stride].fill(0);
                }
            }
        } else {
            break;
        }
    }
    anchors.sort_unstable();
    anchors.dedup_by(|a, b| (*a - *b).abs() < 55);
    anchors
}
/// Baca cost single-resource memakai anchor corner `m.y` (identik dengan tab Buildings).
fn read_card_single_resource_cost(
    screen: &Image,
    anchor_y: i32,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
    assets: &AutoUpgradeAssets,
) -> (ResourceType, u32) {
    let icon_x0 = 1038;
    let icon_y0 = (anchor_y + 25).max(0);
    let icon_x1 = 1070.min(screen.width() as i32);
    let icon_y1 = (anchor_y + 58).min(screen.height() as i32);
    if icon_x1 <= icon_x0 || icon_y1 <= icon_y0 {
        return (ResourceType::Unknown, 0);
    }

    let matcher = TemplateMatcher {
        min_confidence: 0.72,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut best_res = ResourceType::Unknown;
    let mut best_conf = 0.0f32;
    for (rt, tmpl) in &assets.resources {
        if let Some(m) = matcher.find_best_region(screen, tmpl, (icon_x0, icon_y0, icon_x1, icon_y1)) {
            if m.confidence > best_conf {
                best_conf = m.confidence;
                best_res = *rt;
            }
        }
    }
    if best_res == ResourceType::Unknown {
        return (ResourceType::Unknown, 0);
    }

    let cost_region = match best_res {
        ResourceType::Gold => roi.resource_cost.gold_cost,
        ResourceType::Elixir => roi.resource_cost.elixir_cost,
        ResourceType::DarkElixir => roi.resource_cost.dark_cost,
        _ => return (best_res, 0),
    };
    let (ccx, ccy, ccw, cch) = cost_region;
    let cost_y = anchor_y + ccy;
    if !rect_in_bounds(screen, ccx, cost_y, ccw, cch) {
        return (best_res, 0);
    }
    let crop = image::imageops::crop_imm(screen, ccx as u32, cost_y as u32, ccw, cch).to_image();
    let res = ocr.recognize(&crop, "coc-upgrademenu-cost");
    let cost = res.as_ref().map(|r| parse_digits_u32(&r.text)).unwrap_or(0);
    tracing::debug!(
        "card single cost anchor_y={} res={:?} ocr={:?} -> {}",
        anchor_y,
        best_res,
        res.as_ref().map(|r| r.text.as_str()).unwrap_or(""),
        cost
    );
    (best_res, cost)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OreKind {
    Shiny,
    Glowy,
    Starry,
}

fn classify_ore_strip(screen: &Image, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<OreKind> {
    let mut shiny = 0u32;
    let mut glowy = 0u32;
    let mut starry = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            if x < 0 || y < 0 || (x as u32) >= screen.width() || (y as u32) >= screen.height() {
                continue;
            }
            let p = screen.get_pixel(x as u32, y as u32);
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            if b >= 155 && b > r + 40 && g >= 100 {
                shiny += 1;
            } else if r >= 125 && b >= 130 && r > g + 25 && b > g + 25 {
                glowy += 1;
            } else if r >= 200 && g >= 150 && r - b >= 110 && g - b >= 85 {
                starry += 1;
            }
        }
    }
    let best = [(OreKind::Shiny, shiny), (OreKind::Glowy, glowy), (OreKind::Starry, starry)]
        .into_iter()
        .max_by_key(|(_, c)| *c)?;
    if best.1 >= 2 { Some(best.0) } else { None }
}

fn match_ore_by_template(
    screen: &Image,
    band: (i32, i32, i32, i32),
    assets: &AutoUpgradeAssets,
) -> Option<OreKind> {
    let matcher = TemplateMatcher {
        min_confidence: 0.78,
        scales: vec![1.0],
        ..Default::default()
    };
    let tries: [(OreKind, Option<&Template>); 3] = [
        (OreKind::Shiny, assets.res_shiny_ore.as_ref()),
        (OreKind::Glowy, assets.res_glowy_ore.as_ref()),
        (OreKind::Starry, assets.res_starry_ore.as_ref()),
    ];
    let mut best: Option<(OreKind, f32)> = None;
    for (kind, opt) in tries {
        if let Some(t) = opt {
            if let Some(m) = matcher.find_best_region(screen, t, band) {
                if best.map_or(true, |(_, c)| m.confidence > c) {
                    best = Some((kind, m.confidence));
                }
            }
        }
    }
    best.map(|(k, _)| k)
}

/// OCR angka cost per baris dengan auto-upscale dinamis ke tinggi glyph standar `coc-upgrademenu-cost` (~13px).
/// Menangani teks cost Blacksmith yang mengecil saat tampil 2 baris (Shiny+Glowy) atau 3 baris (Shiny+Glowy+Starry).
fn gray_zncc_at(
    seg: &image::GrayImage,
    tmpl: &image::GrayImage,
    dx: i32,
    dy: i32,
) -> f32 {
    let (sw, sh) = seg.dimensions();
    let (tw, th) = tmpl.dimensions();
    if sw == 0 || sh == 0 || tw == 0 || th == 0 {
        return f32::MIN;
    }
    let w = sw.max(tw) as i32 + 2;
    let h = sh.max(th) as i32 + 2;
    let sx_off = (w - sw as i32) / 2;
    let sy_off = (h - sh as i32) / 2;
    let tx_off = (w - tw as i32) / 2 + dx;
    let ty_off = (h - th as i32) / 2 + dy;

    let n = (w * h) as f32;
    let mut sum_a = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut sum_aa = 0.0f32;
    let mut sum_bb = 0.0f32;
    let mut sum_ab = 0.0f32;

    for y in 0..h {
        for x in 0..w {
            let va = if x >= sx_off && x < sx_off + sw as i32 && y >= sy_off && y < sy_off + sh as i32 {
                seg.get_pixel((x - sx_off) as u32, (y - sy_off) as u32).0[0] as f32
            } else {
                0.0
            };
            let vb = if x >= tx_off && x < tx_off + tw as i32 && y >= ty_off && y < ty_off + th as i32 {
                tmpl.get_pixel((x - tx_off) as u32, (y - ty_off) as u32).0[0] as f32
            } else {
                0.0
            };
            sum_a += va;
            sum_b += vb;
            sum_aa += va * va;
            sum_bb += vb * vb;
            sum_ab += va * vb;
        }
    }
    let mean_a = sum_a / n;
    let mean_b = sum_b / n;
    let cov = sum_ab - n * mean_a * mean_b;
    let var_a = (sum_aa - n * mean_a * mean_a).max(0.0);
    let var_b = (sum_bb - n * mean_b * mean_b).max(0.0);
    let denom = (var_a * var_b).sqrt();
    if denom < 1e-6 {
        return 0.0;
    }
    (cov / denom).clamp(-1.0, 1.0)
}

fn gray_zncc_best_shift(seg: &image::GrayImage, tmpl: &image::GrayImage) -> f32 {
    let mut best = f32::MIN;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let s = gray_zncc_at(seg, tmpl, dx, dy);
            if s > best {
                best = s;
            }
        }
    }
    best
}

/// OCR angka cost per baris dengan dukungan angka kecil (mode 2 baris ~11px & 3 baris ~10-12px):
/// 1) Tinggi normal (>=12px) memakai `SymbolOcr::recognize` standar 1:1.
/// 2) Tinggi mengecil / gagal 1:1 memakai segmentasi piksel netral-putih + proportional grayscale ZNCC ±1px.
pub fn ocr_scaled_cost_line(crop: &ImageBuf, ocr: &SymbolOcr) -> (u32, String) {
    let (w, h) = crop.dimensions();
    let Some(font) = ocr.fonts.get("coc-upgrademenu-cost") else {
        return (0, String::new());
    };
    if w == 0 || h == 0 {
        return (0, String::new());
    }

    // 1. Ekstrak piksel teks putih netral (abaikan background tan yg R-B >= 35) atau merah terang saat ore kurang
    let mut luma_img = image::GrayImage::from_pixel(w, h, image::Luma([0u8]));
    let mut core_min_y = h;
    let mut core_max_y = 0u32;
    let mut found_core = false;
    let mut any_fg = false;

    for y in 0..h {
        for x in 0..w {
            let p = crop.get_pixel(x, y);
            let max_c = p[0].max(p[1]).max(p[2]);
            let min_c = p[0].min(p[1]).min(p[2]);
            let is_neutral_white = min_c >= 165 && (max_c - min_c) <= 38;
            let is_red_shortage = p[0] >= 185 && p[1] <= 125 && p[2] <= 125;
            let v = if is_neutral_white {
                max_c
            } else if is_red_shortage {
                p[0]
            } else {
                0
            };
            if v > 0 {
                any_fg = true;
                luma_img.put_pixel(x, y, image::Luma([v]));
                if v >= 200 {
                    found_core = true;
                    core_min_y = core_min_y.min(y);
                    core_max_y = core_max_y.max(y);
                }
            }
        }
    }
    if !any_fg {
        return (0, String::new());
    }

    if found_core && (core_max_y - core_min_y + 1) >= 12 {
        if let Ok(res) = ocr.recognize(crop, "coc-upgrademenu-cost") {
            let d = parse_digits_u32(&res.text);
            if d > 0 && !res.text.contains('?') {
                return (d, res.text);
            }
        }
    }

    // 2. Segmentasi kolom karakter
    let mut col_sum = vec![0u32; w as usize];
    for x in 0..w {
        let mut s = 0u32;
        for y in 0..h {
            if luma_img.get_pixel(x, y).0[0] >= 165 {
                s += 1;
            }
        }
        col_sum[x as usize] = s;
    }

    let mut raw_segs: Vec<(u32, u32)> = Vec::new();
    let mut in_seg = false;
    let mut sx = 0u32;
    for x in 0..=w {
        let active = x < w && col_sum[x as usize] > 0;
        if active && !in_seg {
            in_seg = true;
            sx = x;
        } else if !active && in_seg {
            in_seg = false;
            raw_segs.push((sx, x - sx));
        }
    }

    let mut char_boxes: Vec<(u32, u32, u32, u32)> = Vec::new();
    for (bx, bw) in raw_segs {
        let mut y0 = h;
        let mut y1 = 0u32;
        for y in 0..h {
            for dx in 0..bw {
                if luma_img.get_pixel(bx + dx, y).0[0] >= 165 {
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        if y1 < y0 {
            continue;
        }
        let bh = y1 - y0 + 1;
        if bh < 5 || (bw < 2 && bh < 6) {
            continue;
        }
        if (bw as f32) > (bh as f32) * 1.15 && bw >= 8 {
            let mid_lo = bx + bw / 3;
            let mid_hi = bx + (bw * 2) / 3;
            let mut split_x = bx + bw / 2;
            let mut min_score = u32::MAX;
            for cx in mid_lo..=mid_hi {
                let col_e: u32 = (y0..=y1).map(|yy| luma_img.get_pixel(cx, yy).0[0] as u32).sum();
                if col_e < min_score {
                    min_score = col_e;
                    split_x = cx;
                }
            }
            if split_x > bx + 1 && bx + bw > split_x + 1 {
                char_boxes.push((bx, y0, split_x - bx, bh));
                char_boxes.push((split_x, y0, bx + bw - split_x, bh));
                continue;
            }
        }
        char_boxes.push((bx, y0, bw, bh));
    }

    if char_boxes.is_empty() {
        return (0, String::new());
    }

    // Precompute grayscale template `0..=9`
    let mut base_tmpls: Vec<(char, image::GrayImage)> = Vec::new();
    for (ch, list) in &font.symbols {
        if !ch.is_ascii_digit() {
            continue;
        }
        for t in list {
            let (tw, th) = t.image.dimensions();
            let mut g = image::GrayImage::new(tw, th);
            for (px, py, p) in t.image.enumerate_pixels() {
                g.put_pixel(px, py, image::Luma([p[0].max(p[1]).max(p[2])]));
            }
            base_tmpls.push((*ch, g));
        }
    }

    let mut out = String::new();
    for (bx, by, bw, bh) in char_boxes {
        let seg_crop = image::imageops::crop_imm(&luma_img, bx, by, bw, bh).to_image();
        let seg_aspect = (bw as f32) / (bh as f32);
        let mut best: Option<(char, f32)> = None;

        for (ch, tg) in &base_tmpls {
            let (tw, th) = tg.dimensions();
            if tw == 0 || th == 0 {
                continue;
            }
            let scale = (bh as f32) / (th as f32);
            let rtw = ((tw as f32) * scale).round().max(1.0) as u32;
            let tmpl_aspect = (rtw as f32) / (bh as f32);
            if (tmpl_aspect - seg_aspect).abs() > 0.45 {
                continue;
            }
            let resized_t = image::imageops::resize(tg, rtw, bh, FilterType::Triangle);
            let score = gray_zncc_best_shift(&seg_crop, &resized_t);
            if best.map_or(true, |(_, bs)| score > bs) {
                best = Some((*ch, score));
            }
        }

        #[cfg(test)]
        eprintln!("    seg ({}x{}) best={:?}", bw, bh, best);
        if let Some((ch, score)) = best {
            if score >= 0.55 {
                out.push(ch);
            } else {
                out.push('?');
            }
        } else {
            out.push('?');
        }
    }

    (parse_digits_u32(&out), out)
}

fn read_card_ore_cost(
    screen: &Image,
    y0: i32,
    y1: i32,
    ocr: &SymbolOcr,
    assets: &AutoUpgradeAssets,
    card_name: &str,
) -> OreCost {
    let mut cost = OreCost::default();
    let h = y1 - y0;
    let icon_x0 = 1042;
    let icon_x1 = 1068.min(screen.width() as i32);
    if icon_x1 <= icon_x0 || h < 20 {
        return cost;
    }

    // Deteksi band vertikal setiap ikon Ore secara adaptif (1..3 baris pada kartu tinggi ~59px)
    let scan_y0 = (y0 + 3).max(0);
    let scan_y1 = (y1 - 3).min(screen.height() as i32);
    let mut ore_bands: Vec<(i32, i32)> = Vec::new();
    let mut in_band = false;
    let mut b_start = 0i32;
    let mut gap = 0i32;

    for y in scan_y0..scan_y1 {
        let has_ore_px = classify_ore_strip(screen, icon_x0, y, icon_x1, y + 1).is_some();
        if has_ore_px {
            if !in_band {
                in_band = true;
                b_start = y;
            }
            gap = 0;
        } else if in_band {
            gap += 1;
            if gap >= 3 {
                let b_end = y - gap + 1;
                if b_end - b_start >= 4 {
                    ore_bands.push((b_start, b_end));
                }
                in_band = false;
            }
        }
    }
    if in_band {
        let b_end = scan_y1;
        if b_end - b_start >= 4 {
            ore_bands.push((b_start, b_end));
        }
    }

    let multi_line = ore_bands.len() >= 2;
    let mids: Vec<i32> = ore_bands.iter().map(|(a, b)| (a + b) / 2).collect();
    for (idx, &(ly0, ly1)) in ore_bands.iter().enumerate() {
        let kind = match_ore_by_template(
            screen,
            (icon_x0 - 2, (ly0 - 2).max(y0), icon_x1, (ly1 + 2).min(y1)),
            assets,
        )
        .or_else(|| classify_ore_strip(screen, icon_x0, ly0, icon_x1, ly1));
        let Some(kind) = kind else { continue };

        let mid = mids[idx];
        let (cy, ch) = if multi_line {
            let min_top = idx
                .checked_sub(1)
                .map(|p| (mids[p] + mids[idx]) / 2 + 1)
                .unwrap_or(y0 + 2);
            let max_bot = mids
                .get(idx + 1)
                .map(|&n| (mids[idx] + n) / 2)
                .unwrap_or(y1 - 1);
            let top = (mid - 9).max(min_top).max(y0 + 1);
            let bot = (mid + 8).min(max_bot).min(y1 - 1);
            (top, (bot - top).max(10) as u32)
        } else {
            ((mid - 10).max(y0), 22u32.min((y1 - y0).max(12) as u32))
        };
        let (cx, cw) = (975, 70u32);
        if !rect_in_bounds(screen, cx, cy, cw, ch) {
            continue;
        }
        let crop = image::imageops::crop_imm(screen, cx as u32, cy as u32, cw, ch).to_image();
        let (val, raw_txt) = ocr_scaled_cost_line(&crop, ocr);
        tracing::debug!(
            "card ore [{}] y={}..{} band={}..{} kind={:?} ocr={:?} -> {}",
            card_name,
            y0,
            y1,
            ly0,
            ly1,
            kind,
            raw_txt,
            val
        );
        if val == 0 {
            continue;
        }
        match kind {
            OreKind::Shiny if cost.shiny == 0 => cost.shiny = val,
            OreKind::Glowy if cost.glowy == 0 => cost.glowy = val,
            OreKind::Starry if cost.starry == 0 => cost.starry = val,
            _ => {}
        }
    }
    cost
}

#[derive(Debug, Clone)]
pub struct CardNameRead {
    pub text: String,
    pub confidence: f32,
    pub rect: (i32, i32, u32, u32),
}

/// Baca nama kartu/baris memakai aturan ROI live sesuai `tab` & `section`,
/// sekaligus mengembalikan `confidence` dan koordinat crop terpilih.
pub fn read_card_name_with_meta(
    screen: &Image,
    anchor_y: i32,
    tab: UpgradeTab,
    _section: UpgradeSection,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
    font_name: &str,
) -> Option<CardNameRead> {
    let name_y = anchor_y + NAME_CROP_OFFSET_Y;
    let (_, _, _, name_h) = roi.name_crop;
    let recognize_slice = |nx: i32, nw: u32| -> Option<(CardNameRead, usize)> {
        if !rect_in_bounds(screen, nx, name_y, nw, name_h) {
            return None;
        }
        let crop = image::imageops::crop_imm(screen, nx as u32, name_y as u32, nw, name_h).to_image();
        let res = ocr.recognize(&crop, font_name).ok()?;
        let txt = res
            .text
            .trim()
            .trim_matches(|c: char| c == '\'' || c == '"' || c == '.' || c == '-')
            .trim()
            .to_string();
        if txt.is_empty() {
            return None;
        }
        let unknown_cnt = txt.chars().filter(|&c| c == '?').count();
        Some((
            CardNameRead {
                text: txt,
                confidence: res.confidence,
                rect: (nx, name_y, nw, name_h),
            },
            unknown_cnt,
        ))
    };

    match tab {
        UpgradeTab::Buildings => {
            let (nx, _, nw, _) = roi.name_crop;
            recognize_slice(nx, nw).map(|(r, _)| r)
        }
        UpgradeTab::Laboratory => {
            let (nx, _, _, _) = roi.name_crop;
            let nw = 205u32;
            recognize_slice(nx.max(733), nw).map(|(r, _)| r)
        }
        UpgradeTab::Blacksmith | UpgradeTab::PetHouse => {
            // Blacksmith & Pet House (semua section) memakai 2 ikon dengan start X = roi.name_crop_two_icon (773).
            let (x2, w2) = roi.name_crop_two_icon;
            recognize_slice(x2, w2).map(|(r, _)| r)
        }
    }
}

fn read_card_name_adaptive(
    screen: &Image,
    anchor_y: i32,
    tab: UpgradeTab,
    section: UpgradeSection,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
) -> Option<String> {
    read_card_name_with_meta(
        screen,
        anchor_y,
        tab,
        section,
        roi,
        ocr,
        "coc-upgrademenu-name",
    )
    .map(|r| r.text)
}

/// Scan kartu kandidat pada tab `Laboratory`, `Blacksmith`, atau `PetHouse`
/// memakai corner anchor `menu/upgrade_icon.png` yang sama dengan tab Buildings.
pub fn scan_drawer_tab_rows(
    screen: &Image,
    tab: UpgradeTab,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
) -> Vec<UpgradeCandidate> {
    scan_drawer_tab_rows_with_config(screen, tab, assets, roi, ocr, None)
}

/// Varian `scan_drawer_tab_rows` dengan `config` opsional untuk langsung melewati OCR biaya/Ore
/// pada kartu yang skornya sudah pasti `Disabled`.
pub fn scan_drawer_tab_rows_with_config(
    screen: &Image,
    tab: UpgradeTab,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
    config: Option<&AutoUpgradeConfig>,
) -> Vec<UpgradeCandidate> {
    scan_drawer_tab_rows_with_anchors(screen, tab, assets, roi, ocr, config).0
}

/// Varian `scan_drawer_tab_rows_with_config` yang juga mengembalikan daftar Y corner anchor kartu
/// agar runner bisa membedakan tab kosong (0 kartu) vs kartu yang semuanya ter-skip (maxed/disabled).
pub fn scan_drawer_tab_rows_with_anchors(
    screen: &Image,
    tab: UpgradeTab,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    ocr: &SymbolOcr,
    config: Option<&AutoUpgradeConfig>,
) -> (Vec<UpgradeCandidate>, Vec<i32>) {
    let anchors = find_card_corner_anchors(screen, assets, roi);
    if anchors.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut cur_section = match tab {
        UpgradeTab::Laboratory => UpgradeSection::Other,
        UpgradeTab::Blacksmith => UpgradeSection::Unequipped,
        UpgradeTab::PetHouse => UpgradeSection::Unassigned,
        UpgradeTab::Buildings => UpgradeSection::Normal,
    };

    let list_top = roi.drawer_list_bounds.1;
    let list_bot = roi.drawer_list_bounds.3;
    let mut prev_card_bot = list_top;
    let mut out = Vec::new();

    for &anchor_y in &anchors {
        // Celah >= 18px di atas kartu pertama atau di antara dua kartu adalah Section Header
        if anchor_y - prev_card_bot >= 18 {
            if let Some(sec) = classify_section_header(screen, prev_card_bot, anchor_y, assets, ocr) {
                cur_section = sec;
            }
        }
        let card_bot = anchor_y + 62;
        prev_card_bot = card_bot;

        // Pastikan crop cost (anchor_y + 52) aman di dalam area daftar
        if anchor_y < list_top || anchor_y + 54 > list_bot {
            continue;
        }

        let Some(name) = read_card_name_adaptive(screen, anchor_y, tab, cur_section, roi, ocr) else {
            continue;
        };

        let click_x = roi.row_click.0;
        let click_y = anchor_y + roi.row_click.1;

        if let Some(cfg) = config {
            let mut probe = [UpgradeCandidate {
                resource: ResourceType::Unknown,
                click_x,
                click_y,
                anchor_y,
                name: name.clone(),
                cost: 0,
                score: UpgradeScore::Value(1),
                category: UpgradeCategory::Common,
                section: cur_section,
                ore_cost: None,
            }];
            match tab {
                UpgradeTab::Blacksmith => crate::auto_upgrade::scoring::score_blacksmith_candidates(&mut probe, &cfg.blacksmith),
                UpgradeTab::PetHouse => crate::auto_upgrade::scoring::score_pet_candidates(&mut probe, &cfg.pet_house),
                UpgradeTab::Laboratory => crate::auto_upgrade::scoring::score_lab_candidates(&mut probe, &cfg.lab),
                UpgradeTab::Buildings => {}
            }
            if probe[0].score == UpgradeScore::Disabled {
                out.push(probe.into_iter().next().unwrap());
                continue;
            }
        }

        if tab == UpgradeTab::Blacksmith {
            let ore_cost = read_card_ore_cost(screen, anchor_y, anchor_y + 60, ocr, assets, &name);
            if ore_cost.is_zero() {
                continue;
            }
            out.push(UpgradeCandidate {
                resource: ResourceType::Unknown,
                click_x,
                click_y,
                anchor_y,
                name,
                cost: ore_cost.shiny,
                score: UpgradeScore::Value(1),
                category: UpgradeCategory::Common,
                section: cur_section,
                ore_cost: Some(ore_cost),
            });
        } else {
            let (resource, cost) = read_card_single_resource_cost(screen, anchor_y, roi, ocr, assets);
            if cost == 0 || resource == ResourceType::Gem || resource == ResourceType::Unknown {
                continue;
            }
            out.push(UpgradeCandidate {
                resource,
                click_x,
                click_y,
                anchor_y,
                name,
                cost,
                score: UpgradeScore::Value(1),
                category: UpgradeCategory::Common,
                section: cur_section,
                ore_cost: None,
            });
        }
    }
    (out, anchors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn load_cost_ocr() -> Option<SymbolOcr> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()?
            .parent()?
            .join("assets")
            .join("ocr_symbols");
        if !dir.exists() {
            return None;
        }
        let mut ocr = SymbolOcr::new();
        ocr.load_fonts_dir(&dir).ok()?;
        Some(ocr)
    }

    fn render_digits_strip(ocr: &SymbolOcr, digits: &str) -> ImageBuf {
        let font = ocr.fonts.get("coc-upgrademenu-cost").unwrap();
        let mut glyphs = Vec::new();
        let mut total_w = 4u32;
        let mut max_h = 0u32;
        for ch in digits.chars() {
            let t = &font.symbols.get(&ch).unwrap()[0].image;
            total_w += t.width() + 2;
            max_h = max_h.max(t.height());
            glyphs.push(t);
        }
        let mut canvas = ImageBuf::from_pixel(total_w, max_h + 6, Rgba([0, 0, 0, 255]));
        let mut x = 2u32;
        for g in glyphs {
            for gy in 0..g.height() {
                for gx in 0..g.width() {
                    let p = g.get_pixel(gx, gy);
                    if p[0] >= 200 || p[1] >= 200 || p[2] >= 200 {
                        canvas.put_pixel(x + gx, 3 + gy, Rgba([255, 255, 255, 255]));
                    }
                }
            }
            x += g.width() + 2;
        }
        canvas
    }

    #[test]
    fn scaled_ore_cost_ocr_handles_shrunken_2_and_3_line_digits() {
        let Some(ocr) = load_cost_ocr() else { return };
        for sample in ["3300", "600", "120", "1500"] {
            let full = render_digits_strip(&ocr, sample);
            // full punya tinggi ~19px (3px padding atas/bawah + 13px digit).
            // Simulasikan tinggi digit 13px (1 baris), 10px (2 baris), dan 8px (3 baris).
            for target_digit_h in [13u32, 10u32, 8u32] {
                let scale = target_digit_h as f32 / 13.0;
                let sw = ((full.width() as f32) * scale).round().max(6.0) as u32;
                let sh = ((full.height() as f32) * scale).round().max(10.0) as u32;
                let down = image::imageops::resize(&full, sw, sh, FilterType::Triangle);
                let (val, txt) = ocr_scaled_cost_line(&down, &ocr);
                assert_eq!(
                    val,
                    sample.parse::<u32>().unwrap(),
                    "failed on sample={} target_digit_h={} raw={:?}",
                    sample,
                    target_digit_h,
                    txt
                );
            }
        }
    }

    #[test]
    fn strip_building_count_suffix_handles_digits_and_l_placeholders() {
        assert_eq!(strip_building_count_suffix("Wallxl5"), "Wall");
        assert_eq!(strip_building_count_suffix("Wallxl20"), "Wall");
        assert_eq!(strip_building_count_suffix("Wallxl6"), "Wall");
        assert_eq!(strip_building_count_suffix("Wall x l0l"), "Wall");
        assert_eq!(strip_building_count_suffix("Wallx?5"), "Wall");
        assert_eq!(strip_building_count_suffix("Wallx203"), "Wall");
        assert_eq!(strip_building_count_suffix("GoldMinexl2"), "GoldMine");
        assert_eq!(strip_building_count_suffix("GoldMinex4"), "GoldMine");
        assert_eq!(strip_building_count_suffix("GoldMinexl"), "GoldMine");
        assert_eq!(strip_building_count_suffix("GoldMinex"), "GoldMine");
        assert_eq!(strip_building_count_suffix("ElixirCollector"), "ElixirCollector");
        assert_eq!(strip_building_count_suffix("X-Bow"), "X-Bow");
        assert_eq!(strip_building_count_suffix("WalIx2O4"), "WalI");
        assert_eq!(strip_building_count_suffix("WalIx32"), "WalI");
        assert!(is_wall_building_name("Wall"));
        assert!(is_wall_building_name("WalI"));
        assert!(is_wall_building_name("WaIl"));
        assert!(is_wall_building_name("WalIx2O4"));
        assert!(!is_wall_building_name("TownHall"));
        assert!(!is_wall_building_name("ElixirCollector"));
    }
}
