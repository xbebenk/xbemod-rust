//! Live Clan Games board scanning, OCR, window navigation, and challenge starting.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::bot::Bot;
use crate::clan_games::roi::{
    ClanGamesRoiConfig, CG_CHALLENGE_TEMPLATES_DIR, CG_UI_TEMPLATES_DIR,
};
use crate::clan_games::templates::{
    challenge_id_from_template_stem, parse_cg_remaining_minutes, parse_cg_score_pair,
    sort_candidates_by_score_desc, CgTileCandidate,
};
use crate::helpers::click::{click_drag, tap, wait_ms};
use crate::helpers::image_search::rect_bounds;
use crate::helpers::pixels::grab_screen;
use crate::screen::{detect_screen, ScreenStep};

/// Mask pure-white glyph interiors (`R,G,B >= min_rgb`) onto black for clean OCR segmentation.
pub fn white_fill_mask(img: &image::RgbaImage, min_rgb: u8) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels() {
        let v = if p[0] >= min_rgb && p[1] >= min_rgb && p[2] >= min_rgb {
            255u8
        } else {
            0u8
        };
        out.put_pixel(x, y, image::Rgba([v, v, v, 255]));
    }
    out
}

/// Return `(mv_id, bb_id)` if `id` belongs to one of the 2 shared MV/BB challenge icon pairs.
pub fn twin_pair(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "D-WallWhacker" | "BBD-WallDes" => Some(("D-WallWhacker", "BBD-WallDes")),
        "D-BBreakdown" | "BBD-BuildingDes" => Some(("D-BBreakdown", "BBD-BuildingDes")),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct BoardHit {
    pub id: String,
    pub stem: String,
    pub m: xbemod_vision::Match,
    pub is_bb: bool,
    pub is_shared: bool,
    pub is_unknown: bool,
}

impl BoardHit {
    /// True if this tile could potentially be an enabled MV challenge.
    pub fn could_be_enabled_mv(&self, cfg: &xbemod_common::clan_games::ClanGamesConfig) -> bool {
        if let Some((mv_id, _)) = twin_pair(&self.id) {
            cfg.is_challenge_enabled(mv_id)
        } else {
            !self.is_bb && cfg.is_challenge_enabled(&self.id)
        }
    }

    /// True if this tile could potentially be an enabled BB challenge.
    pub fn could_be_enabled_bb(&self, cfg: &xbemod_common::clan_games::ClanGamesConfig) -> bool {
        if let Some((_, bb_id)) = twin_pair(&self.id) {
            cfg.is_challenge_enabled(bb_id)
        } else {
            self.is_bb && cfg.is_challenge_enabled(&self.id)
        }
    }
}

/// Ensure an OCR symbol font is loaded from `assets/ocr_symbols/<font_name>`.
pub fn ensure_font_loaded(ocr: &mut xbemod_vision::SymbolOcr, font_name: &str) -> bool {
    if ocr.fonts.contains_key(font_name) {
        return true;
    }
    let dir = Path::new("assets").join("ocr_symbols").join(font_name);
    if !xbemod_vision::assets::is_dir(&dir) {
        return false;
    }
    match ocr.load_font(font_name, &dir) {
        Ok(()) => ocr.fonts.contains_key(font_name),
        Err(e) => {
            tracing::warn!("Clan Games: failed loading OCR font {}: {}", font_name, e);
            false
        }
    }
}

/// Safely crop a rect from `screen`.
pub fn crop_rect(
    img: &xbemod_vision::Image,
    rect: (i32, i32, u32, u32),
) -> Option<image::RgbaImage> {
    let (rx, ry, rw, rh) = rect;
    if rx < 0 || ry < 0 || rw == 0 || rh == 0 {
        return None;
    }
    let (x0, y0) = (rx as u32, ry as u32);
    if x0 + rw > img.width() || y0 + rh > img.height() {
        return None;
    }
    Some(image::imageops::crop_imm(img, x0, y0, rw, rh).to_image())
}

/// Open the Clan Games window via the Main Village caravan template.
pub async fn open_clan_games_window(bot: &mut Bot, roi: &ClanGamesRoiConfig) -> Result<bool> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
    if step == ScreenStep::ClanGamesWindow {
        return Ok(true);
    }
    if bot.needs_converge && step == ScreenStep::MainScreen {
        tracing::info!("Clan Games: converging view before searching caravan...");
        let _ = crate::village::view::converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
        bot.needs_converge = false;
        screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    }

    let caravan_path = Path::new(CG_UI_TEMPLATES_DIR).join("caravan.png");
    if !xbemod_vision::assets::exists(&caravan_path) {
        tracing::warn!("Clan Games: missing {}", caravan_path.display());
        return Ok(false);
    }
    let tmpl = xbemod_vision::Template::load(&caravan_path)?;
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };
    let bounds = rect_bounds(roi.caravan_rect);
    let Some(m) = matcher.find_best_region(&screen, &tmpl, bounds) else {
        tracing::warn!("Clan Games: caravan not found in {:?} (min_conf=0.75)", roi.caravan_rect);
        return Ok(false);
    };
    let (cx, cy) = m.center();
    tracing::info!(
        "Clan Games: tapping caravan @ ({},{}) conf={:.3}",
        cx,
        cy,
        m.confidence
    );
    tap(&*bot.emulator, cx, cy).await?;
    wait_ms(1000).await;

    for _ in 0..10 {
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ClanGamesWindow {
            return Ok(true);
        }
        wait_ms(300).await;
    }
    tracing::warn!("Clan Games: window did not open within 3s");
    Ok(false)
}

/// Close the Clan Games window via the calibrated X button.
pub async fn close_clan_games_window(bot: &mut Bot, roi: &ClanGamesRoiConfig) -> Result<()> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let (cx, cy) = roi.close_btn;
    tap(&*bot.emulator, cx, cy).await?;
    wait_ms(500).await;
    let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ClanGamesWindow {
        tap(&*bot.emulator, cx, cy).await?;
        wait_ms(400).await;
    }
    Ok(())
}

