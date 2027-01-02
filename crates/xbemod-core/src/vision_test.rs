//! Vision helpers for the GUI: read the builder upgrade menu via the clock anchor.

use std::path::Path;

use anyhow::Result;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ScreenCapture, SymbolOcr, Template, TemplateMatcher};

/// One parsed upgrade row: clock Y position, OCR text, confidence.
#[derive(Debug, Clone, Default)]
pub struct UpgradeRow {
    pub y_clock: i32,
    pub text: String,
    pub confidence: f32,
}

/// Offset Y (relatif top-left corner tile) untuk crop nama upgrade.
const NAME_CROP_OFFSET_Y: i32 = 8;

/// Capture the screen, find all corner icons (Y anchors), OCR each row, and save a
/// debug image with green (corner) and blue (OCR crop) boxes.
pub async fn read_upgrade_menu(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    corner_path: &Path,
    font_dir: &Path,
    font_name: &str,
) -> Result<Vec<UpgradeRow>> {
    use crate::auto_upgrade::models::{UpgradeSection, UpgradeTab};

    emulator.take_screenshot(screenshot_path).await?;
    let mut screen = capture.capture(None).await?;

    let mut ocr = SymbolOcr::new();
    ocr.load_font(font_name, font_dir)?;

    let dbg_dir = xbemod_common::logs_path("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    let au_dir = Path::new("assets").join("templates").join("auto_upgrade");
    let au_assets = crate::auto_upgrade::assets::AutoUpgradeAssets::load(&au_dir);
    let au_roi = crate::auto_upgrade::roi::AutoUpgradeRoiConfig::default();

    let detected_tab = crate::auto_upgrade::vision::detect_active_drawer_tab(
        &screen,
        Some(&au_assets),
        Some(&ocr),
        &au_roi,
    );
    let tab = detected_tab.unwrap_or(UpgradeTab::Buildings);

    let corner = Template::load(corner_path)?.with_scales(vec![1.0]);
    let matcher = TemplateMatcher {
        min_confidence: 0.90,
        scales: vec![1.0],
        ..Default::default()
    };

    let cx0 = au_roi.corner_search.0.max(0) as u32;
    let cy0 = au_roi.corner_search.1.max(0) as u32;
    let cx1 = (au_roi.corner_search.2.max(0) as u32).min(screen.width());
    let cy1 = (au_roi.corner_search.3.max(0) as u32).min(screen.height());
    let mut corners: Vec<xbemod_vision::Match> = Vec::new();
    if cx1 > cx0 && cy1 > cy0 {
        let mut sub = image::imageops::crop_imm(&screen, cx0, cy0, cx1 - cx0, cy1 - cy0).to_image();
        // Cari semua kemunculan corner.png di sub-image dengan menghapus area yang sudah ketemu
        for _ in 0..15 {
            let found = matcher.find_all(&sub, &corner);
            let Some(mut m) = found.into_iter().next() else {
                break;
            };
            // Hapus (hitamkan) pita horizontal di sekitar match ini supaya iterasi berikutnya cari baris lain
            let clear_y0 = (m.y - 25).max(0) as u32;
            let clear_y1 = (m.y + m.h as i32 + 25).min(sub.height() as i32) as u32;
            for yy in clear_y0..clear_y1 {
                for xx in 0..sub.width() {
                    sub.put_pixel(xx, yy, image::Rgba([0, 0, 0, 255]));
                }
            }
            m.x += cx0 as i32;
            m.y += cy0 as i32;
            corners.push(m);
        }
        corners.sort_by_key(|m| m.y);
    }

    tracing::info!(
        "read_upgrade_menu: tab={:?} (detected={:?}) | total corners detected = {}",
        tab,
        detected_tab,
        corners.len()
    );

    let mut cur_section = match tab {
        UpgradeTab::Laboratory => UpgradeSection::Other,
        UpgradeTab::Blacksmith => UpgradeSection::Unequipped,
        UpgradeTab::PetHouse => UpgradeSection::Unassigned,
        UpgradeTab::Buildings => UpgradeSection::Normal,
    };
    let list_top = au_roi.drawer_list_bounds.1;
    let list_bot = au_roi.drawer_list_bounds.3;
    let mut prev_card_bot = list_top;

    let mut rows = Vec::with_capacity(corners.len());
    for (idx, m) in corners.iter().enumerate() {
        if tab != UpgradeTab::Buildings && m.y - prev_card_bot >= 18 {
            if let Some(sec) = crate::auto_upgrade::vision::classify_section_header(
                &screen,
                prev_card_bot,
                m.y,
                &au_assets,
                &ocr,
            ) {
                cur_section = sec;
            }
        }
        prev_card_bot = m.y + 62;

        if tab != UpgradeTab::Buildings && (m.y < list_top || m.y + 54 > list_bot) {
            tracing::debug!(
                "[row {}] skipped outside drawer_list_bounds y={} ({}..{})",
                idx,
                m.y,
                list_top,
                list_bot
            );
            continue;
        }

        let (_cx, cy) = m.center();
        let fallback_rect = match tab {
            UpgradeTab::Buildings => (
                au_roi.name_crop.0,
                (m.y + NAME_CROP_OFFSET_Y).max(0),
                au_roi.name_crop.2,
                au_roi.name_crop.3,
            ),
            UpgradeTab::Laboratory => (
                au_roi.name_crop.0.max(733),
                (m.y + NAME_CROP_OFFSET_Y).max(0),
                205,
                au_roi.name_crop.3,
            ),
            UpgradeTab::Blacksmith | UpgradeTab::PetHouse => (
                au_roi.name_crop_two_icon.0,
                (m.y + NAME_CROP_OFFSET_Y).max(0),
                au_roi.name_crop_two_icon.1,
                au_roi.name_crop.3,
            ),
        };

        let read_opt = crate::auto_upgrade::vision::read_card_name_with_meta(
            &screen,
            m.y,
            tab,
            cur_section,
            &au_roi,
            &ocr,
            font_name,
        );
        let (crop_x, crop_y, crop_w, crop_h) = read_opt.as_ref().map(|r| r.rect).unwrap_or(fallback_rect);
        let (text, ocr_conf) = read_opt
            .map(|r| (r.text, r.confidence))
            .unwrap_or_else(|| (String::new(), 0.0));

        if crop_x >= 0
            && crop_y >= 0
            && (crop_x as u32) + crop_w <= screen.width()
            && (crop_y as u32) + crop_h <= screen.height()
        {
            let crop = image::imageops::crop_imm(&screen, crop_x as u32, crop_y as u32, crop_w, crop_h).to_image();
            let _ = crop.save(dbg_dir.join(format!("row_{}_crop.png", idx)));
        }

        let new_hit = crate::auto_upgrade::vision::detect_new_badge_at_row(&screen, m.y, &au_assets, &au_roi);
        if let Some((bi, ref bm)) = new_hit {
            tracing::info!(
                "[row {}] sec={:?} m=({}, {}) corner_conf={:.3} crop=({},{},{},{}) -> [NEW BADGE #{} at ({},{}) conf={:.2}] text=\"{}\" (ocr_conf={:.2})",
                idx,
                cur_section,
                m.x,
                m.y,
                m.confidence,
                crop_x,
                crop_y,
                crop_w,
                crop_h,
                bi,
                bm.x,
                bm.y,
                bm.confidence,
                text,
                ocr_conf
            );
        } else {
            tracing::info!(
                "[row {}] sec={:?} m=({}, {}) corner_conf={:.3} crop=({},{},{},{}) -> text=\"{}\" (ocr_conf={:.2})",
                idx,
                cur_section,
                m.x,
                m.y,
                m.confidence,
                crop_x,
                crop_y,
                crop_w,
                crop_h,
                text,
                ocr_conf
            );
        }

        let row_text = if new_hit.is_some() {
            format!("[NEW] {}", text)
        } else {
            text
        };
        rows.push(UpgradeRow {
            y_clock: cy,
            text: row_text,
            confidence: ocr_conf,
        });

        let (nbx, nby_off, nbw, nbh) = au_roi.new_badge;
        crate::helpers::pixels::draw_rect(&mut screen, nbx, m.y + nby_off, nbw, nbh, (255, 80, 220, 255), 1);
        if let Some((_, bm)) = new_hit {
            crate::helpers::pixels::draw_rect(&mut screen, bm.x, bm.y, bm.w, bm.h, (255, 40, 40, 255), 2);
        }

        for offset in 0..2 {
            crate::helpers::pixels::draw_rect(
                &mut screen,
                m.x - offset,
                m.y - offset,
                m.w as u32 + (offset as u32 * 2),
                m.h as u32 + (offset as u32 * 2),
                (0, 255, 0, 255),
                2,
            );
            crate::helpers::pixels::draw_rect(
                &mut screen,
                crop_x - offset,
                crop_y - offset,
                crop_w + (offset as u32 * 2),
                crop_h + (offset as u32 * 2),
                (0, 220, 255, 255),
                2,
            );
        }
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("read_upgrade_menu: failed to save {}: {}", out.display(), e);
    } else {
        tracing::info!("read_upgrade_menu: debug saved to {}", out.display());
    }

    Ok(rows)
}

fn scan_donate_dir_matches(
    screen: &xbemod_vision::Image,
    overlay: &mut xbemod_vision::Image,
    dir: &str,
    bounds: crate::helpers::image_search::RectBounds,
    matcher: &TemplateMatcher,
    color: (u8, u8, u8, u8),
) -> Vec<String> {
    let dir_path = Path::new(dir);
    let Ok(entries) = xbemod_vision::assets::list_files(dir_path) else {
        return Vec::new();
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("png"))
                == Some(true)
        })
        .collect();
    paths.sort();

    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, bounds) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for p in paths {
        let Ok(tmpl) = Template::load(&p) else {
            continue;
        };
        let tmpl = tmpl.with_scales(vec![1.0]);
        for m in matcher.find_all_cached(&cache, &tmpl) {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_string();
            let (cx, cy) = m.center();
            let active = crate::donate::is_slot_active(screen, &m, &tmpl);
            let draw_col = if active { color } else { (128, 128, 128, 255) };
            crate::helpers::pixels::draw_rect(overlay, m.x, m.y, m.w as u32, m.h as u32, draw_col, 2);
            let tag = if active { "" } else { "[GREY]" };
            hits.push(format!("{}{}@({},{},{:.2})", stem, tag, cx, cy, m.confidence));
        }
    }
    hits
}

/// Vision Tester: inspect MainScreen chat tab & `chat_new_badge` calibration,
/// saving raw + overlay images to `Logs/donate_crops/`.
pub async fn test_chat_badge(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("chat_badge_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, screen_cfg);
    let kind = crate::screen::detect_main_kind(&analyzer, &screen, screen_cfg);
    let badge = crate::screen::has_new_chat_badge(&analyzer, &screen, screen_cfg);

    let mut overlay = screen.clone();
    let (tx, ty, tw, th) = screen_cfg.chat_tab_open;
    if tw > 0 && th > 0 {
        crate::helpers::pixels::draw_rect(&mut overlay, tx, ty, tw, th, (0, 220, 255, 255), 2);
    }
    let mut badge_pixels = Vec::new();
    for (idx, p) in screen_cfg.chat_new_badge.iter().enumerate() {
        if !p.is_calibrated() {
            badge_pixels.push(format!("#{}:todo", idx));
            continue;
        }
        let actual = analyzer
            .pixel_color(&screen, p.x, p.y)
            .map(|c| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "oob".to_string());
        let ok = analyzer.color_at(&screen, p.x, p.y, p.color, screen_cfg.tolerance);
        let col = if ok { (0, 255, 0, 255) } else { (255, 60, 60, 255) };
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            p.x as i32 - 4,
            p.y as i32 - 4,
            9,
            9,
            col,
            2,
        );
        badge_pixels.push(format!("#{}({},{})={}:{}", idx, p.x, p.y, actual, ok));
    }
    let _ = overlay.save(dbg_dir.join("chat_badge_overlay.png"));

    Ok(format!(
        "Screen={:?}({:?}) | badge={:?} [{}] | saved Logs/donate_crops/chat_badge_overlay.png",
        step,
        kind,
        badge,
        badge_pixels.join(", ")
    ))
}

/// Vision Tester: capture ChatDrawer/DonateWindow, locate `donate_window_anchor.png`,
/// resolve relative `donate_troop_offset_rect` & `donate_spell_offset_rect`, scan all
/// troop/siege/spell PNGs, and save raw + debug overlay to `Logs/donate_crops/`.
pub async fn test_donate_window(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
    donate_roi: &crate::donate::roi::DonateRoiConfig,
    min_confidence: f32,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let sw = screen.width() as i32;
    let sh = screen.height() as i32;

    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("donate_window_raw.png"));

    let mut overlay = screen.clone();
    let matcher = TemplateMatcher {
        min_confidence: min_confidence.clamp(0.0, 1.0),
        scales: vec![1.0],
        ..Default::default()
    };

    // Draw search strips: anchor (yellow), donate_btn (orange), request_btn (cyan)
    let (ax0, ay0, ax1, ay1) = donate_roi.donate_window_anchor_rect;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        ax0,
        ay0,
        (ax1 - ax0).max(0) as u32,
        (ay1 - ay0).max(0) as u32,
        (255, 220, 0, 255),
        2,
    );

    let mut btn_count = 0usize;
    let donate_btn_path = Path::new("assets/templates/donate/buttons/donate_btn.png");
    if xbemod_vision::assets::exists(donate_btn_path) {
        if let Ok(t) = Template::load(donate_btn_path) {
            let t = t.with_scales(vec![1.0]);
            for m in matcher.find_all_region(&screen, &t, donate_roi.donate_btn_search_rect) {
                btn_count += 1;
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    m.x,
                    m.y,
                    m.w as u32,
                    m.h as u32,
                    (255, 140, 0, 255),
                    2,
                );
            }
        }
    }

    let req_btn_path = Path::new("assets/templates/donate/buttons/request_btn.png");
    let mut req_hit = false;
    if xbemod_vision::assets::exists(req_btn_path) {
        if let Ok(t) = Template::load(req_btn_path) {
            let t = t.with_scales(vec![1.0]);
            if let Some(m) =
                matcher.find_best_region(&screen, &t, donate_roi.request_btn_search_rect)
            {
                req_hit = true;
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    m.x,
                    m.y,
                    m.w as u32,
                    m.h as u32,
                    (0, 220, 255, 255),
                    2,
                );
            }
        }
    }

    let anchor_path = Path::new("assets/templates/donate/buttons/donate_window_anchor.png");
    if !xbemod_vision::assets::exists(anchor_path) {
        let _ = overlay.save(dbg_dir.join("donate_window_overlay.png"));
        return Ok(format!(
            "donate_btn={} req_btn={} | anchor template belum ada ({}) -> saved donate_window_raw.png & overlay",
            btn_count,
            req_hit,
            anchor_path.display()
        ));
    }

    let anchor_tmpl = Template::load(anchor_path)?.with_scales(vec![1.0]);
    let Some(anchor_hit) =
        matcher.find_best_region(&screen, &anchor_tmpl, donate_roi.donate_window_anchor_rect)
    else {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![1.0],
            ..Default::default()
        };
        let best_info = match probe.find_best_region(&screen, &anchor_tmpl, donate_roi.donate_window_anchor_rect) {
            Some(b) => {
                let (bx, by) = b.center();
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    b.x,
                    b.y,
                    b.w as u32,
                    b.h as u32,
                    (255, 80, 80, 255),
                    2,
                );
                format!("best={:.2}@({},{})", b.confidence, bx, by)
            }
            None => "best=NONE".to_string(),
        };
        let _ = overlay.save(dbg_dir.join("donate_window_overlay.png"));
        return Ok(format!(
            "donate_btn={} req_btn={} | donate_window_anchor tidak ketemu di rect {:?} ({}) -> saved overlay",
            btn_count, req_hit, donate_roi.donate_window_anchor_rect, best_info
        ));
    };

    let wx = anchor_hit.x;
    let wy = anchor_hit.y;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        wx,
        wy,
        anchor_hit.w as u32,
        anchor_hit.h as u32,
        (0, 255, 0, 255),
        2,
    );

    let troop_rect =
        crate::donate::resolve_relative_rect((wx, wy), screen_cfg.donate_troop_offset_rect, sw, sh);
    let spell_rect =
        crate::donate::resolve_relative_rect((wx, wy), screen_cfg.donate_spell_offset_rect, sw, sh);

    let mut troop_hits = Vec::new();
    let mut siege_hits = Vec::new();
    if let Some((x, y, w, h)) = troop_rect {
        crate::helpers::pixels::draw_rect(&mut overlay, x, y, w, h, (60, 160, 255, 255), 2);
        let bounds = crate::helpers::image_search::rect_bounds((x, y, w, h));
        troop_hits = scan_donate_dir_matches(
            &screen,
            &mut overlay,
            "assets/templates/donate/troops",
            bounds,
            &matcher,
            (0, 255, 120, 255),
        );
        siege_hits = scan_donate_dir_matches(
            &screen,
            &mut overlay,
            "assets/templates/donate/sieges",
            bounds,
            &matcher,
            (255, 255, 80, 255),
        );
    }

    let mut spell_hits = Vec::new();
    if let Some((x, y, w, h)) = spell_rect {
        crate::helpers::pixels::draw_rect(&mut overlay, x, y, w, h, (255, 80, 220, 255), 2);
        let bounds = crate::helpers::image_search::rect_bounds((x, y, w, h));
        spell_hits = scan_donate_dir_matches(
            &screen,
            &mut overlay,
            "assets/templates/donate/spells",
            bounds,
            &matcher,
            (255, 140, 255, 255),
        );
    }

    let _ = overlay.save(dbg_dir.join("donate_window_overlay.png"));
    Ok(format!(
        "anchor=({}, {}, {:.2}) | troop_rect={:?} hits={:?} sieges={:?} | spell_rect={:?} hits={:?} | donate_btn={} req_btn={} | saved Logs/donate_crops/donate_window_overlay.png",
        wx,
        wy,
        anchor_hit.confidence,
        troop_rect,
        troop_hits,
        siege_hits,
        spell_rect,
        spell_hits,
        btn_count,
        req_hit
    ))
}
fn inspect_button_in_rect(
    screen: &xbemod_vision::Image,
    overlay: &mut xbemod_vision::Image,
    name: &str,
    tmpl_path: &Path,
    rect: crate::helpers::image_search::RectBounds,
    roi_color: (u8, u8, u8, u8),
    check_active: bool,
    min_confidence: f32,
) -> String {
    crate::helpers::pixels::draw_rect(
        overlay,
        rect.0,
        rect.1,
        (rect.2 - rect.0).max(0) as u32,
        (rect.3 - rect.1).max(0) as u32,
        roi_color,
        2,
    );
    if !xbemod_vision::assets::exists(tmpl_path) {
        return format!("{}:NO_TMPL", name);
    }
    let Ok(tmpl) = Template::load(tmpl_path) else {
        return format!("{}:LOAD_ERR", name);
    };
    let tmpl = tmpl.with_scales(vec![1.0]);
    let rw = (rect.2 - rect.0).max(0) as u32;
    let rh = (rect.3 - rect.1).max(0) as u32;
    let (tw, th) = tmpl.image.dimensions();
    if tw > rw || th > rh {
        return format!("{}:TMPL({}x{})>ROI({}x{})", name, tw, th, rw, rh);
    }
    let probe = TemplateMatcher {
        min_confidence: 0.0,
        scales: vec![1.0],
        ..Default::default()
    };
    match probe.find_best_region(screen, &tmpl, rect) {
        Some(m) => {
            let (cx, cy) = m.center();
            let conf_ok = m.confidence >= min_confidence.clamp(0.0, 1.0);
            let active = !check_active || crate::donate::is_slot_active(screen, &m, &tmpl);
            let ((_, pc), (_, tc)) = crate::donate::slot_luma_chroma(screen, &m, &tmpl);
            let hit_col = if !conf_ok {
                (255, 80, 80, 255)
            } else if active {
                (0, 255, 0, 255)
            } else {
                (128, 128, 128, 255)
            };
            crate::helpers::pixels::draw_rect(
                overlay,
                m.x,
                m.y,
                m.w as u32,
                m.h as u32,
                hit_col,
                2,
            );
            if !conf_ok {
                format!("{}:MISS(best={:.2}@({},{}))", name, m.confidence, cx, cy)
            } else if !active {
                format!("{}:GREY@({},{},{:.2},c={:.0}/{:.0})", name, cx, cy, m.confidence, pc, tc)
            } else if check_active {
                format!("{}:MATCH@({},{},{:.2},c={:.0}/{:.0})", name, cx, cy, m.confidence, pc, tc)
            } else {
                format!("{}:MATCH@({},{},{:.2})", name, cx, cy, m.confidence)
            }
        }
        None => format!("{}:NONE", name),
    }
}

/// Vision Tester: inspect `scroll_up`, `scroll_down`, and `donate_btn` inside ChatDrawer,
/// saving raw + debug overlay to `Logs/donate_crops/chat_scroll_overlay.png`.
pub async fn test_chat_scroll_buttons(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
    donate_roi: &crate::donate::roi::DonateRoiConfig,
    min_confidence: f32,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("chat_scroll_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, screen_cfg);
    let mut overlay = screen.clone();

    let up_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "scroll_up",
        Path::new("assets/templates/donate/buttons/scroll_up.png"),
        donate_roi.chat_scroll_up_rect,
        (0, 220, 255, 255),
        true,
        min_confidence,
    );
    let down_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "scroll_down",
        Path::new("assets/templates/donate/buttons/scroll_down.png"),
        donate_roi.chat_scroll_down_rect,
        (255, 80, 220, 255),
        true,
        min_confidence,
    );

    let (dx0, dy0, dx1, dy1) = donate_roi.donate_btn_search_rect;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        dx0,
        dy0,
        (dx1 - dx0).max(0) as u32,
        (dy1 - dy0).max(0) as u32,
        (255, 220, 0, 255),
        2,
    );
    let mut donate_hits = Vec::new();
    let donate_btn_path = Path::new("assets/templates/donate/buttons/donate_btn.png");
    if xbemod_vision::assets::exists(donate_btn_path) {
        if let Ok(t) = Template::load(donate_btn_path) {
            let t = t.with_scales(vec![1.0]);
            let m85 = TemplateMatcher {
                min_confidence: min_confidence.clamp(0.0, 1.0),
                scales: vec![1.0],
                ..Default::default()
            };
            for m in m85.find_all_region(&screen, &t, donate_roi.donate_btn_search_rect) {
                let (cx, cy) = m.center();
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    m.x,
                    m.y,
                    m.w as u32,
                    m.h as u32,
                    (0, 255, 0, 255),
                    2,
                );
                donate_hits.push(format!("({},{},{:.2})", cx, cy, m.confidence));
            }
        }
    }

    let _ = overlay.save(dbg_dir.join("chat_scroll_overlay.png"));
    Ok(format!(
        "Screen={:?} | {} | {} | donate_btn={} {:?} | saved Logs/donate_crops/chat_scroll_overlay.png",
        step,
        up_res,
        down_res,
        donate_hits.len(),
        donate_hits
    ))
}

/// Vision Tester: inspect `request_btn`, `request_made`, `send_request_btn`, and `i_understand`,
/// saving raw + debug overlay to `Logs/donate_crops/request_btn_overlay.png`.
pub async fn test_request_button(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
    donate_roi: &crate::donate::roi::DonateRoiConfig,
    min_confidence: f32,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("request_btn_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, screen_cfg);
    let mut overlay = screen.clone();

    let req_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "request_btn",
        Path::new("assets/templates/donate/buttons/request_btn.png"),
        donate_roi.request_btn_search_rect,
        (0, 220, 255, 255),
        true,
        min_confidence,
    );
    let made_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "request_made",
        Path::new("assets/templates/donate/buttons/request_made.png"),
        donate_roi.request_btn_search_rect,
        (255, 160, 0, 255),
        false,
        min_confidence,
    );
    let send_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "send_request_btn",
        Path::new("assets/templates/donate/buttons/send_request_btn.png"),
        donate_roi.send_request_btn_rect,
        (80, 255, 120, 255),
        true,
        min_confidence,
    );
    let (cx, cy, cw, ch) = donate_roi.send_request_click_rect;
    crate::helpers::pixels::draw_rect(&mut overlay, cx, cy, cw, ch, (255, 255, 255, 255), 2);
    let i_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "i_understand",
        Path::new("assets/templates/donate/buttons/i_understand.png"),
        donate_roi.i_understand_rect,
        (255, 220, 0, 255),
        false,
        min_confidence,
    );

    let _ = overlay.save(dbg_dir.join("request_btn_overlay.png"));
    Ok(format!(
        "Screen={:?} | {} | {} | {} | {} | saved Logs/donate_crops/request_btn_overlay.png",
        step, req_res, made_res, send_res, i_res
    ))
}
/// Vision Tester: inspect `donate_btn.png` inside `donate_btn_search_rect`,
/// saving raw + debug overlay to `Logs/donate_crops/donate_btn_overlay.png`.
/// Vision Tester: inspect `Request Reinforcements` & `Edit Request` (CC capacities OCR,
/// active/locked slots, edit/remove/confirm buttons, 2x8 picker grid, and target plan vs config),
/// saving raw, crops, and `Logs/donate_crops/request_inspect_overlay.png`.
pub async fn test_request_cc(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("request_inspect_raw.png"));

    let mut overlay = screen.clone();
    let roi = &bot.donate_roi;
    let min_conf = bot.config.advanced.template_confidence;
    let tset = crate::donate::request::RequestTemplateSet::load();
    let (ocr, font_name, font_ready) = crate::donate::request::load_request_ocr_font();
    let mode = crate::donate::request::detect_request_popup_mode(&screen, roi, &tset, min_conf);

    let mode_to_scan = mode.unwrap_or(crate::donate::request::RequestPopupMode::Main);
    let ocr_opt = if font_ready { Some((&ocr, font_name)) } else { None };
    let main_strip = if mode_to_scan == crate::donate::request::RequestPopupMode::Main {
        Some(crate::donate::request::inspect_main_request_strip(
            &screen,
            roi,
            &tset,
            ocr_opt,
            Some(&dbg_dir),
        ))
    } else {
        None
    };

    let (caps, raw_caps, slots, slot_details) = if let Some(ref ms) = main_strip {
        (ms.caps.clone(), ms.raw_caps.clone(), ms.slots.clone(), ms.details.clone())
    } else {
        let (c, rc) = crate::donate::request::read_cc_capacities(
            &screen,
            mode_to_scan,
            roi,
            ocr_opt,
            Some(&dbg_dir),
        );
        let (sl, sd) = crate::donate::request::inspect_request_slots(
            &screen,
            mode_to_scan,
            roi,
            &tset,
            ocr_opt,
            min_conf,
            Some(&dbg_dir),
        );
        (c, rc, sl, sd)
    };

    if let Some(ref ms) = main_strip {
        for (r, col) in [
            (roi.req_win_cap_strip_rect, (0, 220, 255, 255)),
            (roi.req_win_qty_strip_rect, (255, 140, 0, 255)),
            (roi.req_win_icons_strip_rect, (0, 220, 255, 255)),
        ] {
            crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, col, 1);
        }
        for &(ax, ay, aw, ah, _) in &ms.x_anchors {
            crate::helpers::pixels::draw_rect(&mut overlay, ax, ay, aw, ah, (255, 230, 0, 255), 1);
        }
        for &(_, _, ix, iy, iw, ih, _, _) in &ms.icon_hits {
            crate::helpers::pixels::draw_rect(&mut overlay, ix, iy, iw, ih, (0, 255, 120, 255), 2);
        }
        for sd in &slot_details {
            let color = if sd.mean_chroma >= 12.0 {
                (0, 255, 100, 255)
            } else {
                (160, 160, 160, 255)
            };
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                sd.slot_rect.0,
                sd.slot_rect.1,
                sd.slot_rect.2,
                sd.slot_rect.3,
                color,
                1,
            );
        }
    } else {
        for r in [
            roi.edit_troop_cap_rect,
            roi.edit_spell_cap_rect,
            roi.edit_siege_cap_rect,
        ] {
            crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, (0, 220, 255, 255), 1);
        }

        for sd in &slot_details {
            let color = if !sd.occupied {
                (130, 130, 130, 255)
            } else if sd.remove_btn_center.is_some() {
                (0, 255, 100, 255)
            } else {
                (255, 200, 0, 255)
            };
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                sd.slot_rect.0,
                sd.slot_rect.1,
                sd.slot_rect.2,
                sd.slot_rect.3,
                color,
                2,
            );
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                sd.qty_rect.0,
                sd.qty_rect.1,
                sd.qty_rect.2,
                sd.qty_rect.3,
                (255, 140, 0, 255),
                1,
            );
            if let Some((rx, ry)) = sd.remove_btn_center {
                crate::helpers::pixels::draw_rect(&mut overlay, rx - 6, ry - 4, 12, 8, (255, 60, 60, 255), 2);
            }
        }
    }

    let mut picker_summary = String::new();
    if mode_to_scan == crate::donate::request::RequestPopupMode::Edit {
        let pr = roi.edit_picker_rect;
        crate::helpers::pixels::draw_rect(&mut overlay, pr.0, pr.1, pr.2, pr.3, (0, 220, 255, 255), 1);
        let hits = crate::donate::request::scan_edit_picker_raw(&screen, roi, &tset, min_conf);
        let mut hit_desc = Vec::new();
        for h in &hits {
            let color = if h.active { (0, 255, 100, 255) } else { (255, 200, 0, 255) };
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                h.rect.0,
                h.rect.1,
                h.rect.2,
                h.rect.3,
                color,
                2,
            );
            let (cx, cy) = h.center();
            crate::helpers::pixels::draw_rect(&mut overlay, cx - 2, cy - 2, 4, 4, (255, 80, 0, 255), 2);
            hit_desc.push(format!(
                "{}({:.2}@{:.2})@({},{})[{},c={:.1}]",
                h.unit,
                h.confidence,
                h.scale,
                cx,
                cy,
                if h.active { "ON" } else { "OFF" },
                h.mean_chroma
            ));
        }
        picker_summary = format!(" | picker_raw({})=[{}]", hit_desc.len(), hit_desc.join(", "));
    }

    let edit_btn_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "edit_btn",
        Path::new("assets/templates/donate/buttons/edit_request_btn.png"),
        roi.req_win_edit_btn_rect,
        (0, 200, 255, 255),
        false,
        min_conf,
    );
    let confirm_btn_res = inspect_button_in_rect(
        &screen,
        &mut overlay,
        "confirm_btn",
        Path::new("assets/templates/donate/buttons/confirm_request_btn.png"),
        roi.edit_confirm_btn_rect,
        (80, 255, 120, 255),
        false,
        min_conf,
    );

    let (specs, invalid_specs) =
        crate::donate::request::parse_request_troops(&bot.config.donate.request_troops);
    let locked_for_plan = if main_strip.is_some() {
        &[][..]
    } else {
        &slots[..]
    };
    let plan = crate::donate::request::build_target_request_plan(
        &specs,
        &caps,
        &bot.config.attack.preferred_siege,
        locked_for_plan,
    );
    let matches_cfg = crate::donate::request::is_current_request_matching(&slots, &caps, &plan);
    let decision_summary = if main_strip.is_some() {
        let dec = crate::donate::request::evaluate_main_request_decision(&caps, &slot_details, &plan);
        let cats: Vec<&str> = dec.editable_categories.iter().map(|c| c.as_str()).collect();
        let fmt_delta = |items: &[(String, u32)]| -> String {
            items.iter().map(|(n, c)| format!("{n}:{c}")).collect::<Vec<_>>().join(",")
        };
        format!(
            " | full={} all_editable={} decision={:?} cats=[{}] delete=[{}] add=[{}] reason={}",
            dec.caps_all_full,
            dec.all_editable,
            dec.edit_mode,
            cats.join(","),
            fmt_delta(&dec.to_delete),
            fmt_delta(&dec.to_add),
            dec.reason
        )
    } else {
        String::new()
    };
    let strip_summary = if let Some(ref ms) = main_strip {
        format!(
            " | x_anchors={} qty_ocr={:?}({:.2})",
            ms.x_anchors.len(),
            ms.qty_ocr_raw,
            ms.qty_ocr_conf
        )
    } else {
        String::new()
    };

    let fmt_cap = |c: Option<crate::donate::card::CapacityProgress>, raw: &str| match c {
        Some(p) => format!("{}/{}", p.current, p.max),
        None => format!("?(raw={:?})", raw),
    };
    let slot_desc: Vec<String> = slot_details
        .iter()
        .filter(|s| s.occupied)
        .map(|s| {
            let u = s
                .best_unit
                .as_ref()
                .map(|(n, _, cf, sc)| format!("{n}({cf:.2}@{sc:.2})"))
                .unwrap_or_else(|| if mode_to_scan == crate::donate::request::RequestPopupMode::Main && s.mean_chroma < 12.0 { "gray".to_string() } else { "?".to_string() });
            let q = s
                .parsed_qty
                .map(|v| format!("{v}x"))
                .unwrap_or_else(|| format!("?x(raw={:?})", s.raw_qty));
            let rm = if mode_to_scan == crate::donate::request::RequestPopupMode::Main {
                if s.mean_chroma >= 12.0 {
                    format!("active,c={:.1}", s.mean_chroma)
                } else {
                    format!("locked,c={:.1}", s.mean_chroma)
                }
            } else {
                s.remove_btn_conf
                    .map(|c| format!("rm={c:.2}"))
                    .unwrap_or_else(|| "locked".to_string())
            };
            format!("#{} {} {} [{}]", s.slot_idx, u, q, rm)
        })
        .collect();

    let _ = overlay.save(dbg_dir.join("request_inspect_overlay.png"));
    Ok(format!(
        "Mode={:?} | font={}({}) | T:{} S:{} G:{} | {} | {}{} | slots=[{}]{}{} | match_cfg={} filler={:?} invalid_cfg={:?} | saved Logs/donate_crops/request_inspect_overlay.png",
        mode,
        font_name,
        if font_ready { "READY" } else { "EMPTY" },
        fmt_cap(caps.troops, &raw_caps[0]),
        fmt_cap(caps.spells, &raw_caps[1]),
        fmt_cap(caps.siege, &raw_caps[2]),
        edit_btn_res,
        confirm_btn_res,
        strip_summary,
        slot_desc.join(" ; "),
        picker_summary,
        decision_summary,
        matches_cfg,
        plan.filler_added,
        invalid_specs
    ))
}

