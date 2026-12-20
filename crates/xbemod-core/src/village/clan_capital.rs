//! Collect Clan Capital Gold (The Forge):
//! 1. Ensure `MainScreen` with `MainKind::Normal`.
//! 2. Converge camera (`converge_view`).
//! 3. Scan `assets/templates/collect/collapse_news.png` inside `(300, 570, 240, 190)` (`xywh`).
//!    If matched: tap to collapse news/events panel and wait 1s.
//! 4. Scan `assets/templates/collect/cc_gold.png` inside `(300, 570, 240, 190)` (`xywh`).
//!    If matched: tap its center coordinate, wait 500ms, then poll `wait_for_forge_window`
//!    (`assets/templates/screens/forge_window.png` in `(500, 125, 90, 60)`) every 500ms.
//! 5. Scan ALL `assets/templates/collect/cc_gold_collect.png` inside `(100, 385, 850, 60)` (`xywh`)
//!    via 2D NMS, sort ascending by `x`.
//!    - Live: tap random point inside `rect(x - 65, y - 10, 135, 55)` for each match (+500ms delay).
//!    - Dry-run: skip tapping collect buttons (overlay tetap disimpan).
//! 6. Read Capital Gold OCR at `(365, 553, 200, 22)` (`xywh`) using `coc-Builders`,
//!    dump glyph crops to `Logs/village_crops/cc_gold_glyphs/`, and store capacity on `Bot`.
//! 7. Dismiss Forge popup with `click_away` and wait 500ms.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{click_away, tap_rect_random};
use crate::helpers::pixels::{draw_line, draw_rect};
use crate::screen::{
    capture_screen, check_main_screen, wait_for_forge_window, wait_main_screen_kind, MainKind,
};
use crate::village::scenery::{get_scenery_ref, resolve_ref_1080};
use crate::village::view::converge_view;
use anyhow::{Context, Result};
use image::Rgba;
use std::path::{Path, PathBuf};
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, SymbolOcr, Template, TemplateMatcher};

/// Scan ROI `(x, y, w, h)` for both `collapse_news.png` and `cc_gold.png`.
pub const CC_GOLD_SCAN_ROI_XYWH: (i32, i32, i32, i32) = (300, 570, 240, 190);
/// Scan ROI `(x, y, w, h)` inside the Forge popup for `cc_gold_collect.png` buttons.
pub const FORGE_COLLECT_ROI_XYWH: (i32, i32, i32, i32) = (100, 385, 850, 60);
/// OCR ROI `(x, y, w, h)` inside the Forge popup for Capital Gold capacity (`current / max`).
pub const FORGE_OCR_ROI_XYWH: (i32, i32, u32, u32) = (365, 553, 200, 22);
/// Default OCR font tested for Forge capacity.
pub const FORGE_OCR_FONT: &str = "coc-Builders";

/// Random click rect relative to matched `cc_gold_collect.png` top-left `(x, y)`.
pub const COLLECT_CLICK_OFFSET_X: i32 = -65;
pub const COLLECT_CLICK_OFFSET_Y: i32 = -10;
pub const COLLECT_CLICK_W: u32 = 135;
pub const COLLECT_CLICK_H: u32 = 55;

pub const COLLAPSE_NEWS_TEMPLATE_PATH: &str = "assets/templates/collect/collapse_news.png";
pub const CC_GOLD_TEMPLATE_PATH: &str = "assets/templates/collect/cc_gold.png";
pub const CC_GOLD_COLLECT_TEMPLATE_PATH: &str = "assets/templates/collect/cc_gold_collect.png";

pub const CC_GOLD_MIN_CONF: f32 = 0.78;
pub const CC_GOLD_DIAG_CONF: f32 = 0.45;
pub const COLLAPSE_SETTLE_DELAY: Duration = Duration::from_secs(1);
pub const FORGE_INITIAL_WAIT: Duration = Duration::from_millis(500);
pub const FORGE_OPEN_TIMEOUT: Duration = Duration::from_secs(5);
pub const FORGE_COLLECT_TAP_DELAY: Duration = Duration::from_millis(500);
pub const FORGE_CLOSE_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CcGoldCapacity {
    pub current: u64,
    pub max: Option<u64>,
    pub raw_text: String,
}

#[derive(Debug, Clone, Default)]
pub struct CcGoldOcrOutcome {
    pub capacity: Option<CcGoldCapacity>,
    pub raw_text: String,
    pub confidence: f32,
    pub glyph_count: usize,
    pub font_loaded: bool,
}

#[derive(Debug, Clone)]
pub struct TemplateHit {
    pub name: &'static str,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub cx: i32,
    pub cy: i32,
    pub confidence: f32,
    pub matched: bool,
}