/// Return `true` if the `Challenge Cooldown` popup is currently displayed.
pub fn is_cooldown_popup_open(img: &xbemod_vision::Image, roi: &ClanGamesRoiConfig) -> bool {
    let cd_path = Path::new(CG_UI_TEMPLATES_DIR).join("cooldown_title.png");
    if !xbemod_vision::assets::exists(&cd_path) {
        return false;
    }
    let Ok(cd_tmpl) = xbemod_vision::Template::load(&cd_path) else {
        return false;
    };
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.80,
        ..Default::default()
    };
    matcher
        .find_best_region(img, &cd_tmpl, rect_bounds(roi.cooldown_title_rect))
        .is_some()
}

fn match_slot1_pixel(img: &xbemod_vision::Image, spec: (i32, i32, [u8; 3])) -> bool {
    let (x, y, [er, eg, eb]) = spec;
    if x < 0 || y < 0 || (x as u32) >= img.width() || (y as u32) >= img.height() {
        return false;
    }
    let p = img.get_pixel(x as u32, y as u32);
    let tol = 35i16;
    (p[0] as i16 - er as i16).abs() <= tol
        && (p[1] as i16 - eg as i16).abs() <= tol
        && (p[2] as i16 - eb as i16).abs() <= tol
}

/// Return `true` if slot 1 shows the yellow active-challenge border (`(425, 330) == #EBC841`).
pub fn is_slot1_active(img: &xbemod_vision::Image, roi: &ClanGamesRoiConfig) -> bool {
    match_slot1_pixel(img, roi.active_slot1_pixel)
}

/// Return `true` if slot 1 shows the red failed-challenge border (`(425, 330) == #EB2B26`).
pub fn is_slot1_failed(img: &xbemod_vision::Image, roi: &ClanGamesRoiConfig) -> bool {
    match_slot1_pixel(img, roi.failed_slot1_pixel)
}

/// Outcome of inspecting an already-active challenge on slot 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveSlotOutcome {
    Enabled { id: String, is_bb: bool },
    DisabledKept { id: String, is_bb: bool },
    Trashed { id: String, cooldown: bool },
    Unknown,
}

/// Inspect active slot 1, disambiguate shared MV/BB icons via `multiplayer.png`/`builder.png`,
/// verify against `enabled_challenges`, and auto-trash if disabled (when `cfg.auto_purge` is on).
pub async fn handle_active_slot1(
    bot: &mut Bot,
    screen: &xbemod_vision::Image,
    roi: &ClanGamesRoiConfig,
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    png_paths: &[PathBuf],
) -> Result<ActiveSlotOutcome> {
    if png_paths.is_empty() {
        return Ok(ActiveSlotOutcome::Unknown);
    }
    let slot_bounds = rect_bounds(roi.active_slot1_rect);
    let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(screen, slot_bounds) else {
        return Ok(ActiveSlotOutcome::Unknown);
    };
    let tile_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.80,
        ..Default::default()
    };

    let mut best: Option<(String, String, xbemod_vision::Match)> = None;
    for p in png_paths {
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        let Ok(tmpl) = xbemod_vision::Template::load(p) else { continue };
        for m in tile_matcher.find_all_cached(&cache, &tmpl) {
            let replace = best
                .as_ref()
                .map(|(_, _, bm)| m.confidence > bm.confidence)
                .unwrap_or(true);
            if replace {
                let id = challenge_id_from_template_stem(stem).to_string();
                best = Some((id, stem.to_string(), m));
            }
        }
    }

    let Some((raw_id, _stem, _tile_m)) = best else {
        let (px, py, exp) = roi.active_slot1_pixel;
        let act = if px >= 0 && py >= 0 && (px as u32) < screen.width() && (py as u32) < screen.height() {
            let p = screen.get_pixel(px as u32, py as u32);
            format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
        } else {
            "oob".to_string()
        };
        tracing::warn!(
            "Clan Games: slot 1 matched active pixel ({},{})={} (exp #{:02X}{:02X}{:02X}) but no template >= 0.80",
            px,
            py,
            act,
            exp[0],
            exp[1],
            exp[2]
        );
        return Ok(ActiveSlotOutcome::Unknown);
    };

    let twin = match raw_id.as_str() {
        "D-WallWhacker" | "BBD-WallDes" => Some(("D-WallWhacker", "BBD-WallDes")),
        "D-BBreakdown" | "BBD-BuildingDes" => Some(("D-BBreakdown", "BBD-BuildingDes")),
        _ => None,
    };

    let (rx, ry, rw, rh) = roi.active_slot1_rect;
    let cx = rx + (rw as i32) / 2;
    let cy = ry + (rh as i32) / 2;

    let trash_path = Path::new(CG_UI_TEMPLATES_DIR).join("trash_btn.png");
    let trash_bounds = rect_bounds(roi.trash_btn_rect);
    let trash_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };

    let mut popup_open = false;
    let mut trash_hit: Option<xbemod_vision::Match> = None;
    let mut resolved_id = raw_id.clone();

    if let Some((mv_id, bb_id)) = twin {
        if !xbemod_vision::assets::exists(&trash_path) {
            return Ok(ActiveSlotOutcome::Unknown);
        }
        let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
        tap(&*bot.emulator, cx, cy).await?;
        popup_open = true;

        let mut pop_img: Option<xbemod_vision::Image> = None;
        for _ in 0..16 {
            wait_ms(500).await;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, trash_bounds) {
                pop_img = Some(s);
                trash_hit = Some(tm);
                break;
            }
        }
        let Some(pop) = pop_img else {
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
            return Ok(ActiveSlotOutcome::Unknown);
        };

        let desc_bounds = rect_bounds(roi.desc_village_rect);
        let desc_matcher = xbemod_vision::TemplateMatcher {
            scales: vec![1.0],
            min_confidence: 0.75,
            ..Default::default()
        };
        let has_marker = |name: &str| -> bool {
            let p = Path::new(CG_UI_TEMPLATES_DIR).join(name);
            let Ok(t) = xbemod_vision::Template::load(&p) else { return false };
            desc_matcher.find_best_region(&pop, &t, desc_bounds).is_some()
        };
        match (has_marker("multiplayer.png"), has_marker("builder.png")) {
            (true, false) => resolved_id = mv_id.to_string(),
            (false, true) => resolved_id = bb_id.to_string(),
            _ => {
                let _ = tap(&*bot.emulator, cx, cy).await;
                wait_ms(350).await;
                return Ok(ActiveSlotOutcome::Unknown);
            }
        }
    }

    let is_bb = xbemod_common::clan_games::find_cg_challenge(&resolved_id)
        .map(|d| d.category.is_bb())
        .unwrap_or(false);

    if cfg.is_challenge_enabled(&resolved_id) {
        if popup_open {
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
        }
        return Ok(ActiveSlotOutcome::Enabled {
            id: resolved_id,
            is_bb,
        });
    }

    if !cfg.auto_purge {
        if popup_open {
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
        }
        return Ok(ActiveSlotOutcome::DisabledKept {
            id: resolved_id,
            is_bb,
        });
    }

    // Disabled active challenge + auto_purge -> Trash via trash_btn -> ConfirmAttackWindow OK
    if !popup_open {
        if !xbemod_vision::assets::exists(&trash_path) {
            return Ok(ActiveSlotOutcome::DisabledKept {
                id: resolved_id,
                is_bb,
            });
        }
        let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
        tap(&*bot.emulator, cx, cy).await?;
        for _ in 0..16 {
            wait_ms(500).await;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, trash_bounds) {
                trash_hit = Some(tm);
                break;
            }
        }
    }

    let Some(tm) = trash_hit else {
        let _ = tap(&*bot.emulator, cx, cy).await;
        wait_ms(350).await;
        return Ok(ActiveSlotOutcome::DisabledKept {
            id: resolved_id,
            is_bb,
        });
    };

    let (tx, ty) = tm.center();
    tap(&*bot.emulator, tx, ty).await?;

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let mut confirmed = false;
    for _ in 0..9 {
        wait_ms(350).await;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ConfirmAttackWindow {
            let (ox, oy) = roi.confirm_ok_btn;
            tap(&*bot.emulator, ox, oy).await?;
            confirmed = true;
            break;
        }
    }
    if !confirmed {
        return Ok(ActiveSlotOutcome::DisabledKept {
            id: resolved_id,
            is_bb,
        });
    }

    wait_ms(1200).await;
    let after = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let cooldown = is_cooldown_popup_open(&after, roi);
    tracing::info!(
        "Clan Games: trashed disabled active challenge {} (cooldown={})",
        resolved_id,
        cooldown
    );
    Ok(ActiveSlotOutcome::Trashed {
        id: resolved_id,
        cooldown,
    })
}