/// Vision Tester: run the full specific CC request reconciliation flow on an open
/// `Request Reinforcements` / `Edit Request` window (`dry_run = true` inspects & plans only).
pub async fn test_request_cc_execute(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    let outcome = crate::donate::request::execute_specific_cc_request(bot, dry_run, true).await?;
    Ok(format!("RequestFlow(dry={}): {:?}", dry_run, outcome))
}

pub async fn test_donate_button(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
    donate_roi: &crate::donate::roi::DonateRoiConfig,
    min_confidence: f32,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("donate_btn_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, screen_cfg);
    let mut overlay = screen.clone();

    let r = donate_roi.donate_btn_search_rect;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        r.0,
        r.1,
        (r.2 - r.0).max(0) as u32,
        (r.3 - r.1).max(0) as u32,
        (255, 220, 0, 255),
        2,
    );

    let btn_path = Path::new("assets/templates/donate/buttons/donate_btn.png");
    if !xbemod_vision::assets::exists(btn_path) {
        let _ = overlay.save(dbg_dir.join("donate_btn_overlay.png"));
        return Ok(format!(
            "Screen={:?} | donate_btn:NO_TMPL ({}) | saved Logs/donate_crops/donate_btn_overlay.png",
            step,
            btn_path.display()
        ));
    }

    let tmpl = Template::load(btn_path)?.with_scales(vec![1.0]);
    let m85 = TemplateMatcher {
        min_confidence: min_confidence.clamp(0.0, 1.0),
        scales: vec![1.0],
        ..Default::default()
    };
    let mut hits = m85.find_all_region(&screen, &tmpl, r);
    hits.sort_by_key(|m| m.y);

    let summary = if hits.is_empty() {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![1.0],
            ..Default::default()
        };
        match probe.find_best_region(&screen, &tmpl, r) {
            Some(best) => {
                let (cx, cy) = best.center();
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    best.x,
                    best.y,
                    best.w as u32,
                    best.h as u32,
                    (255, 80, 80, 255),
                    2,
                );
                format!("MISS(best={:.2}@({},{}))", best.confidence, cx, cy)
            }
            None => "NONE".to_string(),
        }
    } else {
        let desc: Vec<String> = hits
            .iter()
            .map(|m| {
                let (cx, cy) = m.center();
                let active = crate::donate::is_slot_active(&screen, m, &tmpl);
                let col = if active { (0, 255, 0, 255) } else { (128, 128, 128, 255) };
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    m.x,
                    m.y,
                    m.w as u32,
                    m.h as u32,
                    col,
                    2,
                );
                let tag = if active { "" } else { "[GREY]" };
                format!("{}{}({},{},{:.2})", tag, if active { "" } else { "@" }, cx, cy, m.confidence)
            })
            .collect();
        format!("{} hits {:?}", hits.len(), desc)
    };

    let _ = overlay.save(dbg_dir.join("donate_btn_overlay.png"));
    Ok(format!(
        "Screen={:?} | donate_btn: {} | saved Logs/donate_crops/donate_btn_overlay.png",
        step, summary
    ))
}

/// Vision Tester: inspect Donate request cards inside ChatDrawer (`0/50 | 3/3 | 0/1` + `Requested:` tiles),
/// saving overlay, per-card crops, and extracted white glyphs to `Logs/donate_crops/glyphs/`.
pub async fn test_donate_cards(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &crate::screen::CoCScreenConfig,
    donate_roi: &crate::donate::roi::DonateRoiConfig,
    min_confidence: f32,
) -> Result<String> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let screen = capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("donate_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("donate_cards_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, screen_cfg);
    let mut overlay = screen.clone();

    let btn_path = Path::new("assets/templates/donate/buttons/donate_btn.png");
    if !xbemod_vision::assets::exists(btn_path) {
        let _ = overlay.save(dbg_dir.join("donate_cards_overlay.png"));
        return Ok(format!(
            "Screen={:?} | donate_btn:NO_TMPL ({})",
            step,
            btn_path.display()
        ));
    }

    let tmpl = Template::load(btn_path)?.with_scales(vec![1.0]);
    let m85 = TemplateMatcher {
        min_confidence: min_confidence.clamp(0.0, 1.0),
        scales: vec![1.0],
        ..Default::default()
    };
    let mut hits = m85.find_all_region(&screen, &tmpl, donate_roi.donate_btn_search_rect);
    hits.sort_by_key(|m| m.y);

    let mut ocr = SymbolOcr::new();
    let font_path = Path::new("assets/ocr_symbols").join(crate::donate::card::COC_DONATE_FONT);
    if xbemod_vision::assets::is_dir(&font_path) {
        let _ = ocr.load_font(crate::donate::card::COC_DONATE_FONT, &font_path);
    }
    let font_ready = ocr
        .fonts
        .get(crate::donate::card::COC_DONATE_FONT)
        .map(|f| !f.symbols.is_empty())
        .unwrap_or(false);
    let tset = crate::donate::card::CardTemplateSet::load();

    let mut card_summaries = Vec::new();
    for (idx, btn) in hits.iter().enumerate() {
        let tag = format!("card{}", idx);
        let info = crate::donate::card::inspect_donate_card(
            &screen,
            btn,
            if font_ready { Some(&ocr) } else { None },
            Some(&tset),
            None,
            &tag,
        );

        // Draw button (green), cap_band (cyan), cap_clusters (yellow), req_band (magenta), tiles (blue), qty (orange)
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            btn.x,
            btn.y,
            btn.w,
            btn.h,
            (0, 255, 0, 255),
            2,
        );
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            info.cap_band.0,
            info.cap_band.1,
            info.cap_band.2,
            info.cap_band.3,
            (0, 220, 255, 255),
            1,
        );
        if let Some((_, cap_img)) = crate::donate::card::crop_clamped(&screen, info.cap_band) {
            let _ = cap_img.save(dbg_dir.join(format!("{}_cap_band.png", tag)));
            let white = crate::donate::card::isolate_white_text(&cap_img, 215, 32);
            let _ = white.save(dbg_dir.join(format!("{}_cap_white.png", tag)));
        }
        for (c_rect, _, _) in &info.cap_clusters {
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                c_rect.0,
                c_rect.1,
                c_rect.2,
                c_rect.3,
                (255, 220, 0, 255),
                1,
            );
        }
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            info.req_band.0,
            info.req_band.1,
            info.req_band.2,
            info.req_band.3,
            (255, 80, 220, 255),
            1,
        );
        if let Some((_, req_img)) = crate::donate::card::crop_clamped(&screen, info.req_band) {
            let _ = req_img.save(dbg_dir.join(format!("{}_req_band.png", tag)));
        }
        for (t_idx, u) in info.requested.iter().enumerate() {
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                u.tile_rect.0,
                u.tile_rect.1,
                u.tile_rect.2,
                u.tile_rect.3,
                (80, 160, 255, 255),
                2,
            );
            crate::helpers::pixels::draw_rect(
                &mut overlay,
                u.qty_rect.0,
                u.qty_rect.1,
                u.qty_rect.2,
                u.qty_rect.3,
                (255, 140, 0, 255),
                1,
            );
            if let Some((_, t_img)) = crate::donate::card::crop_clamped(&screen, u.tile_rect) {
                let _ = t_img.save(dbg_dir.join(format!("{}_t{}.png", tag, t_idx)));
            }
            if let Some((_, q_img)) = crate::donate::card::crop_clamped(&screen, u.qty_rect) {
                let _ = q_img.save(dbg_dir.join(format!("{}_t{}_qty.png", tag, t_idx)));
                let white_q = crate::donate::card::isolate_white_text(&q_img, 222, 24);
                let _ = white_q.save(dbg_dir.join(format!("{}_t{}_qty_white.png", tag, t_idx)));
            }
        }

        let fmt_cap = |idx_c: usize, c: Option<crate::donate::card::CapacityProgress>| match c {
            Some(p) => format!("{}/{}", p.current, p.max),
            None => match info.cap_clusters.get(idx_c) {
                Some((_, _, raw)) if !raw.is_empty() => format!("?(raw={:?})", raw),
                _ => "?".to_string(),
            },
        };
        let req_desc: Vec<String> = info
            .requested
            .iter()
            .map(|u| {
                let qty = u
                    .count
                    .map(|n| format!("x{}", n))
                    .unwrap_or_else(|| format!("x?(raw={:?})", u.raw_qty_ocr));
                format!(
                    "{} {}({:.2}@{:.2})",
                    u.name, qty, u.match_confidence, u.match_scale
                )
            })
            .collect();
        card_summaries.push(format!(
            "#{}[T:{} S:{} G:{} | req={:?}]",
            idx,
            fmt_cap(0, info.troops),
            fmt_cap(1, info.spells),
            fmt_cap(2, info.siege),
            req_desc
        ));
    }

    let _ = overlay.save(dbg_dir.join("donate_cards_overlay.png"));
    Ok(format!(
        "Screen={:?} | font({})={} | {} cards: {} | saved Logs/donate_crops/donate_cards_overlay.png (glyph via debug OCR toggle)",
        step,
        crate::donate::card::COC_DONATE_FONT,
        if font_ready { "READY" } else { "EMPTY(nyalakan debug OCR)" },
        hits.len(),
        card_summaries.join(" ; ")
    ))
}

/// Vision Tester: inspeksi Builder Menu aktif (Tab 1/2/3/4), progress bar, HUD resource/Ore di kiri,
/// dan semua kartu/section yang terdeteksi, lalu simpan `Logs/upgrade_crops/drawer_overlay.png`.
pub async fn inspect_upgrade_drawer_tab(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("drawer_raw.png"));

    let dir = Path::new("assets").join("templates").join("auto_upgrade");
    bot.auto_upgrade_assets = crate::auto_upgrade::assets::AutoUpgradeAssets::load(&dir);
    let roi = &bot.auto_upgrade_roi;
    let ocr = bot.auto_upgrade_ocr.borrow();
    let tab = crate::auto_upgrade::vision::detect_active_drawer_tab(
        &screen,
        Some(&bot.auto_upgrade_assets),
        Some(&ocr),
        roi,
    );
    let busy = crate::auto_upgrade::vision::has_active_top_progress_bar(&screen, roi);

    let mut overlay = screen.clone();
    let (hx, hy, hw, hh) = roi.drawer_header_title;
    crate::helpers::pixels::draw_rect(&mut overlay, hx, hy, hw, hh, (0, 255, 140, 255), 2);
    let (bx0, by0, bx1, by1) = roi.drawer_list_bounds;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        bx0,
        by0,
        (bx1 - bx0).max(0) as u32,
        (by1 - by0).max(0) as u32,
        (255, 220, 0, 255),
        2,
    );
    let (px, py, pw, ph) = roi.top_progress_bar_region;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        px,
        py,
        pw,
        ph,
        if busy { (0, 255, 0, 255) } else { (255, 140, 0, 255) },
        2,
    );

    let ocr = bot.auto_upgrade_ocr.borrow();
    let mut ores_opt: Option<crate::auto_upgrade::models::OreBalance> = None;
    let mut res_opt: Option<(u64, u64, u64)> = None;
    let hud_desc = if tab == Some(crate::auto_upgrade::models::UpgradeTab::Blacksmith) {
        for r in [roi.drawer_shiny_hud, roi.drawer_glowy_hud, roi.drawer_starry_hud] {
            crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, (0, 220, 255, 255), 1);
        }
        ores_opt = crate::auto_upgrade::vision::read_drawer_ores(&screen, &ocr, roi);
        match ores_opt.as_ref() {
            Some(o) => format!("Ores(S:{} G:{} St:{})", o.shiny, o.glowy, o.starry),
            None => "Ores(NONE)".to_string(),
        }
    } else {
        for r in [roi.drawer_gold_hud, roi.drawer_elixir_hud, roi.drawer_dark_hud] {
            crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, (0, 220, 255, 255), 1);
        }
        res_opt = crate::auto_upgrade::vision::read_drawer_resources(&screen, &ocr, roi, None);
        match res_opt {
            Some((g, e, d)) => format!("Res(G:{} E:{} D:{})", g, e, d),
            None => "Res(NONE)".to_string(),
        }
    };

    let anchors = crate::auto_upgrade::vision::find_card_corner_anchors(&screen, &bot.auto_upgrade_assets, roi);
    for (idx, &ay) in anchors.iter().enumerate() {
        crate::helpers::pixels::draw_rect(&mut overlay, 672, ay, 398, 60, (80, 160, 255, 255), 1);
        let (nx, _, _, nh) = roi.name_crop;
        let (dx, dw) = match tab {
            Some(crate::auto_upgrade::models::UpgradeTab::Blacksmith)
            | Some(crate::auto_upgrade::models::UpgradeTab::PetHouse) => roi.name_crop_two_icon,
            _ => (nx, 205),
        };
        crate::helpers::pixels::draw_rect(&mut overlay, dx, ay + 8, dw, nh, (0, 255, 180, 255), 1);
        crate::helpers::pixels::draw_rect(&mut overlay, 885, ay + 30, 160, 22, (255, 180, 0, 255), 1);
        if ay >= 0 && ((ay + 54) as u32) <= screen.height() {
            let nc = image::imageops::crop_imm(&screen, dx as u32, (ay + 8) as u32, dw, nh).to_image();
            let _ = nc.save(dbg_dir.join(format!("dbg_card_name_{}.png", idx + 1)));
            let (cy, ch) = if tab == Some(crate::auto_upgrade::models::UpgradeTab::Blacksmith) {
                (ay.max(0) as u32, 60u32.min(screen.height().saturating_sub(ay.max(0) as u32)))
            } else {
                ((ay + 30).max(0) as u32, 24u32)
            };
            let cc = image::imageops::crop_imm(&screen, 885, cy, 182, ch).to_image();
            let _ = cc.save(dbg_dir.join(format!("dbg_card_cost_{}.png", idx + 1)));
        }
    }
    tracing::info!("Inspect Drawer anchors={}", anchors.len());
    let scan_tab = tab.unwrap_or(crate::auto_upgrade::models::UpgradeTab::Laboratory);
    let rows_desc = if matches!(
        scan_tab,
        crate::auto_upgrade::models::UpgradeTab::Laboratory
            | crate::auto_upgrade::models::UpgradeTab::Blacksmith
            | crate::auto_upgrade::models::UpgradeTab::PetHouse
    ) {
        let mut cards = crate::auto_upgrade::vision::scan_drawer_tab_rows(
            &screen,
            scan_tab,
            &bot.auto_upgrade_assets,
            roi,
            &ocr,
        );
        let au_cfg = &bot.auto_upgrade_config;
        let (cfg_desc, scored_summary, best_desc) = match scan_tab {
            crate::auto_upgrade::models::UpgradeTab::Blacksmith => {
                let bs_cfg = &au_cfg.blacksmith;
                crate::auto_upgrade::scoring::score_blacksmith_candidates(&mut cards, bs_cfg);
                let ores_val = ores_opt.clone().unwrap_or(crate::auto_upgrade::models::OreBalance {
                    shiny: 0,
                    glowy: 0,
                    starry: 0,
                });
                let summary = crate::auto_upgrade::runner::summarize_blacksmith_rows(
                    &cards,
                    &ores_val,
                    bs_cfg,
                );
                let best = cards
                    .iter()
                    .filter(|c| match (c.score, c.ore_cost.as_ref()) {
                        (crate::auto_upgrade::models::UpgradeScore::Value(_), Some(oc))
                            if !oc.is_zero() =>
                        {
                            ores_opt
                                .as_ref()
                                .map(|o| crate::auto_upgrade::scoring::check_ores_for_upgrade(oc, o, bs_cfg))
                                .unwrap_or(false)
                        }
                        _ => false,
                    })
                    .max_by_key(|c| match c.score {
                        crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                        crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                    });
                let best_s = match best {
                    Some(b) => {
                        let s = match b.score {
                            crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                            crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                        };
                        format!("{}({})", b.name, s)
                    }
                    None => "NONE".to_string(),
                };
                let cfg_s = format!(
                    "cfg(en={} eq={} any={} prio={} minS:{} G:{} St:{})",
                    bs_cfg.enabled,
                    bs_cfg.prioritize_equipped,
                    bs_cfg.upgrade_any,
                    bs_cfg.priority.len(),
                    bs_cfg.min_shiny_ore,
                    bs_cfg.min_glowy_ore,
                    bs_cfg.min_starry_ore
                );
                (cfg_s, summary, best_s)
            }
            crate::auto_upgrade::models::UpgradeTab::Laboratory => {
                let lab_cfg = &au_cfg.lab;
                crate::auto_upgrade::scoring::score_lab_candidates(&mut cards, lab_cfg);
                let (_, e, d) = res_opt.unwrap_or((0, 0, 0));
                let summary = crate::auto_upgrade::runner::summarize_single_tab_rows(
                    &cards,
                    e,
                    d,
                    au_cfg,
                );
                let best = cards
                    .iter()
                    .filter(|c| {
                        matches!(c.score, crate::auto_upgrade::models::UpgradeScore::Value(_))
                            && c.cost > 0
                            && res_opt.is_some()
                            && crate::auto_upgrade::scoring::check_lab_or_pet_resource(c, e, d, au_cfg)
                    })
                    .max_by_key(|c| match c.score {
                        crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                        crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                    });
                let best_s = match best {
                    Some(b) => {
                        let s = match b.score {
                            crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                            crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                        };
                        format!("{}({})", b.name, s)
                    }
                    None => "NONE".to_string(),
                };
                let cfg_s = format!(
                    "cfg(en={} any={} prio={})",
                    lab_cfg.enabled,
                    lab_cfg.upgrade_any,
                    lab_cfg.priority.len()
                );
                (cfg_s, summary, best_s)
            }
            crate::auto_upgrade::models::UpgradeTab::PetHouse => {
                let pet_cfg = &au_cfg.pet_house;
                crate::auto_upgrade::scoring::score_pet_candidates(&mut cards, pet_cfg);
                let (_, e, d) = res_opt.unwrap_or((0, 0, 0));
                let summary = crate::auto_upgrade::runner::summarize_single_tab_rows(
                    &cards,
                    e,
                    d,
                    au_cfg,
                );
                let best = cards
                    .iter()
                    .filter(|c| {
                        matches!(c.score, crate::auto_upgrade::models::UpgradeScore::Value(_))
                            && c.cost > 0
                            && res_opt.is_some()
                            && crate::auto_upgrade::scoring::check_lab_or_pet_resource(c, e, d, au_cfg)
                    })
                    .max_by_key(|c| match c.score {
                        crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                        crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                    });
                let best_s = match best {
                    Some(b) => {
                        let s = match b.score {
                            crate::auto_upgrade::models::UpgradeScore::Value(v) => v,
                            crate::auto_upgrade::models::UpgradeScore::Disabled => 0,
                        };
                        format!("{}({})", b.name, s)
                    }
                    None => "NONE".to_string(),
                };
                let cfg_s = format!(
                    "cfg(en={} assigned={} any={} prio={})",
                    pet_cfg.enabled,
                    pet_cfg.prioritize_assigned,
                    pet_cfg.upgrade_any,
                    pet_cfg.priority.len()
                );
                (cfg_s, summary, best_s)
            }
            _ => unreachable!(),
        };
        tracing::info!(
            "Inspect Drawer scoring ({:?}): {} | Best={} | {} cards [{}]",
            scan_tab,
            cfg_desc,
            best_desc,
            cards.len(),
            scored_summary
        );
        format!("{} | Best={} | {} cards [{}]", cfg_desc, best_desc, cards.len(), scored_summary)
    } else {
        let mut new_hits_desc: Vec<String> = Vec::new();
        for &ay in &anchors {
            let (nbx, nby_off, nbw, nbh) = roi.new_badge;
            crate::helpers::pixels::draw_rect(&mut overlay, nbx, ay + nby_off, nbw, nbh, (255, 80, 220, 255), 1);
            if let Some((bi, bm)) = crate::auto_upgrade::vision::detect_new_badge_at_row(&screen, ay, &bot.auto_upgrade_assets, roi) {
                crate::helpers::pixels::draw_rect(&mut overlay, bm.x, bm.y, bm.w, bm.h, (255, 40, 40, 255), 2);
                tracing::info!("Inspect Drawer: New badge #{} at anchor y={} -> ({},{}) conf={:.2}", bi, ay, bm.x, bm.y, bm.confidence);
                new_hits_desc.push(format!("#{}@({},{})[{:.2}]", bi, bm.x, bm.y, bm.confidence));
            }
        }
        if new_hits_desc.is_empty() && !bot.auto_upgrade_assets.new_badges.is_empty() {
            let badge_matcher = TemplateMatcher { min_confidence: 0.80, scales: vec![1.0], ..Default::default() };
            let scan_x0 = roi.new_badge.0.max(0);
            let scan_x1 = (roi.new_badge.0 + roi.new_badge.2 as i32).min(screen.width() as i32);
            for (bi, tpl) in bot.auto_upgrade_assets.new_badges.iter().enumerate() {
                for bm in badge_matcher.find_all_region(&screen, tpl, (scan_x0, by0.max(0), scan_x1, by1.min(screen.height() as i32))) {
                    crate::helpers::pixels::draw_rect(&mut overlay, bm.x, bm.y, bm.w, bm.h, (255, 40, 40, 255), 2);
                    tracing::info!("Inspect Drawer (full scan): New badge #{} at ({},{}) conf={:.2}", bi, bm.x, bm.y, bm.confidence);
                    new_hits_desc.push(format!("full#{}@({},{})[{:.2}]", bi, bm.x, bm.y, bm.confidence));
                }
            }
        }
        format!("{} corner anchors (Buildings) | new_badges={:?} (loaded={})", anchors.len(), new_hits_desc, bot.auto_upgrade_assets.new_badges.len())
    };

    let gb_main = crate::auto_upgrade::actions::is_goblin_builder_in_main(&screen, &bot.auto_upgrade_assets, roi);
    let gb_menu = crate::auto_upgrade::actions::is_goblin_builder_in_menu(&screen, &bot.auto_upgrade_assets, roi);
    let gl_main = crate::auto_upgrade::actions::is_goblin_lab_in_main(&screen, &bot.auto_upgrade_assets, roi);
    let gl_menu = crate::auto_upgrade::actions::is_goblin_lab_in_menu(&screen, &bot.auto_upgrade_assets, roi);
    for (r, hit) in [
        (roi.goblin_builder_main_roi, gb_main),
        (roi.goblin_builder_menu_roi, gb_menu),
        (roi.goblin_lab_main_roi, gl_main),
        (roi.goblin_lab_menu_roi, gl_menu),
    ] {
        let color = if hit.is_some() { (255, 60, 60, 255) } else { (180, 255, 80, 255) };
        crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, color, 2);
    }
    let fmt_g = |o: Option<f32>| o.map(|c| format!("{c:.2}")).unwrap_or_else(|| "NONE".to_string());
    let goblin_desc = format!(
        "Goblin(tmpl={} b_main={} b_menu={} l_main={} l_menu={})",
        bot.auto_upgrade_assets.goblin_builders.len(),
        fmt_g(gb_main),
        fmt_g(gb_menu),
        fmt_g(gl_main),
        fmt_g(gl_menu)
    );

    let _ = overlay.save(dbg_dir.join("drawer_overlay.png"));
    Ok(format!(
        "Tab={:?} | BusyTopBar={} | {} | {} | {} | saved Logs/upgrade_crops/drawer_overlay.png",
        tab, busy, goblin_desc, hud_desc, rows_desc
    ))
}

/// Vision Tester: run `run_village_report` (`ocr_debug = true`) on MainScreen and
/// inspect MainScreen Goblin Builder / Goblin Lab templates (`Logs/village_crops/goblin_main_overlay.png`).
pub async fn test_village_report(bot: &mut crate::Bot) -> Result<String> {
    let rep = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        crate::village::report::run_village_report(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &ocr,
            &crate::village::report::VillageConfig::default(),
            &bot.screen_cfg,
            None,
            true,
        )
        .await?
    };

    let dir = Path::new("assets").join("templates").join("auto_upgrade");
    bot.auto_upgrade_assets = crate::auto_upgrade::assets::AutoUpgradeAssets::load(&dir);
    let screen = bot.capture.capture(None).await?;
    let roi = &bot.auto_upgrade_roi;
    let gb_main = crate::auto_upgrade::actions::is_goblin_builder_in_main(
        &screen,
        &bot.auto_upgrade_assets,
        roi,
    );
    let gl_main = crate::auto_upgrade::actions::is_goblin_lab_in_main(
        &screen,
        &bot.auto_upgrade_assets,
        roi,
    );

    let mut overlay = screen.clone();
    for (r, hit) in [
        (roi.goblin_builder_main_roi, gb_main),
        (roi.goblin_lab_main_roi, gl_main),
    ] {
        let color = if hit.is_some() {
            (255, 60, 60, 255)
        } else {
            (180, 255, 80, 255)
        };
        crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, color, 2);
    }
    let dbg_dir = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = overlay.save(dbg_dir.join("goblin_main_overlay.png"));

    let fmt_g = |o: Option<f32>| o.map(|c| format!("{c:.2}")).unwrap_or_else(|| "NONE".to_string());
    Ok(format!(
        "VillageReport -> G:{} E:{} D:{} Gem:{} Builders:{}/{} (ok={}) | GoblinMain(tmpl={} b_main={} l_main={}) | saved Logs/village_crops/ & goblin_main_overlay.png",
        rep.gold,
        rep.elixir,
        rep.dark,
        rep.gems,
        rep.free_builders,
        rep.total_builders,
        rep.ok,
        bot.auto_upgrade_assets.goblin_builders.len(),
        fmt_g(gb_main),
        fmt_g(gl_main)
    ))
}

/// Vision Tester: jalankan full loop Auto-Upgrade (`wait_main_screen` -> `run_auto_upgrade`)
/// memakai konfigurasi profil aktif, dengan opsi `dry_run` (`test_mode = true`).
pub async fn test_auto_upgrade_full(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    let was_enabled = bot.auto_upgrade_config.enabled;
    bot.auto_upgrade_config.enabled = true;
    bot.auto_upgrade_config.test_mode = dry_run;
    if !was_enabled {
        tracing::info!(
            "VisionTester: Auto-Upgrade is OFF in config, temporarily enabled for this test"
        );
    }
    tracing::info!(
        "VisionTester: Auto-Upgrade full loop START (dry_run={}, th={}, potion={})",
        dry_run,
        bot.auto_upgrade_config.town_hall_level,
        bot.auto_upgrade_config.use_builder_potion
    );

    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        if !bot.package.is_empty() {
            let _ = bot.emulator.ensure_app_running(&bot.package).await?;
        }
        crate::screen::wait_main_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            std::time::Duration::from_secs(30),
        )
        .await?;
        crate::auto_upgrade::runner::run_auto_upgrade(bot).await
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(()) => {
            let found = bot.auto_upgrade_session.borrow().found_new_upgrade;
            let rep = bot.last_village_report.clone().unwrap_or_default();
            Ok(format!(
                "Auto-Upgrade {} selesai | found_new_upgrade={} | G:{} E:{} D:{} Builders:{}/{}",
                if dry_run { "(DRY-RUN)" } else { "(LIVE)" },
                found,
                rep.gold,
                rep.elixir,
                rep.dark,
                rep.free_builders,
                rep.total_builders
            ))
        }
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Auto-Upgrade test dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: jalankan khusus `run_wall_upgrade` (`wait_main_screen` -> `run_wall_upgrade`)
/// memakai konfigurasi profil aktif, dengan opsi `dry_run` (`test_mode = true`).
pub async fn test_wall_upgrade_full(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    let was_enabled = bot.auto_upgrade_config.walls.enabled;
    bot.auto_upgrade_config.walls.enabled = true;
    bot.auto_upgrade_config.test_mode = dry_run;
    if !was_enabled {
        tracing::info!(
            "VisionTester: Auto-upgrade Walls is OFF in config, temporarily enabled for this test"
        );
    }
    tracing::info!(
        "VisionTester: Wall Upgrade START (dry_run={}, useG={}, minG={}, useE={}, minE={})",
        dry_run,
        bot.auto_upgrade_config.walls.use_gold,
        bot.auto_upgrade_config.walls.min_gold,
        bot.auto_upgrade_config.walls.use_elixir,
        bot.auto_upgrade_config.walls.min_elixir
    );

    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        if !bot.package.is_empty() {
            let _ = bot.emulator.ensure_app_running(&bot.package).await?;
        }
        crate::screen::wait_main_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            std::time::Duration::from_secs(30),
        )
        .await?;
        crate::auto_upgrade::walls::run_wall_upgrade(bot).await
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(upgraded) => {
            let rep = bot.last_village_report.clone().unwrap_or_default();
            Ok(format!(
                "Wall Upgrade {} selesai | upgraded={} | G:{} E:{} Builders:{}/{}",
                if dry_run { "(DRY-RUN)" } else { "(LIVE)" },
                upgraded,
                rep.gold,
                rep.elixir,
                rep.free_builders,
                rep.total_builders
            ))
        }
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Wall Upgrade test dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