impl TemplateHit {
    #[inline]
    pub fn collect_click_rect(&self) -> (i32, i32, u32, u32) {
        collect_click_rect(self.x, self.y)
    }
}

/// Hitung rect klik random tombol `cc_gold_collect` dari koordinat top-left match `(x, y)`:
/// `(x - 65, y - 10, 135, 55)`.
#[inline]
pub fn collect_click_rect(match_x: i32, match_y: i32) -> (i32, i32, u32, u32) {
    (
        (match_x + COLLECT_CLICK_OFFSET_X).max(0),
        (match_y + COLLECT_CLICK_OFFSET_Y).max(0),
        COLLECT_CLICK_W,
        COLLECT_CLICK_H,
    )
}

#[inline]
pub fn rect_xywh_to_xyxy(r: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    (r.0, r.1, r.0 + r.2, r.1 + r.3)
}

fn clamped_roi_xyxy(screen: &Image, roi_xywh: (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0, x1, y1) = rect_xywh_to_xyxy(roi_xywh);
    let cx0 = x0.max(0);
    let cy0 = y0.max(0);
    let cx1 = x1.min(screen.width() as i32);
    let cy1 = y1.min(screen.height() as i32);
    if cx1 <= cx0 || cy1 <= cy0 {
        None
    } else {
        Some((cx0, cy0, cx1, cy1))
    }
}