/// Clear a failed (Out of Time) challenge on slot 1 and return the refreshed board screenshot.
/// Failed challenges clear directly on Trash without a confirmation dialog or cooldown.
pub async fn clear_failed_slot1(
    bot: &mut Bot,
    roi: &ClanGamesRoiConfig,
) -> Result<Option<xbemod_vision::Image>> {
    let trash_path = Path::new(CG_UI_TEMPLATES_DIR).join("trash_btn.png");
    if !xbemod_vision::assets::exists(&trash_path) {
        tracing::warn!("Clan Games: missing {} for failed slot", trash_path.display());
        return Ok(None);
    }
    let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
    let trash_bounds = rect_bounds(roi.trash_btn_rect);
    let trash_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };

    let (rx, ry, rw, rh) = roi.active_slot1_rect;
    let cx = rx + (rw as i32) / 2;
    let cy = ry + (rh as i32) / 2;
    tap(&*bot.emulator, cx, cy).await?;
    wait_ms(900).await;

    let mut trash_hit = None;
    for attempt in 0..10 {
        if attempt > 0 {
            wait_ms(500).await;
        }
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, trash_bounds) {
            trash_hit = Some(tm);
            break;
        }
    }
    let Some(tm) = trash_hit else {
        tracing::warn!("Clan Games: trash_btn not found for failed slot 1");
        let _ = tap(&*bot.emulator, cx, cy).await;
        wait_ms(350).await;
        return Ok(None);
    };

    let (tx, ty) = tm.center();
    tap(&*bot.emulator, tx, ty).await?;

    let analyzer = xbemod_vision::ColorAnalyzer::new();
    for _ in 0..8 {
        wait_ms(500).await;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let st = detect_screen(&analyzer, &s, &bot.screen_cfg);
        if st == ScreenStep::ConfirmAttackWindow {
            let (ox, oy) = roi.confirm_ok_btn;
            tap(&*bot.emulator, ox, oy).await?;
            wait_ms(800).await;
            let refreshed = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            return Ok(Some(refreshed));
        }
        if st == ScreenStep::ClanGamesWindow && !is_slot1_failed(&s, roi) {
            tracing::info!("Clan Games: failed challenge cleared -> continuing on refreshed board");
            return Ok(Some(s));
        }
    }

    tracing::warn!("Clan Games: failed slot did not clear cleanly after Trash");
    Ok(None)
}