async fn converge_before_own_th_test(bot: &mut crate::Bot) -> Result<()> {
    let img = crate::screen::capture_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &img, &bot.screen_cfg);
    if step != crate::screen::ScreenStep::MainScreen {
        return Ok(());
    }
    if crate::screen::detect_main_kind(&analyzer, &img, &bot.screen_cfg)
        != crate::screen::MainKind::Normal
    {
        return Ok(());
    }
    let res = crate::village::view::converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    if !res.scenery.is_empty() {
        if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&res.scenery)
            .map(crate::village::scenery::resolve_ref_1080)
        {
            bot.village_diamond = Some(diamond);
        }
    }
    Ok(())
}

/// Vision Tester: jalankan full loop Donate (`open_clan_chat` -> opsional Request CC ->
/// `run_donate_cc_in_open_chat` -> `close_clan_chat`), bisa dihentikan via `bot.control`.
pub async fn test_donate_full(bot: &mut crate::Bot, include_request: bool) -> Result<String> {
    tracing::info!(
        "VisionTester: Donate full loop START (include_request={}, conf={:.2})",
        include_request,
        bot.config.advanced.template_confidence
    );

    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        if !bot.package.is_empty() {
            let _ = bot.emulator.ensure_app_running(&bot.package).await?;
        }

        if !bot.screenshot_path.as_os_str().is_empty() {
            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        }
        let mut screen = bot.capture.capture(None).await?;
        let analyzer = xbemod_vision::ColorAnalyzer::new();
        let mut step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
        if !matches!(
            step,
            crate::screen::ScreenStep::MainScreen | crate::screen::ScreenStep::ChatDrawer
        ) {
            crate::screen::wait_main_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                std::time::Duration::from_secs(30),
            )
            .await?;
            if !bot.screenshot_path.as_os_str().is_empty() {
                bot.emulator.take_screenshot(&bot.screenshot_path).await?;
            }
            screen = bot.capture.capture(None).await?;
            step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
        }

        let badge = if step == crate::screen::ScreenStep::MainScreen {
            crate::donate::check_chat_badge(&screen, &bot.screen_cfg)
        } else {
            None
        };
        let elixir = if step == crate::screen::ScreenStep::MainScreen {
            let vcfg = crate::village::report::VillageConfig::default();
            let ocr = bot.auto_upgrade_ocr.borrow();
            crate::village::report::read_main_elixir_from_image(
                &screen,
                &ocr,
                &vcfg,
                &bot.screen_cfg,
            )
        } else {
            None
        };
        tracing::info!(
            "VisionTester [Donate Full]: start step={:?}, badge={:?}, elixir={:?}",
            step,
            badge,
            elixir
        );

        if !crate::donate::open_clan_chat(bot).await? {
            return Ok("Donate Full Loop: gagal membuka ChatDrawer (pastikan MainScreen Normal & clan tersedia)".to_string());
        }

        let req_sent = if include_request {
            crate::donate::run_request_cc_in_open_chat(bot).await?
        } else {
            false
        };
        let served = crate::donate::run_donate_cc_in_open_chat(bot).await?;
        crate::donate::close_clan_chat(bot).await?;

        Ok(format!(
            "Donate Full Loop selesai | served={} request(s) | req_sent={} | badge={:?} | elixir={:?}",
            served, req_sent, badge, elixir
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(summary) => Ok(summary),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Donate full loop dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: deteksi own-TH level dari MainScreen Normal (simpan overlay ke Logs/village_crops/own_th_overlay.png).
pub async fn test_detect_own_th(
    bot: &mut crate::Bot,
) -> Result<Option<crate::village::townhall::OwnThMatch>> {
    converge_before_own_th_test(bot).await?;
    crate::village::townhall::detect_own_th_level(bot, true).await
}

/// Vision Tester: deteksi own-TH level beserta diagnostic near-miss saat template belum cocok.
pub async fn test_detect_own_th_with_probe(
    bot: &mut crate::Bot,
) -> Result<crate::village::townhall::ThProbeOutcome> {
    converge_before_own_th_test(bot).await?;
    crate::village::townhall::detect_own_th_level_with_probe(bot, true).await
}

/// Vision Tester: locate Main Village Clan Castle inside diamond (saves locate_cc_raw.png & locate_cc_overlay.png).
pub async fn test_locate_clan_castle_with_probe(
    bot: &mut crate::Bot,
) -> Result<crate::village::treasury::ClanCastleProbeOutcome> {
    converge_before_own_th_test(bot).await?;
    crate::village::treasury::locate_clan_castle_with_probe(bot, true).await
}

/// Vision Tester: converge -> locate CC -> tap adjusted center (x-15, y+15) -> save cc_modal_raw.png.
pub async fn test_tap_clan_castle_modal(
    bot: &mut crate::Bot,
) -> Result<String> {
    converge_before_own_th_test(bot).await?;
    let outcome = crate::village::treasury::locate_clan_castle_with_probe(bot, true).await?;
    let Some(hit) = outcome.best else {
        return Ok(format!(
            "Tap CC -> NOT FOUND ({} tmpl)",
            outcome.template_count
        ));
    };
    let projected = crate::village::treasury::cc_norm_to_screen(hit.norm_pos, hit.diamond, hit.zoom);
    crate::helpers::click::tap(&*bot.emulator, hit.click_pos.0, hit.click_pos.1).await?;
    crate::helpers::click::wait_ms(900).await;
    let modal = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let dbg_dir = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = modal.save(dbg_dir.join("cc_modal_raw.png"));
    Ok(format!(
        "Tap CC -> tmpl={} conf={:.2} match=({},{}) click=({},{}) norm=({:.1},{:.1}) zoom={:.3} roundtrip=({},{}) | saved Logs/village_crops/cc_modal_raw.png",
        hit.template_name,
        hit.confidence,
        hit.center.0,
        hit.center.1,
        hit.click_pos.0,
        hit.click_pos.1,
        hit.norm_pos.0,
        hit.norm_pos.1,
        hit.zoom,
        projected.0,
        projected.1
    ))
}

/// Vision Tester: converge -> locate CC -> tap CC -> wait 1s -> click treasury_btn -> wait 1s -> click random collect_btn -> click_away.
pub async fn test_collect_treasury(bot: &mut crate::Bot) -> Result<String> {
    converge_before_own_th_test(bot).await?;
    match crate::village::treasury::locate_and_collect_treasury(bot, true).await? {
        crate::village::treasury::TreasuryOutcome::Collected {
            cc_click,
            treasury_pos,
            treasury_conf,
            collect_conf,
        } => Ok(format!(
            "Collect Treasury -> COLLECTED cc=({},{}) treasury=({},{})[conf={:.2}] collect_conf={:.2} | saved treasury_btn_overlay.png, treasury_collect_overlay.png",
            cc_click.0, cc_click.1, treasury_pos.0, treasury_pos.1, treasury_conf, collect_conf
        )),
        crate::village::treasury::TreasuryOutcome::TreasuryBtnNotFound { cc_click, best_conf } => Ok(format!(
            "Collect Treasury -> treasury_btn NOT FOUND after cc=({},{}) (best_conf={:?}) | saved treasury_btn_overlay.png",
            cc_click.0, cc_click.1, best_conf
        )),
        crate::village::treasury::TreasuryOutcome::CollectBtnDisabled {
            cc_click,
            treasury_pos,
            collect_conf,
            green_ratio,
            avg_sat,
        } => Ok(format!(
            "Collect Treasury -> collect_btn DISABLED (grey) (cc=({},{}), treasury=({},{}), conf={:.2}, green={:.1}%, sat={:.3}) | saved treasury_collect_overlay.png",
            cc_click.0,
            cc_click.1,
            treasury_pos.0,
            treasury_pos.1,
            collect_conf,
            green_ratio * 100.0,
            avg_sat
        )),
        crate::village::treasury::TreasuryOutcome::CollectBtnNotFound { cc_click, treasury_pos, best_conf } => Ok(format!(
            "Collect Treasury -> collect_btn NOT FOUND (cc=({},{}), treasury=({},{}), best_conf={:?}) | saved treasury_collect_overlay.png",
            cc_click.0, cc_click.1, treasury_pos.0, treasury_pos.1, best_conf
        )),
        crate::village::treasury::TreasuryOutcome::CcNotFound { template_count } => Ok(format!(
            "Collect Treasury -> CC NOT FOUND ({} tmpl in clan_castle/)",
            template_count
        )),
        crate::village::treasury::TreasuryOutcome::MissingTemplate(p) => Ok(format!(
            "Collect Treasury -> MISSING TEMPLATE {}",
            p
        )),
    }
}

/// Vision Tester: zoom-out + converge -> find barrel.png in (50,100,300,200) -> tap -> verify BoostSupertroopWindow.
pub async fn test_open_super_troop_barrel(bot: &mut crate::Bot) -> Result<String> {
    use crate::village::super_troop::{fmt_rgb_hex, open_super_troop_window, OpenBarrelOutcome};
    match open_super_troop_window(bot, true).await? {
        OpenBarrelOutcome::AlreadyOpen => Ok(
            "Open Barrel -> BoostSupertroopWindow is already open (no tap needed).".to_string(),
        ),
        OpenBarrelOutcome::AlreadyBoostedByBar {
            template,
            barrel_pos,
            conf,
            bar1_rgb,
        } => Ok(format!(
            "Open Barrel -> ALREADY BOOSTED (bar1_3x3=true) tmpl={} barrel=({},{}) conf={:.3} rgb={}",
            template,
            barrel_pos.0,
            barrel_pos.1,
            conf,
            fmt_rgb_hex(bar1_rgb)
        )),
        OpenBarrelOutcome::Opened {
            template,
            barrel_pos,
            conf,
            waited_ms,
            bar1_present,
            diag_bar1,
        } => Ok(format!(
            "Open Barrel -> OPENED BoostSupertroopWindow! tmpl={} barrel=({},{}) conf={:.3} waited={}ms bar1_3x3({},{})={} ({}) | saved super_troop_barrel_overlay.png, super_troop_window_raw.png",
            template,
            barrel_pos.0,
            barrel_pos.1,
            conf,
            waited_ms,
            barrel_pos.0 - 8,
            barrel_pos.1 - 30,
            bar1_present,
            fmt_rgb_hex(diag_bar1),
        )),
        OpenBarrelOutcome::WindowTimeout {
            template,
            barrel_pos,
            conf,
            waited_ms,
            last_step,
            px1,
            px2,
        } => Ok(format!(
            "Open Barrel -> TIMEOUT waiting BoostSupertroopWindow after {}ms | tmpl={} barrel=({},{}) conf={:.3} last_step={:?} px(455,120)={} (exp #BD2324) px(920,147)={} (exp #D0191D) | saved super_troop_barrel_overlay.png, super_troop_window_raw.png",
            waited_ms,
            template,
            barrel_pos.0,
            barrel_pos.1,
            conf,
            last_step,
            fmt_rgb_hex(px1),
            fmt_rgb_hex(px2)
        )),
        OpenBarrelOutcome::BarrelNotFound { best_template, best_conf } => Ok(format!(
            "Open Barrel -> barrel*.png NOT FOUND in (50,100,300,200) best_tmpl={:?} best_conf={:?} | saved super_troop_barrel_overlay.png",
            best_template, best_conf
        )),
        OpenBarrelOutcome::MissingTemplate(p) => Ok(format!("Open Barrel -> MISSING TEMPLATE {}", p)),
        OpenBarrelOutcome::NotMainNormal(step) => Ok(format!(
            "Open Barrel -> ABORTED: expected Normal MainScreen, got {:?}",
            step
        )),
    }
}

/// Vision Tester: in open BoostSupertroopWindow, check timer (d/h/m) & activate the first unboosted target.
pub async fn test_scan_super_troops(bot: &mut crate::Bot) -> Result<String> {
    use crate::village::super_troop::{
        activate_super_troop_from_open_window, fmt_rgb_hex, ActivateOutcome, AlreadyBoostedEntry,
    };
    let fmt_boosted = |list: &[AlreadyBoostedEntry]| -> String {
        if list.is_empty() {
            "none".to_string()
        } else {
            list.iter()
                .map(|e| format!("{}@p{}[{} exp={:?}]", e.name, e.page, e.timer.state.label(), e.recorded_expiry))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let targets = bot.config.village.boost_super_troop_list.clone();
    let priority = bot.config.village.effective_super_troop_priority();
    match activate_super_troop_from_open_window(bot, &targets, priority, true).await? {
        ActivateOutcome::Activated {
            slot,
            matched,
            method,
            potion_avail,
            potion_avg_chroma,
            confirm_rgb,
            after_step,
            recorded_expiry,
            already_boosted,
        } => Ok(format!(
            "Activate Boost Super Troop -> ACTIVATED {} via {} (slot={}, page={}, pos=({},{}), conf={:.3}, potion_avail={}, ch={:.1}, confirm_rgb={}, exp={}, after_step={:?}) | ALREADY_BOOSTED=[{}] | saved super_troop_timer_overlay.png, super_troop_upgrade_overlay.png, super_troop_confirm_raw.png, super_troop_after_confirm.png",
            matched.name,
            method.as_str(),
            slot,
            matched.page,
            matched.center.0,
            matched.center.1,
            matched.conf,
            potion_avail,
            potion_avg_chroma,
            fmt_rgb_hex(Some(confirm_rgb)),
            recorded_expiry,
            after_step,
            fmt_boosted(&already_boosted)
        )),
        ActivateOutcome::AllAlreadyBoosted { slot, already_boosted } => Ok(format!(
            "Activate Boost Super Troop -> ALL ALREADY BOOSTED (slot={}) [{}] | saved super_troop_timer_overlay.png",
            slot,
            fmt_boosted(&already_boosted)
        )),
        ActivateOutcome::UpgradeWindowTimeout { matched, last_step } => Ok(format!(
            "Activate Boost Super Troop -> TIMEOUT waiting UpgradeWindow after tapping {} at ({},{}) (last_step={:?}) | saved super_troop_upgrade_overlay.png",
            matched.name, matched.center.0, matched.center.1, last_step
        )),
        ActivateOutcome::ConfirmPixelMismatch {
            matched,
            method,
            potion_avail,
            potion_avg_chroma,
            expected,
            actual,
            max_diff,
        } => Ok(format!(
            "Activate Boost Super Troop -> CONFIRM PIXEL MISMATCH for {} via {} (potion_avail={}, ch={:.1}, px(525,565)={} exp={} max_diff={:?}) | saved super_troop_upgrade_overlay.png, super_troop_confirm_raw.png",
            matched.name,
            method.as_str(),
            potion_avail,
            potion_avg_chroma,
            fmt_rgb_hex(actual),
            fmt_rgb_hex(Some(expected)),
            max_diff
        )),
        ActivateOutcome::TroopNotFound { missing, already_boosted, pages_scanned, reached_end } => {
            let miss_str = missing
                .iter()
                .map(|(n, c)| match c {
                    Some(v) => format!("{}(best={:.3})", n, v),
                    None => format!("{}(no_hit)", n),
                })
                .collect::<Vec<_>>()
                .join(", ");
            Ok(format!(
                "Activate Boost Super Troop -> NOT FOUND (pages={}, end={}, missing=[{}], already_boosted=[{}]) | saved Logs/village_crops/super_troop_scan_p*.png",
                pages_scanned,
                reached_end,
                miss_str,
                fmt_boosted(&already_boosted)
            ))
        }
        ActivateOutcome::WindowNotOpen(step) => Ok(format!(
            "Activate Boost Super Troop -> ABORTED: expected BoostSupertroopWindow open, got {:?}",
            step
        )),
        ActivateOutcome::NoTargetsSelected => Ok(
            "Activate Boost Super Troop -> ABORTED: no Super Troops selected in Village settings (max 2)."
                .to_string(),
        ),
        ActivateOutcome::MissingTemplate(p) => Ok(format!(
            "Activate Boost Super Troop -> MISSING TEMPLATE {}",
            p
        )),
    }
}

/// Vision Tester: in open ArmyOverviewWindow, detect activate.png in (470,290,545,45), tap, wait 1s,
/// verify pixel (820,180)==#EB1115, match potion/DE icon in (325,500,420,90), and tap payment ROI.
pub async fn test_army_overview_super_troop(bot: &mut crate::Bot) -> Result<String> {
    use crate::village::super_troop::{
        fmt_rgb_hex, try_boost_super_troop_in_army_overview, ArmyOverviewBoostOutcome,
    };
    let priority = bot.config.village.effective_super_troop_priority();
    match try_boost_super_troop_in_army_overview(bot, priority, true).await? {
        ArmyOverviewBoostOutcome::ActivateButtonNotFound { best_conf } => Ok(format!(
            "Army Overview Boost -> activate.png NOT FOUND in (470,290,545,45) best_conf={:?} | saved army_st_activate_overlay.png",
            best_conf
        )),
        ArmyOverviewBoostOutcome::BoostWindowNotOpened {
            activate_pos,
            activate_conf,
            actual_rgb,
            expected_rgb,
            max_diff,
        } => Ok(format!(
            "Army Overview Boost -> POPUP PIXEL MISMATCH after tap ({},{}) conf={:.3} | px(820,180)={} exp={} max_diff={:?} | saved army_st_activate_overlay.png, army_st_popup_raw.png",
            activate_pos.0,
            activate_pos.1,
            activate_conf,
            fmt_rgb_hex(actual_rgb),
            fmt_rgb_hex(Some(expected_rgb)),
            max_diff
        )),
        ArmyOverviewBoostOutcome::PaymentButtonNotFound {
            activate_pos,
            priority,
            potion_conf,
            de_conf,
        } => Ok(format!(
            "Army Overview Boost -> PAYMENT BUTTON NOT FOUND (activate=({},{}), priority={:?}, potion_conf={:?}, de_conf={:?}) | saved army_st_activate_overlay.png, army_st_popup_raw.png, army_st_pay_overlay.png",
            activate_pos.0,
            activate_pos.1,
            priority,
            potion_conf,
            de_conf
        )),
        ArmyOverviewBoostOutcome::PaymentClicked {
            activate_pos,
            activate_conf,
            check_rgb,
            method,
            priority,
            potion_conf,
            de_conf,
            clicked_pos,
            after_step,
        } => Ok(format!(
            "Army Overview Boost -> CLICKED {} at ({},{}) | activate=({},{}) conf={:.3} px(820,180)={} priority={:?} potion_conf={:?} de_conf={:?} after_step={:?} | saved army_st_activate_overlay.png, army_st_popup_raw.png, army_st_pay_overlay.png, army_st_after_pay.png",
            method.as_str(),
            clicked_pos.0,
            clicked_pos.1,
            activate_pos.0,
            activate_pos.1,
            activate_conf,
            fmt_rgb_hex(Some(check_rgb)),
            priority,
            potion_conf,
            de_conf,
            after_step
        )),
        ArmyOverviewBoostOutcome::MissingTemplate(p) => Ok(format!(
            "Army Overview Boost -> MISSING TEMPLATE {}",
            p
        )),
    }
}

fn draw_rect_bounds(
    img: &mut xbemod_vision::Image,
    bounds: (i32, i32, i32, i32),
    color: (u8, u8, u8, u8),
    thickness: i32,
) {
    let w = (bounds.2 - bounds.0).max(0) as u32;
    let h = (bounds.3 - bounds.1).max(0) as u32;
    if w > 0 && h > 0 {
        crate::helpers::pixels::draw_rect(img, bounds.0, bounds.1, w, h, color, thickness);
    }
}

fn draw_boat_probe(
    screen: &xbemod_vision::Image,
    overlay: &mut xbemod_vision::Image,
    det: &crate::builderbase::BoatDetection,
    roi_color: (u8, u8, u8, u8),
) -> String {
    draw_rect_bounds(overlay, det.search_rect, roi_color, 2);
    if det.fallback_rect.2 > 0 && det.fallback_rect.3 > 0 {
        crate::helpers::pixels::draw_rect(
            overlay,
            det.fallback_rect.0,
            det.fallback_rect.1,
            det.fallback_rect.2,
            det.fallback_rect.3,
            (0, 220, 255, 255),
            2,
        );
    }
    let scanned = det.template_paths.len();
    if let Some(m) = &det.template_match {
        let (cx, cy) = m.center();
        let name = Path::new(&det.template_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&det.template_path);
        crate::helpers::pixels::draw_rect(overlay, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
        return format!(
            "{}:TEMPLATE[{}]@({},{},conf={:.2},scanned={})",
            det.direction, name, cx, cy, m.confidence, scanned
        );
    }

    let mut near_miss: Option<(String, xbemod_vision::Match)> = None;
    if det.template_exists {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![0.95, 1.0, 1.05],
            ..Default::default()
        };
        for tmpl_path in &det.template_paths {
            if let Ok(t) = Template::load(Path::new(tmpl_path)) {
                if let Some(cand) = probe.find_best_region(screen, &t, det.search_rect) {
                    if near_miss
                        .as_ref()
                        .map_or(true, |(_, best)| cand.confidence > best.confidence)
                    {
                        let name = Path::new(tmpl_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(tmpl_path)
                            .to_string();
                        near_miss = Some((name, cand));
                    }
                }
            }
        }
    }

    if let Some((nm_name, nm)) = near_miss {
        let (cx, cy) = nm.center();
        crate::helpers::pixels::draw_rect(overlay, nm.x, nm.y, nm.w, nm.h, (255, 70, 70, 255), 2);
        format!(
            "{}:{}(target={:?}, near_miss[{}]={:.2}@({},{}), scanned={})",
            det.direction, det.source, det.target, nm_name, nm.confidence, cx, cy, scanned
        )
    } else {
        format!(
            "{}:{}(target={:?}, tmpl_exists={}, scanned={})",
            det.direction, det.source, det.target, det.template_exists, scanned
        )
    }
}

/// Vision Tester: inspect MainKind & Boat detection (`boat_to_builder*.png` / `boat_to_main*.png` + fallback rects),
/// saving raw + overlay to `Logs/builderbase_crops/boat_overlay.png`.
pub async fn test_builderbase_boat_detect(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("builderbase_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("boat_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };

    let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
    let mut overlay = screen.clone();

    let boat_desc = match kind {
        crate::screen::MainKind::Normal => {
            let det = crate::builderbase::detect_boat_to_builder(
                &screen,
                &roi,
                bot.screen_cfg.main_boat_to_builder,
            );
            draw_boat_probe(&screen, &mut overlay, &det, (255, 220, 0, 255))
        }
        crate::screen::MainKind::Builder => {
            let det = crate::builderbase::detect_boat_to_main(
                &screen,
                &roi,
                bot.screen_cfg.builder_boat_to_main,
            );
            draw_boat_probe(&screen, &mut overlay, &det, (255, 220, 0, 255))
        }
        crate::screen::MainKind::Unknown => {
            let d1 = crate::builderbase::detect_boat_to_builder(
                &screen,
                &roi,
                bot.screen_cfg.main_boat_to_builder,
            );
            let d2 = crate::builderbase::detect_boat_to_main(
                &screen,
                &roi,
                bot.screen_cfg.builder_boat_to_main,
            );
            format!(
                "{} | {}",
                draw_boat_probe(&screen, &mut overlay, &d1, (255, 220, 0, 255)),
                draw_boat_probe(&screen, &mut overlay, &d2, (255, 120, 0, 255))
            )
        }
    };

    let _ = overlay.save(dbg_dir.join("boat_overlay.png"));
    Ok(format!(
        "Screen={:?}({:?}) | {} | saved Logs/builderbase_crops/boat_overlay.png",
        step, kind, boat_desc
    ))
}

/// Vision Tester: live roundtrip Boat switch (`MainKind::Normal` -> `MainKind::Builder` -> `MainKind::Normal`)
/// using responsive 5s polling + retry.
pub async fn test_builderbase_switch_roundtrip(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let t0 = std::time::Instant::now();
        let to_bb = crate::builderbase::switch_to_builder_base(bot, std::time::Duration::from_secs(30)).await?;
        let bb_ms = t0.elapsed().as_millis();
        if !to_bb {
            return Ok(format!(
                "Switch Roundtrip gagal pada Normal->Builder ({}ms). Cek Logs/builderbase_crops/boat_overlay.png atau template boat_to_builder.png",
                bb_ms
            ));
        }

        crate::control::sleep_control(std::time::Duration::from_millis(600)).await?;

        let t1 = std::time::Instant::now();
        let to_main = crate::builderbase::switch_to_main_village(bot, std::time::Duration::from_secs(30)).await?;
        let main_ms = t1.elapsed().as_millis();
        if !to_main {
            return Ok(format!(
                "Normal->Builder OK ({}ms), tapi Builder->Normal GAGAL ({}ms). Cek template boat_to_main.png / builder_boat_to_main",
                bb_ms, main_ms
            ));
        }

        bot.force_zoomout_on_converge = true;
        let tc = std::time::Instant::now();
        let cv = crate::village::view::converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
        bot.needs_converge = false;
        let conv_ms = tc.elapsed().as_millis();
        Ok(format!(
            "Switch Roundtrip OK | Normal->Builder={}ms | Builder->Normal={}ms | Converge={}ms ok={} scenery={} zoom={:.3}",
            bb_ms, main_ms, conv_ms, cv.success, cv.scenery, cv.zoom
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Builder Base switch roundtrip dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: scan Builder Base diamond (`BL`/`BH`), `bb_gold`, `bb_elixir`, `bb_gems`, `elixir_cart`,
/// and `clock_tower`, saving overlay to `Logs/builderbase_crops/collect_overlay.png`.
/// Set `execute_taps = true` to actually tap the detected targets on Builder Base.
pub async fn test_builderbase_collect_scan(
    bot: &mut crate::Bot,
    execute_taps: bool,
) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("builderbase_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("collect_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };

    let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
    let vs = crate::village::size::get_village_size(&screen);
    let (hits, missing) =
        crate::builderbase::collect::scan_builder_base_collect_targets(&screen, vs.diamond, &roi);

    let mut overlay = screen.clone();
    if let Some((l, r, t, b)) = vs.diamond {
        let mid_x = (l + r) / 2;
        let mid_y = (t + b) / 2;
        crate::helpers::pixels::draw_line(&mut overlay, (mid_x, t), (r, mid_y), (0, 220, 255, 255), 2);
        crate::helpers::pixels::draw_line(&mut overlay, (r, mid_y), (mid_x, b), (0, 220, 255, 255), 2);
        crate::helpers::pixels::draw_line(&mut overlay, (mid_x, b), (l, mid_y), (0, 220, 255, 255), 2);
        crate::helpers::pixels::draw_line(&mut overlay, (l, mid_y), (mid_x, t), (0, 220, 255, 255), 2);
    }
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.elixir_cart_search_rect), (255, 165, 0, 255), 2);
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.clock_tower_search_rect), (255, 80, 220, 255), 1);

    let mut hit_desc = Vec::new();
    for h in &hits {
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            h.bbox.0,
            h.bbox.1,
            h.bbox.2,
            h.bbox.3,
            (0, 255, 0, 255),
            2,
        );
        hit_desc.push(format!("{}@({},{},{:.2})", h.label, h.tap_x, h.tap_y, h.confidence));
    }

    let ct_path = Path::new(crate::builderbase::roi::asset_paths::CLOCK_TOWER);
    let ct_desc = if xbemod_vision::assets::exists(ct_path) {
        if let Ok(tmpl) = Template::load(ct_path) {
            if let Some(m) = crate::helpers::image_search::match_in_rect(
                &screen,
                &tmpl,
                crate::helpers::image_search::rect_bounds(roi.clock_tower_search_rect),
                0.78,
            ) {
                let (cx, cy) = m.center();
                crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (255, 80, 220, 255), 2);
                format!("ClockTower@({},{},{:.2})", cx, cy, m.confidence)
            } else {
                "ClockTower:MISS".to_string()
            }
        } else {
            "ClockTower:LOAD_ERR".to_string()
        }
    } else {
        "ClockTower:NO_TMPL".to_string()
    };

    let _ = overlay.save(dbg_dir.join("collect_overlay.png"));

    let mut live_note = String::new();
    if execute_taps && kind == crate::screen::MainKind::Builder {
        let ctrl = std::sync::Arc::clone(&bot.control);
        let res = crate::control::scope_control(ctrl, async {
            crate::builderbase::collect::collect_builder_base(bot, &roi, false).await
        })
        .await?;
        live_note = format!(
            " | LIVE tapped={} cart={} ct={}",
            res.hits.len(),
            res.elixir_cart_collected,
            res.clock_tower_boosted
        );
    }

    Ok(format!(
        "Screen={:?}({:?}) scenery={} | hits={:?} | {} | missing={:?}{} | saved Logs/builderbase_crops/collect_overlay.png",
        step, kind, vs.scenery, hit_desc, ct_desc, missing, live_note
    ))
}

/// Vision Tester: scan (and optionally remove) Builder Base obstacles (`BL` / `BH`, shovel-safe).
/// Saves overlay to `Logs/builderbase_crops/bb_obstacles_overlay.png`.
pub async fn test_builderbase_obstacles_scan(
    bot: &mut crate::Bot,
    dry_run: bool,
    clear_stone: bool,
) -> Result<String> {
    let opts = crate::builderbase::obstacles::BbObstacleClearOptions {
        clear_normal: true,
        clear_stone,
        dry_run,
        ..Default::default()
    };
    let ctrl = std::sync::Arc::clone(&bot.control);
    let (_removed, msg) = crate::control::scope_control(ctrl, async {
        crate::builderbase::obstacles::clear_bb_obstacles_with_options(bot, opts).await
    })
    .await?;
    Ok(msg)
}

/// Vision Tester: inspect Builder Base HUD (`BG`/`BE`/`GEM`/`MasterBuilders`) and run BB upgrade scan
/// (`dry_run = true` scans without tapping Upgrade), saving HUD overlay to `Logs/builderbase_crops/upgrade_hud_overlay.png`.
pub async fn test_builderbase_upgrade_scan(
    bot: &mut crate::Bot,
    dry_run: bool,
) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("builderbase_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("upgrade_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };

    let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
    let mut overlay = screen.clone();
    for (r, col) in [
        (roi.bb_gold_hud, (255, 220, 0, 255)),
        (roi.bb_elixir_hud, (255, 80, 220, 255)),
        (roi.bb_gems_hud, (0, 255, 140, 255)),
        (roi.bb_builders_hud, (0, 220, 255, 255)),
    ] {
        crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, col, 2);
    }
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        bot.auto_upgrade_roi.builder_btn_rect.0,
        bot.auto_upgrade_roi.builder_btn_rect.1,
        bot.auto_upgrade_roi.builder_btn_rect.2,
        bot.auto_upgrade_roi.builder_btn_rect.3,
        (255, 140, 0, 255),
        2,
    );
    let _ = overlay.save(dbg_dir.join("upgrade_hud_overlay.png"));

    let hud_rep = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        crate::builderbase::upgrade::read_bb_report_from_image(&screen, &ocr, &roi, &bot.screen_cfg)
    };

    if kind != crate::screen::MainKind::Builder && step != crate::screen::ScreenStep::BuilderMenu {
        return Ok(format!(
            "Screen={:?}({:?}) | bukan Builder Base (pindah ke BB dulu untuk scan BuilderMenu) | saved Logs/builderbase_crops/upgrade_hud_overlay.png",
            step, kind
        ));
    }

    let ctrl = std::sync::Arc::clone(&bot.control);
    let res = crate::control::scope_control(ctrl, async {
        crate::builderbase::upgrade::run_builder_base_upgrade(bot, &roi, dry_run).await
    })
    .await?;

    Ok(format!(
        "BB Upgrade ({}) | BG={} BE={} GEM={} Builders={}/{} | tab={:?} hdr={:?} | bld_cand={} lab_cand={} | upgraded(bld={}, lab={}) | saved Logs/builderbase_crops/upgrade_hud_overlay.png",
        if dry_run { "DRY-RUN" } else { "LIVE" },
        hud_rep.gold.max(res.report.gold),
        hud_rep.elixir.max(res.report.elixir),
        hud_rep.gems.max(res.report.gems),
        res.report.free_builders,
        res.report.total_builders,
        res.active_tab,
        res.drawer_header,
        res.buildings_candidates,
        res.lab_candidates,
        res.buildings_upgraded,
        res.lab_upgraded
    ))
}