/// Isolate crisp neutral-white Forge OCR text onto a pure black background.
pub fn isolate_forge_white_text(img: &ImageBuf, min_chan: u8, max_chroma: u8) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    for (x, y, p) in img.enumerate_pixels() {
        let (r, g, b) = (p[0], p[1], p[2]);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if min_c >= min_chan && (max_c - min_c) <= max_chroma {
            out.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    out
}

/// Segment individual character glyph crops (`(x, y, w, h)`) from a white-on-black binary image.
pub fn segment_glyph_boxes(bin_img: &ImageBuf) -> Vec<(u32, u32, u32, u32)> {
    let (w, h) = bin_img.dimensions();
    let mut col_active = vec![false; w as usize];
    for x in 0..w {
        for y in 0..h {
            if bin_img.get_pixel(x, y).0[0] >= 200 {
                col_active[x as usize] = true;
                break;
            }
        }
    }

    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut in_run = false;
    let mut run_start = 0u32;
    for (x, &active) in col_active.iter().enumerate() {
        let xu = x as u32;
        if active && !in_run {
            in_run = true;
            run_start = xu;
        } else if !active && in_run {
            runs.push((run_start, xu));
            in_run = false;
        }
    }
    if in_run {
        runs.push((run_start, w));
    }

    let mut boxes = Vec::new();
    for (rx0, rx1) in runs {
        let rw = rx1.saturating_sub(rx0);
        if rw < 2 {
            continue;
        }
        let mut min_y = h;
        let mut max_y = 0u32;
        let mut any = false;
        for y in 0..h {
            for x in rx0..rx1 {
                if bin_img.get_pixel(x, y).0[0] >= 200 {
                    any = true;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    break;
                }
            }
        }
        if !any {
            continue;
        }
        let rh = max_y - min_y + 1;
        if rh < 6 {
            continue;
        }
        boxes.push((rx0, min_y, rw, rh));
    }
    boxes
}

/// Parse Capital Gold capacity strings like `"12500#35000"`, `"12 500 / 35 000"`, or `"12500"`.
pub fn parse_cc_gold_capacity(raw: &str) -> Option<CcGoldCapacity> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('?') {
        return None;
    }
    if let Some(pos) = trimmed.find(['#', '/']) {
        let left: String = trimmed[..pos].chars().filter(|c| c.is_ascii_digit()).collect();
        let right: String = trimmed[pos + 1..]
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        if left.is_empty() || right.is_empty() {
            return None;
        }
        let current: u64 = left.parse().ok()?;
        let max: u64 = right.parse().ok()?;
        if max == 0 {
            return None;
        }
        return Some(CcGoldCapacity {
            current,
            max: Some(max),
            raw_text: trimmed.to_string(),
        });
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let current: u64 = digits.parse().ok()?;
    Some(CcGoldCapacity {
        current,
        max: None,
        raw_text: trimmed.to_string(),
    })
}

fn resolve_ocr_font_dir(font_name: &str) -> PathBuf {
    let local = Path::new("assets").join("ocr_symbols").join(font_name);
    if xbemod_vision::assets::is_dir(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("ocr_symbols")
            .join(font_name)
    }
}

fn ensure_forge_ocr_font(bot: &Bot) {
    let already_loaded = bot
        .auto_upgrade_ocr
        .borrow()
        .fonts
        .contains_key(FORGE_OCR_FONT);
    if already_loaded {
        return;
    }
    let dir = resolve_ocr_font_dir(FORGE_OCR_FONT);
    if xbemod_vision::assets::is_dir(&dir) {
        if let Err(e) = bot.auto_upgrade_ocr.borrow_mut().load_font(FORGE_OCR_FONT, &dir) {
            tracing::warn!("cc_gold: gagal load OCR font {}: {}", FORGE_OCR_FONT, e);
        }
    }
}

fn dump_ocr_crops_and_glyphs(
    raw_crop: &ImageBuf,
    white_crop: &ImageBuf,
    glyph_boxes: &[(u32, u32, u32, u32)],
) {
    let dir = xbemod_common::logs_path("village_crops");
    let glyph_dir = dir.join("cc_gold_glyphs");
    if std::fs::create_dir_all(&glyph_dir).is_err() {
        return;
    }
    let _ = raw_crop.save(dir.join("cc_gold_ocr_raw.png"));
    let _ = white_crop.save(dir.join("cc_gold_ocr_white.png"));

    if let Ok(entries) = std::fs::read_dir(&glyph_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("png") {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    for (idx, &(gx, gy, gw, gh)) in glyph_boxes.iter().enumerate() {
        let g = image::imageops::crop_imm(white_crop, gx, gy, gw, gh).to_image();
        let _ = g.save(glyph_dir.join(format!("g_{:02}.png", idx)));
    }
}

/// Read Forge Capital Gold capacity OCR in `FORGE_OCR_ROI_XYWH` `(365, 553, 200, 22)`,
/// optionally dumping raw/white crops and segmented character glyphs to `Logs/village_crops/cc_gold_glyphs/`.
pub fn read_cc_gold_capacity(
    screen: &Image,
    ocr: &SymbolOcr,
    dump_glyphs: bool,
) -> CcGoldOcrOutcome {
    let (rx, ry, rw, rh) = FORGE_OCR_ROI_XYWH;
    let (iw, ih) = screen.dimensions();
    let x0 = rx.max(0).min(iw as i32) as u32;
    let y0 = ry.max(0).min(ih as i32) as u32;
    let x1 = (rx + rw as i32).max(0).min(iw as i32) as u32;
    let y1 = (ry + rh as i32).max(0).min(ih as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return CcGoldOcrOutcome::default();
    }

    let raw_crop = image::imageops::crop_imm(screen, x0, y0, x1 - x0, y1 - y0).to_image();
    let white_crop = isolate_forge_white_text(&raw_crop, 232, 18);
    let glyph_boxes = segment_glyph_boxes(&white_crop);
    if dump_glyphs {
        dump_ocr_crops_and_glyphs(&raw_crop, &white_crop, &glyph_boxes);
    }

    let font_loaded = ocr.fonts.contains_key(FORGE_OCR_FONT);
    let mut raw_text = String::new();
    let mut confidence = 0.0f32;
    let mut capacity = None;

    if font_loaded {
        match ocr.recognize(&white_crop, FORGE_OCR_FONT) {
            Ok(res) => {
                raw_text = res.text.trim().to_string();
                confidence = res.confidence;
                capacity = parse_cc_gold_capacity(&raw_text);
            }
            Err(e) => {
                tracing::warn!("cc_gold: OCR {} error: {}", FORGE_OCR_FONT, e);
            }
        }
    }

    CcGoldOcrOutcome {
        capacity,
        raw_text,
        confidence,
        glyph_count: glyph_boxes.len(),
        font_loaded,
    }
}

/// Scan `tmpl` inside `roi_xywh` (`xywh`), returning best match (`matched=true`) or diagnostic near-miss (`matched=false`).
pub fn find_template_in_roi(
    screen: &Image,
    roi_xywh: (i32, i32, i32, i32),
    tmpl: &Template,
    name: &'static str,
) -> Option<TemplateHit> {
    let xyxy = clamped_roi_xyxy(screen, roi_xywh)?;
    let cache = TemplateMatcher::prepare_region_cache(screen, xyxy)?;
    let matcher = TemplateMatcher {
        min_confidence: CC_GOLD_MIN_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    if let Some(m) = matcher.find_best_region_cached(&cache, tmpl) {
        let (cx, cy) = m.center();
        return Some(TemplateHit {
            name,
            x: m.x,
            y: m.y,
            w: m.w,
            h: m.h,
            cx,
            cy,
            confidence: m.confidence,
            matched: true,
        });
    }
    let diag = TemplateMatcher {
        min_confidence: CC_GOLD_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    diag.find_best_region_cached(&cache, tmpl).map(|m| {
        let (cx, cy) = m.center();
        TemplateHit {
            name,
            x: m.x,
            y: m.y,
            w: m.w,
            h: m.h,
            cx,
            cy,
            confidence: m.confidence,
            matched: false,
        }
    })
}

/// Scan ALL occurrences of `tmpl` inside `roi_xywh` (`xywh`) via 2D NMS, sorted ascending by `x`.
pub fn find_all_templates_in_roi_sorted_x(
    screen: &Image,
    roi_xywh: (i32, i32, i32, i32),
    tmpl: &Template,
    name: &'static str,
) -> (Vec<TemplateHit>, Option<TemplateHit>) {
    let Some(xyxy) = clamped_roi_xyxy(screen, roi_xywh) else {
        return (Vec::new(), None);
    };
    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, xyxy) else {
        return (Vec::new(), None);
    };
    let matcher = TemplateMatcher {
        min_confidence: CC_GOLD_MIN_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut hits: Vec<TemplateHit> = matcher
        .find_all_region_cached_nms(&cache, tmpl)
        .into_iter()
        .map(|m| {
            let (cx, cy) = m.center();
            TemplateHit {
                name,
                x: m.x,
                y: m.y,
                w: m.w,
                h: m.h,
                cx,
                cy,
                confidence: m.confidence,
                matched: true,
            }
        })
        .collect();
    hits.sort_by_key(|h| h.x);

    let diag = if hits.is_empty() {
        let probe = TemplateMatcher {
            min_confidence: CC_GOLD_DIAG_CONF,
            scales: vec![1.0],
            ..Default::default()
        };
        probe.find_best_region_cached(&cache, tmpl).map(|m| {
            let (cx, cy) = m.center();
            TemplateHit {
                name,
                x: m.x,
                y: m.y,
                w: m.w,
                h: m.h,
                cx,
                cy,
                confidence: m.confidence,
                matched: false,
            }
        })
    } else {
        None
    };

    (hits, diag)
}

fn draw_hit(ov: &mut Image, hit: &TemplateHit, match_col: (u8, u8, u8, u8)) {
    let col = if hit.matched {
        match_col
    } else {
        (255, 140, 0, 255)
    };
    draw_rect(ov, hit.x, hit.y, hit.w, hit.h, col, 2);
    if hit.matched {
        draw_line(ov, (hit.cx - 8, hit.cy), (hit.cx + 8, hit.cy), col, 2);
        draw_line(ov, (hit.cx, hit.cy - 8), (hit.cx, hit.cy + 8), col, 2);
    }
}

fn save_cc_overlay(
    screen: &Image,
    filename: &str,
    collapse_hit: Option<&TemplateHit>,
    cc_gold_hit: Option<&TemplateHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = CC_GOLD_SCAN_ROI_XYWH;
    draw_rect(
        &mut ov,
        rx,
        ry,
        rw.max(0) as u32,
        rh.max(0) as u32,
        (0, 220, 255, 255),
        2,
    );
    if let Some(ch) = collapse_hit {
        draw_hit(&mut ov, ch, (255, 230, 0, 255));
    }
    if let Some(gh) = cc_gold_hit {
        draw_hit(&mut ov, gh, (0, 255, 120, 255));
    }
    ov.save(dir.join(filename)).is_ok()
}

fn save_forge_overlay(
    screen: &Image,
    hits: &[TemplateHit],
    diag: Option<&TemplateHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = FORGE_COLLECT_ROI_XYWH;
    draw_rect(
        &mut ov,
        rx,
        ry,
        rw.max(0) as u32,
        rh.max(0) as u32,
        (0, 220, 255, 255),
        2,
    );
    let (ox, oy, ow, oh) = FORGE_OCR_ROI_XYWH;
    draw_rect(&mut ov, ox, oy, ow, oh, (255, 80, 220, 255), 2);
    let (wx, wy, ww, wh) = crate::screen::FORGE_WINDOW_ROI;
    draw_rect(&mut ov, wx, wy, ww, wh, (80, 160, 255, 255), 2);

    for h in hits {
        draw_hit(&mut ov, h, (0, 255, 120, 255));
        let (cx, cy, cw, ch) = h.collect_click_rect();
        draw_rect(&mut ov, cx, cy, cw, ch, (255, 230, 0, 255), 2);
    }
    if let Some(d) = diag {
        draw_hit(&mut ov, d, (255, 140, 0, 255));
    }
    ov.save(dir.join("cc_gold_forge_overlay.png")).is_ok()
}

/// Vision Tester manual: baca OCR kapasitas CC Gold di `(365, 553, 200, 22)` langsung dari layar
/// saat popup Forge sudah dibuka manual oleh user, sekaligus dump `cc_gold_ocr_raw.png`,
/// `cc_gold_ocr_white.png`, dan `Logs/village_crops/cc_gold_glyphs/g_*.png`.
pub async fn test_read_cc_gold_ocr_manual(bot: &mut Bot) -> Result<String> {
    check_control().await?;
    ensure_forge_ocr_font(bot);
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let forge_win = crate::screen::is_forge_window(&screen, &bot.screen_cfg);
    let _ = save_forge_overlay(&screen, &[], None);

    let ocr_res = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_cc_gold_capacity(&screen, &ocr, true)
    };

    if let Some(ref cap) = ocr_res.capacity {
        bot.last_cc_gold = Some(cap.current);
        if cap.max.is_some() {
            bot.last_cc_gold_max = cap.max;
        }
    }

    let msg = match &ocr_res.capacity {
        Some(cap) => format!(
            "cc_gold_ocr [MANUAL]: {}/{} | raw={:?} conf={:.2} glyphs={} forge_win={} | saved Logs/village_crops/cc_gold_glyphs/",
            cap.current,
            cap.max
                .map(|m| m.to_string())
                .unwrap_or_else(|| "?".to_string()),
            ocr_res.raw_text,
            ocr_res.confidence,
            ocr_res.glyph_count,
            forge_win
        ),
        None => format!(
            "cc_gold_ocr [MANUAL]: NONE | font={} raw={:?} conf={:.2} glyphs={} forge_win={} | saved Logs/village_crops/cc_gold_glyphs/",
            if ocr_res.font_loaded { "ok" } else { "missing" },
            ocr_res.raw_text,
            ocr_res.confidence,
            ocr_res.glyph_count,
            forge_win
        ),
    };
    tracing::info!("{}", msg);
    Ok(msg)
}

/// Entrypoint produksi: live tap `collapse_news` -> `cc_gold` -> wait `ForgeWindow` ->
/// collect all `cc_gold_collect` -> read OCR capacity -> `click_away`.
pub async fn collect_clan_capital_gold(bot: &mut Bot) -> Result<bool> {
    let (collected, _msg) = collect_clan_capital_gold_with_options(bot, false, false).await?;
    Ok(collected)
}

/// Flow lengkap (juga dipakai Vision Tester):
/// Normal MainScreen -> `converge_view` -> collapse `collapse_news.png` (+1s) ->
/// tap `cc_gold.png` -> wait `ForgeWindow` (poll 500ms) -> scan all `cc_gold_collect.png` (sorted by `x` asc) ->
/// - Live: tap random inside `rect(x - 65, y - 10, 135, 55)` (+500ms) -> read OCR & dump glyphs -> `click_away` (+500ms)
/// - Dry-run: simpan overlay, read OCR & dump glyphs, skip tap collect -> `click_away` (+500ms)
pub async fn collect_clan_capital_gold_with_options(
    bot: &mut Bot,
    dry_run: bool,
    force_overlay: bool,
) -> Result<(bool, String)> {
    check_control().await?;
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(20),
            )
            .await?
        }
    };
    if kind != MainKind::Normal {
        let msg = format!("cc_gold: butuh MainKind::Normal, terbaca {:?}", kind);
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }

    // 1. Converge sebelum scan agar posisi kamera & Forge sejajar di ROI.
    let conv = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    if !conv.scenery.is_empty() {
        if let Some((_, diamond)) = get_scenery_ref(&conv.scenery).map(resolve_ref_1080) {
            bot.village_diamond = Some(diamond);
        }
    }
    if !conv.success {
        tracing::warn!("cc_gold: converge_view belum optimal ({})", conv.reason);
    }
    check_control().await?;

    let save_ov = force_overlay
        || dry_run
        || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let mode_lbl = if dry_run { "DRY-RUN" } else { "LIVE" };

    // 2. Scan & collapse button news jika muncul di ROI (300,570,240,190).
    let mut screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let collapse_path = Path::new(COLLAPSE_NEWS_TEMPLATE_PATH);
    let mut collapse_note = "collapse=none".to_string();

    if xbemod_vision::assets::exists(collapse_path) {
        let collapse_tmpl = Template::load(collapse_path)
            .with_context(|| format!("Gagal load template {}", COLLAPSE_NEWS_TEMPLATE_PATH))?;
        let collapse_hit =
            find_template_in_roi(&screen, CC_GOLD_SCAN_ROI_XYWH, &collapse_tmpl, "collapse_news");
        match collapse_hit {
            Some(ref ch) if ch.matched => {
                if save_ov {
                    let _ = save_cc_overlay(
                        &screen,
                        "cc_gold_collapse_overlay.png",
                        Some(ch),
                        None,
                    );
                }
                tracing::info!(
                    "cc_gold [{}]: collapse_news terdeteksi di ({},{}) conf={:.2} -> tap & tunggu 1s",
                    mode_lbl, ch.cx, ch.cy, ch.confidence
                );
                bot.emulator.tap(ch.cx, ch.cy).await?;
                sleep_control(COLLAPSE_SETTLE_DELAY).await?;
                screen =
                    capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
                        .await?;
                collapse_note = format!("collapsed@({},{}) conf={:.2}", ch.cx, ch.cy, ch.confidence);
            }
            Some(ref nm) => {
                collapse_note = format!(
                    "collapse=near_miss@({},{}) conf={:.2}",
                    nm.cx, nm.cy, nm.confidence
                );
            }
            None => {}
        }
    } else {
        collapse_note = "collapse=no_tmpl".to_string();
        tracing::warn!("cc_gold: template {} tidak ditemukan", COLLAPSE_NEWS_TEMPLATE_PATH);
    }

    // 3. Scan `cc_gold.png` di ROI (300,570,240,190).
    let cc_path = Path::new(CC_GOLD_TEMPLATE_PATH);
    if !xbemod_vision::assets::exists(cc_path) {
        let msg = format!("cc_gold: template {} tidak ditemukan", CC_GOLD_TEMPLATE_PATH);
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }
    let cc_tmpl = Template::load(cc_path)
        .with_context(|| format!("Gagal load template {}", CC_GOLD_TEMPLATE_PATH))?;
    let cc_hit = find_template_in_roi(&screen, CC_GOLD_SCAN_ROI_XYWH, &cc_tmpl, "cc_gold");

    let saved_ov = save_ov
        && save_cc_overlay(&screen, "cc_gold_overlay.png", None, cc_hit.as_ref());
    let ov_suffix = if saved_ov {
        " | saved Logs/village_crops/cc_gold_overlay.png"
    } else {
        ""
    };

    let cc_target = match cc_hit {
        Some(h) if h.matched => h,
        Some(nm) => {
            let msg = format!(
                "cc_gold [{}]: NOT FOUND (near_miss@({},{}) conf={:.2} < {:.2}) | {}{}",
                mode_lbl,
                nm.cx,
                nm.cy,
                nm.confidence,
                CC_GOLD_MIN_CONF,
                collapse_note,
                ov_suffix
            );
            tracing::info!("{}", msg);
            return Ok((false, msg));
        }
        None => {
            let msg = format!(
                "cc_gold [{}]: NOT FOUND (best < {:.2}) | {}{}",
                mode_lbl,
                CC_GOLD_DIAG_CONF,
                collapse_note,
                ov_suffix
            );
            tracing::info!("{}", msg);
            return Ok((false, msg));
        }
    };

    // 4. Tap `cc_gold` -> tunggu 500ms -> poll `wait_for_forge_window` setiap 500ms (max 5s).
    check_control().await?;
    tracing::info!(
        "cc_gold [{}]: FOUND@({},{}) conf={:.2} -> tap & tunggu ForgeWindow (poll 500ms)",
        mode_lbl,
        cc_target.cx,
        cc_target.cy,
        cc_target.confidence
    );
    bot.emulator.tap(cc_target.cx, cc_target.cy).await?;
    sleep_control(FORGE_INITIAL_WAIT).await?;

    let (forge_screen, forge_win_ok) = match wait_for_forge_window(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        FORGE_OPEN_TIMEOUT,
    )
    .await?
    {
        Some(img) => (img, true),
        None => {
            tracing::warn!(
                "cc_gold [{}]: forge_window.png belum terdeteksi dalam {}s, lanjut fallback capture",
                mode_lbl,
                FORGE_OPEN_TIMEOUT.as_secs()
            );
            let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            (img, false)
        }
    };

    // 5. Scan semua `cc_gold_collect.png` di ROI (100,385,850,60), urut by `x` asc.
    //    Live: tap rect(x-65, y-10, 135, 55) (+500ms). Dry-run: skip tap tombol collect.
    let collect_path = Path::new(CC_GOLD_COLLECT_TEMPLATE_PATH);
    let mut tapped_coords: Vec<String> = Vec::new();

    let forge_diag_note = if xbemod_vision::assets::exists(collect_path) {
        let collect_tmpl = Template::load(collect_path)
            .with_context(|| format!("Gagal load template {}", CC_GOLD_COLLECT_TEMPLATE_PATH))?;
        let (hits, diag) = find_all_templates_in_roi_sorted_x(
            &forge_screen,
            FORGE_COLLECT_ROI_XYWH,
            &collect_tmpl,
            "cc_gold_collect",
        );
        let saved_forge = save_ov && save_forge_overlay(&forge_screen, &hits, diag.as_ref());
        let forge_ov_note = if saved_forge {
            " | saved Logs/village_crops/cc_gold_forge_overlay.png"
        } else {
            ""
        };

        if hits.is_empty() {
            match diag {
                Some(d) => format!(
                    "collect=0 (near_miss@({},{}) conf={:.2}){}",
                    d.cx, d.cy, d.confidence, forge_ov_note
                ),
                None => format!("collect=0{}", forge_ov_note),
            }
        } else if dry_run {
            let preview: Vec<String> = hits
                .iter()
                .map(|h| {
                    let r = h.collect_click_rect();
                    format!(
                        "({},{})->rect({},{},{},{})[{:.2}]",
                        h.x, h.y, r.0, r.1, r.2, r.3, h.confidence
                    )
                })
                .collect();
            format!(
                "found={} (DRY-RUN SKIP tap) [{}]{}",
                hits.len(),
                preview.join(", "),
                forge_ov_note
            )
        } else {
            for (idx, h) in hits.iter().enumerate() {
                check_control().await?;
                let rect = h.collect_click_rect();
                tracing::info!(
                    "cc_gold [LIVE]: tap collect #{}/{} match=({},{}) conf={:.2} rect={:?}",
                    idx + 1,
                    hits.len(),
                    h.x,
                    h.y,
                    h.confidence,
                    rect
                );
                tap_rect_random(&*bot.emulator, rect).await?;
                tapped_coords.push(format!(
                    "rect({},{},{},{})[{:.2}]",
                    rect.0, rect.1, rect.2, rect.3, h.confidence
                ));
                sleep_control(FORGE_COLLECT_TAP_DELAY).await?;
            }
            format!(
                "collected={} [{}]{}",
                tapped_coords.len(),
                tapped_coords.join(", "),
                forge_ov_note
            )
        }
    } else {
        tracing::warn!("cc_gold: template {} tidak ditemukan", CC_GOLD_COLLECT_TEMPLATE_PATH);
        format!("collect=no_tmpl ({})", CC_GOLD_COLLECT_TEMPLATE_PATH)
    };

    // 6. Baca OCR kapasitas CC Gold di (365, 553, 200, 22) + dump glyph crops, lalu simpan ke Bot.
    ensure_forge_ocr_font(bot);
    let ocr_screen = if !dry_run && !tapped_coords.is_empty() {
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?
    } else {
        forge_screen
    };
    let ocr_res = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_cc_gold_capacity(&ocr_screen, &ocr, save_ov)
    };
    if let Some(ref cap) = ocr_res.capacity {
        bot.last_cc_gold = Some(cap.current);
        if cap.max.is_some() {
            bot.last_cc_gold_max = cap.max;
        }
    }
    let ocr_note = match &ocr_res.capacity {
        Some(cap) => format!(
            "ocr={}/{} (raw={:?} conf={:.2} glyphs={})",
            cap.current,
            cap.max
                .map(|m| m.to_string())
                .unwrap_or_else(|| "?".to_string()),
            ocr_res.raw_text,
            ocr_res.confidence,
            ocr_res.glyph_count
        ),
        None => format!(
            "ocr=NONE (font={} raw={:?} conf={:.2} glyphs={})",
            if ocr_res.font_loaded { "ok" } else { "missing" },
            ocr_res.raw_text,
            ocr_res.confidence,
            ocr_res.glyph_count
        ),
    };

    // 7. Tutup popup Forge dengan `click_away` + delay 500ms.
    check_control().await?;
    click_away(&*bot.emulator, crate::screen::UNKNOWN_SAFE_CLICK_RECT).await?;
    sleep_control(FORGE_CLOSE_DELAY).await?;

    let msg = format!(
        "cc_gold [{}]: tapped@({},{}) conf={:.2} forge_win={} | {} | {} | {} | click_away{}",
        mode_lbl,
        cc_target.cx,
        cc_target.cy,
        cc_target.confidence,
        forge_win_ok,
        collapse_note,
        forge_diag_note,
        ocr_note,
        ov_suffix
    );
    tracing::info!("{}", msg);
    Ok((!tapped_coords.is_empty(), msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_roi_xyxy_and_collect_click_rect() {
        assert_eq!(rect_xywh_to_xyxy(CC_GOLD_SCAN_ROI_XYWH), (300, 570, 540, 760));
        assert_eq!(rect_xywh_to_xyxy(FORGE_COLLECT_ROI_XYWH), (100, 385, 950, 445));
        assert_eq!(collect_click_rect(170, 410), (105, 400, 135, 55));
        assert_eq!(collect_click_rect(30, 5), (0, 0, 135, 55));
    }

    #[test]
    fn parse_cc_gold_capacity_handles_slash_hash_spaces_and_single() {
        assert_eq!(
            parse_cc_gold_capacity("12500#35000"),
            Some(CcGoldCapacity {
                current: 12500,
                max: Some(35000),
                raw_text: "12500#35000".to_string(),
            })
        );
        assert_eq!(
            parse_cc_gold_capacity(" 24 500 / 35 000 "),
            Some(CcGoldCapacity {
                current: 24500,
                max: Some(35000),
                raw_text: "24 500 / 35 000".to_string(),
            })
        );
        assert_eq!(
            parse_cc_gold_capacity("17500"),
            Some(CcGoldCapacity {
                current: 17500,
                max: None,
                raw_text: "17500".to_string(),
            })
        );
        assert_eq!(parse_cc_gold_capacity("0#0"), None);
        assert_eq!(parse_cc_gold_capacity("1?50#35000"), None);
        assert_eq!(parse_cc_gold_capacity(""), None);
    }

    #[test]
    fn isolate_forge_white_text_rejects_cream_bg_and_keeps_white_digits() {
        let mut raw = ImageBuf::from_pixel(10, 10, Rgba([0xE1, 0xE1, 0xDD, 255]));
        raw.put_pixel(4, 4, Rgba([0xFF, 0xFF, 0xFF, 255]));
        raw.put_pixel(5, 4, Rgba([0xEE, 0xEF, 0xEE, 255]));
        raw.put_pixel(6, 4, Rgba([0xFF, 0xD2, 0x30, 255])); // colored progress bar
        let white = isolate_forge_white_text(&raw, 232, 18);
        assert_eq!(white.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(white.get_pixel(4, 4).0, [255, 255, 255, 255]);
        assert_eq!(white.get_pixel(5, 4).0, [255, 255, 255, 255]);
        assert_eq!(white.get_pixel(6, 4).0, [0, 0, 0, 255]);
    }

    #[test]
    fn segment_glyph_boxes_splits_isolated_white_glyphs() {
        let mut img = ImageBuf::from_pixel(60, 22, Rgba([0, 0, 0, 255]));
        // Glyph 0: x=5..10, y=5..16
        for y in 5..16u32 {
            for x in 5..10u32 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        // Glyph 1: x=14..18, y=6..15
        for y in 6..15u32 {
            for x in 14..18u32 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let boxes = segment_glyph_boxes(&img);
        assert_eq!(boxes, vec![(5, 5, 5, 11), (14, 6, 4, 9)]);
    }

    #[test]
    fn find_template_in_roi_hits_inside_and_ignores_outside() {
        let mut screen = Image::new(1080, 760);
        for (x, y, px) in screen.enumerate_pixels_mut() {
            *px = Rgba([(x % 64) as u8, (y % 64) as u8, 30, 255]);
        }

        let mut pat = Image::new(15, 15);
        for (x, y, px) in pat.enumerate_pixels_mut() {
            let v = if (x + y) % 2 == 0 { 245 } else { 25 };
            *px = Rgba([v, (x * 15) as u8, (y * 15) as u8, 255]);
            screen.put_pixel(100 + x, 650 + y, *px);
            screen.put_pixel(410 + x, 650 + y, *px);
        }

        let tmpl = Template {
            name: Some("cc_gold_test".to_string()),
            image: pat,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };

        let hit = find_template_in_roi(&screen, CC_GOLD_SCAN_ROI_XYWH, &tmpl, "cc_gold")
            .expect("harus ketemu di dalam ROI");
        assert!(hit.matched);
        assert_eq!((hit.x, hit.y), (410, 650));
        assert_eq!((hit.cx, hit.cy), (417, 657));
    }

    #[test]
    fn find_all_templates_in_roi_sorted_x_returns_ascending_order() {
        let mut screen = Image::new(1080, 760);
        for (x, y, px) in screen.enumerate_pixels_mut() {
            *px = Rgba([(x % 70) as u8, (y % 70) as u8, 25, 255]);
        }

        let mut pat = Image::new(24, 18);
        for (x, y, px) in pat.enumerate_pixels_mut() {
            let v = if (x + y) % 2 == 0 { 240 } else { 20 };
            *px = Rgba([v, (x * 10) as u8, (y * 12) as u8, 255]);
        }

        for &(ox, oy) in &[(40u32, 405u32), (620u32, 405u32), (180u32, 405u32), (400u32, 405u32)] {
            for (x, y, px) in pat.enumerate_pixels() {
                screen.put_pixel(ox + x, oy + y, *px);
            }
        }

        let tmpl = Template {
            name: Some("collect_test".to_string()),
            image: pat,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };

        let (hits, _diag) = find_all_templates_in_roi_sorted_x(
            &screen,
            FORGE_COLLECT_ROI_XYWH,
            &tmpl,
            "cc_gold_collect",
        );
        assert_eq!(hits.len(), 3);
        assert_eq!((hits[0].x, hits[1].x, hits[2].x), (180, 400, 620));
        assert_eq!(hits[0].collect_click_rect(), (115, 395, 135, 55));
    }
}