/// Read personal score (`score/limit`) from `roi.score_rect` using `coc-cgscore` on a white-only mask
/// (strips the yellow progress bar behind digits once score > 0).
pub fn read_personal_score(
    bot: &Bot,
    img: &xbemod_vision::Image,
    roi: &ClanGamesRoiConfig,
) -> Option<(u32, u32)> {
    let crop = crop_rect(img, roi.score_rect)?;
    let (cw, ch) = crop.dimensions();
    let mut white_crop = image::RgbaImage::from_pixel(cw, ch, image::Rgba([0, 0, 0, 255]));
    for (x, y, p) in crop.enumerate_pixels() {
        let mx = p[0].max(p[1]).max(p[2]);
        let mn = p[0].min(p[1]).min(p[2]);
        if p[0] >= 190 && p[1] >= 190 && p[2] >= 190 && mx - mn <= 55 {
            white_crop.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    if !ensure_font_loaded(&mut ocr, "coc-cgscore") {
        return None;
    }
    let res = ocr.recognize(&white_crop, "coc-cgscore").ok()?;
    dump_unknown_cg_glyphs("coc-cgscore", &res.text, &crop, &white_crop);
    parse_cg_score_pair(&res.text)
}

/// Read remaining event time in minutes from `roi.time_remain_rect` using masked `coc-cgremain`.
pub fn read_event_remaining_minutes(
    bot: &Bot,
    img: &xbemod_vision::Image,
    roi: &ClanGamesRoiConfig,
) -> Option<u32> {
    let crop = crop_rect(img, roi.time_remain_rect)?;
    let masked = white_fill_mask(&crop, 242);
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    if !ensure_font_loaded(&mut ocr, "coc-cgremain") {
        return None;
    }
    let res = ocr.recognize(&masked, "coc-cgremain").ok()?;
    dump_unknown_cg_glyphs("coc-cgremain", &res.text, &crop, &masked);
    parse_cg_remaining_minutes(&res.text)
}

/// List sorted `.png` template paths under `assets/templates/clan_games/challenges/`.
pub fn list_challenge_template_paths() -> Vec<PathBuf> {
    let dir = Path::new(CG_CHALLENGE_TEMPLATES_DIR);
    let Ok(entries) = xbemod_vision::assets::list_files(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("png"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();
    paths
}

/// Scan a board rect for all matching challenge tiles (preserving horizontal/vertical duplicates).
pub struct CachedCgTemplate {
    pub id: String,
    pub stem: String,
    pub is_bb: bool,
    pub is_shared: bool,
    pub is_unknown: bool,
    pub tmpl: xbemod_vision::Template,
}

pub struct CachedCgBundle {
    pub templates: Vec<CachedCgTemplate>,
    pub batch: Option<xbemod_vision::SameSizeTemplateBatch>,
}

pub fn cached_challenge_bundle() -> std::sync::Arc<CachedCgBundle> {
    static CACHE: std::sync::OnceLock<std::sync::Arc<CachedCgBundle>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let paths = list_challenge_template_paths();
        let mut loaded = Vec::with_capacity(paths.len());
        for path in paths {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let id = challenge_id_from_template_stem(stem).to_string();
            let is_shared = twin_pair(&id).is_some();
            let def_opt = xbemod_common::clan_games::find_cg_challenge(&id);
            let is_unknown = def_opt.is_none();
            let is_bb = def_opt.map(|d| d.category.is_bb()).unwrap_or(false);
            if let Ok(tmpl) = xbemod_vision::Template::load(&path) {
                loaded.push(CachedCgTemplate {
                    id,
                    stem: stem.to_string(),
                    is_bb,
                    is_shared,
                    is_unknown,
                    tmpl: tmpl.with_scales(vec![1.0]),
                });
            }
        }
        let refs: Vec<&xbemod_vision::Template> = loaded.iter().map(|c| &c.tmpl).collect();
        let batch = xbemod_vision::SameSizeTemplateBatch::new(&refs, 4);
        tracing::info!(
            "CG template cache initialized: count={} same_size_batch={}",
            loaded.len(),
            batch.is_some()
        );
        std::sync::Arc::new(CachedCgBundle {
            templates: loaded,
            batch,
        })
    }).clone()
}

pub fn cached_challenge_templates() -> std::sync::Arc<CachedCgBundle> {
    cached_challenge_bundle()
}

pub fn cached_challenge_count() -> usize {
    cached_challenge_bundle().templates.len()
}

pub fn scan_region_hits(
    img: &xbemod_vision::Image,
    rect: (i32, i32, u32, u32),
    _png_paths: &[PathBuf],
) -> Vec<BoardHit> {
    let bounds = rect_bounds(rect);
    let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(img, bounds) else {
        return Vec::new();
    };
    let bundle = cached_challenge_bundle();
    if bundle.templates.is_empty() {
        return Vec::new();
    }

    let raw_hits: Vec<(String, String, bool, bool, bool, xbemod_vision::Match)> = if let Some(ref batch) = bundle.batch {
        batch
            .find_all_cached(&cache, 0.80, 0.30)
            .into_iter()
            .filter_map(|(idx, m)| {
                let item = bundle.templates.get(idx)?;
                Some((item.id.clone(), item.stem.clone(), item.is_bb, item.is_shared, item.is_unknown, m))
            })
            .collect()
    } else {
        // Safe parallel fallback if templates have mixed sizes.
        let matcher = xbemod_vision::TemplateMatcher {
            scales: vec![1.0],
            min_confidence: 0.80,
            ..Default::default()
        };
        let num_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 16);
        if num_threads <= 1 || bundle.templates.len() <= 4 {
            let mut out = Vec::new();
            for item in bundle.templates.iter() {
                for m in matcher.find_all_cached(&cache, &item.tmpl) {
                    out.push((item.id.clone(), item.stem.clone(), item.is_bb, item.is_shared, item.is_unknown, m));
                }
            }
            out
        } else {
            let chunk_size = (bundle.templates.len() + num_threads - 1) / num_threads;
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(num_threads);
                for chunk in bundle.templates.chunks(chunk_size) {
                    let cache_ref = &cache;
                    let matcher_ref = &matcher;
                    handles.push(s.spawn(move || {
                        let mut chunk_out = Vec::new();
                        for item in chunk {
                            for m in matcher_ref.find_all_cached(cache_ref, &item.tmpl) {
                                chunk_out.push((item.id.clone(), item.stem.clone(), item.is_bb, item.is_shared, item.is_unknown, m));
                            }
                        }
                        chunk_out
                    }));
                }
                let mut all = Vec::new();
                for h in handles {
                    if let Ok(batch_hits) = h.join() {
                        all.extend(batch_hits);
                    }
                }
                all
            })
        }
    };

    let mut hits: Vec<BoardHit> = Vec::new();
    for (id, stem, is_bb, is_shared, is_unknown, m) in raw_hits {
        let (cx, cy) = m.center();
        if let Some(existing) = hits.iter_mut().find(|h| {
            let (ex, ey) = h.m.center();
            (ex - cx).abs() < 40 && (ey - cy).abs() < 40
        }) {
            if m.confidence > existing.m.confidence {
                existing.id = id;
                existing.stem = stem;
                existing.m = m;
                existing.is_bb = is_bb;
                existing.is_shared = is_shared;
                existing.is_unknown = is_unknown;
            }
        } else {
            hits.push(BoardHit {
                id,
                stem,
                m,
                is_bb,
                is_shared,
                is_unknown,
            });
        }
    }

    hits.sort_by(|a, b| {
        let (ax, ay) = a.m.center();
        let (bx, by) = b.m.center();
        ay.cmp(&by).then_with(|| ax.cmp(&bx))
    });
    hits
}