/// Vision Tester: jalankan khusus `run_bb_wall_upgrade` (2-pass BB Builder Menu, max 8 scroll).
pub async fn test_builderbase_wall_upgrade(
    bot: &mut crate::Bot,
    dry_run: bool,
) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };
    if kind != crate::screen::MainKind::Builder && step != crate::screen::ScreenStep::BuilderMenu {
        return Ok(format!(
            "Screen={:?}({:?}) | bukan Builder Base (pindah ke BB dulu untuk Test BB Upgrade Wall)",
            step, kind
        ));
    }

    let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
    let ctrl = std::sync::Arc::clone(&bot.control);
    let upgraded = crate::control::scope_control(ctrl, async {
        crate::builderbase::walls::run_bb_wall_upgrade(bot, &roi, dry_run).await
    })
    .await?;

    Ok(format!(
        "BB Upgrade Wall ({}) | upgraded={} | overlay: Logs/builderbase_crops/bb_wall_confirm_overlay.png",
        if dry_run { "DRY-RUN" } else { "LIVE" },
        upgraded
    ))
}

/// Vision Tester: detect Builder Base MainScreen + VillageReportBB (BG/BE/GEM/Builders)
/// + Star Bonus availability (`bb_star_bonus_rect`), saving overlay to
/// `Logs/builderbase_crops/bb_main_status_overlay.png`.
pub async fn test_builderbase_main_status_and_stars(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("builderbase_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("bb_main_status_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };

    let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
    let (rep, star_info) = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        let rep = crate::builderbase::upgrade::read_bb_report_from_image(&screen, &ocr, &roi, &bot.screen_cfg);
        let star_info = crate::builderbase::attack::inspect_bb_star_bonus(&screen, &ocr, &roi);
        (rep, star_info)
    };
    let star_avail = star_info.available;

    let mut overlay = screen.clone();
    for (r, col) in [
        (roi.bb_gold_hud, (255, 220, 0, 255)),
        (roi.bb_elixir_hud, (255, 80, 220, 255)),
        (roi.bb_gems_hud, (0, 255, 140, 255)),
        (roi.bb_builders_hud, (0, 220, 255, 255)),
    ] {
        crate::helpers::pixels::draw_rect(&mut overlay, r.0, r.1, r.2, r.3, col, 2);
    }
    let star_col = if star_avail { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        roi.bb_star_bonus_rect.0,
        roi.bb_star_bonus_rect.1,
        roi.bb_star_bonus_rect.2,
        roi.bb_star_bonus_rect.3,
        star_col,
        2,
    );
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        roi.bb_attack_btn.0,
        roi.bb_attack_btn.1,
        roi.bb_attack_btn.2,
        roi.bb_attack_btn.3,
        (80, 180, 255, 255),
        2,
    );
    for (idx, p) in bot.screen_cfg.builder_base_attack.iter().enumerate() {
        if p.is_calibrated() {
            let ok = analyzer.color_at(&screen, p.x, p.y, p.color, bot.screen_cfg.tolerance);
            let c = if ok { (0, 255, 90, 255) } else { (255, 65, 65, 255) };
            crate::helpers::pixels::draw_rect(&mut overlay, p.x as i32 - 5, p.y as i32 - 5, 11, 11, c, 2);
            crate::helpers::pixels::draw_text_5x7(
                &mut overlay,
                p.x as i32 - 5,
                (p.y as i32 - 14).max(2),
                &format!("BB{}", idx),
                1,
                c,
            );
        }
    }
    let _ = overlay.save(dbg_dir.join("bb_main_status_overlay.png"));

    Ok(format!(
        "Screen={:?}({:?}) | VillageReportBB: BG={} BE={} GEM={} Builders={}/{} ok={} | StarBonus={} (ocr={:?}/{:?} raw={:?}) | saved Logs/builderbase_crops/bb_main_status_overlay.png",
        step,
        kind,
        rep.gold,
        rep.elixir,
        rep.gems,
        rep.free_builders,
        rep.total_builders,
        rep.ok,
        if star_avail { "AVAIL" } else { "DONE/NONE" },
        star_info.current,
        star_info.target,
        star_info.raw_text
    ))
}

/// Vision Tester: click the Builder Base Attack button and verify `StartAttackWindow` (`Find Now!` page),
/// without tapping `Find Now!`. Saves overlay to `Logs/builderbase_crops/bb_find_now_overlay.png`.
pub async fn test_builderbase_attack_open_find_now(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
        let analyzer = xbemod_vision::ColorAnalyzer::new();
        let dbg_dir = xbemod_common::logs_path("builderbase_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);

        let initial = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let mut step = crate::screen::detect_screen(&analyzer, &initial, &bot.screen_cfg);
        let mut kind = if step == crate::screen::ScreenStep::MainScreen {
            crate::screen::detect_main_kind(&analyzer, &initial, &bot.screen_cfg)
        } else {
            crate::screen::MainKind::Unknown
        };

        let mut tapped_attack = false;
        let t0 = std::time::Instant::now();
        let mut screen = initial;

        if step == crate::screen::ScreenStep::MainScreen && kind == crate::screen::MainKind::Builder
        {
            crate::helpers::click::tap_rect_random(&*bot.emulator, roi.bb_attack_btn).await?;
            tapped_attack = true;
            for _ in 0..16 {
                crate::control::sleep_control(std::time::Duration::from_millis(450)).await?;
                screen = crate::helpers::pixels::grab_screen(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                )
                .await?;
                step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
                if step == crate::screen::ScreenStep::StartAttackWindow {
                    break;
                }
            }
        } else if step != crate::screen::ScreenStep::StartAttackWindow {
            return Ok(format!(
                "Screen={:?}({:?}) | harus di MainScreen(Builder) atau StartAttackWindow untuk test ini",
                step, kind
            ));
        }

        let elapsed_ms = t0.elapsed().as_millis();
        kind = if step == crate::screen::ScreenStep::MainScreen {
            crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
        } else {
            crate::screen::MainKind::Unknown
        };

        let (rx, ry, rw, rh) = roi.bb_find_now_btn;
        let x0 = rx.max(0) as u32;
        let y0 = ry.max(0) as u32;
        let x1 = (rx + rw as i32).min(screen.width() as i32).max(0) as u32;
        let y1 = (ry + rh as i32).min(screen.height() as i32).max(0) as u32;
        let mut green_px = 0usize;
        for y in (y0..y1).step_by(2) {
            for x in (x0..x1).step_by(2) {
                let p = screen.get_pixel(x, y).0;
                if p[1] >= 165 && p[1] >= p[0].saturating_add(30) && p[1] >= p[2].saturating_add(65) {
                    green_px += 1;
                }
            }
        }
        let find_now_ready =
            step == crate::screen::ScreenStep::StartAttackWindow && green_px >= 60;

        let mut overlay = screen.clone();
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            roi.bb_attack_btn.0,
            roi.bb_attack_btn.1,
            roi.bb_attack_btn.2,
            roi.bb_attack_btn.3,
            (80, 180, 255, 255),
            2,
        );
        let fn_col = if find_now_ready { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
        crate::helpers::pixels::draw_rect(&mut overlay, rx, ry, rw, rh, fn_col, 2);
        for (idx, p) in bot.screen_cfg.start_attack_window.iter().enumerate() {
            if p.is_calibrated() {
                let ok = analyzer.color_at(&screen, p.x, p.y, p.color, bot.screen_cfg.tolerance);
                let c = if ok { (0, 255, 90, 255) } else { (255, 65, 65, 255) };
                crate::helpers::pixels::draw_rect(&mut overlay, p.x as i32 - 5, p.y as i32 - 5, 11, 11, c, 2);
                crate::helpers::pixels::draw_text_5x7(
                    &mut overlay,
                    p.x as i32 - 5,
                    (p.y as i32 - 14).max(2),
                    &format!("SA{}", idx),
                    1,
                    c,
                );
            }
        }
        let _ = overlay.save(dbg_dir.join("bb_find_now_overlay.png"));

        Ok(format!(
            "Screen={:?}({:?}) | tapped_attack={} ({}ms) | StartAttackWindow={} | FindNow_btn={:?} green_px={} ready={} | saved Logs/builderbase_crops/bb_find_now_overlay.png",
            step,
            kind,
            tapped_attack,
            elapsed_ms,
            step == crate::screen::ScreenStep::StartAttackWindow,
            roi.bb_find_now_btn,
            green_px,
            find_now_ready
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Test BB Attack -> Find Now dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}
/// Vision Tester: run 1 full Builder Base attack loop from `MainScreen(Builder)`
/// (tap Attack -> Find Now! -> scout & deploy -> ability taps -> 2-star surrender -> return home).
/// Temporarily bypasses `builder_base_attack_only_star_bonus` so a test can always run.
pub async fn test_builderbase_attack_full_loop(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let roi = crate::builderbase::roi::BuilderBaseRoiConfig::default();
        let analyzer = xbemod_vision::ColorAnalyzer::new();

        let initial = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let star_before_info = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            crate::builderbase::attack::inspect_bb_star_bonus(&initial, &ocr, &roi)
        };

        let prev_only_star = bot.config.village.builder_base_attack_only_star_bonus;
        bot.config.village.builder_base_attack_only_star_bonus = false;
        let run_res = crate::builderbase::attack::run_builder_base_attack(bot, &roi).await;
        bot.config.village.builder_base_attack_only_star_bonus = prev_only_star;
        let outcome = run_res?;

        let end_screen = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let end_step = crate::screen::detect_screen(&analyzer, &end_screen, &bot.screen_cfg);
        let end_kind = crate::screen::check_main_screen(&analyzer, &end_screen, &bot.screen_cfg)
            .unwrap_or(crate::screen::MainKind::Unknown);

        Ok(format!(
            "BB Attack 1-Loop: executed={} stars={} slots_deployed={} dur={}s skip={} | star_before={} (ocr={:?}/{:?} raw={:?}) | end_screen={:?}({:?})",
            outcome.executed,
            outcome.stars,
            outcome.slots_deployed,
            outcome.duration_secs,
            if outcome.skipped_reason.is_empty() { "-" } else { &outcome.skipped_reason },
            if star_before_info.available { "AVAIL" } else { "DONE/NONE" },
            star_before_info.current,
            star_before_info.target,
            star_before_info.raw_text,
            end_step,
            end_kind
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Test BB Attack (1 Loop) dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: strict BuilderMenu entry-point flow test for both Home Village and Builder Base:
/// 1) Verify MainScreen (auto-detect Normal vs Builder)
/// 2) Log builder button pixel & tap builder button
/// 3) Poll `is_builder_menu` + `detect_screen` for up to 2500ms and report exact pixel diffs.
pub async fn test_builder_menu_entry_flow(bot: &mut crate::Bot) -> Result<String> {
    use std::time::{Duration, Instant};

    let dbg_dir = xbemod_common::logs_path("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);


    async fn grab(
        emu: &dyn xbemod_emulator::EmulatorControl,
        cap: &mut dyn xbemod_vision::ScreenCapture,
        sp: &std::path::Path,
    ) -> Result<xbemod_vision::Image> {
        if !sp.as_os_str().is_empty() {
            emu.take_screenshot(sp).await?;
        }
        Ok(cap.capture(None).await?)
    }

    let fmt_bm_pixels = |img: &xbemod_vision::Image, cfg: &crate::screen::CoCScreenConfig| -> String {
        let mut parts = Vec::new();
        for (idx, p) in cfg.builder_menu.iter().enumerate() {
            if p.x < img.width() && p.y < img.height() {
                let a = img.get_pixel(p.x, p.y).0;
                let e = p.color.0;
                let dr = (a[0] as i32 - e[0] as i32).abs();
                let dg = (a[1] as i32 - e[1] as i32).abs();
                let db = (a[2] as i32 - e[2] as i32).abs();
                let md = dr.max(dg).max(db);
                let ok = if md <= cfg.tolerance as i32 { "OK" } else { "MISS" };
                parts.push(format!(
                    "p{}({},{})=#{:02X}{:02X}{:02X}/exp#{:02X}{:02X}{:02X}(diff={} {})",
                    idx + 1,
                    p.x,
                    p.y,
                    a[0],
                    a[1],
                    a[2],
                    e[0],
                    e[1],
                    e[2],
                    md,
                    ok
                ));
            } else {
                parts.push(format!("p{}({},{})=OOB", idx + 1, p.x, p.y));
            }
        }
        format!("tol={} [{}]", cfg.tolerance, parts.join(" | "))
    };

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let cfg = bot.screen_cfg.clone();

    // STEP 1: Verify MainScreen
    let before = grab(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step_before = crate::screen::detect_screen(&analyzer, &before, &cfg);
    let is_main = crate::screen::is_main_screen(&analyzer, &before, &cfg);
    let main_kind = if is_main {
        crate::screen::detect_main_kind(&analyzer, &before, &cfg)
    } else {
        crate::screen::MainKind::Unknown
    };
    let is_bm_before = crate::screen::is_builder_menu(&analyzer, &before, &cfg);
    let is_rh_bb_before = crate::screen::is_return_home_bb(&analyzer, &before, &cfg);

    if !is_main || !matches!(main_kind, crate::screen::MainKind::Normal | crate::screen::MainKind::Builder) {
        let _ = before.save(dbg_dir.join("bm_flow_fail_not_main.png"));
        let px_info = fmt_bm_pixels(&before, &cfg);
        let msg = format!(
            "FAIL [Step 1 MainScreen] | step={:?} is_main={} kind={:?} is_bm={} is_rh_bb={} | {} | saved Logs/upgrade_crops/bm_flow_fail_not_main.png",
            step_before, is_main, main_kind, is_bm_before, is_rh_bb_before, px_info
        );
        tracing::warn!("VisionTester BuilderMenuFlow: {}", msg);
        return Ok(msg);
    }

    // STEP 2: Read shared builder button pixel & tap random inside shared rectangle (HV & BB)
    let mode = if main_kind == crate::screen::MainKind::Builder { "BB" } else { "HV" };
    let roi = &bot.auto_upgrade_roi;
    let btn_px = roi.builder_btn_pixel;
    let btn_exp = roi.builder_btn_orange;
    let btn_rect = roi.builder_btn_rect;
    let (tap_x, tap_y) = (btn_rect.0, btn_rect.1);

    let (bx, by) = (btn_px.0.max(0) as u32, btn_px.1.max(0) as u32);
    let (btn_hex, btn_diff) = if bx < before.width() && by < before.height() {
        let a = before.get_pixel(bx, by).0;
        let dr = (a[0] as i32 - btn_exp.0 as i32).abs();
        let dg = (a[1] as i32 - btn_exp.1 as i32).abs();
        let db = (a[2] as i32 - btn_exp.2 as i32).abs();
        (format!("#{:02X}{:02X}{:02X}", a[0], a[1], a[2]), dr.max(dg).max(db))
    } else {
        ("OOB".to_string(), 999)
    };
    let btn_ok = btn_diff <= 35;

    tracing::info!(
        "VisionTester BuilderMenuFlow [{}]: Step 1 OK (MainScreen/{:?}) -> Step 2 tap random rect {:?} | btn({},{})={} exp#{:02X}{:02X}{:02X} diff={} ok={}",
        mode, main_kind, btn_rect, bx, by, btn_hex, btn_exp.0, btn_exp.1, btn_exp.2, btn_diff, btn_ok
    );
    crate::helpers::click::tap_rect_random(&*bot.emulator, btn_rect).await?;

    // STEP 3: Poll is_builder_menu & detect_screen up to 2500ms
    let started = Instant::now();
    let timeout = Duration::from_millis(2500);
    let mut polls = 0u32;
    let (last_img, last_step, last_bm, last_main, last_rh_bb) = loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        polls += 1;
        let img = grab(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = crate::screen::detect_screen(&analyzer, &img, &cfg);
        let bm = crate::screen::is_builder_menu(&analyzer, &img, &cfg);
        let main = crate::screen::is_main_screen(&analyzer, &img, &cfg);
        let rh_bb = crate::screen::is_return_home_bb(&analyzer, &img, &cfg);

        if bm {
            let elapsed = started.elapsed().as_millis();
            let px_info = fmt_bm_pixels(&img, &cfg);
            if step == crate::screen::ScreenStep::BuilderMenu {
                let _ = img.save(dbg_dir.join("bm_flow_open_ok.png"));
                let msg = format!(
                    "PASS [{}] | {}ms ({} polls) | tap({},{}) btn={} (ok={}) | step=BuilderMenu is_bm=true | {} | left open | saved Logs/upgrade_crops/bm_flow_open_ok.png",
                    mode, elapsed, polls, tap_x, tap_y, btn_hex, btn_ok, px_info
                );
                tracing::info!("VisionTester BuilderMenuFlow: {}", msg);
                return Ok(msg);
            } else {
                let _ = img.save(dbg_dir.join("bm_flow_shadowed.png"));
                let msg = format!(
                    "SHADOWED [{}] | {}ms ({} polls) | is_bm=true TAPI detect_screen={:?} | is_main={} is_rh_bb={} | tap({},{}) btn={} | {} | saved Logs/upgrade_crops/bm_flow_shadowed.png",
                    mode, elapsed, polls, step, main, rh_bb, tap_x, tap_y, btn_hex, px_info
                );
                tracing::warn!("VisionTester BuilderMenuFlow: {}", msg);
                return Ok(msg);
            }
        }

        if started.elapsed() >= timeout {
            break (img, step, bm, main, rh_bb);
        }
    };

    let _ = last_img.save(dbg_dir.join("bm_flow_open_fail.png"));
    let px_info = fmt_bm_pixels(&last_img, &cfg);
    let msg = format!(
        "FAIL [{}] [Step 3 is_builder_menu] | {}ms ({} polls) | tap({},{}) btn={} (diff={}, ok={}) | step={:?} is_bm={} is_main={} is_rh_bb={} | {} | saved Logs/upgrade_crops/bm_flow_open_fail.png",
        mode,
        started.elapsed().as_millis(),
        polls,
        tap_x,
        tap_y,
        btn_hex,
        btn_diff,
        btn_ok,
        last_step,
        last_bm,
        last_main,
        last_rh_bb,
        px_info
    );
    tracing::warn!("VisionTester BuilderMenuFlow: {}", msg);
    Ok(msg)
}

/// Vision Tester: inspect Clan Capital screen status, `cc_medal.png`, `airship.png`, & `return_home.png`,
/// saving raw + overlay to `Logs/capital_crops/capital_overlay.png`.
pub async fn test_capital_status_and_airship(
    bot: &mut crate::Bot,
    pan_first: bool,
) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    let analyzer = xbemod_vision::ColorAnalyzer::new();

    if pan_first {
        if !bot.screenshot_path.as_os_str().is_empty() {
            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        }
        let pre = bot.capture.capture(None).await?;
        if crate::screen::check_main_screen(&analyzer, &pre, &bot.screen_cfg)
            == Some(crate::screen::MainKind::Normal)
        {
            let _ = crate::village::view::converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
            bot.needs_converge = false;
            let post_conv = crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?;
            crate::capital::pan_camera_for_airship(
                bot,
                post_conv.width(),
                post_conv.height(),
                &roi,
            )
            .await?;
        }
    }

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("capital_raw.png"));

    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    let kind = if step == crate::screen::ScreenStep::MainScreen {
        crate::screen::detect_main_kind(&analyzer, &screen, &bot.screen_cfg)
    } else {
        crate::screen::MainKind::Unknown
    };
    let (px0_ok, px1_ok, medal_conf) =
        crate::screen::probe_clan_capital(&analyzer, &screen, &bot.screen_cfg);
    let is_cc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_clan_capital(&analyzer, &screen, &bot.screen_cfg);
    let (rm_px0_ok, rm_px1_ok, rtc_conf) =
        crate::screen::probe_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);
    let is_raid_map = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);

    let mut overlay = screen.clone();
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.airship_search_rect), (255, 220, 0, 255), 2);
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.cc_medal_rect), (183, 25, 224, 255), 2);
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.return_home_search_rect), (0, 220, 255, 255), 2);
    draw_rect_bounds(&mut overlay, crate::helpers::image_search::rect_bounds(roi.start_raid_rect), (255, 140, 0, 255), 2);

    let airship_det = crate::capital::detect_airship(&screen, &roi);
    let airship_desc = if let Some(m) = &airship_det.template_match {
        let (cx, cy) = m.center();
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
        format!("FOUND@({},{}) conf={:.2}", cx, cy, m.confidence)
    } else {
        let near_miss = if airship_det.template_exists {
            Template::load(Path::new(airship_det.template_path))
                .ok()
                .and_then(|t| {
                    let probe = TemplateMatcher {
                        min_confidence: 0.0,
                        scales: vec![0.95, 1.0, 1.05],
                        ..Default::default()
                    };
                    probe.find_best_region(&screen, &t, airship_det.search_rect)
                })
        } else {
            None
        };
        if let Some(nm) = near_miss {
            let (cx, cy) = nm.center();
            crate::helpers::pixels::draw_rect(&mut overlay, nm.x, nm.y, nm.w, nm.h, (255, 70, 70, 255), 2);
            format!("MISS(near={:.2}@({},{}))", nm.confidence, cx, cy)
        } else {
            format!("MISS(tmpl_exists={})", airship_det.template_exists)
        }
    };

    let rh_desc = if let Some(m) = crate::capital::detect_capital_return_home(&screen, &roi) {
        let (cx, cy) = m.center();
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
        format!("FOUND@({},{}) conf={:.2}", cx, cy, m.confidence)
    } else {
        "MISS".to_string()
    };

    let (raid_state, start_det, raid_map_det) =
        crate::capital::detect_capital_raid_state(&screen, &roi);
    if let Some(m) = &start_det.template_match {
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (255, 200, 0, 255), 2);
    }
    if let Some(m) = &raid_map_det.template_match {
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
    }
    let rtc_desc = if let Some(m) = crate::capital::detect_return_to_capital(&screen, &roi) {
        let (cx, cy) = m.center();
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 180, 255), 2);
        format!("FOUND@({},{}) conf={:.2}", cx, cy, m.confidence)
    } else {
        rtc_conf
            .map(|c| format!("MISS({:.2})", c))
            .unwrap_or_else(|| "MISS".to_string())
    };

    let _ = overlay.save(dbg_dir.join("capital_overlay.png"));
    let medal_str = medal_conf
        .map(|c| format!("{:.2}", c))
        .unwrap_or_else(|| "none".to_string());
    let raid_btn_desc = format!(
        "{:?}(start={:.2}, raid_map={:.2})",
        raid_state, start_det.confidence, raid_map_det.confidence
    );

    Ok(format!(
        "Screen={:?}({:?}) | ClanCapital={} (px0={} px1={} cc_medal={}) | RaidMap={} (px0={} px1={} rtc={}) | Airship={} | ReturnHome={} | ReturnToCap={} | RaidBtn={} | saved Logs/capital_crops/capital_overlay.png",
        step, kind, is_cc, px0_ok, px1_ok, medal_str, is_raid_map, rm_px0_ok, rm_px1_ok, rtc_desc, airship_desc, rh_desc, rtc_desc, raid_btn_desc
    ))
}

/// Vision Tester: live switch from Home Village -> Clan Capital Map (converge -> pan -> Airship -> wait ClanCapital).
pub async fn test_capital_switch_to_map(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let t0 = std::time::Instant::now();
        let ok = crate::capital::switch_to_capital_map(bot, std::time::Duration::from_secs(30)).await?;
        let ms = t0.elapsed().as_millis();
        if ok {
            Ok(format!("Switch -> Capital Map OK ({}ms)", ms))
        } else {
            Ok(format!(
                "Switch -> Capital Map GAGAL ({}ms). Jalankan Test Capital Status & cek Logs/capital_crops/capital_overlay.png",
                ms
            ))
        }
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Switch -> Capital Map dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: live roundtrip `MainKind::Normal` -> `ClanCapital` -> `MainKind::Normal`.
pub async fn test_capital_switch_roundtrip(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let t0 = std::time::Instant::now();
        let to_cap =
            crate::capital::switch_to_capital_map(bot, std::time::Duration::from_secs(30)).await?;
        let cap_ms = t0.elapsed().as_millis();
        if !to_cap {
            return Ok(format!(
                "Capital Roundtrip gagal pada Normal->Capital ({}ms). Cek Logs/capital_crops/capital_overlay.png",
                cap_ms
            ));
        }

        crate::control::sleep_control(std::time::Duration::from_millis(600)).await?;

        let t1 = std::time::Instant::now();
        let to_main =
            crate::capital::switch_to_normal_village(bot, std::time::Duration::from_secs(30))
                .await?;
        let main_ms = t1.elapsed().as_millis();
        if !to_main {
            return Ok(format!(
                "Normal->Capital OK ({}ms), tapi Capital->Normal GAGAL ({}ms). Cek template return_home.png",
                cap_ms, main_ms
            ));
        }

        let tc = std::time::Instant::now();
        let cv = crate::village::view::converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
        bot.needs_converge = false;
        let conv_ms = tc.elapsed().as_millis();
        Ok(format!(
            "Capital Roundtrip OK | Normal->Capital={}ms | Capital->Normal={}ms | Converge={}ms ok={} scenery={} zoom={:.3}",
            cap_ms, main_ms, conv_ms, cv.success, cv.scenery, cv.zoom
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Capital switch roundtrip dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: inspect `start_raid.png` vs `raid_map.png` in `(960, 645, 95, 95)` on Clan Capital Map.
/// Safety: if `start_raid.png` matches (`NeedsStart`), NEVER taps even when `dry_run == false`.
/// Only taps random `(960, 645, 95, 95)` when `raid_map.png` matches (`Ready`), then waits for `CapitalRaidMap`
/// and saves `Logs/capital_crops/raid_map_raw.png` + `raid_map_overlay.png`.
pub async fn test_capital_start_raid_btn(
    bot: &mut crate::Bot,
    dry_run: bool,
) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    let analyzer = xbemod_vision::ColorAnalyzer::new();

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("raid_btn_raw.png"));

    let is_cc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_clan_capital(&analyzer, &screen, &bot.screen_cfg);
    let is_rm = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);

    let mut overlay = screen.clone();
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.start_raid_rect),
        (255, 140, 0, 255),
        2,
    );

    let (state, start_det, raid_det) = crate::capital::detect_capital_raid_state(&screen, &roi);
    if let Some(m) = &start_det.template_match {
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (255, 200, 0, 255), 2);
    }
    if let Some(m) = &raid_det.template_match {
        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
    }
    let _ = overlay.save(dbg_dir.join("raid_btn_overlay.png"));

    let state_desc = format!(
        "state={:?} start_raid={:.2} raid_map={:.2}",
        state, start_det.confidence, raid_det.confidence
    );

    if dry_run {
        return Ok(format!(
            "EnterRaidMap [DRY-RUN] | ClanCapital={} CapitalRaidMap={} | {} | saved raid_btn_overlay.png",
            is_cc, is_rm, state_desc
        ));
    }

    if is_rm {
        let (px0, px1, rtc) =
            crate::screen::probe_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);
        return Ok(format!(
            "EnterRaidMap: sudah di CapitalRaidMap (px0={} px1={} rtc={:?})",
            px0, px1, rtc
        ));
    }

    if !is_cc {
        return Ok(format!(
            "EnterRaidMap [LIVE] dibatalkan: layar saat ini bukan ClanCapital | {}",
            state_desc
        ));
    }

    let t0 = std::time::Instant::now();
    let outcome = crate::capital::enter_raid_map(bot, std::time::Duration::from_secs(8)).await?;
    let ms = t0.elapsed().as_millis();

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let after = bot.capture.capture(None).await?;
    let _ = after.save(dbg_dir.join("raid_map_raw.png"));
    let (px0, px1, rtc) =
        crate::screen::probe_capital_raid_map(&analyzer, &after, &bot.screen_cfg);
    let entered = !crate::screen::is_main_screen(&analyzer, &after, &bot.screen_cfg)
        && crate::screen::is_capital_raid_map(&analyzer, &after, &bot.screen_cfg);

    let mut post_ov = after.clone();
    draw_rect_bounds(
        &mut post_ov,
        crate::helpers::image_search::rect_bounds(roi.return_to_capital_search_rect),
        (0, 220, 255, 255),
        2,
    );
    if let Some(m) = crate::capital::detect_return_to_capital(&after, &roi) {
        crate::helpers::pixels::draw_rect(&mut post_ov, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
    }
    let _ = post_ov.save(dbg_dir.join("raid_map_overlay.png"));

    Ok(format!(
        "EnterRaidMap [LIVE] | outcome={:?} ({}ms) | {} | CapitalRaidMap={} (px0={} px1={} rtc={:.2}) | saved raid_map_raw.png & raid_map_overlay.png",
        outcome,
        ms,
        state_desc,
        entered,
        px0,
        px1,
        rtc.unwrap_or(0.0)
    ))
}