/// Find `start_btn.png` inside `roi.start_btn_rect`.
pub fn find_start_btn(
    img: &xbemod_vision::Image,
    roi: &ClanGamesRoiConfig,
) -> Option<xbemod_vision::Match> {
    let start_path = Path::new(CG_UI_TEMPLATES_DIR).join("start_btn.png");
    let start_tmpl = xbemod_vision::Template::load(&start_path).ok()?;
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };
    matcher.find_best_region(img, &start_tmpl, rect_bounds(roi.start_btn_rect))
}

/// Scroll the challenge board down to reveal row 3.
pub async fn scroll_to_row3(bot: &mut Bot, roi: &ClanGamesRoiConfig) -> Result<xbemod_vision::Image> {
    let (sx, sy, ex, ey) = roi.board_scroll_drag;
    click_drag(bot, sx, sy, ex, ey, 500).await;
    wait_ms(800).await;
    grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await
}

/// Scroll the challenge board back up to rows 1-2.
pub async fn scroll_back_to_top(bot: &mut Bot, roi: &ClanGamesRoiConfig) -> Result<xbemod_vision::Image> {
    let (sx, sy, ex, ey) = roi.board_scroll_drag;
    click_drag(bot, ex, ey, sx, sy, 500).await;
    wait_ms(800).await;
    grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await
}

fn resolve_popup_village(
    pop: &xbemod_vision::Image,
    sx: i32,
    sy: i32,
    roi: &ClanGamesRoiConfig,
) -> Option<bool> {
    let (ddx, ddy, dw, dh) = roi.start_desc_offset;
    let desc_bounds = rect_bounds((sx + ddx, sy + ddy, dw, dh));
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };
    let check = |name: &str| -> Option<f32> {
        let p = Path::new(CG_UI_TEMPLATES_DIR).join(name);
        let t = xbemod_vision::Template::load(&p).ok()?;
        matcher.find_best_region(pop, &t, desc_bounds).map(|m| m.confidence)
    };
    match (check("multiplayer.png"), check("builder.png")) {
        (Some(_), None) => Some(false),
        (None, Some(_)) => Some(true),
        (Some(mc), Some(bc)) => Some(bc > mc),
        (None, None) => None,
    }
}

/// Probe `hits` (OCR points + resolve shared MV/BB via `multiplayer.png`/`builder.png`),
/// returning only confirmed enabled candidates.
/// If `fast_start_if_single_matches_bb` is `Some(want_bb)` and there is only 1 hit that matches
/// `want_bb` and is enabled, it clicks Start immediately without closing the popup first.
pub async fn probe_candidates(
    bot: &mut Bot,
    hits: &[BoardHit],
    roi: &ClanGamesRoiConfig,
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    fast_start_if_single_matches_bb: Option<bool>,
) -> Result<(Vec<CgTileCandidate>, Option<CgTileCandidate>)> {
    if hits.is_empty() {
        return Ok((Vec::new(), None));
    }

    let mut candidates: Vec<CgTileCandidate> = Vec::new();
    let single = hits.len() == 1;

    for h in hits {
        let (cx, cy) = h.m.center();
        tap(&*bot.emulator, cx, cy).await?;
        wait_ms(900).await;
        let pop = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let Some(sm) = find_start_btn(&pop, roi) else {
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
            continue;
        };
        let (sx, sy) = sm.center();

        let (resolved_id, resolved_bb) = if let Some((mv_id, bb_id)) = twin_pair(&h.id) {
            match resolve_popup_village(&pop, sx, sy, roi) {
                Some(false) => (mv_id.to_string(), false),
                Some(true) => (bb_id.to_string(), true),
                None => {
                    tracing::warn!("Clan Games: shared {} MV/BB marker unknown, skipping", h.id);
                    let _ = tap(&*bot.emulator, cx, cy).await;
                    wait_ms(350).await;
                    continue;
                }
            }
        } else {
            (h.id.clone(), h.is_bb)
        };

        if !cfg.is_challenge_enabled(&resolved_id) {
            tracing::debug!("Clan Games: resolved {} is disabled in settings, skipping", resolved_id);
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
            continue;
        }

        let Some(score) = read_popup_points(bot, &pop, sx, sy, roi) else {
            tracing::warn!("Clan Games: point OCR failed for {}, skipping", resolved_id);
            let _ = tap(&*bot.emulator, cx, cy).await;
            wait_ms(350).await;
            continue;
        };

        let cand = CgTileCandidate {
            id: resolved_id,
            template_stem: h.stem.clone(),
            x: cx,
            y: cy,
            score,
            is_bb: resolved_bb,
        };

        if single && fast_start_if_single_matches_bb == Some(cand.is_bb) {
            tap(&*bot.emulator, sx, sy).await?;
            tracing::info!(
                "Clan Games: started {} ({} pts, is_bb={}) @ ({},{})",
                cand.id,
                cand.score,
                cand.is_bb,
                cand.x,
                cand.y
            );
            return Ok((vec![cand.clone()], Some(cand)));
        }

        candidates.push(cand);
        tap(&*bot.emulator, cx, cy).await?;
        wait_ms(350).await;
    }

    Ok((candidates, None))
}

/// Open and click Start on the highest-scoring candidate from `candidates`.
pub async fn start_best_candidate(
    bot: &mut Bot,
    candidates: &mut [CgTileCandidate],
    roi: &ClanGamesRoiConfig,
) -> Result<Option<CgTileCandidate>> {
    if candidates.is_empty() {
        return Ok(None);
    }
    sort_candidates_by_score_desc(candidates);
    let best = candidates[0].clone();

    tap(&*bot.emulator, best.x, best.y).await?;
    wait_ms(900).await;
    let pop = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let Some(sm) = find_start_btn(&pop, roi) else {
        tracing::warn!("Clan Games: start_btn disappeared for {}", best.id);
        let _ = tap(&*bot.emulator, best.x, best.y).await;
        return Ok(None);
    };
    let (sx, sy) = sm.center();
    tap(&*bot.emulator, sx, sy).await?;
    tracing::info!(
        "Clan Games: started best {} ({} pts, is_bb={}) @ ({},{})",
        best.id,
        best.score,
        best.is_bb,
        best.x,
        best.y
    );
    Ok(Some(best))
}

fn read_popup_points(
    bot: &Bot,
    pop: &xbemod_vision::Image,
    sx: i32,
    sy: i32,
    roi: &ClanGamesRoiConfig,
) -> Option<u32> {
    let (pdx, pdy, pw, ph) = roi.start_point_offset;
    let crop = crop_rect(pop, (sx + pdx, sy + pdy, pw, ph))?;
    let masked = white_fill_mask(&crop, 242);
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    if !ensure_font_loaded(&mut ocr, "coc-cgpoint") {
        return None;
    }
    let res = ocr.recognize(&masked, "coc-cgpoint").ok()?;
    dump_unknown_cg_glyphs("coc-cgpoint", &res.text, &crop, &masked);
    let digits: String = res.text.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

/// State of the bottom-right `Challenge Progress` popup on Home / Builder Base.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChallengeProgressState {
    NotVisible,
    InProgress {
        title_conf: f32,
        title_center: (i32, i32),
        end_conf: f32,
        end_center: (i32, i32),
    },
    Completed {
        new_btn_conf: f32,
        new_btn_center: (i32, i32),
        title_conf: Option<f32>,
    },
}

/// Full inspection result for Vision Tester and polling.
#[derive(Debug, Clone)]
pub struct ChallengeProgressInspect {
    pub state: ChallengeProgressState,
    pub title_best: Option<xbemod_vision::Match>,
    pub end_best: Option<xbemod_vision::Match>,
    pub btn_best: Option<xbemod_vision::Match>,
}

/// Inspect the bottom-right `Challenge Progress` popup on an already captured frame.
/// Keeps raw best scores so Vision Tester can display confidences even below `min_confidence`.
/// `InProgress` requires both `challenge_progress_title.png` and `challenge_progress_end.png`.
pub fn inspect_challenge_progress(
    screen: &xbemod_vision::Image,
    roi: &ClanGamesRoiConfig,
    min_confidence: f32,
) -> ChallengeProgressInspect {
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.0,
        ..Default::default()
    };
    let bounds = rect_bounds(roi.challenge_progress_rect);

    let title_path = Path::new(CG_UI_TEMPLATES_DIR).join("challenge_progress_title.png");
    let end_path = Path::new(CG_UI_TEMPLATES_DIR).join("challenge_progress_end.png");
    let btn_path = Path::new(CG_UI_TEMPLATES_DIR).join("new_challenge_btn.png");

    let title_best = if xbemod_vision::assets::exists(&title_path) {
        xbemod_vision::Template::load(&title_path)
            .ok()
            .and_then(|t| matcher.find_best_region(screen, &t, bounds))
    } else {
        tracing::warn!("Clan Games: missing {}", title_path.display());
        None
    };

    let end_best = if xbemod_vision::assets::exists(&end_path) {
        xbemod_vision::Template::load(&end_path)
            .ok()
            .and_then(|t| matcher.find_best_region(screen, &t, bounds))
    } else {
        tracing::warn!("Clan Games: missing {}", end_path.display());
        None
    };

    let btn_best = if xbemod_vision::assets::exists(&btn_path) {
        xbemod_vision::Template::load(&btn_path)
            .ok()
            .and_then(|t| matcher.find_best_region(screen, &t, bounds))
    } else {
        tracing::warn!("Clan Games: missing {}", btn_path.display());
        None
    };

    let btn_hit = btn_best.as_ref().filter(|m| m.confidence >= min_confidence);
    let title_hit = title_best.as_ref().filter(|m| m.confidence >= min_confidence);
    let end_hit = end_best.as_ref().filter(|m| m.confidence >= min_confidence);

    let state = if let Some(bm) = btn_hit {
        ChallengeProgressState::Completed {
            new_btn_conf: bm.confidence,
            new_btn_center: bm.center(),
            title_conf: title_best.as_ref().map(|m| m.confidence),
        }
    } else if let (Some(tm), Some(em)) = (title_hit, end_hit) {
        ChallengeProgressState::InProgress {
            title_conf: tm.confidence,
            title_center: tm.center(),
            end_conf: em.confidence,
            end_center: em.center(),
        }
    } else {
        ChallengeProgressState::NotVisible
    };

    ChallengeProgressInspect {
        state,
        title_best,
        end_best,
        btn_best,
    }
}