/// Vision Tester: live roundtrip `ClanCapital` -> `CapitalRaidMap` -> `ClanCapital`.
pub async fn test_capital_raid_map_roundtrip(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let t0 = std::time::Instant::now();
        let outcome =
            crate::capital::enter_raid_map(bot, std::time::Duration::from_secs(10)).await?;
        let enter_ms = t0.elapsed().as_millis();
        match outcome {
            crate::capital::EnterRaidOutcome::NeedsStart => {
                return Ok(format!(
                    "RaidMap Roundtrip: start_raid.png terdeteksi (Raid belum di-start Leader/Co-leader) — batal klik ({}ms)",
                    enter_ms
                ));
            }
            crate::capital::EnterRaidOutcome::NotReady => {
                return Ok(format!(
                    "RaidMap Roundtrip gagal masuk CapitalRaidMap ({}ms). Pastikan di ClanCapital & cek raid_btn_overlay.png",
                    enter_ms
                ));
            }
            crate::capital::EnterRaidOutcome::Entered => {}
        }

        crate::control::sleep_control(std::time::Duration::from_millis(600)).await?;

        let t1 = std::time::Instant::now();
        let back =
            crate::capital::return_from_raid_map_to_capital(bot, std::time::Duration::from_secs(10))
                .await?;
        let back_ms = t1.elapsed().as_millis();

        Ok(format!(
            "RaidMap Roundtrip {} | Capital->RaidMap={}ms | RaidMap->Capital={}ms",
            if back { "OK" } else { "GAGAL balik" },
            enter_ms,
            back_ms
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("RaidMap roundtrip dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: scan `percent.png` inside `(160, 160, 700, 520)` sorted by `y` descending,
/// run `coc-ms` OCR on `(cx-55, cy-15, 50, 30)`, and dump overlay + crops to `Logs/capital_crops/`.
pub async fn test_capital_scan_districts(bot: &mut crate::Bot) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    if !bot.auto_upgrade_ocr.borrow().fonts.contains_key(&roi.percent_ocr_font) {
        let local_font = Path::new("assets").join("ocr_symbols").join(&roi.percent_ocr_font);
        if xbemod_vision::assets::is_dir(&local_font) {
            let _ = bot
                .auto_upgrade_ocr
                .borrow_mut()
                .load_font(&roi.percent_ocr_font, &local_font);
        }
    }

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("raid_districts_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let is_rm = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);

    crate::capital::ensure_capital_ocr_fonts(bot);
    let (remain_ocr, candidates) = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        let ra = crate::capital::read_remain_attacks(&screen, &ocr, &roi, Some(&dbg_dir));
        let cands = crate::capital::scan_raid_districts(&screen, &ocr, &roi, Some(&dbg_dir));
        (ra, cands)
    };

    let mut overlay = screen.clone();
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.raid_percent_roi),
        (255, 165, 0, 255),
        2,
    );
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.remain_attack_ocr_rect),
        (255, 0, 255, 255),
        2,
    );

    let mut details = Vec::with_capacity(candidates.len());
    for (idx, c) in candidates.iter().enumerate() {
        let pct_color = if c.attackable {
            (0, 255, 0, 255)
        } else if c.destruction_pct == Some(100) {
            (255, 220, 0, 255)
        } else {
            (255, 70, 70, 255)
        };
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            c.percent_match.x,
            c.percent_match.y,
            c.percent_match.w,
            c.percent_match.h,
            pct_color,
            2,
        );
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            c.ocr_rect.0,
            c.ocr_rect.1,
            c.ocr_rect.2,
            c.ocr_rect.3,
            (0, 220, 255, 255),
            2,
        );
        details.push(format!(
            "#{}@({},{}) %=conf:{:.2} pct={:?}{} [w={:?} r={:?} oc={:.2}]",
            idx + 1,
            c.cx,
            c.cy,
            c.percent_match.confidence,
            c.destruction_pct,
            if c.attackable { " ATK" } else { "" },
            c.white_ocr_text,
            c.raw_ocr_text,
            c.ocr_confidence
        ));
    }

    let _ = overlay.save(dbg_dir.join("raid_districts_overlay.png"));
    let attackable_cnt = candidates.iter().filter(|c| c.attackable).count();
    let font_ok = bot
        .auto_upgrade_ocr
        .borrow()
        .fonts
        .contains_key(&roi.percent_ocr_font);

    Ok(format!(
        "ScanDistricts | RaidMap={} font({})={} | RemainAtk={:?} (font={} w={:?} r={:?} oc={:.2}) | hits={} attackable={} | {} | saved raid_districts_overlay.png (glyph via debug OCR toggle)",
        is_rm,
        roi.percent_ocr_font,
        font_ok,
        remain_ocr.remaining,
        remain_ocr.font_used,
        remain_ocr.white_text,
        remain_ocr.raw_text,
        remain_ocr.confidence,
        candidates.len(),
        attackable_cnt,
        if details.is_empty() {
            "none".to_string()
        } else {
            details.join(" ; ")
        }
    ))
}

/// Vision Tester: from `CapitalRaidMap`, run pre-attack flow up to `AttackNow` (BEFORE clicking `attack_2.png`):
/// check remain attacks -> tap bottom-most attackable district `(x,y,60,100)` -> scan & tap `attack_1.png`
/// -> verify `close_attacknow.png` -> verify `super_miner.png` -> scan `attack_2.png` (no click).
pub async fn test_capital_enter_attack_now(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let dbg_dir = xbemod_common::logs_path("capital_crops");
        let t0 = std::time::Instant::now();
        let res = crate::capital::prepare_capital_attack_to_attack_now(bot, false, Some(&dbg_dir)).await?;
        let ms = t0.elapsed().as_millis();

        let fmt_hit = |h: &Option<xbemod_vision::Match>, n: &Option<xbemod_vision::Match>| -> String {
            if let Some(m) = h {
                let (cx, cy) = m.center();
                format!("OK@({},{}) {:.2}", cx, cy, m.confidence)
            } else if let Some(nm) = n {
                let (cx, cy) = nm.center();
                format!("MISS(near={:.2}@({},{}))", nm.confidence, cx, cy)
            } else {
                "MISS".to_string()
            }
        };

        Ok(format!(
            "EnterAttackNow [{}ms] | stage={} | RemainAtk={:?} ({}) | District={:?} tap={:?} | atk1={} | close_an={} | super_miner={} ({}) | atk2={} | saved district_scout_overlay.png & attack_now_overlay.png",
            ms,
            res.stage_reached,
            res.remain_attacks,
            res.remain_ocr_raw,
            res.picked_district,
            res.district_tap_rect,
            fmt_hit(&res.attack_1_hit, &res.attack_1_near),
            fmt_hit(&res.close_attacknow_hit, &res.close_attacknow_near),
            res.has_super_miner,
            fmt_hit(&res.super_miner_hit, &res.super_miner_near),
            fmt_hit(&res.attack_2_hit, &res.attack_2_near),
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Test Enter -> AttackNow dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester: read Clan Capital Map HUD report (`cc_gold`, `cc_medal`, `cc_trophy`)
/// and save `Logs/capital_crops/report_overlay.png` + per-field raw/white crops.
pub async fn test_capital_report(bot: &mut crate::Bot) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    crate::capital::ensure_capital_ocr_fonts(bot);

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("report_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let is_cc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_clan_capital(&analyzer, &screen, &bot.screen_cfg);

    let report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        crate::capital::read_capital_report(&screen, &ocr, &roi, Some(&dbg_dir))
    };

    let mut overlay = screen.clone();
    for (r, col) in [
        (roi.report_gold_rect, (183, 25, 224, 255)),
        (roi.report_medal_rect, (0, 220, 255, 255)),
        (roi.report_trophy_rect, (255, 215, 0, 255)),
    ] {
        draw_rect_bounds(
            &mut overlay,
            crate::helpers::image_search::rect_bounds(r),
            col,
            2,
        );
    }
    let _ = overlay.save(dbg_dir.join("report_overlay.png"));

    Ok(format!(
        "CapitalReport | ClanCapital={} | Gold={:?} [w={:?} r={:?} oc={:.2}] | Medal={:?} [w={:?} r={:?} oc={:.2}] | Trophy={:?} [w={:?} r={:?} oc={:.2}] | saved Logs/capital_crops/report_overlay.png",
        is_cc,
        report.cc_gold.value,
        report.cc_gold.white_text,
        report.cc_gold.raw_text,
        report.cc_gold.confidence,
        report.cc_medal.value,
        report.cc_medal.white_text,
        report.cc_medal.raw_text,
        report.cc_medal.confidence,
        report.cc_trophy.value,
        report.cc_trophy.white_text,
        report.cc_trophy.raw_text,
        report.cc_trophy.confidence,
    ))
}

/// Vision Tester (read-only): inspect `AttackPageCapital` & `ReturnMapCapital`, scan `capital/attack_bar`,
/// detect deploy candidates, troop green healthbars, & predicted Frost lead target,
/// saving `Logs/capital_crops/attack_page_overlay.png`.
pub async fn test_capital_attack_screen_inspect(bot: &mut crate::Bot) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    let assets = crate::capital::attack::load_capital_attack_assets();

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("attack_page_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let (ap_px0, ap_px1, ap_sur) =
        crate::screen::probe_attack_page_capital(&analyzer, &screen, &bot.screen_cfg);
    let is_apc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_attack_page_capital(&analyzer, &screen, &bot.screen_cfg);

    let (rm_px0, rm_px1, rm_ret) =
        crate::screen::probe_return_map_capital(&analyzer, &screen, &bot.screen_cfg);
    let is_ret = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_return_map_capital(&analyzer, &screen, &bot.screen_cfg);

    let bar = crate::capital::attack::scan_capital_attack_bar(bot, &screen, &assets);
    let scenery_res = crate::capital::scenery::measure_capital_scenery(&screen);
    let candidates = crate::capital::attack::find_capital_deploy_candidates_in_diamond(&screen, scenery_res.diamond);
    let bars = crate::capital::attack::detect_capital_troop_health_bars(&screen, scenery_res.diamond);
    let origin = candidates.first().copied().unwrap_or((600, 520));
    let frost_pred =
        crate::capital::attack::predict_frost_target_safe(&screen, &bars, origin, None, &[], &roi, scenery_res.diamond, 10.0);

    let mut overlay = screen.clone();
    crate::capital::scenery::draw_capital_scenery_overlay(&mut overlay, &scenery_res);
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.attackpage_surrender_rect),
        (255, 80, 80, 255),
        2,
    );
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.return_map_capital_rect),
        (255, 220, 0, 255),
        2,
    );
    for (idx, &(cx, cy)) in candidates.iter().enumerate() {
        let col = if idx == 0 {
            (0, 255, 0, 255)
        } else {
            (0, 200, 120, 255)
        };
        crate::helpers::pixels::draw_rect(&mut overlay, cx - 8, cy - 8, 16, 16, col, 2);
    }
    for b in &bars {
        crate::helpers::pixels::draw_rect(&mut overlay, b.x - 7, b.y - 4, 14, 8, (180, 255, 80, 255), 1);
    }
    if let Some((fx, fy, (clx, cly))) = frost_pred {
        crate::helpers::pixels::draw_rect(&mut overlay, clx - 10, cly - 10, 20, 20, (255, 220, 0, 255), 2);
        crate::helpers::pixels::draw_rect(&mut overlay, fx - 14, fy - 14, 28, 28, (0, 220, 255, 255), 3);
    }
    let _ = overlay.save(dbg_dir.join("attack_page_overlay.png"));

    let bar_desc: Vec<String> = bar
        .slots
        .iter()
        .map(|s| format!("{}x{}@({},{})", s.name, s.amount, s.tap_x, s.tap_y))
        .collect();

    Ok(format!(
        "AttackCapital={} (px0={} px1={} sur={:.2}) | ReturnMapCap={} (px0={} px1={} ret={:.2}) | Bar=[{}] | DeployCand={} (top={:?}) | HPBars={} | FrostPred={:?} | saved Logs/capital_crops/attack_page_overlay.png",
        is_apc,
        ap_px0,
        ap_px1,
        ap_sur.unwrap_or(0.0),
        is_ret,
        rm_px0,
        rm_px1,
        rm_ret.unwrap_or(0.0),
        bar_desc.join(", "),
        candidates.len(),
        candidates.first(),
        bars.len(),
        frost_pred.map(|(fx, fy, _)| (fx, fy)),
    ))
}

/// Vision Tester (LIVE): run 1 full Capital battle.
/// Works from either `AttackPageCapital` directly OR from `CapitalRaidMap`
/// (enters bottom-most district -> verifies Super Miner -> clicks `attack_2` -> deploys -> Frost -> returns to `CapitalRaidMap`).
pub async fn test_capital_run_single_battle(bot: &mut crate::Bot) -> Result<String> {
    let ctrl = std::sync::Arc::clone(&bot.control);
    let fut = async {
        let roi = crate::capital::roi::CapitalRoiConfig::default();
        let assets = crate::capital::attack::load_capital_attack_assets();
        let dbg_dir = xbemod_common::logs_path("capital_crops");
        let analyzer = xbemod_vision::ColorAnalyzer::new();

        let screen = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let on_apc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
            && crate::screen::is_attack_page_capital(&analyzer, &screen, &bot.screen_cfg);

        if !on_apc {
            let entry =
                crate::capital::prepare_capital_attack_to_attack_now(bot, true, Some(&dbg_dir))
                    .await?;
            if entry.stage_reached != "attack_2_clicked" {
                return Ok(format!(
                    "RunCapitalBattle berhenti di pre-attack: stage={} RemainAtk={:?} super_miner={}",
                    entry.stage_reached, entry.remain_attacks, entry.has_super_miner
                ));
            }
            crate::control::sleep_control(std::time::Duration::from_millis(1200)).await?;
        }

        let res =
            crate::capital::attack::run_capital_single_battle(bot, &roi, &assets, Some(&dbg_dir))
                .await?;
        Ok(format!(
            "RunCapitalBattle executed={} note={} | SuperMiners={} @ {:?} | Frosts={} | ReturnedMap={} | {:.1}s",
            res.executed,
            res.note,
            res.super_miners_deployed,
            res.deploy_point,
            res.frosts_cast,
            res.returned_to_raid_map,
            res.elapsed_secs
        ))
    };

    match crate::control::scope_control(ctrl, fut).await {
        Ok(msg) => Ok(msg),
        Err(e) if crate::control::is_stopped_error(&e) => {
            Ok("Run Capital Battle dihentikan oleh user.".to_string())
        }
        Err(e) => Err(e),
    }
}

/// Vision Tester (read-only): measure Clan Capital district scenery (`pillar_693_543.png` & `stone_649_97.png`),
/// zoom, camera delta, and dynamic diamond, saving `Logs/capital_crops/capital_scenery_overlay.png`.
pub async fn test_capital_scenery(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("capital_scenery_raw.png"));

    let res = crate::capital::scenery::measure_capital_scenery(&screen);
    let mut overlay = screen.clone();
    crate::capital::scenery::draw_capital_scenery_overlay(&mut overlay, &res);
    let _ = overlay.save(dbg_dir.join("capital_scenery_overlay.png"));

    let fmt_m = |m: &Option<xbemod_vision::Match>| -> String {
        m.as_ref()
            .map(|h| {
                let (cx, cy) = h.center();
                format!("OK@({},{}) {:.2}", cx, cy, h.confidence)
            })
            .unwrap_or_else(|| "MISS".to_string())
    };
    Ok(format!(
        "CapitalScenery | measured={} zoom={:.3} dist={:?} delta={:?} | pillar={} stone={} | diamond={:?} | saved Logs/capital_crops/capital_scenery_overlay.png",
        res.measured,
        res.zoom,
        res.distance.map(|d| format!("{:.2}", d)),
        res.delta,
        fmt_m(&res.pillar),
        fmt_m(&res.stone),
        res.diamond
    ))
}

/// Vision Tester (read-only): inspect brown building density vs active frost glow in scout/battle mode,
/// saving `Logs/capital_crops/frost_density_raw.png` and `Logs/capital_crops/frost_density_overlay.png`.
pub async fn test_capital_frost_density(bot: &mut crate::Bot) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("frost_density_raw.png"));

    let scenery = crate::capital::scenery::measure_capital_scenery(&screen);
    let diamond = scenery.diamond;
    let (cells, top) = crate::capital::attack::score_frost_density_grid(&screen, diamond);
    let frozen_cnt = cells.iter().filter(|c| c.frozen).count();

    let mut overlay = screen.clone();
    crate::capital::attack::draw_frost_density_overlay(&mut overlay, &cells, &top);
    let _ = overlay.save(dbg_dir.join("frost_density_overlay.png"));

    let top_desc = top
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "#{}({},{}) b={}({:.0}%) f={}",
                i + 1,
                c.x,
                c.y,
                c.brown_count,
                c.brown_ratio * 100.0,
                c.frost_count
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");

    Ok(format!(
        "FrostDensity | measured={} diamond={:?} | cells={} frozen={} | top=[{}] | saved frost_density_raw.png & frost_density_overlay.png",
        scenery.measured, diamond, cells.len(), frozen_cnt, top_desc
    ))
}

/// Vision Tester (read-only, zero troop taps): requires `AttackPageCapital` with visible attack bar.
/// Centers camera using the live `center_capital_camera` helper, saves `deploy_plan_raw.png` and
/// `deploy_plan_overlay.png` with diamond, center crosshair, all 16 pizza-slice rays (r=90..430),
/// and numbered deploy candidates color-coded by origin.
pub async fn test_capital_deploy_plan(bot: &mut crate::Bot) -> Result<String> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let initial = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let is_cap_page = crate::screen::is_attack_page_capital(&analyzer, &initial, &bot.screen_cfg);
    let is_cap_hud = crate::capital::attack::is_capital_battle_hud_visible(&analyzer, &initial, &bot.screen_cfg);
    if !is_cap_page && !is_cap_hud {
        let step = crate::screen::detect_screen(&analyzer, &initial, &bot.screen_cfg);
        return Ok(format!(
            "DeployPlan ABORTED: requires AttackPageCapital (is_cap_page={} is_cap_hud={} current={:?})",
            is_cap_page, is_cap_hud, step
        ));
    }
    tracing::info!(
        "DeployPlan: Capital screen OK (is_cap_page={} is_cap_hud={})",
        is_cap_page,
        is_cap_hud
    );

    let (centered, scenery) = crate::capital::scenery::center_capital_camera(bot, 35, 3).await?;
    let diamond = scenery.diamond;
    let plan = crate::capital::attack::trace_capital_deploy_candidates(&centered, diamond);

    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = centered.save(dbg_dir.join("deploy_plan_raw.png"));
    let ov = crate::capital::attack::render_deploy_plan_overlay(&centered, diamond, &plan);
    let _ = ov.save(dbg_dir.join("deploy_plan_overlay.png"));

    let cand_desc = plan
        .candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "#{}({},{})[{}deg r={} pale={}/{} wat={} bld={}]",
                i + 1,
                c.x,
                c.y,
                c.deg as i32,
                c.radius,
                c.pale,
                c.total,
                c.water,
                c.bld
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let ray_desc = plan
        .rays
        .iter()
        .map(|r| match r.best {
            Some(b) => format!("{}deg->({},{})[pale={}/{}]", r.deg as i32, b.x, b.y, b.pale, b.total),
            None => format!("{}deg->none", r.deg as i32),
        })
        .collect::<Vec<_>>()
        .join(" ; ");

    tracing::info!(
        "DeployPlan: measured={} zoom={:.3} diamond={:?} center={:?} total={} (0 hardcoded)",
        scenery.measured,
        scenery.zoom,
        diamond,
        plan.center,
        plan.candidates.len()
    );
    tracing::info!("DeployPlan Candidates: {}", cand_desc);
    tracing::info!("DeployPlan Rays(16): {}", ray_desc);

    Ok(format!(
        "DeployPlan | measured={} zoom={:.3} diamond={:?} center={:?} | total={} | [{}] | saved Logs/capital_crops/deploy_plan_raw.png & deploy_plan_overlay.png",
        scenery.measured,
        scenery.zoom,
        diamond,
        plan.center,
        plan.candidates.len(),
        cand_desc
    ))
}

/// Inspect Clan Games schedule/calibration/template counts and save a fresh 1080x760 capture
/// under `Logs/cg_capture_YYYYMMDD_HHMMSS.png` for template cropping.
pub async fn test_clan_games_status(bot: &mut crate::Bot) -> Result<String> {
    let now = crate::clan_games::local_now();
    let phase = crate::clan_games::classify_cg_phase(now);
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let counts = crate::clan_games::templates::scan_cg_template_counts(
        std::path::Path::new("assets/templates/clan_games"),
    );
    let enabled = bot.config.village.clan_games_config.enabled_challenges.len();

    let logs_dir = std::path::PathBuf::from("Logs");
    let _ = std::fs::create_dir_all(&logs_dir);
    let cap_path = logs_dir.join(format!(
        "cg_capture_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
        now.year, now.month, now.day, now.hour, now.minute, 0
    ));
    let img = crate::helpers::pixels::grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (w, h) = (img.width(), img.height());
    let save_note = match img.save(&cap_path) {
        Ok(()) => format!("saved={} ({}x{})", cap_path.display(), w, h),
        Err(e) => format!("save_failed={}", e),
    };

    Ok(format!(
        "Clan Games Status (local {:04}-{:02}-{:02} {:02}:{:02})\n\
         phase={:?} | enabled={} | th={} | calibrated={}\n\
         enabled_challenges={} | stop_score={} | purge_until_days={}\n\
         templates: ui={} | challenges={} ({} unique IDs) | rewards={}\n\
         capture: {}",
        now.year,
        now.month,
        now.day,
        now.hour,
        now.minute,
        phase,
        bot.config.village.clan_games,
        bot.auto_upgrade_config.town_hall_level,
        roi.calibrated,
        enabled,
        bot.config.village.clan_games_config.effective_stop_score(),
        bot.config.village.clan_games_config.purge_until_days,
        counts.ui_pngs,
        counts.challenge_pngs,
        counts.unique_challenge_ids,
        counts.reward_pngs,
        save_note
    ))
}

/// Vision Tester: converge -> find & tap `caravan.png` in `(200, 0, 250, 180)` -> delay 1s ->
/// wait up to 3s for `ScreenStep::ClanGamesWindow`.
pub async fn test_clan_games_open_window(bot: &mut crate::Bot) -> Result<String> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();

    let pre = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let pre_step = crate::screen::detect_screen(&analyzer, &pre, &bot.screen_cfg);
    if pre_step == crate::screen::ScreenStep::ClanGamesWindow {
        return Ok("ClanGamesWindow is already open (no click needed).".to_string());
    }

    let is_normal = pre_step == crate::screen::ScreenStep::MainScreen
        && crate::screen::check_main_screen(&analyzer, &pre, &bot.screen_cfg)
            == Some(crate::screen::MainKind::Normal);
    if !is_normal {
        return Ok(format!(
            "Not on Main Village Normal screen (detected={:?}). Return to Main Village first.",
            pre_step
        ));
    }

    // 1. Converge so the caravan lands inside ROI
    let _ = crate::village::view::converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
    bot.needs_converge = false;

    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut overlay = screen.clone();
    let bounds = crate::helpers::image_search::rect_bounds(roi.caravan_rect);
    draw_rect_bounds(&mut overlay, bounds, (255, 220, 0, 255), 2);

    let caravan_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
        .join("caravan.png");
    if !xbemod_vision::assets::exists(&caravan_path) {
        let _ = overlay.save(dbg_dir.join("cg_caravan_overlay.png"));
        return Ok(format!(
            "Missing caravan template: {}",
            caravan_path.display()
        ));
    }

    let tmpl = xbemod_vision::Template::load(&caravan_path)?;
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.0,
        ..Default::default()
    };
    let best = matcher.find_best_region(&screen, &tmpl, bounds);
    let min_conf = 0.75_f32;

    let Some(m) = best else {
        let _ = overlay.save(dbg_dir.join("cg_caravan_overlay.png"));
        return Ok(format!(
            "caravan.png returned no match inside ROI {:?} (overlay saved).",
            roi.caravan_rect
        ));
    };

    let (cx, cy) = m.center();
    let box_col = if m.confidence >= min_conf {
        (0, 255, 0, 255)
    } else {
        (255, 80, 80, 255)
    };
    crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, box_col, 2);
    let _ = overlay.save(dbg_dir.join("cg_caravan_overlay.png"));

    if m.confidence < min_conf {
        return Ok(format!(
            "caravan.png confidence too low: {:.3} < {:.2} at ({},{}) (overlay saved to Logs/cg_crops/cg_caravan_overlay.png)",
            m.confidence, min_conf, cx, cy
        ));
    }

    // 2. Click caravan, delay 1s
    crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
    crate::helpers::click::wait_ms(1000).await;

    // 3. Poll up to ~3s for ClanGamesWindow (handles CoC lag up to ~2s)
    let mut opened = false;
    let mut waited_ms: u64 = 1000;
    let mut last_step = crate::screen::ScreenStep::Unknown;
    let mut last_img = screen;
    for attempt in 1..=10 {
        last_img = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        last_step = crate::screen::detect_screen(&analyzer, &last_img, &bot.screen_cfg);
        if last_step == crate::screen::ScreenStep::ClanGamesWindow {
            opened = true;
            break;
        }
        if attempt < 10 {
            crate::helpers::click::wait_ms(300).await;
            waited_ms += 300;
        }
    }

    let _ = last_img.save(dbg_dir.join("cg_window_raw.png"));
    let fmt_px = |img: &xbemod_vision::Image, x: u32, y: u32| -> String {
        if x < img.width() && y < img.height() {
            let p = img.get_pixel(x, y);
            format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
        } else {
            "OOB".to_string()
        }
    };
    let px1 = fmt_px(&last_img, 320, 695);
    let px2 = fmt_px(&last_img, 1030, 695);

    if opened {
        Ok(format!(
            "OPENED ClanGamesWindow!\ncaravan=({},{}) conf={:.3}\nwaited={}ms | px(320,695)={} px(1030,695)={}\nsaved: Logs/cg_crops/cg_caravan_overlay.png, cg_window_raw.png",
            cx, cy, m.confidence, waited_ms, px1, px2
        ))
    } else {
        Ok(format!(
            "TIMEOUT waiting ClanGamesWindow after {}ms\ncaravan=({},{}) conf={:.3}\nlast_step={:?} | px(320,695)={} px(1030,695)={} (expected #4F86C6)\nsaved: Logs/cg_crops/cg_caravan_overlay.png, cg_window_raw.png",
            waited_ms, cx, cy, m.confidence, last_step, px1, px2
        ))
    }
}

/// Vision Tester: crop Clan Games score ROI `(69, 660, 185, 20)` and test OCR with `coc-ms`
/// (and `coc-Builders` for comparison) on both raw and white-filtered crops.
pub async fn test_clan_games_score_ocr(bot: &mut crate::Bot) -> Result<String> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let (rx, ry, rw, rh) = roi.score_rect;

    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);

    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    if x0 + rw > screen.width() || y0 + rh > screen.height() {
        return Ok(format!(
            "score_rect {:?} out of bounds for {}x{}",
            roi.score_rect,
            screen.width(),
            screen.height()
        ));
    }

    let raw_crop = image::imageops::crop_imm(&screen, x0, y0, rw, rh).to_image();
    let mut white_crop = image::RgbaImage::from_pixel(rw, rh, image::Rgba([0, 0, 0, 255]));
    for py in 0..rh {
        for px in 0..rw {
            let p = raw_crop.get_pixel(px, py);
            let mx = p[0].max(p[1]).max(p[2]);
            let mn = p[0].min(p[1]).min(p[2]);
            if p[0] >= 230 && p[1] >= 230 && p[2] >= 230 && mx - mn <= 35 {
                white_crop.put_pixel(px, py, image::Rgba([255, 255, 255, 255]));
            }
        }
    }

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut overlay = screen.clone();
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.score_rect),
        (255, 220, 0, 255),
        2,
    );
    let _ = overlay.save(dbg_dir.join("cg_score_overlay.png"));
    let _ = raw_crop.save(dbg_dir.join("cg_score_raw.png"));
    let _ = white_crop.save(dbg_dir.join("cg_score_white.png"));

    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    let mut lines = vec![format!(
        "CG Score OCR | screen={:?} | ROI={:?}",
        step, roi.score_rect
    )];

    for font_name in ["coc-cgscore", "coc-ms", "coc-Builders"] {
        if !ocr.fonts.contains_key(font_name) {
            let dir = std::path::Path::new("assets").join("ocr_symbols").join(font_name);
            if xbemod_vision::assets::is_dir(&dir) {
                if let Err(e) = ocr.load_font(font_name, &dir) {
                    lines.push(format!("[{}] load_font error: {}", font_name, e));
                    continue;
                }
            } else {
                lines.push(format!("[{}] font dir missing: {}", font_name, dir.display()));
                continue;
            }
        }

        let raw_txt = ocr.recognize(&raw_crop, font_name).map(|r| r.text).unwrap_or_default();
        let white_txt = ocr.recognize(&white_crop, font_name).map(|r| r.text).unwrap_or_default();
        let raw_parsed = crate::clan_games::parse_cg_score_pair(&raw_txt);
        let white_parsed = crate::clan_games::parse_cg_score_pair(&white_txt);
        lines.push(format!(
            "[{}] raw={:?} -> {:?} | white={:?} -> {:?}",
            font_name, raw_txt, raw_parsed, white_txt, white_parsed
        ));
    }

    lines.push("saved: Logs/cg_crops/cg_score_raw.png, cg_score_white.png, cg_score_overlay.png".to_string());
    Ok(lines.join("\n"))
}