/// Result of [`poll_challenge_progress_detailed`], shared by live bot loop and Vision Tester.
pub struct ChallengeProgressPollResult {
    pub state: ChallengeProgressState,
    pub last_screen: Option<xbemod_vision::Image>,
    pub last_inspect: Option<ChallengeProgressInspect>,
    pub elapsed_ms: u64,
    pub recoveries: u32,
}

/// Poll the bottom-right `Challenge Progress` popup while remaining on `ScreenStep::MainScreen`:
/// - If another popup/screen covers `MainScreen`, waits via `wait_main_screen_kind` (up to 6x)
///   and resets poll/confirm timers before resuming.
/// - Returns `Completed` immediately when `new_challenge_btn.png` is detected.
/// - Once `challenge_progress_title.png` is detected without `new_challenge_btn.png`, keeps polling
///   for `confirm_wait_ms` for `new_challenge_btn.png`. At the end of the confirmation window, only
///   returns `InProgress` if both `title` and `challenge_progress_end.png` still match.
pub async fn poll_challenge_progress_detailed(
    bot: &mut Bot,
    roi: &ClanGamesRoiConfig,
    min_confidence: f32,
    max_wait_ms: u64,
    confirm_wait_ms: u64,
) -> Result<ChallengeProgressPollResult> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let step_ms: u64 = 400;
    let mut started = std::time::Instant::now();
    let max_wait = std::time::Duration::from_millis(max_wait_ms);
    let confirm_wait = std::time::Duration::from_millis(confirm_wait_ms);
    let mut confirm_started: Option<std::time::Instant> = None;
    let mut recover_count: u32 = 0;
    const MAX_RECOVERIES: u32 = 6;
    let mut last_screen: Option<xbemod_vision::Image> = None;
    let mut last_inspect: Option<ChallengeProgressInspect> = None;

    loop {
        if bot.check_abort().is_some() {
            return Ok(ChallengeProgressPollResult {
                state: ChallengeProgressState::NotVisible,
                last_screen,
                last_inspect,
                elapsed_ms: started.elapsed().as_millis() as u64,
                recoveries: recover_count,
            });
        }
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let cur_step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
        if cur_step != ScreenStep::MainScreen {
            if recover_count >= MAX_RECOVERIES {
                tracing::warn!(
                    "Clan Games: Challenge Progress poll stopped after {} recoveries (screen={:?})",
                    recover_count,
                    cur_step
                );
                return Ok(ChallengeProgressPollResult {
                    state: ChallengeProgressState::NotVisible,
                    last_screen: Some(screen),
                    last_inspect,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    recoveries: recover_count,
                });
            }
            recover_count += 1;
            tracing::info!(
                "Clan Games: Challenge Progress poll interrupted (screen={:?}) -> recovering MainScreen ({}/{}) and resuming",
                cur_step,
                recover_count,
                MAX_RECOVERIES
            );
            let rec_start = std::time::Instant::now();
            match crate::screen::wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                std::time::Duration::from_secs(30),
            )
            .await
            {
                Ok(kind) => {
                    let rec_dur = rec_start.elapsed();
                    tracing::info!(
                        "Clan Games: back on MainScreen ({:?}) after {}ms -> resetting timers and resuming Challenge Progress poll",
                        kind,
                        rec_dur.as_millis()
                    );
                    started = std::time::Instant::now();
                    confirm_started = None;
                    continue;
                }
                Err(e) => {
                    tracing::warn!(
                        "Clan Games: Challenge Progress poll stopped; wait_main_screen_kind failed: {}",
                        e
                    );
                    return Ok(ChallengeProgressPollResult {
                        state: ChallengeProgressState::NotVisible,
                        last_screen: Some(screen),
                        last_inspect,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        recoveries: recover_count,
                    });
                }
            }
        }

        let insp = inspect_challenge_progress(&screen, roi, min_confidence);
        if let ChallengeProgressState::Completed { .. } = insp.state {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let state = insp.state;
            tracing::debug!(
                "Clan Games: Challenge Progress settled after {}ms -> {:?}",
                elapsed_ms,
                state
            );
            return Ok(ChallengeProgressPollResult {
                state,
                last_screen: Some(screen),
                last_inspect: Some(insp),
                elapsed_ms,
                recoveries: recover_count,
            });
        }

        let title_hit = insp.title_best.as_ref().filter(|m| m.confidence >= min_confidence);
        let end_hit = insp.end_best.as_ref().filter(|m| m.confidence >= min_confidence);

        if let Some(tm) = title_hit {
            let cs = match confirm_started {
                Some(t) => t,
                None => {
                    let now = std::time::Instant::now();
                    confirm_started = Some(now);
                    tracing::debug!(
                        "Clan Games: Challenge Progress title seen (title={:.3}, end={:?}) -> polling {}ms for New Challenge",
                        tm.confidence,
                        insp.end_best.as_ref().map(|m| m.confidence),
                        confirm_wait_ms
                    );
                    now
                }
            };
            if cs.elapsed() >= confirm_wait {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                if let Some(em) = end_hit {
                    let state = ChallengeProgressState::InProgress {
                        title_conf: tm.confidence,
                        title_center: tm.center(),
                        end_conf: em.confidence,
                        end_center: em.center(),
                    };
                    tracing::debug!(
                        "Clan Games: Challenge Progress confirmed InProgress after {}ms (confirm={}ms) -> {:?}",
                        elapsed_ms,
                        cs.elapsed().as_millis(),
                        state
                    );
                    return Ok(ChallengeProgressPollResult {
                        state,
                        last_screen: Some(screen),
                        last_inspect: Some(insp),
                        elapsed_ms,
                        recoveries: recover_count,
                    });
                } else {
                    tracing::info!(
                        "Clan Games: Challenge Progress title seen without end marker or New Challenge after {}ms confirm (title={:.3}, end={:?}) -> NotVisible",
                        cs.elapsed().as_millis(),
                        tm.confidence,
                        insp.end_best.as_ref().map(|m| m.confidence)
                    );
                    return Ok(ChallengeProgressPollResult {
                        state: ChallengeProgressState::NotVisible,
                        last_screen: Some(screen),
                        last_inspect: Some(insp),
                        elapsed_ms,
                        recoveries: recover_count,
                    });
                }
            }
        } else {
            if confirm_started.take().is_some() {
                tracing::debug!(
                    "Clan Games: Challenge Progress title disappeared during confirm poll (elapsed={}ms)",
                    started.elapsed().as_millis()
                );
            }
            if started.elapsed() >= max_wait {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                return Ok(ChallengeProgressPollResult {
                    state: ChallengeProgressState::NotVisible,
                    last_screen: Some(screen),
                    last_inspect: Some(insp),
                    elapsed_ms,
                    recoveries: recover_count,
                });
            }
        }

        last_screen = Some(screen);
        last_inspect = Some(insp);
        wait_ms(step_ms).await;
    }
}

/// Thin wrapper returning only [`ChallengeProgressState`] for the live bot loop.
pub async fn poll_challenge_progress(
    bot: &mut Bot,
    roi: &ClanGamesRoiConfig,
    min_confidence: f32,
    max_wait_ms: u64,
    confirm_wait_ms: u64,
) -> Result<ChallengeProgressState> {
    poll_challenge_progress_detailed(bot, roi, min_confidence, max_wait_ms, confirm_wait_ms)
        .await
        .map(|r| r.state)
}

/// Tap the green `New Challenge` button on the `Challenge Progress` popup and wait
/// for `ScreenStep::ClanGamesWindow` (skips caravan lookup).
pub async fn open_clan_games_via_new_challenge(
    bot: &mut Bot,
    tap_xy: (i32, i32),
    roi: &ClanGamesRoiConfig,
) -> Result<bool> {
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let (cx, cy) = tap_xy;
    tap(&*bot.emulator, cx, cy).await?;
    wait_ms(600).await;
    let mut waited_ms: u64 = 600;
    for _ in 0..15 {
        if bot.check_abort().is_some() {
            return Ok(false);
        }
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ClanGamesWindow {
            tracing::info!(
                "Clan Games: New Challenge @ ({},{}) opened ClanGamesWindow in {}ms",
                cx,
                cy,
                waited_ms
            );
            // Wait for the window open + completion/score roll-up animation first,
            // then poll until the completed challenge's yellow slot-1 border clears.
            wait_ms(2500).await;
            if bot.check_abort().is_some() {
                return Ok(false);
            }
            let mut cur = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let mut yellow_waited_ms: u64 = 0;
            let yellow_step_ms: u64 = 250;
            let yellow_max_ms: u64 = 5000;
            while is_slot1_active(&cur, roi) && yellow_waited_ms < yellow_max_ms {
                if bot.check_abort().is_some() {
                    return Ok(false);
                }
                wait_ms(yellow_step_ms).await;
                yellow_waited_ms = yellow_waited_ms.saturating_add(yellow_step_ms);
                cur = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            }
            if is_slot1_active(&cur, roi) {
                tracing::warn!(
                    "Clan Games: slot 1 yellow border still active after 2500ms + {}ms poll; waiting 1000ms and continuing",
                    yellow_waited_ms
                );
            } else {
                tracing::info!(
                    "Clan Games: slot 1 yellow border cleared (2500ms + {}ms poll); waiting 1000ms for settle",
                    yellow_waited_ms
                );
            }
            wait_ms(1000).await;
            return Ok(true);
        }
        wait_ms(300).await;
        waited_ms = waited_ms.saturating_add(300);
    }
    tracing::warn!(
        "Clan Games: New Challenge @ ({},{}) did not open ClanGamesWindow within {}ms",
        cx,
        cy,
        waited_ms
    );
    Ok(false)
}

fn fnv1a_rgba(img: &image::RgbaImage) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in img.as_raw() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Dump unknown (`?`) Clan Games OCR crops & tight-cropped white-on-black glyphs to
/// `Logs/cg_crops/unknown_glyphs/<font_name>/`, deduplicated by FNV-1a pixel hash.
fn dump_unknown_cg_glyphs(
    font_name: &str,
    ocr_text: &str,
    raw_crop: &image::RgbaImage,
    masked_crop: &image::RgbaImage,
) {
    if !ocr_text.contains('?') {
        return;
    }
    let dir = xbemod_common::logs_path("cg_crops")
        .join("unknown_glyphs")
        .join(font_name);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }

    let ctx_hash = fnv1a_rgba(masked_crop);
    let raw_path = dir.join(format!("ctx_{:016x}_raw.png", ctx_hash));
    let mask_path = dir.join(format!("ctx_{:016x}_mask.png", ctx_hash));
    let mut saved_ctx = false;
    if !raw_path.exists() {
        let _ = raw_crop.save(&raw_path);
        saved_ctx = true;
    }
    if !mask_path.exists() {
        let _ = masked_crop.save(&mask_path);
        saved_ctx = true;
    }

    let boxes = crate::village::clan_capital::segment_glyph_boxes(masked_crop);
    let chars: Vec<char> = ocr_text.chars().collect();
    let aligned = chars.len() == boxes.len();
    let mut new_glyphs = 0usize;

    for (idx, &(gx, gy, gw, gh)) in boxes.iter().enumerate() {
        if aligned && chars[idx] != '?' {
            continue;
        }
        let g = image::imageops::crop_imm(masked_crop, gx, gy, gw, gh).to_image();
        let gh_hash = fnv1a_rgba(&g);
        let g_path = dir.join(format!("g_{:016x}.png", gh_hash));
        if !g_path.exists() && g.save(&g_path).is_ok() {
            new_glyphs += 1;
        }
    }

    if saved_ctx || new_glyphs > 0 {
        tracing::info!(
            "Clan Games OCR [{}]: unknown '?' in \"{}\" -> saved {} new glyph(s) (aligned={}) to {}",
            font_name,
            ocr_text,
            new_glyphs,
            aligned,
            dir.display()
        );
    }
}