/// Vision Tester: scan all PNGs in `assets/templates/clan_games/challenges/` inside
/// `(370, 165, 620, 330)` using a single shared `RegionCache` and `find_all_cached`
/// so duplicate challenges (horizontal and vertical) are all preserved.
pub async fn test_clan_games_find_challenges(bot: &mut crate::Bot, probe_start_btn: bool) -> Result<String> {
    use std::collections::HashSet;

    let started = std::time::Instant::now();
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let bounds = crate::helpers::image_search::rect_bounds(roi.board_rect);
    let min_conf = 0.80_f32;

    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("cg_challenges_raw.png"));
    let mut overlay = screen.clone();
    draw_rect_bounds(&mut overlay, bounds, (255, 220, 0, 255), 2);

    let dir = std::path::Path::new(crate::clan_games::roi::CG_CHALLENGE_TEMPLATES_DIR);
    let mut png_paths: Vec<std::path::PathBuf> = match xbemod_vision::assets::list_files(dir) {
        Ok(entries) => entries
            .into_iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    png_paths.sort();

    if png_paths.is_empty() {
        let _ = overlay.save(dbg_dir.join("cg_challenges_overlay.png"));
        return Ok(format!(
            "CG FindChallenges | screen={:?} | ROI={:?}\nNo .png templates found in {}\nsaved: Logs/cg_crops/cg_challenges_raw.png, cg_challenges_overlay.png",
            step,
            roi.board_rect,
            dir.display()
        ));
    }

    struct Hit {
        id: String,
        stem: String,
        m: xbemod_vision::Match,
        enabled: bool,
    }

    let mut unique_ids: HashSet<String> = HashSet::new();
    for path in &png_paths {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            unique_ids.insert(crate::clan_games::challenge_id_from_template_stem(stem).to_string());
        }
    }

    let scan12_started = std::time::Instant::now();
    let batch_hits = crate::clan_games::board::scan_region_hits(&screen, roi.board_rect, &png_paths);
    let scan12_ms = scan12_started.elapsed().as_millis();
    let cached_count = crate::clan_games::board::cached_challenge_count();
    let load_errors = png_paths.len().saturating_sub(cached_count);

    let mut hits: Vec<Hit> = batch_hits
        .into_iter()
        .map(|bh| {
            let enabled = bot
                .config
                .village
                .clan_games_config
                .is_challenge_enabled(&bh.id);
            Hit {
                id: bh.id,
                stem: bh.stem,
                m: bh.m,
                enabled,
            }
        })
        .collect();
    // Sort top-to-bottom, left-to-right
    hits.sort_by(|a, b| {
        let (ax, ay) = a.m.center();
        let (bx, by) = b.m.center();
        ay.cmp(&by).then_with(|| ax.cmp(&bx))
    });

    for h in &hits {
        let col = if h.enabled {
            (0, 255, 0, 255)
        } else {
            (0, 210, 255, 255)
        };
        crate::helpers::pixels::draw_rect(&mut overlay, h.m.x, h.m.y, h.m.w, h.m.h, col, 2);
    }
    let _ = overlay.save(dbg_dir.join("cg_challenges_overlay.png"));

    let elapsed_ms = started.elapsed().as_millis();
    let mut lines = vec![format!(
        "CG FindChallenges | screen={:?} | ROI={:?} | min_conf={:.2} | scan_r12={}ms | total_r12={}ms",
        step, roi.board_rect, min_conf, scan12_ms, elapsed_ms
    )];
    lines.push(format!(
        "templates={} ({} unique IDs, load_err={}) | matched_tiles={}",
        png_paths.len(),
        unique_ids.len(),
        load_errors,
        hits.len()
    ));

    for (i, h) in hits.iter().enumerate() {
        let (cx, cy) = h.m.center();
        let flag = if h.enabled { "ENABLED" } else { "disabled" };
        lines.push(format!(
            "  #{:02} [{}] {} ({}) @ ({},{}) conf={:.3}",
            i + 1,
            flag,
            h.id,
            h.stem,
            cx,
            cy,
            h.m.confidence
        ));
    }
    if probe_start_btn && !hits.is_empty() {
        let start_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
            .join("start_btn.png");
        if !xbemod_vision::assets::exists(&start_path) {
            lines.push(format!(
                "START_BTN PROBE SKIPPED: missing {}",
                start_path.display()
            ));
        } else {
            let start_tmpl = xbemod_vision::Template::load(&start_path)?;
            let start_bounds = crate::helpers::image_search::rect_bounds(roi.start_btn_rect);
            let start_matcher = xbemod_vision::TemplateMatcher {
                scales: vec![1.0],
                min_confidence: 0.75,
                ..Default::default()
            };
            lines.push(format!(
                "--- start_btn probe (ROI={:?}, min_conf=0.75) ---",
                roi.start_btn_rect
            ));

            for (i, h) in hits.iter().enumerate() {
                let (cx, cy) = h.m.center();
                crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
                crate::helpers::click::wait_ms(1000).await;

                let pop = crate::helpers::pixels::grab_screen(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                )
                .await?;
                let mut pop_ov = pop.clone();
                draw_rect_bounds(&mut pop_ov, start_bounds, (255, 220, 0, 255), 2);
                crate::helpers::pixels::draw_rect(&mut pop_ov, h.m.x, h.m.y, h.m.w, h.m.h, (0, 255, 0, 255), 2);

                if let Some(sm) = start_matcher.find_best_region(&pop, &start_tmpl, start_bounds) {
                    let (sx, sy) = sm.center();
                    crate::helpers::pixels::draw_rect(&mut pop_ov, sm.x, sm.y, sm.w, sm.h, (0, 255, 0, 255), 2);

                    let (pdx, pdy, pw, ph) = roi.start_point_offset;
                    let (tdx, tdy, tw, th) = roi.start_time_offset;
                    let (ddx, ddy, dw, dh) = roi.start_desc_offset;
                    let point_rect = (sx + pdx, sy + pdy, pw, ph);
                    let time_rect = (sx + tdx, sy + tdy, tw, th);
                    let desc_rect = (sx + ddx, sy + ddy, dw, dh);
                    let desc_bounds = crate::helpers::image_search::rect_bounds(desc_rect);
                    draw_rect_bounds(&mut pop_ov, crate::helpers::image_search::rect_bounds(time_rect), (0, 220, 255, 255), 1);
                    draw_rect_bounds(&mut pop_ov, crate::helpers::image_search::rect_bounds(point_rect), (255, 0, 220, 255), 1);
                    draw_rect_bounds(&mut pop_ov, desc_bounds, (255, 180, 0, 255), 1);

                    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
                    let pt_font = "coc-cgpoint";
                    let tm_font = "coc-cgtime";
                    let fonts = [pt_font, tm_font];
                    for f in fonts {
                        if !ocr.fonts.contains_key(f) {
                            let dir = std::path::Path::new("assets").join("ocr_symbols").join(f);
                            if xbemod_vision::assets::is_dir(&dir) {
                                if let Err(e) = ocr.load_font(f, &dir) {
                                    tracing::warn!("CG probe: failed loading {}: {}", f, e);
                                }
                            }
                        }
                    }

                    let crop_and_save = |img: &xbemod_vision::Image, r: (i32, i32, u32, u32), tag: &str| -> Option<image::RgbaImage> {
                        let (rx, ry, rw, rh) = r;
                        if rx < 0 || ry < 0 {
                            return None;
                        }
                        let (x0, y0) = (rx as u32, ry as u32);
                        if x0 + rw > img.width() || y0 + rh > img.height() {
                            return None;
                        }
                        let crop = image::imageops::crop_imm(img, x0, y0, rw, rh).to_image();
                        let _ = crop.save(dbg_dir.join(format!("cg_tile_{:02}_{}_raw.png", i + 1, tag)));
                        Some(crop)
                    };

                    let pt_crop = crop_and_save(&pop, point_rect, "point");
                    let tm_crop = crop_and_save(&pop, time_rect, "time");

                    let white_fill_mask = |img: &image::RgbaImage, min_rgb: u8| -> image::RgbaImage {
                        let (w, h) = img.dimensions();
                        let mut out = image::RgbaImage::new(w, h);
                        for (x, y, p) in img.enumerate_pixels() {
                            let v = if p[0] >= min_rgb && p[1] >= min_rgb && p[2] >= min_rgb { 255u8 } else { 0u8 };
                            out.put_pixel(x, y, image::Rgba([v, v, v, 255]));
                        }
                        out
                    };
                    let pt_masked = pt_crop.as_ref().map(|c| {
                        let m = white_fill_mask(c, 242);
                        let _ = m.save(dbg_dir.join(format!("cg_tile_{:02}_point_mask.png", i + 1)));
                        m
                    });
                    let tm_masked = tm_crop.as_ref().map(|c| {
                        let m = white_fill_mask(c, 242);
                        let _ = m.save(dbg_dir.join(format!("cg_tile_{:02}_time_mask.png", i + 1)));
                        m
                    });

                    let mut per_font = Vec::new();
                    if ocr.fonts.contains_key(pt_font) {
                        let pt_txt = pt_masked
                            .as_ref()
                            .and_then(|c| ocr.recognize(c, pt_font).ok())
                            .map(|r| r.text)
                            .unwrap_or_default();
                        per_font.push(format!("{}:pt={:?}", pt_font, pt_txt));
                    } else {
                        per_font.push(format!("{}:not_loaded", pt_font));
                    }
                    if ocr.fonts.contains_key(tm_font) {
                        let tm_txt = tm_masked
                            .as_ref()
                            .and_then(|c| ocr.recognize(c, tm_font).ok())
                            .map(|r| r.text)
                            .unwrap_or_default();
                        per_font.push(format!("{}:tm={:?}", tm_font, tm_txt));
                    } else {
                        per_font.push(format!("{}:not_loaded", tm_font));
                    }
                    drop(ocr);

                    let desc_matcher = xbemod_vision::TemplateMatcher {
                        scales: vec![1.0],
                        min_confidence: 0.75,
                        ..Default::default()
                    };
                    let check_desc = |name: &str| -> Option<xbemod_vision::Match> {
                        let p = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR).join(name);
                        let t = xbemod_vision::Template::load(&p).ok()?;
                        desc_matcher.find_best_region(&pop, &t, desc_bounds)
                    };
                    let mp_hit = check_desc("multiplayer.png");
                    let bb_hit = check_desc("builder.png");
                    if let Some(ref m) = mp_hit {
                        crate::helpers::pixels::draw_rect(&mut pop_ov, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
                    }
                    if let Some(ref m) = bb_hit {
                        crate::helpers::pixels::draw_rect(&mut pop_ov, m.x, m.y, m.w, m.h, (0, 160, 255, 255), 2);
                    }
                    let village_tag = match (mp_hit.as_ref(), bb_hit.as_ref()) {
                        (Some(m), None) => format!("MV({:.3})", m.confidence),
                        (None, Some(b)) => format!("BB({:.3})", b.confidence),
                        (Some(m), Some(b)) => format!("BOTH({:.3}/{:.3})", m.confidence, b.confidence),
                        (None, None) => "UNKNOWN".to_string(),
                    };
                    per_font.push(format!("side={}", village_tag));

                    lines.push(format!(
                        "  #{:02} {} tile=({},{}) start=({},{}) conf={:.3} | {}",
                        i + 1,
                        h.id,
                        cx,
                        cy,
                        sx,
                        sy,
                        sm.confidence,
                        per_font.join(" | ")
                    ));
                } else {
                    lines.push(format!(
                        "  #{:02} {} tile=({},{}) -> start_btn NOT FOUND",
                        i + 1,
                        h.id,
                        cx,
                        cy
                    ));
                }
                let _ = pop_ov.save(dbg_dir.join(format!("cg_start_{:02}.png", i + 1)));

                // Click the same tile again to close popup
                crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
                crate::helpers::click::wait_ms(400).await;
            }
        }
    }

    // Optional cooldown popup check before scrolling
    let cd_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
        .join("cooldown_title.png");
    let mut cooldown_open = false;
    if xbemod_vision::assets::exists(&cd_path) {
        if let Ok(cd_tmpl) = xbemod_vision::Template::load(&cd_path) {
            let cd_matcher = xbemod_vision::TemplateMatcher {
                scales: vec![1.0],
                min_confidence: 0.80,
                ..Default::default()
            };
            let cd_bounds = crate::helpers::image_search::rect_bounds(roi.cooldown_title_rect);
            if let Some(m) = cd_matcher.find_best_region(&screen, &cd_tmpl, cd_bounds) {
                cooldown_open = true;
                lines.push(format!(
                    "COOLDOWN POPUP DETECTED (conf={:.3}) -> skipping scroll to row 3",
                    m.confidence
                ));
            }
        }
    }

    if !cooldown_open {
        let (dsx, dsy, dex, dey) = roi.board_scroll_drag;
        crate::helpers::click::click_drag(bot, dsx, dsy, dex, dey, 500).await;
        crate::helpers::click::wait_ms(800).await;

        let screen3 = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let _ = screen3.save(dbg_dir.join("cg_challenges_row3_raw.png"));
        let row3_bounds = crate::helpers::image_search::rect_bounds(roi.row3_rect);
        let mut overlay3 = screen3.clone();
        draw_rect_bounds(&mut overlay3, row3_bounds, (255, 220, 0, 255), 2);

        let scan3_started = std::time::Instant::now();
        let batch_hits3 = crate::clan_games::board::scan_region_hits(&screen3, roi.row3_rect, &png_paths);
        let scan3_ms = scan3_started.elapsed().as_millis();
        let hits3: Vec<Hit> = batch_hits3
            .into_iter()
            .map(|bh| {
                let enabled = bot.config.village.clan_games_config.is_challenge_enabled(&bh.id);
                Hit {
                    id: bh.id,
                    stem: bh.stem,
                    m: bh.m,
                    enabled,
                }
            })
            .collect();
        for h in &hits3 {
            let col = if h.enabled { (0, 255, 0, 255) } else { (0, 210, 255, 255) };
            crate::helpers::pixels::draw_rect(&mut overlay3, h.m.x, h.m.y, h.m.w, h.m.h, col, 2);
        }
        lines.push(format!(
            "--- Row 3 after scroll ({},{})->({},{}) | ROI={:?} | matched={} | scan_r3={}ms ---",
            dsx, dsy, dex, dey, roi.row3_rect, hits3.len(), scan3_ms
        ));
        for (i, h) in hits3.iter().enumerate() {
            let (cx, cy) = h.m.center();
            let flag = if h.enabled { "ENABLED" } else { "disabled" };
            lines.push(format!(
                "  #R3-{:02} [{}] {} ({}) @ ({},{}) conf={:.3}",
                i + 1, flag, h.id, h.stem, cx, cy, h.m.confidence
            ));
        }        let _ = overlay3.save(dbg_dir.join("cg_challenges_row3_overlay.png"));
    }

    lines.push("saved: cg_challenges_raw.png, cg_challenges_overlay.png, cg_challenges_row3_raw.png, cg_challenges_row3_overlay.png".to_string());
    Ok(lines.join("\n"))
}

pub async fn test_clan_games_event_time(bot: &mut crate::Bot) -> Result<String> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let (rx, ry, rw, rh) = roi.time_remain_rect;
    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut overlay = screen.clone();
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.time_remain_rect),
        (0, 220, 255, 255),
        2,
    );
    let _ = overlay.save(dbg_dir.join("cg_event_time_overlay.png"));

    if rx < 0 || ry < 0 || (rx as u32) + rw > screen.width() || (ry as u32) + rh > screen.height() {
        return Ok(format!(
            "CG EventTime | screen={:?} | ROI={:?} out of bounds for {}x{}",
            step,
            roi.time_remain_rect,
            screen.width(),
            screen.height()
        ));
    }

    let crop = image::imageops::crop_imm(&screen, rx as u32, ry as u32, rw, rh).to_image();
    let _ = crop.save(dbg_dir.join("cg_event_time_raw.png"));

    let bg_tl = crop.get_pixel(1, 1);
    let bg_br = crop.get_pixel(rw.saturating_sub(2), rh.saturating_sub(2));
    let mut cnt_max_230 = 0u32;
    let mut cnt_min_240 = 0u32;
    let mut cnt_min_250 = 0u32;
    for p in crop.pixels() {
        let mx = p[0].max(p[1]).max(p[2]);
        let mn = p[0].min(p[1]).min(p[2]);
        if mx >= 230 { cnt_max_230 += 1; }
        if mn >= 240 { cnt_min_240 += 1; }
        if mn >= 250 { cnt_min_250 += 1; }
    }

    let font_name = "coc-cgremain";
    let mut ocr_note = format!("{}:not_loaded", font_name);
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    if !ocr.fonts.contains_key(font_name) {
        let dir = std::path::Path::new("assets").join("ocr_symbols").join(font_name);
        if xbemod_vision::assets::is_dir(&dir) {
            if let Err(e) = ocr.load_font(font_name, &dir) {
                ocr_note = format!("{}:load_err={}", font_name, e);
            }
        }
    }
    if ocr.fonts.contains_key(font_name) {
        let (cw, ch) = crop.dimensions();
        let mut masked = image::RgbaImage::new(cw, ch);
        for (x, y, p) in crop.enumerate_pixels() {
            let v = if p[0] >= 242 && p[1] >= 242 && p[2] >= 242 { 255u8 } else { 0u8 };
            masked.put_pixel(x, y, image::Rgba([v, v, v, 255]));
        }
        let _ = masked.save(dbg_dir.join("cg_event_time_mask.png"));
        ocr_note = match ocr.recognize(&masked, font_name) {
            Ok(r) => format!("{}:masked={:?}", font_name, r.text),
            Err(e) => format!("{}:err={}", font_name, e),
        };
    }

    Ok(format!(
        "CG EventTime | screen={:?} | ROI={:?}\n\
         bg_tl=({},{},{}) bg_br=({},{},{}) | px max>=230:{} min>=240:{} min>=250:{}\n\
         ocr: {}\n\
         saved: Profiles/.../Logs/cg_crops/cg_event_time_raw.png, cg_event_time_overlay.png",
        step,
        roi.time_remain_rect,
        bg_tl[0], bg_tl[1], bg_tl[2],
        bg_br[0], bg_br[1], bg_br[2],
        cnt_max_230, cnt_min_240, cnt_min_250,
        ocr_note
    ))
}

pub async fn test_clan_games_start_first(bot: &mut crate::Bot) -> Result<String> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let board_bounds = crate::helpers::image_search::rect_bounds(roi.board_rect);
    let start_bounds = crate::helpers::image_search::rect_bounds(roi.start_btn_rect);

    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    if step != crate::screen::ScreenStep::ClanGamesWindow {
        return Ok(format!(
            "CG StartFirst | ABORTED: expected ClanGamesWindow, got {:?}",
            step
        ));
    }

    let start_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
        .join("start_btn.png");
    if !xbemod_vision::assets::exists(&start_path) {
        return Ok(format!(
            "CG StartFirst | ABORTED: missing {}",
            start_path.display()
        ));
    }

    let dir = std::path::Path::new(crate::clan_games::roi::CG_CHALLENGE_TEMPLATES_DIR);
    let mut png_paths: Vec<std::path::PathBuf> = match xbemod_vision::assets::list_files(dir) {
        Ok(entries) => entries
            .into_iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    png_paths.sort();

    let tile_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.80,
        ..Default::default()
    };
    let enabled_ids = &bot.config.village.clan_games_config.enabled_challenges;
    let mut fallback: Option<(String, String, xbemod_vision::Match)> = None;
    let mut chosen: Option<(String, String, xbemod_vision::Match)> = None;

    for p in png_paths {
        let Ok(tmpl) = xbemod_vision::Template::load(&p) else { continue };
        if let Some(m) = tile_matcher.find_best_region(&screen, &tmpl, board_bounds) {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            let id = crate::clan_games::templates::challenge_id_from_template_stem(&stem);
            if enabled_ids.iter().any(|e| e == id) {
                chosen = Some((id.to_string(), stem, m));
                break;
            }
            if fallback.is_none() {
                fallback = Some((id.to_string(), stem, m));
            }
        }
    }
    let Some((id, stem, tm)) = chosen.or(fallback) else {
        return Ok("CG StartFirst | NO matching challenge tile found in board_rect".to_string());
    };

    let (cx, cy) = tm.center();
    crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
    crate::helpers::click::wait_ms(1000).await;

    let pop = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let mut ov = pop.clone();
    draw_rect_bounds(&mut ov, start_bounds, (255, 220, 0, 255), 2);
    crate::helpers::pixels::draw_rect(&mut ov, tm.x, tm.y, tm.w, tm.h, (0, 255, 0, 255), 2);

    let start_tmpl = xbemod_vision::Template::load(&start_path)?;
    let start_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    let Some(sm) = start_matcher.find_best_region(&pop, &start_tmpl, start_bounds) else {
        let _ = ov.save(dbg_dir.join("cg_before_start_overlay.png"));
        return Ok(format!(
            "CG StartFirst | tile={} ({}) @ ({},{}) -> start_btn NOT FOUND\nsaved: cg_before_start_overlay.png",
            id, stem, cx, cy
        ));
    };

    let (sx, sy) = sm.center();
    crate::helpers::pixels::draw_rect(&mut ov, sm.x, sm.y, sm.w, sm.h, (0, 255, 0, 255), 2);
    let _ = ov.save(dbg_dir.join("cg_before_start_overlay.png"));

    crate::helpers::click::tap(&*bot.emulator, sx, sy).await?;
    crate::helpers::click::wait_ms(1200).await;

    let after = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let _ = after.save(dbg_dir.join("cg_after_start_raw.png"));
    let after_step = crate::screen::detect_screen(&analyzer, &after, &bot.screen_cfg);

    Ok(format!(
        "CG StartFirst | STARTED {} ({})\n\
         tile=({},{}) conf={:.3} -> start=({},{}) conf={:.3} | after_screen={:?}\n\
         saved: Profiles/.../Logs/cg_crops/cg_before_start_overlay.png, cg_after_start_raw.png",
        id, stem, cx, cy, tm.confidence, sx, sy, sm.confidence, after_step
    ))
}

pub async fn test_clan_games_active_slot(bot: &mut crate::Bot, auto_trash: bool) -> Result<String> {
    let started = std::time::Instant::now();
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let roi = crate::clan_games::ClanGamesRoiConfig::default();

    let screen = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let step = crate::screen::detect_screen(&analyzer, &screen, &bot.screen_cfg);
    if step != crate::screen::ScreenStep::ClanGamesWindow {
        return Ok(format!(
            "CG ActiveSlot | ABORTED: expected ClanGamesWindow, got {:?}",
            step
        ));
    }

    let slot_active = crate::clan_games::board::is_slot1_active(&screen, &roi);
    let slot_failed = crate::clan_games::board::is_slot1_failed(&screen, &roi);

    if slot_failed {
        let dbg_dir = xbemod_common::logs_path("cg_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let (rx, ry, rw, rh) = roi.active_slot1_rect;
        let cx = rx + (rw as i32) / 2;
        let cy = ry + (rh as i32) / 2;
        crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
        crate::helpers::click::wait_ms(900).await;

        let trash_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
            .join("trash_btn.png");
        let trash_bounds = crate::helpers::image_search::rect_bounds(roi.trash_btn_rect);
        let trash_matcher = xbemod_vision::TemplateMatcher {
            scales: vec![1.0],
            min_confidence: 0.75,
            ..Default::default()
        };

        let mut pop = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let _ = pop.save(dbg_dir.join("cg_failed_slot_raw.png"));

        let mut trash_hit = None;
        if xbemod_vision::assets::exists(&trash_path) {
            if let Ok(trash_tmpl) = xbemod_vision::Template::load(&trash_path) {
                for attempt in 0..10 {
                    if attempt > 0 {
                        crate::helpers::click::wait_ms(500).await;
                        pop = crate::helpers::pixels::grab_screen(
                            &*bot.emulator,
                            &mut *bot.capture,
                            &bot.screenshot_path,
                        )
                        .await?;
                    }
                    if let Some(tm) = trash_matcher.find_best_region(&pop, &trash_tmpl, trash_bounds) {
                        trash_hit = Some(tm);
                        break;
                    }
                }
            }
        }

        let mut ov = pop.clone();
        draw_rect_bounds(&mut ov, crate::helpers::image_search::rect_bounds(roi.active_slot1_rect), (255, 60, 60, 255), 2);
        draw_rect_bounds(&mut ov, trash_bounds, (0, 220, 255, 255), 2);
        if let Some(ref tm) = trash_hit {
            crate::helpers::pixels::draw_rect(&mut ov, tm.x, tm.y, tm.w, tm.h, (0, 255, 0, 255), 2);
        }
        let _ = ov.save(dbg_dir.join("cg_failed_slot_overlay.png"));

        let Some(tm) = trash_hit else {
            let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
            return Ok(format!(
                "CG ActiveSlot | slot1_failed=true (#EB2B26) | trash_btn NOT FOUND in {:?}\n\
                 saved: cg_failed_slot_raw.png, cg_failed_slot_overlay.png (cek template/ROI kanan!)",
                roi.trash_btn_rect
            ));
        };

        let (tx, ty) = tm.center();
        if !auto_trash {
            let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
            return Ok(format!(
                "CG ActiveSlot | slot1_failed=true (#EB2B26) | trash_btn=HIT({},{}) conf={:.3} in {:?} | [DRY-RUN]\n\
                 saved: cg_failed_slot_raw.png, cg_failed_slot_overlay.png",
                tx, ty, tm.confidence, roi.trash_btn_rect
            ));
        }

        crate::helpers::click::tap(&*bot.emulator, tx, ty).await?;
        let mut saw_screens: Vec<String> = Vec::new();
        let mut confirm_note = "no OkCancelPage within 3.5s".to_string();
        for idx in 0..7 {
            crate::helpers::click::wait_ms(500).await;
            let s = crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?;
            if idx == 0 {
                let _ = s.save(dbg_dir.join("cg_failed_after_trash.png"));
            }
            let st = crate::screen::detect_screen(&analyzer, &s, &bot.screen_cfg);
            saw_screens.push(format!("{:?}", st));
            if st == crate::screen::ScreenStep::OkCancelPage {
                let (ox, oy) = roi.confirm_ok_btn;
                crate::helpers::click::tap(&*bot.emulator, ox, oy).await?;
                confirm_note = format!("OkCancelPage -> clicked OK ({},{})", ox, oy);
                break;
            }
            if st == crate::screen::ScreenStep::ClanGamesWindow
                && !crate::clan_games::board::is_slot1_failed(&s, &roi)
            {
                confirm_note = "Failed slot cleared directly (no confirm popup)".to_string();
                break;
            }
        }

        crate::helpers::click::wait_ms(1200).await;
        let after = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        let after_step = crate::screen::detect_screen(&analyzer, &after, &bot.screen_cfg);
        let cooldown = crate::clan_games::board::is_cooldown_popup_open(&after, &roi);

        return Ok(format!(
            "CG ActiveSlot | slot1_failed=true | clicked trash ({},{}) conf={:.3}\n\
             poll_screens=[{}] | {}\n\
             after_screen={:?} | cooldown_popup={} | {}ms\n\
             saved: cg_failed_slot_raw.png, cg_failed_slot_overlay.png, cg_failed_after_trash.png",
            tx, ty, tm.confidence,
            saw_screens.join(", "),
            confirm_note,
            after_step,
            cooldown,
            started.elapsed().as_millis()
        ));
    }

    if !slot_active {
        return Ok("CG ActiveSlot | slot1_yellow=false, slot1_failed=false".to_string());
    }

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let slot_bounds = crate::helpers::image_search::rect_bounds(roi.active_slot1_rect);

    // Step 1: Scan all challenge templates inside active_slot1_rect (370,165,120,155).
    let png_paths = crate::clan_games::board::list_challenge_template_paths();
    let tile_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.80,
        ..Default::default()
    };
    let mut best: Option<(String, String, xbemod_vision::Match)> = None;
    if let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(&screen, slot_bounds) {
        for p in &png_paths {
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
            let Ok(tmpl) = xbemod_vision::Template::load(p) else { continue };
            for m in tile_matcher.find_all_cached(&cache, &tmpl) {
                let replace = best
                    .as_ref()
                    .map(|(_, _, bm)| m.confidence > bm.confidence)
                    .unwrap_or(true);
                if replace {
                    let id = crate::clan_games::templates::challenge_id_from_template_stem(stem).to_string();
                    best = Some((id, stem.to_string(), m));
                }
            }
        }
    }

    let Some((raw_id, stem, tile_m)) = best else {
        let mut ov = screen.clone();
        draw_rect_bounds(&mut ov, slot_bounds, (255, 220, 0, 255), 2);
        let _ = ov.save(dbg_dir.join("cg_active_slot_overlay.png"));
        return Ok(format!(
            "CG ActiveSlot | slot1_yellow=true | NO challenge template matched in {:?} (safe skip)\nsaved: cg_active_slot_overlay.png",
            roi.active_slot1_rect
        ));
    };

    let twin = match raw_id.as_str() {
        "D-WallWhacker" | "BBD-WallDes" => Some(("D-WallWhacker", "BBD-WallDes")),
        "D-BBreakdown" | "BBD-BuildingDes" => Some(("D-BBreakdown", "BBD-BuildingDes")),
        _ => None,
    };

    let (rx, ry, rw, rh) = roi.active_slot1_rect;
    let cx = rx + (rw as i32) / 2;
    let cy = ry + (rh as i32) / 2;

    let trash_path = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR)
        .join("trash_btn.png");
    let trash_bounds = crate::helpers::image_search::rect_bounds(roi.trash_btn_rect);
    let trash_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };

    let mut popup_open = false;
    let mut pop_img: Option<xbemod_vision::Image> = None;
    let mut trash_hit: Option<xbemod_vision::Match> = None;

    let mut resolved_id = raw_id.clone();
    let mut marker_note = "non-shared (no tap needed)".to_string();

    if let Some((mv_id, bb_id)) = twin {
        if !xbemod_vision::assets::exists(&trash_path) {
            return Ok(format!(
                "CG ActiveSlot | matched shared {} ({}) conf={:.3} | ABORTED: missing {}",
                raw_id, stem, tile_m.confidence, trash_path.display()
            ));
        }
        let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
        crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
        popup_open = true;

        for _ in 0..16 {
            crate::helpers::click::wait_ms(500).await;
            let s = crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?;
            if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, trash_bounds) {
                pop_img = Some(s);
                trash_hit = Some(tm);
                break;
            }
        }

        let (Some(pop), Some(tm)) = (pop_img.as_ref(), trash_hit.as_ref()) else {
            let last = crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?;
            let _ = last.save(dbg_dir.join("cg_active_slot_timeout.png"));
            let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
            return Ok(format!(
                "CG ActiveSlot | matched shared {} ({}) | trash_btn NOT FOUND in {:?} within 8s\nsaved: cg_active_slot_timeout.png",
                raw_id, stem, roi.trash_btn_rect
            ));
        };

        let desc_bounds = crate::helpers::image_search::rect_bounds(roi.desc_village_rect);
        let desc_matcher = xbemod_vision::TemplateMatcher {
            scales: vec![1.0],
            min_confidence: 0.75,
            ..Default::default()
        };
        let check_marker = |name: &str| -> (String, Option<xbemod_vision::Match>) {
            let p = std::path::Path::new(crate::clan_games::roi::CG_UI_TEMPLATES_DIR).join(name);
            if !xbemod_vision::assets::exists(&p) {
                return (format!("{}=missing", name), None);
            }
            let Ok(t) = xbemod_vision::Template::load(&p) else {
                return (format!("{}=load_err", name), None);
            };
            match desc_matcher.find_best_region(pop, &t, desc_bounds) {
                Some(m) => (format!("{}=HIT({:.3})", name, m.confidence), Some(m)),
                None => (format!("{}=miss", name), None),
            }
        };
        let (mp_note, mp_hit) = check_marker("multiplayer.png");
        let (bb_note, bb_hit) = check_marker("builder.png");
        marker_note = format!("shared -> {} | {}", mp_note, bb_note);

        let mut ov = pop.clone();
        draw_rect_bounds(&mut ov, slot_bounds, (255, 220, 0, 255), 2);
        draw_rect_bounds(&mut ov, trash_bounds, (255, 80, 80, 255), 2);
        draw_rect_bounds(&mut ov, desc_bounds, (0, 220, 255, 255), 2);
        crate::helpers::pixels::draw_rect(&mut ov, tm.x, tm.y, tm.w, tm.h, (0, 255, 0, 255), 2);
        if let Some(ref m) = mp_hit {
            crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
        }
        if let Some(ref m) = bb_hit {
            crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 160, 255, 255), 2);
        }
        let _ = ov.save(dbg_dir.join("cg_active_slot_overlay.png"));

        match (mp_hit.is_some(), bb_hit.is_some()) {
            (true, false) => resolved_id = mv_id.to_string(),
            (false, true) => resolved_id = bb_id.to_string(),
            _ => {
                let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
                return Ok(format!(
                    "CG ActiveSlot | shared {} ({}) -> {} | AMBIGUOUS/UNKNOWN (safe skip, no trash)\nsaved: cg_active_slot_overlay.png",
                    raw_id, stem, marker_note
                ));
            }
        }
    } else {
        let mut ov = screen.clone();
        draw_rect_bounds(&mut ov, slot_bounds, (255, 220, 0, 255), 2);
        crate::helpers::pixels::draw_rect(&mut ov, tile_m.x, tile_m.y, tile_m.w, tile_m.h, (0, 255, 0, 255), 2);
        let _ = ov.save(dbg_dir.join("cg_active_slot_overlay.png"));
    }

    let is_bb = xbemod_common::clan_games::find_cg_challenge(&resolved_id)
        .map(|d| d.category.is_bb())
        .unwrap_or(false);
    let enabled = bot.config.village.clan_games_config.is_challenge_enabled(&resolved_id);

    if enabled {
        if popup_open {
            let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
        }
        return Ok(format!(
            "CG ActiveSlot | id={} ({}) conf={:.3} | is_bb={} | ENABLED | {} | {}ms\nsaved: cg_active_slot_overlay.png",
            resolved_id, stem, tile_m.confidence, is_bb, marker_note, started.elapsed().as_millis()
        ));
    }

    if !auto_trash {
        if popup_open {
            let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
        }
        return Ok(format!(
            "CG ActiveSlot | id={} ({}) conf={:.3} | is_bb={} | DISABLED | [DRY-RUN] would trash | {} | {}ms\nsaved: cg_active_slot_overlay.png",
            resolved_id, stem, tile_m.confidence, is_bb, marker_note, started.elapsed().as_millis()
        ));
    }

    if !popup_open {
        if !xbemod_vision::assets::exists(&trash_path) {
            return Ok(format!(
                "CG ActiveSlot | id={} DISABLED | ABORTED: missing {}",
                resolved_id, trash_path.display()
            ));
        }
        let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
        crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
        for _ in 0..16 {
            crate::helpers::click::wait_ms(500).await;
            let s = crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?;
            if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, trash_bounds) {
                trash_hit = Some(tm);
                break;
            }
        }
    }

    let Some(tm) = trash_hit else {
        let _ = crate::helpers::click::tap(&*bot.emulator, cx, cy).await;
        return Ok(format!(
            "CG ActiveSlot | id={} DISABLED | trash_btn NOT FOUND in {:?} within 8s",
            resolved_id, roi.trash_btn_rect
        ));
    };

    let (tx, ty) = tm.center();
    crate::helpers::click::tap(&*bot.emulator, tx, ty).await?;

    let mut confirmed = false;
    for _ in 0..9 {
        crate::helpers::click::wait_ms(350).await;
        let s = crate::helpers::pixels::grab_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
        )
        .await?;
        if crate::screen::detect_screen(&analyzer, &s, &bot.screen_cfg)
            == crate::screen::ScreenStep::OkCancelPage
        {
            let (ox, oy) = roi.confirm_ok_btn;
            crate::helpers::click::tap(&*bot.emulator, ox, oy).await?;
            confirmed = true;
            break;
        }
    }

    if !confirmed {
        return Ok(format!(
            "CG ActiveSlot | id={} DISABLED | clicked trash ({},{}) but OkCancelPage did not appear",
            resolved_id, tx, ty
        ));
    }

    crate::helpers::click::wait_ms(800).await;
    let after = crate::helpers::pixels::grab_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
    )
    .await?;
    let cooldown = crate::clan_games::board::is_cooldown_popup_open(&after, &roi);

    Ok(format!(
        "CG ActiveSlot | id={} ({}) is_bb={} | DISABLED -> TRASHED (ok={:?}, cooldown_popup={}) | {} | {}ms",
        resolved_id,
        stem,
        is_bb,
        roi.confirm_ok_btn,
        cooldown,
        marker_note,
        started.elapsed().as_millis()
    ))
}

/// Vision Tester: probe bottom-right `Challenge Progress` popup (`NotVisible` / `InProgress` / `Completed`),
/// save overlay to `Logs/cg_crops/cg_progress_overlay.png`, and optionally tap `New Challenge` to verify
/// opening `ScreenStep::ClanGamesWindow`.
pub async fn test_clan_games_challenge_progress(
    bot: &mut crate::Bot,
    tap_new_challenge: bool,
) -> Result<String> {
    let roi = crate::clan_games::ClanGamesRoiConfig::default();
    let min_conf = 0.75_f32;
    let settle_ms = 1000_u64;
    let max_wait_ms = 5500_u64;
    let confirm_wait_ms = 3000_u64;

    crate::helpers::click::wait_ms(settle_ms).await;
    let poll_res = crate::clan_games::board::poll_challenge_progress_detailed(
        bot,
        &roi,
        min_conf,
        max_wait_ms,
        confirm_wait_ms,
    )
    .await?;

    let screen = match poll_res.last_screen {
        Some(img) => img,
        None => {
            crate::helpers::pixels::grab_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
            )
            .await?
        }
    };
    let insp = poll_res
        .last_inspect
        .unwrap_or_else(|| crate::clan_games::board::inspect_challenge_progress(&screen, &roi, min_conf));
    let state = poll_res.state;

    let dbg_dir = xbemod_common::logs_path("cg_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut overlay = screen.clone();
    let bounds = crate::helpers::image_search::rect_bounds(roi.challenge_progress_rect);
    draw_rect_bounds(&mut overlay, bounds, (255, 220, 0, 255), 2);

    let title_str = if let Some(ref tm) = insp.title_best {
        let col = if tm.confidence >= min_conf { (0, 255, 0, 255) } else { (255, 80, 80, 255) };
        crate::helpers::pixels::draw_rect(&mut overlay, tm.x, tm.y, tm.w, tm.h, col, 2);
        let (cx, cy) = tm.center();
        format!("{:.3} @ ({},{})", tm.confidence, cx, cy)
    } else {
        "none (missing template?)".to_string()
    };

    let end_str = if let Some(ref em) = insp.end_best {
        let col = if em.confidence >= min_conf { (0, 255, 0, 255) } else { (255, 80, 80, 255) };
        crate::helpers::pixels::draw_rect(&mut overlay, em.x, em.y, em.w, em.h, col, 2);
        let (cx, cy) = em.center();
        format!("{:.3} @ ({},{})", em.confidence, cx, cy)
    } else {
        "none (missing template?)".to_string()
    };

    let btn_str = if let Some(ref bm) = insp.btn_best {
        let col = if bm.confidence >= min_conf { (0, 255, 0, 255) } else { (255, 80, 80, 255) };
        crate::helpers::pixels::draw_rect(&mut overlay, bm.x, bm.y, bm.w, bm.h, col, 2);
        let (cx, cy) = bm.center();
        format!("{:.3} @ ({},{})", bm.confidence, cx, cy)
    } else {
        "none (missing template?)".to_string()
    };

    let _ = overlay.save(dbg_dir.join("cg_progress_overlay.png"));

    let mut report = format!(
        "Challenge Progress Popup ({}x{}, ROI={:?}, min_conf={:.2}, settle={}ms, max_wait={}ms, confirm={}ms, elapsed={}ms, recoveries={})\n\
         state={:?}\n\
         title={}\n\
         end={}\n\
         new_challenge_btn={}\n\
         overlay=Logs/cg_crops/cg_progress_overlay.png",
        screen.width(),
        screen.height(),
        roi.challenge_progress_rect,
        min_conf,
        settle_ms,
        max_wait_ms,
        confirm_wait_ms,
        poll_res.elapsed_ms,
        poll_res.recoveries,
        state,
        title_str,
        end_str,
        btn_str
    );

    if tap_new_challenge {
        if let crate::clan_games::board::ChallengeProgressState::Completed {
            new_btn_center: (cx, cy),
            ..
        } = state
        {
            let analyzer = xbemod_vision::ColorAnalyzer::new();
            crate::helpers::click::tap(&*bot.emulator, cx, cy).await?;
            crate::helpers::click::wait_ms(600).await;
            let mut waited_ms: u64 = 600;
            let mut opened = false;
            let mut last_step = crate::screen::ScreenStep::Unknown;
            for _ in 0..15 {
                let s = crate::helpers::pixels::grab_screen(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                )
                .await?;
                last_step = crate::screen::detect_screen(&analyzer, &s, &bot.screen_cfg);
                if last_step == crate::screen::ScreenStep::ClanGamesWindow {
                    opened = true;
                    break;
                }
                crate::helpers::click::wait_ms(300).await;
                waited_ms += 300;
            }
            report.push_str(&format!(
                "\ntap_new_challenge=({}, {}) -> opened={} waited={}ms last_step={:?}",
                cx, cy, opened, waited_ms, last_step
            ));
        } else {
            report.push_str("\ntap_new_challenge skipped (state is not Completed).");
        }
    }

    Ok(report)
}

/// Vision Tester: BuilderMenu -> Laboratory tab -> ROI overlay + check_lab_potion.
pub async fn test_lab_potion(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    use crate::auto_upgrade::actions::{
        check_lab_potion, is_least_upgrade_time_over_one_day, open_main_builder,
        probe_research_potion_used, switch_builder_tab, RESEARCH_POTION_USED_ROI,
    };
    use crate::auto_upgrade::models::UpgradeTab;
    use crate::auto_upgrade::vision::has_active_top_progress_bar;
    use crate::helpers::pixels::{draw_rect, grab_screen};

    if bot.auto_upgrade_assets.tab_lab.is_none() {
        let au_dir = std::path::Path::new("assets").join("templates").join("auto_upgrade");
        bot.auto_upgrade_assets = crate::auto_upgrade::assets::AutoUpgradeAssets::load(&au_dir);
    }
    tracing::info!(
        "VisionTester [Lab Potion]: assets tab_lab={} least_time_d={} research_potion={} research_potion_used={}",
        bot.auto_upgrade_assets.tab_lab.is_some(),
        bot.auto_upgrade_assets.least_time_d.is_some(),
        bot.auto_upgrade_assets.research_potion.is_some(),
        bot.auto_upgrade_assets.research_potion_used.is_some(),
    );

    if !open_main_builder(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path, &bot.auto_upgrade_roi, &bot.screen_cfg).await? {
        return Ok("lab_potion: gagal membuka BuilderMenu".to_string());
    }
    if !switch_builder_tab(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path, &bot.auto_upgrade_assets, &*bot.auto_upgrade_ocr.borrow(), &bot.auto_upgrade_roi, UpgradeTab::Laboratory).await? {
        return Ok("lab_potion: gagal pindah ke tab Laboratory".to_string());
    }
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let active_bar = has_active_top_progress_bar(&screen, &bot.auto_upgrade_roi);
    let over_1d = is_least_upgrade_time_over_one_day(&screen, &bot.auto_upgrade_assets, &bot.auto_upgrade_roi).await;
    let d_conf = bot.auto_upgrade_assets.least_time_d.as_ref().and_then(|tpl| {
        let (rx, ry, rw, rh) = bot.auto_upgrade_roi.least_upgrade_time;
        xbemod_vision::TemplateMatcher { min_confidence: 0.0, ..Default::default() }
            .find_best_region(&screen, tpl, (rx, ry, rx + rw as i32, ry + rh as i32))
            .map(|m| m.confidence)
    });
    let (used_active, used_hit) = probe_research_potion_used(&screen, &bot.auto_upgrade_assets);
    let used_conf = used_hit.map(|h| h.4);

    let dir = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dir);
    let mut ov = screen.clone();
    let (lx, ly, lw, lh) = bot.auto_upgrade_roi.least_upgrade_time;
    draw_rect(&mut ov, lx, ly, lw, lh, if over_1d { (0, 255, 120, 255) } else { (255, 140, 0, 255) }, 2);
    let (mx, my, mw, mh) = bot.auto_upgrade_roi.magic_items_btn_region;
    draw_rect(&mut ov, mx, my, mw, mh, (0, 220, 255, 255), 2);
    let (ux, uy, uw, uh) = RESEARCH_POTION_USED_ROI;
    draw_rect(&mut ov, ux, uy, uw, uh, if used_active { (0, 255, 120, 255) } else { (255, 180, 0, 255) }, 2);
    if let Some((hx, hy, hw, hh, _)) = used_hit {
        draw_rect(&mut ov, hx, hy, hw, hh, if used_active { (0, 255, 120, 255) } else { (255, 140, 0, 255) }, 2);
    }
    let ov_saved = ov.save(dir.join("lab_potion_tab_overlay.png")).is_ok();
    let ov_note = if ov_saved { " | overlay: Logs/village_crops/lab_potion_tab_overlay.png" } else { "" };
    let mode = if dry_run { "DRY-RUN" } else { "LIVE" };

    tracing::info!(
        "VisionTester [Lab Potion]: active_bar={} over_1d={} d_conf={:?} used_active={} used_conf={:?} used_roi={:?} least_roi={:?} magic_btn_roi={:?} overlay={}",
        active_bar, over_1d, d_conf, used_active, used_conf, RESEARCH_POTION_USED_ROI, bot.auto_upgrade_roi.least_upgrade_time, bot.auto_upgrade_roi.magic_items_btn_region, ov_saved
    );
    if !active_bar {
        return Ok(format!("lab_potion [{}]: active_bar=false over_1d={} d_conf={:?} used_active={} used_conf={:?} -> skip{}", mode, over_1d, d_conf, used_active, used_conf, ov_note));
    }

    let prev_use = bot.auto_upgrade_config.use_lab_potion;
    let prev_test = bot.auto_upgrade_config.test_mode;
    bot.auto_upgrade_config.use_lab_potion = true;
    bot.auto_upgrade_config.test_mode = dry_run;
    let res = check_lab_potion(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path, &bot.auto_upgrade_assets, &bot.auto_upgrade_roi, &bot.auto_upgrade_config, &bot.screen_cfg, None).await;
    bot.auto_upgrade_config.use_lab_potion = prev_use;
    bot.auto_upgrade_config.test_mode = prev_test;
    let used = res?;
    Ok(format!("lab_potion [{}]: active_bar=true over_1d={} d_conf={:?} used_active={} used_conf={:?} used={}{}", mode, over_1d, d_conf, used_active, used_conf, used, ov_note))
}

/// Vision Tester (Trader steps 1..3): converge -> scan trader.png in barrel ROI -> tap (+1s) -> verify TraderWindow.
pub async fn test_open_trader_window(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    crate::village::trader::test_open_trader_window(bot, dry_run).await
}

/// Vision Tester (Trader free items): ensure TraderWindow & gems_tab (#9CCF1B) -> scan & dedup free_item.png -> tap in live mode.
pub async fn test_trader_free_items(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    crate::village::trader::test_trader_free_items(bot, dry_run).await
}

/// Vision Tester (Trader Raid Medals scan): switch to raid_tab (#9CCF1B), capture p0 + scan ores/research_pot in (280,200,730,200),
/// and in LIVE mode scroll down 4x (513,663 -> 513,400) to capture p4. No purchase taps yet.
pub async fn test_trader_raid_scan(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    crate::village::trader::test_trader_raid_scan(bot, dry_run).await
}

/// Vision Tester (Trader Raid Medals buy): OCR coc-trader at (75,669,90,20), buy enabled items on P0 then P4 (4x scroll),
/// verifying confirm popup #85CD2B at (510,490) and stopping when medal < min_save + 350.
pub async fn test_trader_raid_buy(bot: &mut crate::Bot, dry_run: bool, min_save_medals: u64) -> Result<String> {
    crate::village::trader::test_trader_raid_buy(bot, dry_run, min_save_medals).await
}

/// Vision Tester (steps 2 & 3 of Capital Auto-Upgrade):
/// Read `CapitalReport` (cc_gold) and scan `capital/auto_upgrade/builder.png` in `(360, 5, 300, 65)`.
/// Dry-run: overlay only (no tap). Live: tap matched button, wait 800ms, save `capital_builder_menu_after.png`.
pub async fn test_capital_open_builder_menu(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    crate::capital::ensure_capital_ocr_fonts(bot);

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("capital_builder_menu_raw.png"));

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let is_cc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_clan_capital(&analyzer, &screen, &bot.screen_cfg);

    let report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        crate::capital::read_capital_report(&screen, &ocr, &roi, Some(&dbg_dir))
    };

    let tmpl_path = std::path::Path::new(crate::capital::CAPITAL_BUILDER_BTN_TEMPLATE);
    let tmpl_exists = xbemod_vision::assets::exists(tmpl_path);
    let (hit, near) = crate::capital::detect_capital_builder_btn(&screen, &roi);

    let mut overlay = screen.clone();
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.report_gold_rect),
        (183, 25, 224, 255),
        2,
    );
    draw_rect_bounds(
        &mut overlay,
        crate::helpers::image_search::rect_bounds(roi.builder_btn_rect),
        (0, 220, 255, 255),
        2,
    );
    if let Some(m) = hit.as_ref() {
        draw_rect_bounds(
            &mut overlay,
            crate::helpers::image_search::rect_bounds((m.x, m.y, m.w, m.h)),
            (0, 255, 120, 255),
            2,
        );
    } else if let Some(m) = near.as_ref() {
        draw_rect_bounds(
            &mut overlay,
            crate::helpers::image_search::rect_bounds((m.x, m.y, m.w, m.h)),
            (255, 140, 0, 255),
            2,
        );
    }
    let ov_saved = overlay
        .save(dbg_dir.join("capital_builder_menu_overlay.png"))
        .is_ok();

    let mode = if dry_run { "DRY-RUN" } else { "LIVE" };
    let builder_desc = if let Some(m) = hit.as_ref() {
        let cx = m.x + (m.w as i32) / 2;
        let cy = m.y + (m.h as i32) / 2;
        format!(
            "MATCH xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2}",
            m.x, m.y, m.w, m.h, cx, cy, m.confidence, m.scale
        )
    } else if let Some(m) = near.as_ref() {
        let cx = m.x + (m.w as i32) / 2;
        let cy = m.y + (m.h as i32) / 2;
        format!(
            "NEAR_MISS xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2} (< {:.2})",
            m.x, m.y, m.w, m.h, cx, cy, m.confidence, m.scale, roi.button_min_confidence
        )
    } else {
        "NONE".to_string()
    };

    tracing::info!(
        "VisionTester [Capital Builder Menu {}]: ClanCapital={} gold={:?} [w={:?} r={:?} oc={:.2}] tmpl_exists={} roi={:?} builder={} overlay={}",
        mode,
        is_cc,
        report.cc_gold.value,
        report.cc_gold.white_text,
        report.cc_gold.raw_text,
        report.cc_gold.confidence,
        tmpl_exists,
        roi.builder_btn_rect,
        builder_desc,
        ov_saved
    );

    let mut tap_note = String::new();
    if let Some(m) = hit.as_ref() {
        if !dry_run {
            let rect = (m.x, m.y, m.w, m.h);
            crate::helpers::click::tap_rect_random(&*bot.emulator, rect).await?;
            tracing::info!(
                "VisionTester [Capital Builder Menu LIVE]: tapped builder rect={:?}, polling menu open (max 3s)...",
                rect
            );

            // Step 4a: poll until Upgrades in progress popup opens.
            let menu_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            let (menu_open, menu_screen) = loop {
                crate::control::check_control().await?;
                crate::control::sleep_control(std::time::Duration::from_millis(250)).await?;
                if !bot.screenshot_path.as_os_str().is_empty() {
                    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
                }
                let img = bot.capture.capture(None).await?;
                if crate::capital::is_capital_builder_menu_open(&img) {
                    break (true, img);
                }
                if std::time::Instant::now() >= menu_deadline {
                    break (false, img);
                }
            };
            let _ = menu_screen.save(dbg_dir.join("capital_builder_menu_after.png"));
            let px_diag = crate::capital::probe_capital_builder_menu_pixels(&menu_screen);

            // Step 4b: scan all cc_gold_menu.png rows sorted ascending by y.
            let gold_tmpl_exists = xbemod_vision::assets::exists(std::path::Path::new(
                crate::capital::CAPITAL_CC_GOLD_MENU_TEMPLATE,
            ));
            let rows = crate::capital::detect_capital_builder_menu_gold_rows(&menu_screen, &roi);
            let rows_desc: Vec<String> = rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    format!(
                        "#{}({},{},c={:.3})",
                        i + 1,
                        r.x + (r.w as i32) / 2,
                        r.y + (r.h as i32) / 2,
                        r.confidence
                    )
                })
                .collect();

            let preview_excludes = ["wall", "tomb", "pillar", "ruin"];
            let row_ocrs: Vec<(crate::capital::CapitalBuilderMenuRowOcr, bool)> = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                rows.iter()
                    .map(|r| {
                        let res = crate::capital::read_capital_builder_menu_row_name(&menu_screen, r, &ocr);
                        let excl = crate::capital::is_capital_builder_row_excluded(&res.text, &preview_excludes);
                        (res, excl)
                    })
                    .collect()
            };
            let ocr_desc: Vec<String> = row_ocrs
                .iter()
                .enumerate()
                .map(|(i, (res, excl))| {
                    let tag = if *excl { "EXCL" } else { "KEEP" };
                    format!("#{}[{}]={:?}({:.2},{})", i + 1, tag, res.text, res.confidence, res.color_tag)
                })
                .collect();

            let mut list_ov = menu_screen.clone();
            draw_rect_bounds(
                &mut list_ov,
                crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
                (0, 220, 255, 255),
                2,
            );
            for (i, r) in rows.iter().enumerate() {
                let col = if i == 0 {
                    (0, 255, 120, 255)
                } else {
                    (255, 215, 0, 255)
                };
                draw_rect_bounds(
                    &mut list_ov,
                    crate::helpers::image_search::rect_bounds((r.x, r.y, r.w, r.h)),
                    col,
                    2,
                );
                if let Some((res, excl)) = row_ocrs.get(i) {
                    let name_col = if *excl { (255, 80, 80, 255) } else { (0, 220, 255, 255) };
                    draw_rect_bounds(
                        &mut list_ov,
                        crate::helpers::image_search::rect_bounds(res.name_rect),
                        name_col,
                        1,
                    );
                }
            }
            let top_click_rect = rows
                .first()
                .map(|top| ((top.x - 60).max(0), (top.y - 4).max(0), 70u32, 18u32));
            if let Some(cr) = top_click_rect {
                draw_rect_bounds(
                    &mut list_ov,
                    crate::helpers::image_search::rect_bounds(cr),
                    (255, 0, 255, 255),
                    2,
                );
            }
            let list_ov_saved = list_ov
                .save(dbg_dir.join("capital_builder_menu_list_overlay.png"))
                .is_ok();

            tracing::info!(
                "VisionTester [Capital Builder Menu LIVE]: menu_open={} px=[{}] gold_tmpl={} rows={} [{}] ocr=[{}] top_click={:?} list_ov={}",
                menu_open,
                px_diag,
                gold_tmpl_exists,
                rows.len(),
                rows_desc.join(", "),
                ocr_desc.join(", "),
                top_click_rect,
                list_ov_saved
            );

            if !menu_open {
                tap_note = format!(
                    " | menu_open=false px=[{}] rows={} ocr=[{}] | overlay: capital_builder_menu_list_overlay.png",
                    px_diag,
                    rows.len(),
                    ocr_desc.join(", ")
                );
            } else if let Some(cr) = top_click_rect {
                // Step 5: tap topmost row, wait 3s for clouds, dismiss LeftChatPopup/Gatcha if shown, poll upgrade_button.png.
                crate::helpers::click::tap_rect_random(&*bot.emulator, cr).await?;
                crate::control::sleep_control(std::time::Duration::from_secs(3)).await?;
                let mut upg_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                let mut chat_dismissed = 0u32;

                let (upg_hit, upg_near, last_img) = loop {
                    crate::control::check_control().await?;
                    crate::control::sleep_control(std::time::Duration::from_millis(300)).await?;
                    if !bot.screenshot_path.as_os_str().is_empty() {
                        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
                    }
                    let img = bot.capture.capture(None).await?;

                    if crate::screen::is_left_chat_popup(&analyzer, &img, &bot.screen_cfg) {
                        chat_dismissed += 1;
                        tracing::info!(
                            "VisionTester [Capital Builder Menu LIVE]: LeftChatPopup detected -> dismissing rect {:?}",
                            bot.screen_cfg.left_chat_popup_close
                        );
                        crate::helpers::click::tap_rect_random(
                            &*bot.emulator,
                            bot.screen_cfg.left_chat_popup_close,
                        )
                        .await?;
                        crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
                        upg_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                        continue;
                    }
                    if crate::screen::is_left_chat_popup_gatcha(&analyzer, &img, &bot.screen_cfg) {
                        chat_dismissed += 1;
                        tracing::info!(
                            "VisionTester [Capital Builder Menu LIVE]: LeftChatPopupGatcha detected -> dismissing rect {:?}",
                            bot.screen_cfg.left_chat_popup_gatcha_close
                        );
                        crate::helpers::click::tap_rect_random(
                            &*bot.emulator,
                            bot.screen_cfg.left_chat_popup_gatcha_close,
                        )
                        .await?;
                        crate::control::sleep_control(std::time::Duration::from_millis(500)).await?;
                        upg_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                        continue;
                    }

                    let (h, n) = crate::capital::detect_capital_upgrade_btn(&img, &roi);
                    if h.is_some() || std::time::Instant::now() >= upg_deadline {
                        break (h, n, img);
                    }
                };

                let upg_tmpl_exists = xbemod_vision::assets::exists(std::path::Path::new(
                    crate::capital::CAPITAL_UPGRADE_BTN_TEMPLATE,
                ));
                let _ = last_img.save(dbg_dir.join("capital_upgrade_btn_raw.png"));
                let mut upg_ov = last_img.clone();
                draw_rect_bounds(
                    &mut upg_ov,
                    crate::helpers::image_search::rect_bounds(roi.upgrade_btn_rect),
                    (0, 220, 255, 255),
                    2,
                );
                let upg_desc = if let Some(u) = upg_hit.as_ref() {
                    draw_rect_bounds(
                        &mut upg_ov,
                        crate::helpers::image_search::rect_bounds((u.x, u.y, u.w, u.h)),
                        (0, 255, 120, 255),
                        2,
                    );
                    format!(
                        "MATCH xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2}",
                        u.x,
                        u.y,
                        u.w,
                        u.h,
                        u.x + (u.w as i32) / 2,
                        u.y + (u.h as i32) / 2,
                        u.confidence,
                        u.scale
                    )
                } else if let Some(u) = upg_near.as_ref() {
                    draw_rect_bounds(
                        &mut upg_ov,
                        crate::helpers::image_search::rect_bounds((u.x, u.y, u.w, u.h)),
                        (255, 140, 0, 255),
                        2,
                    );
                    format!(
                        "NEAR_MISS xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2} (< {:.2})",
                        u.x,
                        u.y,
                        u.w,
                        u.h,
                        u.x + (u.w as i32) / 2,
                        u.y + (u.h as i32) / 2,
                        u.confidence,
                        u.scale,
                        roi.button_min_confidence
                    )
                } else {
                    "NONE".to_string()
                };
                let upg_ov_saved = upg_ov
                    .save(dbg_dir.join("capital_upgrade_btn_overlay.png"))
                    .is_ok();

                tracing::info!(
                    "VisionTester [Capital Builder Menu LIVE]: chat_dismissed={} upg_tmpl={} roi={:?} upgrade_btn={} ov={}",
                    chat_dismissed,
                    upg_tmpl_exists,
                    roi.upgrade_btn_rect,
                    upg_desc,
                    upg_ov_saved
                );

                let mut step6_note = String::new();
                if let Some(u) = upg_hit.as_ref() {
                    // Step 6: tap upgrade_button -> delay 1s -> verify upgrade window -> scan cc_gold_upgrade -> tap random ROI.
                    let upg_rect = (u.x, u.y, u.w, u.h);
                    crate::helpers::click::tap_rect_random(&*bot.emulator, upg_rect).await?;
                    crate::control::sleep_control(std::time::Duration::from_secs(1)).await?;
                    if !bot.screenshot_path.as_os_str().is_empty() {
                        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
                    }
                    let win_img = bot.capture.capture(None).await?;
                    let win_open = crate::capital::is_capital_upgrade_window(&win_img);
                    let win_px = crate::capital::probe_capital_upgrade_window_pixels(&win_img);
                    let contrib_tmpl_exists = xbemod_vision::assets::exists(std::path::Path::new(
                        crate::capital::CAPITAL_CC_GOLD_UPGRADE_TEMPLATE,
                    ));
                    let (c_hit, c_near) = crate::capital::detect_capital_contribute_btn(&win_img, &roi);

                    let _ = win_img.save(dbg_dir.join("capital_upgrade_window_raw.png"));
                    let mut win_ov = win_img.clone();
                    draw_rect_bounds(
                        &mut win_ov,
                        crate::helpers::image_search::rect_bounds(roi.upgrade_window_contribute_rect),
                        (0, 220, 255, 255),
                        2,
                    );
                    for &(px, py, _) in &crate::capital::CAPITAL_UPGRADE_WINDOW_PIXELS {
                        let col = if win_open {
                            (0, 255, 120, 255)
                        } else {
                            (255, 80, 80, 255)
                        };
                        draw_rect_bounds(
                            &mut win_ov,
                            crate::helpers::image_search::rect_bounds((px as i32 - 4, py as i32 - 4, 9, 9)),
                            col,
                            2,
                        );
                    }
                    let contrib_desc = if let Some(ch) = c_hit.as_ref() {
                        draw_rect_bounds(
                            &mut win_ov,
                            crate::helpers::image_search::rect_bounds((ch.x, ch.y, ch.w, ch.h)),
                            (0, 255, 120, 255),
                            2,
                        );
                        format!(
                            "MATCH xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2}",
                            ch.x,
                            ch.y,
                            ch.w,
                            ch.h,
                            ch.x + (ch.w as i32) / 2,
                            ch.y + (ch.h as i32) / 2,
                            ch.confidence,
                            ch.scale
                        )
                    } else if let Some(cn) = c_near.as_ref() {
                        draw_rect_bounds(
                            &mut win_ov,
                            crate::helpers::image_search::rect_bounds((cn.x, cn.y, cn.w, cn.h)),
                            (255, 140, 0, 255),
                            2,
                        );
                        format!(
                            "NEAR_MISS xy=({},{}) size={}x{} center=({},{}) conf={:.3} scale={:.2} (< {:.2})",
                            cn.x,
                            cn.y,
                            cn.w,
                            cn.h,
                            cn.x + (cn.w as i32) / 2,
                            cn.y + (cn.h as i32) / 2,
                            cn.confidence,
                            cn.scale,
                            roi.button_min_confidence
                        )
                    } else {
                        "NONE".to_string()
                    };
                    let win_ov_saved = win_ov
                        .save(dbg_dir.join("capital_upgrade_window_overlay.png"))
                        .is_ok();

                    let mut contributed = false;
                    if win_open && c_hit.is_some() {
                        crate::helpers::click::tap_rect_random(
                            &*bot.emulator,
                            roi.upgrade_window_contribute_rect,
                        )
                        .await?;
                        contributed = true;
                    }

                    tracing::info!(
                        "VisionTester [Capital Upgrade Window LIVE]: win_open={} px=[{}] contrib_tmpl={} roi={:?} contrib={} tapped_roi={} ov={}",
                        win_open,
                        win_px,
                        contrib_tmpl_exists,
                        roi.upgrade_window_contribute_rect,
                        contrib_desc,
                        contributed,
                        win_ov_saved
                    );
                    step6_note = format!(
                        " | win_open={} px=[{}] contrib_tmpl={} contrib={} tapped_roi={}",
                        win_open, win_px, contrib_tmpl_exists, contrib_desc, contributed
                    );
                }

                tap_note = format!(
                    " | menu_open=true rows={} top_click={:?} chat_dismissed={} upg_tmpl={} upgrade_btn={}{} | overlays: capital_builder_menu_list_overlay.png, capital_upgrade_btn_overlay.png, capital_upgrade_window_overlay.png",
                    rows.len(),
                    cr,
                    chat_dismissed,
                    upg_tmpl_exists,
                    upg_desc,
                    step6_note
                );
            } else {
                tap_note = format!(
                    " | menu_open=true rows=0 (gold_tmpl={}) | overlay: capital_builder_menu_list_overlay.png",
                    gold_tmpl_exists
                );
            }
        } else {
            let rows = crate::capital::detect_capital_builder_menu_gold_rows(&screen, &roi);
            if rows.is_empty() {
                tap_note = " | dry-run: skip tap (menu closed: 0 cc_gold_menu rows)".to_string();
            } else {
                let preview_excludes = ["wall", "tomb", "pillar", "ruin"];
                let row_ocrs: Vec<(crate::capital::CapitalBuilderMenuRowOcr, bool)> = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    rows.iter()
                        .map(|r| {
                            let res = crate::capital::read_capital_builder_menu_row_name(&screen, r, &ocr);
                            let excl = crate::capital::is_capital_builder_row_excluded(&res.text, &preview_excludes);
                            (res, excl)
                        })
                        .collect()
                };
                let ocr_desc: Vec<String> = row_ocrs
                    .iter()
                    .enumerate()
                    .map(|(i, (res, excl))| {
                        let tag = if *excl { "EXCL" } else { "KEEP" };
                        format!("#{}[{}]={:?}({:.2},{})", i + 1, tag, res.text, res.confidence, res.color_tag)
                    })
                    .collect();

                let mut list_ov = screen.clone();
                draw_rect_bounds(
                    &mut list_ov,
                    crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
                    (0, 220, 255, 255),
                    2,
                );
                for (i, r) in rows.iter().enumerate() {
                    let col = if i == 0 { (0, 255, 120, 255) } else { (255, 215, 0, 255) };
                    draw_rect_bounds(
                        &mut list_ov,
                        crate::helpers::image_search::rect_bounds((r.x, r.y, r.w, r.h)),
                        col,
                        2,
                    );
                    if let Some((res, excl)) = row_ocrs.get(i) {
                        let name_col = if *excl { (255, 80, 80, 255) } else { (0, 220, 255, 255) };
                        draw_rect_bounds(
                            &mut list_ov,
                            crate::helpers::image_search::rect_bounds(res.name_rect),
                            name_col,
                            1,
                        );
                    }
                }
                let list_ov_saved = list_ov
                    .save(dbg_dir.join("capital_builder_menu_list_overlay.png"))
                    .is_ok();
                tracing::info!(
                    "VisionTester [Capital Builder Menu DRY-RUN OCR]: rows={} ocr=[{}] list_ov={}",
                    rows.len(),
                    ocr_desc.join(", "),
                    list_ov_saved
                );
                tap_note = format!(
                    " | dry-run OCR rows={} [{}] | list_overlay: Logs/capital_crops/capital_builder_menu_list_overlay.png",
                    rows.len(),
                    ocr_desc.join(", ")
                );
            }
        }
    } else if dry_run {
        let rows = crate::capital::detect_capital_builder_menu_gold_rows(&screen, &roi);
        if !rows.is_empty() {
            let preview_excludes = ["wall", "tomb", "pillar", "ruin"];
            let row_ocrs: Vec<(crate::capital::CapitalBuilderMenuRowOcr, bool)> = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                rows.iter()
                    .map(|r| {
                        let res = crate::capital::read_capital_builder_menu_row_name(&screen, r, &ocr);
                        let excl = crate::capital::is_capital_builder_row_excluded(&res.text, &preview_excludes);
                        (res, excl)
                    })
                    .collect()
            };
            let ocr_desc: Vec<String> = row_ocrs
                .iter()
                .enumerate()
                .map(|(i, (res, excl))| {
                    let tag = if *excl { "EXCL" } else { "KEEP" };
                    format!("#{}[{}]={:?}({:.2},{})", i + 1, tag, res.text, res.confidence, res.color_tag)
                })
                .collect();
            let mut list_ov = screen.clone();
            draw_rect_bounds(
                &mut list_ov,
                crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
                (0, 220, 255, 255),
                2,
            );
            for (i, r) in rows.iter().enumerate() {
                draw_rect_bounds(
                    &mut list_ov,
                    crate::helpers::image_search::rect_bounds((r.x, r.y, r.w, r.h)),
                    (255, 215, 0, 255),
                    2,
                );
                if let Some((res, excl)) = row_ocrs.get(i) {
                    let name_col = if *excl { (255, 80, 80, 255) } else { (0, 220, 255, 255) };
                    draw_rect_bounds(
                        &mut list_ov,
                        crate::helpers::image_search::rect_bounds(res.name_rect),
                        name_col,
                        1,
                    );
                }
            }
            let list_ov_saved = list_ov
                .save(dbg_dir.join("capital_builder_menu_list_overlay.png"))
                .is_ok();
            tracing::info!(
                "VisionTester [Capital Builder Menu DRY-RUN OCR (menu open)]: rows={} ocr=[{}] list_ov={}",
                rows.len(),
                ocr_desc.join(", "),
                list_ov_saved
            );
            tap_note = format!(
                " | dry-run OCR rows={} [{}] | list_overlay: Logs/capital_crops/capital_builder_menu_list_overlay.png",
                rows.len(),
                ocr_desc.join(", ")
            );
        }
    }

    Ok(format!(
        "CapitalBuilderMenu [{}] | ClanCapital={} | Gold={:?} [w={:?} r={:?} oc={:.2}] | tmpl={} | {}{} | overlay: Logs/capital_crops/capital_builder_menu_overlay.png",
        mode,
        is_cc,
        report.cc_gold.value,
        report.cc_gold.white_text,
        report.cc_gold.raw_text,
        report.cc_gold.confidence,
        tmpl_exists,
        builder_desc,
        tap_note
    ))
}

/// Vision Tester (Stage 2): scan unlocked district labels (`map-name/*.png`) in `(209, 274, 664, 447)`.
/// Dry-run: scan + overlay only. Live: enter topmost unlocked district, open builder menu, OCR all rows
/// with `DEFAULT_CAPITAL_EXCLUDE_KEYWORDS`, then return safely to `ClanCapital` Map (no gold spent).
pub async fn test_capital_districts_scan(bot: &mut crate::Bot, dry_run: bool) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    crate::capital::ensure_capital_ocr_fonts(bot);

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let is_cc = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && crate::screen::is_clan_capital(&analyzer, &screen, &bot.screen_cfg);

    let scan = crate::capital::scan_unlocked_capital_districts(&screen, &roi);
    let mut ov = screen.clone();
    draw_rect_bounds(
        &mut ov,
        crate::helpers::image_search::rect_bounds(roi.district_map_names_rect),
        (0, 220, 255, 255),
        2,
    );

    let hits_desc: Vec<String> = scan
        .hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            draw_rect_bounds(
                &mut ov,
                crate::helpers::image_search::rect_bounds((h.m.x, h.m.y, h.m.w, h.m.h)),
                (0, 255, 120, 255),
                2,
            );
            if i == 0 {
                let tr = crate::capital::capital_district_tap_rect(h, screen.width(), screen.height());
                draw_rect_bounds(
                    &mut ov,
                    crate::helpers::image_search::rect_bounds(tr),
                    (255, 0, 255, 255),
                    2,
                );
            }
            format!("#{} {}@({},{})[{:.3}]", i + 1, h.name, h.m.x, h.m.y, h.m.confidence)
        })
        .collect();

    let misses_desc: Vec<String> = scan
        .misses
        .iter()
        .map(|(name, near)| match near {
            Some(m) => {
                draw_rect_bounds(
                    &mut ov,
                    crate::helpers::image_search::rect_bounds((m.x, m.y, m.w, m.h)),
                    (255, 140, 0, 255),
                    1,
                );
                format!("{}({:.3}@({},{})", name, m.confidence, m.x, m.y)
            }
            None => format!("{}(none)", name),
        })
        .collect();

    let ov_saved = ov.save(dbg_dir.join("capital_districts_overlay.png")).is_ok();
    let mode = if dry_run { "DRY-RUN" } else { "LIVE" };
    tracing::info!(
        "VisionTester [Capital Districts {}]: ClanCapital={} tmpls={} hits={} [{}] misses=[{}] ov={}",
        mode,
        is_cc,
        scan.template_count,
        scan.hits.len(),
        hits_desc.join(", "),
        misses_desc.join(", "),
        ov_saved
    );

    if dry_run {
        return Ok(format!(
            "CapitalDistricts [DRY-RUN] | ClanCapital={} | tmpls={} | hits={} [{}] | misses=[{}] | overlay: Logs/capital_crops/capital_districts_overlay.png",
            is_cc,
            scan.template_count,
            scan.hits.len(),
            hits_desc.join(", "),
            misses_desc.join(", ")
        ));
    }

    let Some(first) = scan.hits.first() else {
        return Ok(format!(
            "CapitalDistricts [LIVE] | ClanCapital={} | no unlocked district matched >= {:.2} | misses=[{}] | overlay: Logs/capital_crops/capital_districts_overlay.png",
            is_cc,
            crate::capital::CAPITAL_DISTRICT_MAP_NAME_MIN_CONF,
            misses_desc.join(", ")
        ));
    };

    let tap_rect = crate::capital::capital_district_tap_rect(first, screen.width(), screen.height());
    crate::helpers::click::tap_rect_random(&*bot.emulator, tap_rect).await?;
    crate::control::sleep_control(std::time::Duration::from_secs(3)).await?;

    let enter_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (d_screen, still_cc, b_hit, b_near) = loop {
        crate::control::check_control().await?;
        if !bot.screenshot_path.as_os_str().is_empty() {
            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        }
        let img = bot.capture.capture(None).await?;
        let s_cc = !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && crate::screen::is_clan_capital(&analyzer, &img, &bot.screen_cfg);
        let (bh, bn) = crate::capital::detect_capital_builder_btn(&img, &roi);
        if bh.is_some() || std::time::Instant::now() >= enter_deadline {
            break (img, s_cc, bh, bn);
        }
        crate::control::sleep_control(std::time::Duration::from_millis(300)).await?;
    };

    let Some(b_m) = b_hit else {
        let _ = d_screen.save(dbg_dir.join("capital_district_enter_debug.png"));
        let returned = if !still_cc {
            crate::capital::return_from_district_to_capital(bot, std::time::Duration::from_secs(10))
                .await
                .unwrap_or(false)
        } else {
            true
        };
        return Ok(format!(
            "CapitalDistricts [LIVE] | tapped {} {:?} | still_cc={} | builder.png miss (near={:?}) | saved capital_district_enter_debug.png | returned={}",
            first.name,
            tap_rect,
            still_cc,
            b_near.map(|n| (n.x, n.y, n.confidence)),
            returned
        ));
    };

    crate::helpers::click::tap_rect_random(&*bot.emulator, (b_m.x, b_m.y, b_m.w, b_m.h)).await?;
    let menu_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let (menu_open, menu_screen) = loop {
        crate::control::check_control().await?;
        crate::control::sleep_control(std::time::Duration::from_millis(250)).await?;
        if !bot.screenshot_path.as_os_str().is_empty() {
            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        }
        let img = bot.capture.capture(None).await?;
        if crate::capital::is_capital_builder_menu_open_any(&img, &roi) {
            break (true, img);
        }
        if std::time::Instant::now() >= menu_deadline {
            break (false, img);
        }
    };

    let rows = crate::capital::detect_capital_builder_menu_gold_rows(&menu_screen, &roi);
    let ocr_desc: Vec<String> = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        let mut list_ov = menu_screen.clone();
        draw_rect_bounds(
            &mut list_ov,
            crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
            (0, 220, 255, 255),
            2,
        );
        let items: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let res = crate::capital::read_capital_builder_menu_row_name(&menu_screen, r, &ocr);
                let excl = crate::capital::is_capital_builder_row_excluded(
                    &res.text,
                    &crate::capital::DEFAULT_CAPITAL_EXCLUDE_KEYWORDS,
                );
                let col = if excl { (255, 80, 80, 255) } else { (0, 255, 120, 255) };
                draw_rect_bounds(
                    &mut list_ov,
                    crate::helpers::image_search::rect_bounds(res.name_rect),
                    col,
                    1,
                );
                let tag = if excl { "EXCL" } else { "KEEP" };
                format!("#{}[{}]={:?}({:.2},{})", i + 1, tag, res.text, res.confidence, res.color_tag)
            })
            .collect();
        let _ = list_ov.save(dbg_dir.join("capital_district_menu_overlay.png"));
        items
    };

    // Return back to ClanCapital Map (no gold spent).
    let returned = crate::capital::return_from_district_to_capital(bot, std::time::Duration::from_secs(10))
        .await
        .unwrap_or(false);

    tracing::info!(
        "VisionTester [Capital Districts LIVE]: district={} still_cc={} menu_open={} rows={} ocr=[{}] returned={}",
        first.name,
        still_cc,
        menu_open,
        rows.len(),
        ocr_desc.join(", "),
        returned
    );

    Ok(format!(
        "CapitalDistricts [LIVE] | entered={} {:?} | still_cc={} | menu_open={} | rows={} [{}] | returned={} | overlays: capital_districts_overlay.png, capital_district_menu_overlay.png",
        first.name,
        tap_rect,
        still_cc,
        menu_open,
        rows.len(),
        ocr_desc.join(", "),
        returned
    ))
}

/// Vision Tester (read-only): OCR every visible row in the currently opened Capital Builder Menu
/// (`Suggested upgrades:` / `Upgrades in progress:`) using `coc-capitalmenu-name` and check
/// `DEFAULT_CAPITAL_EXCLUDE_KEYWORDS`. Never taps anything.
pub async fn test_capital_builder_menu_ocr(bot: &mut crate::Bot) -> Result<String> {
    let roi = crate::capital::roi::CapitalRoiConfig::default();
    crate::capital::ensure_capital_ocr_fonts(bot);

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;
    let dbg_dir = xbemod_common::logs_path("capital_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    let rows = crate::capital::detect_capital_builder_menu_gold_rows(&screen, &roi);
    if rows.is_empty() {
        let mut ov = screen.clone();
        draw_rect_bounds(
            &mut ov,
            crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
            (255, 140, 0, 255),
            2,
        );
        let _ = ov.save(dbg_dir.join("capital_builder_menu_ocr_overlay.png"));
        let msg = format!(
            "CapitalBuilderMenuOCR | rows=0 (no cc_gold_menu.png in {:?}) | open the popup manually first | overlay: Logs/capital_crops/capital_builder_menu_ocr_overlay.png",
            roi.builder_menu_gold_rect
        );
        tracing::info!("VisionTester [Capital Builder Menu OCR]: {}", msg);
        return Ok(msg);
    }

    let mut keep_cnt = 0usize;
    let mut excl_cnt = 0usize;
    let mut ov = screen.clone();
    draw_rect_bounds(
        &mut ov,
        crate::helpers::image_search::rect_bounds(roi.builder_menu_gold_rect),
        (0, 220, 255, 255),
        2,
    );

    let ocr_desc: Vec<String> = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                draw_rect_bounds(
                    &mut ov,
                    crate::helpers::image_search::rect_bounds((r.x, r.y, r.w, r.h)),
                    (255, 215, 0, 255),
                    2,
                );
                let res = crate::capital::read_capital_builder_menu_row_name(&screen, r, &ocr);
                let excl = crate::capital::is_capital_builder_row_excluded(
                    &res.text,
                    &crate::capital::DEFAULT_CAPITAL_EXCLUDE_KEYWORDS,
                );
                if excl {
                    excl_cnt += 1;
                } else {
                    keep_cnt += 1;
                }
                let col = if excl { (255, 80, 80, 255) } else { (0, 255, 120, 255) };
                draw_rect_bounds(
                    &mut ov,
                    crate::helpers::image_search::rect_bounds(res.name_rect),
                    col,
                    1,
                );
                let tag = if excl { "EXCL" } else { "KEEP" };
                format!(
                    "#{}[{}]={:?}({:.2},{})",
                    i + 1,
                    tag,
                    res.text,
                    res.confidence,
                    res.color_tag
                )
            })
            .collect()
    };

    let ov_saved = ov
        .save(dbg_dir.join("capital_builder_menu_ocr_overlay.png"))
        .is_ok();
    tracing::info!(
        "VisionTester [Capital Builder Menu OCR]: rows={} keep={} excl={} ocr=[{}] ov={}",
        rows.len(),
        keep_cnt,
        excl_cnt,
        ocr_desc.join(", "),
        ov_saved
    );

    Ok(format!(
        "CapitalBuilderMenuOCR | rows={} keep={} excl={} | [{}] | overlay: Logs/capital_crops/capital_builder_menu_ocr_overlay.png",
        rows.len(),
        keep_cnt,
        excl_cnt,
        ocr_desc.join(", ")
    ))
}

/// Vision Tester: dry-run preview of an Attack CSV script over the current battle screenshot.
/// Draws village diamond, `deploy_bounds`, and every `MAKE` vector (`+` outward green, `0` aqua,
/// `-` inward spell magenta) to `Logs/attack_crops/csv_preview_overlay.png`.
pub async fn test_csv_attack_preview(bot: &mut crate::Bot) -> Result<String> {
    let _ = crate::attack_csv::ensure_csv_attack_dir_and_sample();
    let (csv_path, used_fallback_path) = match bot
        .config
        .attack
        .csv_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => (std::path::PathBuf::from(p), false),
        None => (
            std::path::PathBuf::from("CSV/attack/xbebenkMod-EdragLoon.csv"),
            true,
        ),
    };

    if !csv_path.exists() {
        anyhow::bail!(
            "CSV file not found: {} (set attack.csv_file or place sample CSV/attack/xbebenkMod-EdragLoon.csv)",
            csv_path.display()
        );
    }

    let csv = crate::attack_csv::parse_attack_csv(&csv_path)?;
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;

    let dbg_dir = xbemod_common::logs_path("attack_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = screen.save(dbg_dir.join("csv_preview_raw.png"));

    let vs = crate::village::size::get_village_size_with_scope(
        &screen,
        crate::village::scenery::ScanScope::AllSceneries,
    );
    let diamond_fallback = vs.diamond.is_none();
    let diamond = vs.diamond.unwrap_or((99, 903, 59, 672));
    let bounds = crate::attack::csv::CSV_DEPLOY_BOUNDS;
    let main_side = crate::attack::csv::resolve_main_side(&csv.side.forced_side);
    let buildings = crate::attack::csv::scan_csv_target_buildings(&screen, diamond, &csv);
    let plan = crate::attack::csv::plan_csv_dry_run_with_buildings(
        &csv,
        diamond,
        main_side,
        None,
        bounds,
        Some(&buildings),
    );
    let tile_px = plan.tile_px;

    let mut overlay = screen.clone();

    // Draw detected target buildings (pink boxes)
    let bldg_color = (255, 100, 180, 255);
    if let Some((bx, by, _)) = &buildings.townhall {
        crate::helpers::pixels::draw_rect(&mut overlay, bx - 10, by - 10, 21, 21, bldg_color, 2);
    }
    for (bx, by, _) in buildings
        .eagles
        .iter()
        .chain(buildings.infernos.iter())
        .chain(buildings.monoliths.iter())
        .chain(buildings.airdefenses.iter())
    {
        crate::helpers::pixels::draw_rect(&mut overlay, bx - 9, by - 9, 19, 19, bldg_color, 2);
    }

    // Draw village diamond (cyan)
    let (dl, dr, dt, db) = diamond;
    let mid_x = (dl + dr) / 2;
    let mid_y = (dt + db) / 2;
    let cyan = (0, 220, 255, 255);
    crate::helpers::pixels::draw_line(&mut overlay, (dl, mid_y), (mid_x, dt), cyan, 2);
    crate::helpers::pixels::draw_line(&mut overlay, (mid_x, dt), (dr, mid_y), cyan, 2);
    crate::helpers::pixels::draw_line(&mut overlay, (dr, mid_y), (mid_x, db), cyan, 2);
    crate::helpers::pixels::draw_line(&mut overlay, (mid_x, db), (dl, mid_y), cyan, 2);

    // Draw safe deploy_bounds (yellow)
    let bw = (bounds.1 - bounds.0).max(1) as u32;
    let bh = (bounds.3 - bounds.2).max(1) as u32;
    crate::helpers::pixels::draw_rect(
        &mut overlay,
        bounds.0,
        bounds.2,
        bw,
        bh,
        (255, 220, 0, 255),
        2,
    );

    // Draw planned MAKE vectors
    let mut skip_list: Vec<String> = Vec::new();
    for v in &plan.vectors {
        if let Some(reason) = &v.skip_reason {
            skip_list.push(format!("{}:{}", v.vector, reason));
            tracing::debug!(
                "CSVPreview MAKE line {} '{}': SKIP reason={} side={}",
                v.line_no,
                v.vector,
                reason,
                v.side_raw
            );
            continue;
        }
        let color = if v.add_tiles > 0 {
            (40, 255, 90, 255)
        } else if v.add_tiles == 0 {
            (0, 255, 220, 255)
        } else {
            (255, 70, 255, 255)
        };
        for pair in v.points.windows(2) {
            crate::helpers::pixels::draw_line(&mut overlay, pair[0], pair[1], color, 2);
        }
        for (idx, &(px, py)) in v.points.iter().enumerate() {
            crate::helpers::pixels::draw_rect(&mut overlay, px - 2, py - 2, 5, 5, color, 2);
            if idx == 0 {
                crate::helpers::pixels::draw_rect(
                    &mut overlay,
                    px - 4,
                    py - 4,
                    9,
                    9,
                    (255, 255, 255, 255),
                    1,
                );
                let lbl = format!("{}{:+}", v.vector, v.add_tiles);
                crate::helpers::pixels::draw_text_5x7(
                    &mut overlay,
                    (px + 6).clamp(2, 1020),
                    (py - 6).clamp(2, 740),
                    &lbl,
                    1,
                    color,
                );
            }
        }
        tracing::debug!(
            "CSVPreview MAKE line {} '{}': OK slice={:?} add_tiles={} versus={} pts={} first={:?} last={:?}",
            v.line_no,
            v.vector,
            v.slice8.map(|s| s.as_str()),
            v.add_tiles,
            v.versus,
            v.points.len(),
            v.points.first(),
            v.points.last()
        );
    }

    // Map built vector name -> points so we can draw actual DROP tap markers
    let mut vec_map: std::collections::HashMap<String, &Vec<(i32, i32)>> =
        std::collections::HashMap::new();
    for v in &plan.vectors {
        if v.skip_reason.is_none() {
            vec_map.insert(v.vector.clone(), &v.points);
        }
    }

    // Track per-pixel label stack count so overlapping drops (e.g. Q10 heroes) stay readable
    let mut label_stack: std::collections::HashMap<(i32, i32), i32> =
        std::collections::HashMap::new();
    let mut drawn_drops: usize = 0;

    // Draw & log simulated DROP plan
    for d in &csv.drop {
        let low = d.troop_name.to_ascii_lowercase();
        let alias = if low == "remain" {
            "REMAIN_ALL_TROOPS".to_string()
        } else {
            let a = crate::attack::csv::unit_aliases(&d.troop_name);
            if a.is_empty() {
                "unmapped".to_string()
            } else {
                a.join("/")
            }
        };

        let is_spell = low.contains("spell");
        let is_hero = matches!(
            low.as_str(),
            "king" | "queen" | "warden" | "champion" | "minionp" | "prince" | "duke"
        );
        let is_siege_or_cc = matches!(
            low.as_str(),
            "castle"
                | "clancastle"
                | "cc"
                | "wallw"
                | "battleb"
                | "stones"
                | "siegeb"
                | "logl"
                | "flamef"
                | "battled"
                | "troopl"
                | "skyw"
        );
        let marker_color = if is_spell {
            (255, 230, 0, 255)
        } else if is_hero {
            (0, 255, 255, 255)
        } else if is_siege_or_cc {
            (255, 140, 0, 255)
        } else {
            (120, 255, 120, 255)
        };
        let short_tag = if low == "remain" {
            "REM".to_string()
        } else {
            d.troop_name.chars().take(3).collect::<String>().to_ascii_uppercase()
        };

        let vec_keys = crate::attack::csv::parse_vector_keys(&d.vector);
        for vkey in &vec_keys {
            let Some(pts) = vec_map.get(vkey) else {
                continue;
            };
            let indices = crate::attack::csv::parse_indices(&d.index, pts.len());
            for pt_idx in indices {
                let (px, py) = pts[pt_idx];
                drawn_drops += 1;
                if is_spell {
                    crate::helpers::pixels::draw_rect(
                        &mut overlay,
                        px - 8,
                        py - 8,
                        17,
                        17,
                        marker_color,
                        2,
                    );
                    crate::helpers::pixels::draw_rect(
                        &mut overlay,
                        px - 3,
                        py - 3,
                        7,
                        7,
                        (255, 255, 255, 255),
                        1,
                    );
                } else {
                    crate::helpers::pixels::draw_rect(
                        &mut overlay,
                        px - 5,
                        py - 5,
                        11,
                        11,
                        marker_color,
                        2,
                    );
                }
                let bucket = (px / 14, py / 14);
                let stack = *label_stack.get(&bucket).unwrap_or(&0);
                label_stack.insert(bucket, stack + 1);
                // Keep dense troop lines compact: label only first 4 stacked tags per bucket
                if stack < 4 {
                    let lbl = format!("{}{}:{}", vkey, pt_idx + 1, short_tag);
                    let lx = (px + 10).clamp(4, 1010);
                    let ly = (py - 8 + stack * 10).clamp(32, 725);
                    crate::helpers::pixels::draw_text_5x7(
                        &mut overlay,
                        lx + 1,
                        ly + 1,
                        &lbl,
                        1,
                        (0, 0, 0, 255),
                    );
                    crate::helpers::pixels::draw_text_5x7(
                        &mut overlay,
                        lx,
                        ly,
                        &lbl,
                        1,
                        marker_color,
                    );
                }
            }
        }

        tracing::debug!(
            "CSVPreview DROP line {}: vec={} idx={} qty={} troop={} ({}) dd={} dc={} sa={}",
            d.line_no,
            d.vector,
            d.index,
            d.qty_spec,
            d.troop_name,
            alias,
            d.delay_drop,
            d.delay_change,
            d.sleep_after
        );
    }

    let file_name = csv_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("csv");
    let header = format!(
        "CSV {} | side={} | ok={} skip={} drops={} | tile={:.1} bot={}",
        file_name,
        main_side.as_str(),
        plan.ok_count,
        plan.skipped_count,
        drawn_drops,
        tile_px,
        bounds.3
    );
    // Solid dark strip behind header so text never collides with enemy name
    for hy in 6..30 {
        crate::helpers::pixels::draw_line(&mut overlay, (8, hy), (1070, hy), (0, 0, 0, 255), 1);
    }
    crate::helpers::pixels::draw_text_5x7(&mut overlay, 14, 11, &header, 2, (255, 255, 255, 255));
    let _ = overlay.save(dbg_dir.join("csv_preview_overlay.png"));

    tracing::info!(
        "CSVPreview: file={} (fallback={}) scenery={} (diamond_fallback={}) diamond={:?} bounds={:?} tile_px={:.2} forced='{}' main_side={} make_ok={} make_skip={} drops={} waits={} ignored_legacy={} warnings={}",
        csv_path.display(),
        used_fallback_path,
        vs.scenery,
        diamond_fallback,
        diamond,
        bounds,
        tile_px,
        csv.side.forced_side,
        main_side.as_str(),
        plan.ok_count,
        plan.skipped_count,
        csv.drop.len(),
        csv.wait.len(),
        csv.ignored_legacy_lines,
        csv.parse_warnings.len()
    );

    Ok(format!(
        "CSV={} ({}) | scenery={}{} | side={} (forced='{}') | MAKE ok={} skip={} [{}] | DROP={} WAIT={} | tile={:.2} bounds={:?} | saved Logs/attack_crops/csv_preview_overlay.png",
        file_name,
        if used_fallback_path { "sample" } else { "config" },
        vs.scenery,
        if diamond_fallback { "(FALLBACK)" } else { "" },
        main_side.as_str(),
        csv.side.forced_side,
        plan.ok_count,
        plan.skipped_count,
        skip_list.join(", "),
        csv.drop.len(),
        csv.wait.len(),
        tile_px,
        bounds
    ))
}

/// Vision Tester (LIVE TAP): scan AttackBar on the currently open battle screen and execute
/// the configured CSV attack script (`attack.csv_file` or `CSV/attack/xbebenkMod-EdragLoon.csv`).
pub async fn test_csv_attack_execute(bot: &mut crate::Bot) -> Result<String> {
    let _ = crate::attack_csv::ensure_csv_attack_dir_and_sample();
    let (csv_path, used_fallback_path) = match bot
        .config
        .attack
        .csv_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => (std::path::PathBuf::from(p), false),
        None => (
            std::path::PathBuf::from("CSV/attack/xbebenkMod-EdragLoon.csv"),
            true,
        ),
    };

    if !csv_path.exists() {
        anyhow::bail!(
            "CSV file not found: {} (set attack.csv_file or place sample CSV/attack/xbebenkMod-EdragLoon.csv)",
            csv_path.display()
        );
    }

    let csv = crate::attack_csv::parse_attack_csv(&csv_path)?;
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let img = bot.capture.capture(None).await?;
    let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let mut bar = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        crate::attack::bar::scan_attack_bar(
            &img,
            &ocr,
            &bot.attack_roi,
            &bot.attack_assets,
            save_debug,
        )
    };

    if !bar.has_any_unit() {
        anyhow::bail!(
            "AttackBar empty — open an Attack screen with units before running Test CSV Execute"
        );
    }

    let scanned_slots = bar.slots.len();
    let scanned_units = bar.total_remaining();
    crate::attack::search::wait_until_boost_buttons_gone(bot, Some(&img)).await?;
    let preferred_siege = bot.config.attack.preferred_siege.clone();
    if !preferred_siege.trim().is_empty() {
        match crate::attack::siege::ensure_preferred_siege(bot, &bar, &preferred_siege, false).await
        {
            Ok(crate::attack::siege::SiegeSwitchOutcome::Switched { from, to, conf }) => {
                tracing::info!(
                    "VisionTester CSVExecute: siege switched {:?} -> {} (conf={:.3}); rescanning AttackBar",
                    from,
                    to,
                    conf
                );
                if let Ok(fresh) = crate::screen::capture_screen(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                )
                .await
                {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    let new_bar = crate::attack::bar::scan_attack_bar(
                        &fresh,
                        &ocr,
                        &bot.attack_roi,
                        &bot.attack_assets,
                        true,
                    );
                    crate::attack::siege::apply_switched_siege_to_bar(&mut bar, &new_bar, &to);
                }
            }
            Ok(other) => {
                tracing::info!("VisionTester CSVExecute: siege outcome={:?}", other);
            }
            Err(e) => {
                tracing::warn!("VisionTester CSVExecute: siege switch failed ({:#})", e);
            }
        }
    }

    tracing::info!(
        "VisionTester CSVExecute: file={} (fallback={}) slots={} units={} steps={}",
        csv_path.display(),
        used_fallback_path,
        scanned_slots,
        scanned_units,
        csv.steps.len()
    );

    let loot = crate::attack::models::LootInfo::default();
    let summary = crate::attack::csv::run_csv_attack_with_debug(bot, &csv, &mut bar, &loot, true).await?;

    let file_name = csv_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("csv");
    Ok(format!(
        "CSVExecute={} ({}) | slots={} units={} | deployed={} dur={}s stars={} pct={:?} won={:?} reason={}",
        file_name,
        if used_fallback_path { "sample" } else { "config" },
        scanned_slots,
        scanned_units,
        summary.units_deployed,
        summary.duration_secs,
        summary.stars,
        summary.destruction_pct,
        summary.won,
        summary.end_reason
    ))
}

