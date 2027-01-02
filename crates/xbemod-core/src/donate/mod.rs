//! Clan Castle Request & Donate automation (1080x760 MuMu).
//!
//! Designed for fast "always quick" donation without keyword or whitelist/blacklist filtering:
//! - Detects unread red badge on the chat tab (`CoCScreenConfig::chat_new_badge`) when calibrated.
//! - Opens Clan Chat, optionally sends CC Request, then scans Donate buttons.
//! - Finds `donate_window_anchor.png` inside a vertical strip to get the dynamic popup `(wx, wy)`,
//!   resolves relative `donate_troop_offset_rect` / `donate_spell_offset_rect`, clicks configured
//!   troop/siege/spell templates until full (anchor disappears) or re-taps the Donate button to close.

pub mod card;
pub mod request;
pub mod roi;

use self::roi::DonateRoiConfig;
use crate::bot::Bot;
use crate::helpers::click::{tap, tap_rect_center};
use crate::helpers::image_search::{rect_bounds, Rect, RectBounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{
    detect_screen_in_context, dismiss_screen_step, has_new_chat_badge, CoCScreenConfig,
    ScreenContext, ScreenStep,
};
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, Match, Template, TemplateMatcher};

const BUTTONS_DIR: &str = "assets/templates/donate/buttons";
const TROOPS_DIR: &str = "assets/templates/donate/troops";
const SPELLS_DIR: &str = "assets/templates/donate/spells";
const SIEGES_DIR: &str = "assets/templates/donate/sieges";

const MATCH_CONFIDENCE: f32 = 0.85;

fn matcher_with_conf(min_confidence: f32) -> TemplateMatcher {
    TemplateMatcher {
        scales: vec![1.0],
        min_confidence: min_confidence.clamp(0.0, 1.0),
        ..Default::default()
    }
}

#[allow(dead_code)]
fn matcher_exact() -> TemplateMatcher {
    matcher_with_conf(MATCH_CONFIDENCE)
}

fn load_button_template(name: &str) -> Option<Template> {
    let path = Path::new(BUTTONS_DIR).join(format!("{name}.png"));
    if !xbemod_vision::assets::exists(&path) {
        return None;
    }
    match Template::load(&path) {
        Ok(t) => Some(t.with_scales(vec![1.0])),
        Err(e) => {
            tracing::warn!("donate: failed to load template {}: {}", path.display(), e);
            None
        }
    }
}

const MAX_CHAT_SCROLL_PAGES: u8 = 5;

/// Load all `.png` templates from `dirs` in deterministic filename order (no priority filtering).
fn load_all_category_templates(dirs: &[&str]) -> Vec<(String, Vec<Template>)> {
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    for dir in dirs {
        let dir_path = Path::new(dir);
        if !xbemod_vision::assets::is_dir(dir_path) {
            continue;
        }
        let Ok(entries) = xbemod_vision::assets::list_files(dir_path) else {
            continue;
        };
        for p in entries {
            if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("png"))
                == Some(true)
            {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    files.push((stem.to_string(), p));
                }
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (stem, path) in files {
        match Template::load(&path) {
            Ok(t) => out.push((stem, vec![t.with_scales(vec![1.0])])),
            Err(e) => tracing::warn!("donate: failed to load {}: {}", path.display(), e),
        }
    }
    out
}

/// Check whether the unread red badge is visible on the chat tab while on MainScreen.
pub fn check_chat_badge(screen: &Image, cfg: &CoCScreenConfig) -> Option<bool> {
    let analyzer = ColorAnalyzer::new();
    has_new_chat_badge(&analyzer, screen, cfg)
}

const I_UNDERSTAND_MIN_CONF: f32 = 0.92;
const I_UNDERSTAND_NEAR_MISS_FLOOR: f32 = 0.70;

async fn dismiss_i_understand(bot: &mut Bot, roi: &DonateRoiConfig) -> Result<()> {
    let Some(tmpl) = load_button_template("i_understand") else {
        return Ok(());
    };
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let min_conf = bot
        .config
        .advanced
        .template_confidence
        .max(I_UNDERSTAND_MIN_CONF);
    let matcher = matcher_with_conf(I_UNDERSTAND_NEAR_MISS_FLOOR);
    if let Some(m) = matcher.find_best_region(&screen, &tmpl, roi.i_understand_rect) {
        let (cx, cy) = m.center();
        if m.confidence >= min_conf {
            tracing::info!(
                "donate: clicking 'I Understand' at ({}, {}) conf={:.3} (min={:.2})",
                cx,
                cy,
                m.confidence,
                min_conf
            );
            tap(&*bot.emulator, cx, cy).await?;
            crate::control::sleep_control(Duration::from_millis(600)).await?;
        } else {
            tracing::info!(
                "donate: skipping 'I Understand' near-miss at ({}, {}) conf={:.3} < min={:.2}",
                cx,
                cy,
                m.confidence,
                min_conf
            );
        }
    }
    Ok(())
}

/// Ensure the left Clan Chat drawer is open. Returns `true` if ChatDrawer is active.
pub async fn open_clan_chat(bot: &mut Bot) -> Result<bool> {
    let cfg = bot.screen_cfg.clone();
    let roi = bot.donate_roi.clone();
    let analyzer = ColorAnalyzer::new();

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    match detect_screen_in_context(&analyzer, &screen, &cfg, ScreenContext::ClanChat) {
        ScreenStep::ChatDrawer => {
            dismiss_i_understand(bot, &roi).await?;
            return Ok(true);
        }
        ScreenStep::MainScreen => {}
        other => {
            tracing::warn!(
                "donate: not on MainScreen/ChatDrawer ({:?}), aborting open chat",
                other
            );
            return Ok(false);
        }
    }

    tap_rect_center(&*bot.emulator, cfg.chat_tab_open).await?;
    for _ in 0..10 {
        crate::control::sleep_control(Duration::from_millis(300)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen_in_context(&analyzer, &s, &cfg, ScreenContext::ClanChat)
            == ScreenStep::ChatDrawer
        {
            dismiss_i_understand(bot, &roi).await?;
            return Ok(true);
        }
    }

    tracing::warn!("donate: failed to open ChatDrawer after tapping chat tab");
    Ok(false)
}

/// Close Clan Chat drawer (and DonateWindow if still open) back to MainScreen.
pub async fn close_clan_chat(bot: &mut Bot) -> Result<()> {
    let cfg = bot.screen_cfg.clone();
    let analyzer = ColorAnalyzer::new();
    for _ in 0..4 {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen_in_context(&analyzer, &screen, &cfg, ScreenContext::ClanChat);
        match step {
            ScreenStep::MainScreen => return Ok(()),
            ScreenStep::DonateWindow => {
                if !dismiss_screen_step(&*bot.emulator, step, &cfg).await? {
                    tracing::warn!(
                        "close_clan_chat: failed to dismiss DonateWindow -> skipping blind fallback outside tap"
                    );
                }
            }
            ScreenStep::RequestWindow | ScreenStep::ChatDrawer | ScreenStep::GlobalChatDrawer => {
                let _ = dismiss_screen_step(&*bot.emulator, step, &cfg).await?;
            }
            _ => return Ok(()),
        }
        crate::control::sleep_control(Duration::from_millis(350)).await?;
    }
    Ok(())
}

/// Green OK button inside `OkCancelPage` (matches `clan_games::roi::CgRoiConfig::confirm_ok_btn`).
const OK_CANCEL_CONFIRM_OK_BTN: (i32, i32) = (660, 495);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashCcOutcome {
    /// `request_trash.png` clicked, `OkCancelPage` confirmed, returned to `ArmyOverviewWindow`.
    Trashed,
    /// `request_trash.png` not visible in `army_overview_cc_trash_rect` (CC likely empty).
    NotVisible,
    /// Template missing, confirmation popup did not appear, or did not return to `ArmyOverviewWindow`.
    Failed,
}

fn cc_trash_account_key(bot: &Bot) -> u32 {
    bot.active_account_slot().unwrap_or(0)
}

/// Returns whether the active account is flagged to clear CC via ArmyOverview Trash.
pub fn cc_request_need_trash(bot: &Bot) -> bool {
    bot.cc_request_need_trash.contains(&cc_trash_account_key(bot))
}

/// Set or clear the per-account ArmyOverview CC Trash flag.
pub fn set_cc_request_need_trash(bot: &mut Bot, needed: bool) {
    let key = cc_trash_account_key(bot);
    if needed {
        bot.cc_request_need_trash.insert(key);
    } else {
        bot.cc_request_need_trash.remove(&key);
    }
}

/// Inside `ArmyOverviewWindow`, locate `request_trash.png`, tap it, confirm `OkCancelPage` OK,
/// and wait to return to `ArmyOverviewWindow`.
pub async fn try_trash_cc_in_army_overview(bot: &mut Bot) -> Result<TrashCcOutcome> {
    let Some(trash_tmpl) = load_button_template("request_trash") else {
        tracing::warn!(
            "request (ArmyOverview): template {}/request_trash.png missing",
            BUTTONS_DIR
        );
        return Ok(TrashCcOutcome::Failed);
    };

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let bounds = bot.attack_roi.army_overview_cc_trash_rect;
    let m = matcher_with_conf(bot.config.advanced.template_confidence);
    let Some(hit) = m.find_best_region(&screen, &trash_tmpl, bounds) else {
        tracing::info!(
            "request (ArmyOverview): request_trash not visible in {:?} (CC likely empty)",
            bounds
        );
        return Ok(TrashCcOutcome::NotVisible);
    };

    let (tx, ty) = hit.center();
    tracing::info!(
        "request (ArmyOverview): clicking request_trash at ({}, {}) conf={:.2}",
        tx,
        ty,
        hit.confidence
    );
    tap(&*bot.emulator, tx, ty).await?;

    let analyzer = ColorAnalyzer::new();
    let mut confirmed = false;
    for _ in 0..12 {
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if crate::screen::detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::OkCancelPage {
            let (ox, oy) = OK_CANCEL_CONFIRM_OK_BTN;
            tracing::info!("request (ArmyOverview): confirming OkCancelPage OK at ({}, {})", ox, oy);
            tap(&*bot.emulator, ox, oy).await?;
            confirmed = true;
            break;
        }
    }
    if !confirmed {
        tracing::warn!("request (ArmyOverview): OkCancelPage did not appear after tapping request_trash");
        return Ok(TrashCcOutcome::Failed);
    }

    for _ in 0..12 {
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if crate::screen::detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ArmyOverviewWindow {
            tracing::info!("request (ArmyOverview): CC trashed and back on ArmyOverviewWindow");
            return Ok(TrashCcOutcome::Trashed);
        }
    }
    tracing::warn!("request (ArmyOverview): did not return to ArmyOverviewWindow after confirming CC trash");
    Ok(TrashCcOutcome::Failed)
}

/// Reusable helper: locate `request_btn.png` in `search_bounds`, check active/grey, tap, and confirm Send.
pub async fn try_submit_cc_request_in_region(
    bot: &mut Bot,
    search_bounds: crate::helpers::image_search::RectBounds,
    source_label: &str,
) -> Result<bool> {
    try_submit_cc_request_in_region_inner(bot, search_bounds, source_label, false).await
}

async fn try_submit_cc_request_in_region_inner(
    bot: &mut Bot,
    search_bounds: crate::helpers::image_search::RectBounds,
    source_label: &str,
    allow_trash: bool,
) -> Result<bool> {
    let roi = bot.donate_roi.clone();
    let Some(req_tmpl) = load_button_template("request_btn") else {
        tracing::warn!(
            "request ({}): template {}/request_btn.png missing, skipping request",
            source_label,
            BUTTONS_DIR
        );
        return Ok(false);
    };
    let Some(send_tmpl) = load_button_template("send_request_btn") else {
        tracing::warn!(
            "request ({}): template {}/send_request_btn.png missing, skipping request",
            source_label,
            BUTTONS_DIR
        );
        return Ok(false);
    };

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let m = matcher_with_conf(bot.config.advanced.template_confidence);

    let req_opt = m.find_best_region(&screen, &req_tmpl, search_bounds);
    let made_tmpl_opt = load_button_template("request_made");
    let made_opt = made_tmpl_opt
        .as_ref()
        .and_then(|t| m.find_best_region(&screen, t, search_bounds));

    let req_match = match (req_opt, made_opt) {
        (Some(rm), Some(mm)) if mm.confidence >= rm.confidence => {
            tracing::info!(
                "request ({}): Request CC still on cooldown (made_conf={:.2} >= req_conf={:.2})",
                source_label,
                mm.confidence,
                rm.confidence
            );
            return Ok(false);
        }
        (Some(rm), _) => rm,
        (None, Some(mm)) => {
            tracing::info!(
                "request ({}): Request CC still on cooldown / already sent (made_conf={:.2})",
                source_label,
                mm.confidence
            );
            return Ok(false);
        }
        (None, None) => {
            let probe = matcher_with_conf(0.0);
            let req_near = probe
                .find_best_region(&screen, &req_tmpl, search_bounds)
                .map(|h| format!("{:.2}@({},{})", h.confidence, h.center().0, h.center().1))
                .unwrap_or_else(|| "none".to_string());
            let made_near = made_tmpl_opt
                .as_ref()
                .and_then(|t| probe.find_best_region(&screen, t, search_bounds))
                .map(|h| format!("{:.2}@({},{})", h.confidence, h.center().0, h.center().1))
                .unwrap_or_else(|| "none".to_string());
            tracing::info!(
                "request ({}): Request button unavailable (req_near={}, made_near={}, bounds={:?}, min_conf={:.2})",
                source_label,
                req_near,
                made_near,
                search_bounds,
                bot.config.advanced.template_confidence
            );
            return Ok(false);
        }
    };
    if !is_slot_active(&screen, &req_match, &req_tmpl) {
        let ((pl, pc), (tl, tc)) = slot_luma_chroma(&screen, &req_match, &req_tmpl);
        tracing::info!(
            "request ({}): Request button grayed out (CC full), skip (luma={:.0}/{:.0}, chroma={:.1}/{:.1})",
            source_label, pl, tl, pc, tc
        );
        return Ok(false);
    }

    if allow_trash && cc_request_need_trash(bot) {
        tracing::info!("request ({}): cc_request_need_trash flag set -> attempting CC trash first", source_label);
        match try_trash_cc_in_army_overview(bot).await? {
            TrashCcOutcome::Trashed => {
                set_cc_request_need_trash(bot, false);
                crate::control::sleep_control(Duration::from_millis(250)).await?;
            }
            TrashCcOutcome::NotVisible => {
                set_cc_request_need_trash(bot, false);
            }
            TrashCcOutcome::Failed => {
                tracing::warn!("request ({}): CC trash failed/incomplete -> deferring request", source_label);
                return Ok(false);
            }
        }
    }

    let (rx, ry) = req_match.center();
    tracing::info!("request ({}): clicking Request button at ({}, {})", source_label, rx, ry);
    tap(&*bot.emulator, rx, ry).await?;

    for _ in 0..10 {
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(send_match) = m.find_best_region(&s, &send_tmpl, roi.send_request_btn_rect) {
            let (sx, sy) = send_match.center();
            if !bot.config.donate.request_specific_enabled {
                tracing::info!(
                    "request ({}): Send button detected at ({}, {}) conf={:.2} -> direct Send (specific troop disabled)",
                    source_label,
                    sx,
                    sy,
                    send_match.confidence
                );
                crate::helpers::click::tap_rect_center(&*bot.emulator, roi.send_request_click_rect).await?;
                crate::control::sleep_control(Duration::from_millis(600)).await?;
                return Ok(true);
            }
            tracing::info!(
                "request ({}): Send button detected at ({}, {}) conf={:.2} -> running specific request flow",
                source_label,
                sx,
                sy,
                send_match.confidence
            );
            match request::execute_specific_cc_request(bot, false, true).await {
                Ok(request::RequestExecutionOutcome::LegacyDirectSend)
                | Ok(request::RequestExecutionOutcome::AlreadyMatched) => {
                    set_cc_request_need_trash(bot, false);
                    return Ok(true);
                }
                Ok(request::RequestExecutionOutcome::EditedAndSent {
                    filler_added,
                    missing_units,
                    ..
                }) => {
                    set_cc_request_need_trash(bot, false);
                    tracing::info!(
                        "request ({}): edited & sent (filler={:?}, missing={:?})",
                        source_label,
                        filler_added,
                        missing_units
                    );
                    return Ok(true);
                }
                Ok(request::RequestExecutionOutcome::IncompleteEdit {
                    unremoved_units,
                    missing_units,
                    ..
                }) => {
                    set_cc_request_need_trash(bot, true);
                    tracing::warn!(
                        "request ({}): incomplete edit (unremoved={:?}, missing={:?}) -> flagged cc_request_need_trash",
                        source_label,
                        unremoved_units,
                        missing_units
                    );
                    return Ok(false);
                }
                Ok(other) => {
                    tracing::warn!("request ({}): unexpected outcome {:?}", source_label, other);
                    return Ok(false);
                }
                Err(e) => {
                    tracing::warn!("request ({}): specific request flow failed ({:#})", source_label, e);
                    return Ok(false);
                }
            }
        }
    }

    tracing::warn!("request ({}): Send Request popup did not appear", source_label);
    Ok(false)
}

/// Run CC Request inside an already-open ChatDrawer. Returns `true` if a request was sent.
pub async fn run_request_cc_in_open_chat(bot: &mut Bot) -> Result<bool> {
    try_submit_cc_request_in_region(bot, bot.donate_roi.request_btn_search_rect, "chat").await
}

/// Try CC Request from `ArmyOverviewWindow` before attacking whenever request is enabled.
/// Relies directly on the live in-game button state (ready / full-grey / cooldown icon)
/// instead of duplicating CoC's cooldown timer in bot memory.
pub async fn try_request_cc_in_army_overview(bot: &mut Bot) -> Result<bool> {
    if !bot.config.donate.request_enabled {
        return Ok(false);
    }

    let bounds = bot.attack_roi.army_overview_request_btn_search_rect;
    try_submit_cc_request_in_region_inner(bot, bounds, "ArmyOverview", true).await
}

/// Open chat, try requesting CC, then close chat.
pub async fn run_request_cc(bot: &mut Bot) -> Result<bool> {
    if !bot.config.donate.request_enabled {
        return Ok(false);
    }
    if !open_clan_chat(bot).await? {
        return Ok(false);
    }
    let res = run_request_cc_in_open_chat(bot).await;
    let _ = close_clan_chat(bot).await;
    res
}

fn region_luma_chroma(
    img: &Image,
    x0: i32,
    y0: i32,
    w: u32,
    h: u32,
    ignore_transparent: bool,
) -> (f32, f32) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let rx0 = x0.max(0);
    let ry0 = y0.max(0);
    let rx1 = (x0 + w as i32).min(iw);
    let ry1 = (y0 + h as i32).min(ih);
    let mut sum_luma = 0.0f64;
    let mut sum_chroma = 0.0f64;
    let mut count = 0u64;
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            let p = img.get_pixel(x as u32, y as u32).0;
            if ignore_transparent && p[3] < 128 {
                continue;
            }
            let r = p[0] as f64;
            let g = p[1] as f64;
            let b = p[2] as f64;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            sum_luma += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum_chroma += max_c - min_c;
            count += 1;
        }
    }
    if count == 0 {
        return (0.0, 0.0);
    }
    (
        (sum_luma / count as f64) as f32,
        (sum_chroma / count as f64) as f32,
    )
}

/// Return `((patch_luma, patch_chroma), (tmpl_luma, tmpl_chroma))` for an active/grey check.
pub fn slot_luma_chroma(screen: &Image, hit: &Match, tmpl: &Template) -> ((f32, f32), (f32, f32)) {
    let tmpl_lc = region_luma_chroma(
        &tmpl.image,
        0,
        0,
        tmpl.image.width(),
        tmpl.image.height(),
        true,
    );
    let patch_lc = region_luma_chroma(screen, hit.x, hit.y, hit.w, hit.h, false);
    (patch_lc, tmpl_lc)
}

/// Reject greyed-out / dimmed slots/buttons based on chroma.
pub fn is_slot_active(screen: &Image, hit: &Match, tmpl: &Template) -> bool {
    let ((patch_luma, patch_chroma), (tmpl_luma, tmpl_chroma)) =
        slot_luma_chroma(screen, hit, tmpl);
    if patch_luma < tmpl_luma * 0.65 {
        return false;
    }
    if tmpl_chroma >= 10.0 && patch_chroma < (tmpl_chroma * 0.45).max(6.0) {
        return false;
    }
    true
}

#[allow(dead_code)]
fn find_first_category_match<'a>(
    screen: &Image,
    items: &'a [(String, Vec<Template>)],
    scan_bounds: RectBounds,
) -> Option<(&'a str, Match)> {
    let m = matcher_exact();
    for (name, tmpls) in items {
        for tmpl in tmpls {
            let mut hits = m.find_all_region(screen, tmpl, scan_bounds);
            hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
            for hit in hits {
                if is_slot_active(screen, &hit, tmpl) {
                    return Some((name.as_str(), hit));
                }
            }
        }
    }
    None
}

fn rect_is_calibrated(r: Rect) -> bool {
    r.2 > 0 && r.3 > 0
}

/// Convert an offset `(dx, dy, w, h)` relative to `anchor (wx, wy)` into clamped screen `Rect`.
pub fn resolve_relative_rect(anchor: (i32, i32), offset: Rect, sw: i32, sh: i32) -> Option<Rect> {
    if !rect_is_calibrated(offset) {
        return None;
    }
    let x = (anchor.0 + offset.0).clamp(0, sw.saturating_sub(1));
    let y = (anchor.1 + offset.1).clamp(0, sh.saturating_sub(1));
    let max_w = (sw - x).max(0) as u32;
    let max_h = (sh - y).max(0) as u32;
    let w = offset.2.min(max_w);
    let h = offset.3.min(max_h);
    if w == 0 || h == 0 {
        None
    } else {
        Some((x, y, w, h))
    }
}

/// Tight bounding box around the matched anchor so we can verify in <1ms if DonateWindow is still open.
fn anchor_presence_bounds(hit: &Match, sw: i32, sh: i32) -> RectBounds {
    let pad = 12;
    (
        (hit.x - pad).max(0),
        (hit.y - pad).max(0),
        (hit.x + hit.w as i32 + pad).min(sw),
        (hit.y + hit.h as i32 + pad).min(sh),
    )
}

async fn wait_donate_window_anchor(
    bot: &mut Bot,
    roi: &DonateRoiConfig,
    anchor_tmpl: &Template,
) -> Result<Option<(Match, i32, i32)>> {
    let m = matcher_with_conf(bot.config.advanced.template_confidence);
    for _ in 0..8 {
        crate::control::sleep_control(Duration::from_millis(220)).await?;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(hit) = m.find_best_region(&s, anchor_tmpl, roi.donate_window_anchor_rect) {
            return Ok(Some((hit, s.width() as i32, s.height() as i32)));
        }
    }
    Ok(None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DonateCat {
    Troop,
    Siege,
    Spell,
}

/// Cek apakah DonateWindow masih terbuka; jika sudah auto-close mengembalikan `Ok(true)`
/// tanpa tap tombol Donate lagi (mencegah salah klik kartu yang naik dari bawah).
async fn close_donate_window_by_retap(
    bot: &mut Bot,
    cfg: &CoCScreenConfig,
    _roi: &DonateRoiConfig,
    donate_btn_pos: (i32, i32),
    anchor_tmpl: &Template,
    anchor_bounds: RectBounds,
) -> Result<bool> {
    crate::control::sleep_control(Duration::from_millis(250)).await?;
    let m = matcher_with_conf(bot.config.advanced.template_confidence);
    let s_pre = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if m.find_best_region(&s_pre, anchor_tmpl, anchor_bounds).is_none() {
        tracing::debug!("donate: DonateWindow already auto-closed before re-tap");
        return Ok(true);
    }

    tracing::debug!(
        "donate: closing DonateWindow by re-tapping Donate button ({}, {})",
        donate_btn_pos.0,
        donate_btn_pos.1
    );
    tap(&*bot.emulator, donate_btn_pos.0, donate_btn_pos.1).await?;
    crate::control::sleep_control(Duration::from_millis(350)).await?;

    let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if m.find_best_region(&s, anchor_tmpl, anchor_bounds).is_some()
    {
        if rect_is_calibrated(cfg.donate_window_close) {
            tap_rect_center(&*bot.emulator, cfg.donate_window_close).await?;
        } else {
            tracing::warn!(
                "donate: cfg.donate_window_close is not calibrated -> skipping blind fallback outside tap"
            );
        }
        crate::control::sleep_control(Duration::from_millis(300)).await?;
    }
    Ok(false)
}

async fn donate_scan_current_view(
    bot: &mut Bot,
    anchor_tmpl: &Template,
    anchor_bounds: RectBounds,
    items: &[(String, Vec<Template>)],
    scan_rect: Option<Rect>,
    cat: DonateCat,
    plan: &mut card::DonatePlan,
) -> Result<bool> {
    let Some(rect) = scan_rect else {
        return Ok(false);
    };
    if items.is_empty() || !rect_is_calibrated(rect) {
        return Ok(false);
    }
    let is_spell_cat = cat == DonateCat::Spell;
    let bounds = rect_bounds(rect);
    let m = matcher_with_conf(bot.config.advanced.template_confidence);

    loop {
        let cat_ok = match cat {
            DonateCat::Troop => plan.need_troops && plan.troop_max_clicks > 0,
            DonateCat::Siege => plan.need_siege && plan.siege_max_clicks > 0,
            DonateCat::Spell => plan.need_spells && plan.spell_max_clicks > 0,
        };
        if !cat_ok || plan.all_requested_done() {
            break;
        }

        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if m.find_best_region(&s, anchor_tmpl, anchor_bounds).is_none() {
            tracing::debug!("donate: DonateWindow anchor gone (CC full / auto-closed)");
            return Ok(true);
        }

        let Some(cache) = TemplateMatcher::prepare_region_cache(&s, bounds) else {
            break;
        };

        let mut matched: Option<(&str, Match, &Template)> = None;
        'outer: for (name, tmpls) in items {
            if !plan.allows_template(name, is_spell_cat) {
                continue;
            }
            for tmpl in tmpls {
                let mut hits = m.find_all_cached(&cache, tmpl);
                hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
                for hit in hits {
                    if is_slot_active(&s, &hit, tmpl) {
                        matched = Some((name.as_str(), hit, tmpl));
                        break 'outer;
                    }
                }
            }
        }

        let Some((name, hit, tmpl)) = matched else {
            break;
        };
        plan.mark_seen(name);

        let budget = plan.burst_budget(name, is_spell_cat);
        if budget == 0 {
            break;
        }

        let canon_name = card::canonical_donate_stem(name).to_ascii_lowercase();
        let has_exact = plan
            .requested_remaining
            .get(&canon_name)
            .and_then(|v| *v)
            .is_some();

        const CHUNK_TAPS: usize = 3;
        let (cx, cy) = hit.center();
        for burst_idx in 0..budget {
            let need_screen_check = burst_idx > 0 && (!has_exact || burst_idx % CHUNK_TAPS == 0);
            if need_screen_check {
                let s_chk = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if m.find_best_region(&s_chk, anchor_tmpl, anchor_bounds).is_none() {
                    tracing::debug!("donate: DonateWindow anchor gone during burst {}", name);
                    return Ok(true);
                }
                if !is_slot_active(&s_chk, &hit, tmpl) {
                    tracing::debug!("donate: slot {} grayed out after {} clicks", name, burst_idx);
                    break;
                }
            }
            tracing::info!(
                "donate: clicking {} at ({}, {}) conf={:.2} ({}/{})",
                name,
                cx,
                cy,
                hit.confidence,
                burst_idx + 1,
                budget
            );
            crate::control::check_control().await?;
            bot.emulator.tap(cx, cy).await?;
            plan.record_click(name, is_spell_cat);
            let is_last = burst_idx + 1 >= budget;
            if has_exact {
                if !is_last {
                    let delay_ms = if (burst_idx + 1) % CHUNK_TAPS == 0 { 450 } else { 100 };
                    crate::control::sleep_control(Duration::from_millis(delay_ms)).await?;
                }
            } else {
                crate::control::sleep_control(Duration::from_millis(100)).await?;
            }
            if plan.all_requested_done() {
                return Ok(false);
            }
        }
    }

    Ok(false)
}

async fn swipe_category_horizontal(bot: &Bot, rect: Rect) {
    let sx = rect.0 + (rect.2 as i32 * 85) / 100;
    let ex = rect.0 + (rect.2 as i32 * 18) / 100;
    let sy = rect.1 + (rect.3 as i32) / 2;
    let _ = bot.emulator.swipe(sx, sy, ex, sy, 450).await;
}

/// Run CC Donate inside an already-open ChatDrawer. Returns number of requests donated.
pub async fn run_donate_cc_in_open_chat(bot: &mut Bot) -> Result<usize> {
    let cfg = bot.screen_cfg.clone();
    let roi = bot.donate_roi.clone();
    let Some(donate_btn_tmpl) = load_button_template("donate_btn") else {
        tracing::warn!(
            "donate: template {}/donate_btn.png missing, skipping donate",
            BUTTONS_DIR
        );
        return Ok(0);
    };
    let Some(anchor_tmpl) = load_button_template("donate_window_anchor") else {
        tracing::warn!(
            "donate: template {}/donate_window_anchor.png missing, skipping donate",
            BUTTONS_DIR
        );
        return Ok(0);
    };

    if !rect_is_calibrated(cfg.donate_troop_offset_rect)
        && !rect_is_calibrated(cfg.donate_spell_offset_rect)
    {
        tracing::warn!(
            "donate: donate_troop_offset_rect & donate_spell_offset_rect still (0,0,0,0) in screen.rs"
        );
        return Ok(0);
    }

    let troops = load_all_category_templates(&[TROOPS_DIR]);
    let sieges = load_all_category_templates(&[SIEGES_DIR]);
    let spells = load_all_category_templates(&[SPELLS_DIR]);
    if troops.is_empty() && sieges.is_empty() && spells.is_empty() {
        tracing::warn!(
            "donate: no troop/siege/spell templates in assets/templates/donate/"
        );
        return Ok(0);
    }

    let card_tset = card::CardTemplateSet::load();
    let scroll_up_tmpl = load_button_template("scroll_up");
    let scroll_down_tmpl = load_button_template("scroll_down");
    let m = matcher_with_conf(bot.config.advanced.template_confidence);

    // Klik panah scroll_up (!) sampai hilang sebelum scan tombol Donate.
    if let Some(ref up_tmpl) = scroll_up_tmpl {
        for _ in 0..MAX_CHAT_SCROLL_PAGES {
            crate::control::check_control().await?;
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(hit) = m.find_best_region(&s, up_tmpl, roi.chat_scroll_up_rect) {
                let (ux, uy) = hit.center();
                tracing::info!("donate: clicking scroll_up at ({}, {}) conf={:.2}", ux, uy, hit.confidence);
                tap(&*bot.emulator, ux, uy).await?;
                crate::control::sleep_control(Duration::from_millis(450)).await?;
            } else {
                break;
            }
        }
    }

    let mut requests_served = 0usize;
    let analyzer = ColorAnalyzer::new();

    for page in 0..=MAX_CHAT_SCROLL_PAGES {
        let mut min_y = roi.donate_btn_search_rect.1;

        for _ in 0..10 {
            crate::control::check_control().await?;
            let search_bounds = (
                roi.donate_btn_search_rect.0,
                min_y,
                roi.donate_btn_search_rect.2,
                roi.donate_btn_search_rect.3,
            );
            if search_bounds.3 <= search_bounds.1 {
                break;
            }

            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if detect_screen_in_context(&analyzer, &s, &cfg, ScreenContext::ClanChat)
                != ScreenStep::ChatDrawer
            {
                tracing::info!("donate: ChatDrawer closed, stopping scan");
                return Ok(requests_served);
            }

            let prev_min_y = min_y;
            let mut buttons = m.find_all_region(&s, &donate_btn_tmpl, search_bounds);
            buttons.sort_by_key(|b| b.y);
            let mut chosen = None;
            for b in buttons {
                min_y = b.y + b.h as i32 + 12;
                if is_slot_active(&s, &b, &donate_btn_tmpl) {
                    chosen = Some(b);
                    break;
                }
            }
            let Some(btn) = chosen else {
                if min_y > search_bounds.1 {
                    continue;
                }
                break;
            };


            let card_info = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                card::inspect_donate_card(&s, &btn, Some(&ocr), Some(&card_tset), None, "")
            };
            let mut plan = card::DonatePlan::from_card(Some(&card_info));
            tracing::info!(
                "donate: card plan T={:?} S={:?} G={:?} req={:?} (need T={} S={} G={} exact={})",
                card_info.troops,
                card_info.spells,
                card_info.siege,
                card_info
                    .requested
                    .iter()
                    .map(|u| format!("{}:x{:?}", u.name, u.count))
                    .collect::<Vec<_>>(),
                plan.need_troops,
                plan.need_spells,
                plan.need_siege,
                plan.all_requested_known
            );

            if card_info.clipped_top {
                tracing::info!("donate: card at y={} clipped by top header, skipping to avoid wrong donate", btn.center().1);
                continue;
            }
            if !plan.need_troops && !plan.need_spells && !plan.need_siege {
                tracing::info!("donate: all card capacities full, skipping this button");
                continue;
            }

            let (bx, by) = btn.center();
            tracing::info!("donate: clicking Donate button at ({}, {})", bx, by);
            tap(&*bot.emulator, bx, by).await?;

            let Some((anchor_hit, sw, sh)) =
                wait_donate_window_anchor(bot, &roi, &anchor_tmpl).await?
            else {
                tracing::warn!("donate: donate_window_anchor did not appear, moving to next button");
                continue;
            };

            let anchor_pos = (anchor_hit.x, anchor_hit.y);
            let anchor_bounds = anchor_presence_bounds(&anchor_hit, sw, sh);
            let troop_rect = resolve_relative_rect(anchor_pos, cfg.donate_troop_offset_rect, sw, sh);
            let spell_rect = resolve_relative_rect(anchor_pos, cfg.donate_spell_offset_rect, sw, sh);
            tracing::info!(
                "donate: anchor at ({}, {}) conf={:.2} -> troop_rect={:?}, spell_rect={:?}",
                anchor_pos.0,
                anchor_pos.1,
                anchor_hit.confidence,
                troop_rect,
                spell_rect
            );

            let mut window_closed = false;
            // CoC otomatis memajukan semua troop/siege/spell yang diminta ke halaman 0 DonateWindow,
            // dan unit lain di luar request memang tidak boleh di-donate -> cukup scan halaman 0 (0usize).
            let max_hpage = if plan.has_requested_cards { 0usize } else if plan.need_siege { 4usize } else { 2usize };

            for hpage in 0..=max_hpage {
                if plan.need_troops && plan.troop_max_clicks > 0 && !troops.is_empty() {
                    if donate_scan_current_view(
                        bot,
                        &anchor_tmpl,
                        anchor_bounds,
                        &troops,
                        troop_rect,
                        DonateCat::Troop,
                        &mut plan,
                    )
                    .await?
                    {
                        window_closed = true;
                        break;
                    }
                }

                if plan.all_requested_done() {
                    break;
                }

                if plan.need_siege && plan.siege_max_clicks > 0 && !sieges.is_empty() {
                    if donate_scan_current_view(
                        bot,
                        &anchor_tmpl,
                        anchor_bounds,
                        &sieges,
                        troop_rect,
                        DonateCat::Siege,
                        &mut plan,
                    )
                    .await?
                    {
                        window_closed = true;
                        break;
                    }
                }

                if plan.all_requested_done() {
                    break;
                }

                if hpage <= 1 && plan.has_remaining_spell() && !spells.is_empty() {
                    if donate_scan_current_view(
                        bot,
                        &anchor_tmpl,
                        anchor_bounds,
                        &spells,
                        spell_rect,
                        DonateCat::Spell,
                        &mut plan,
                    )
                    .await?
                    {
                        window_closed = true;
                        break;
                    }
                }

                if plan.all_requested_done() {
                    break;
                }

                // Cek cepat apakah window sudah auto-close sebelum swipe ke halaman kanan
                let s_chk = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if m.find_best_region(&s_chk, &anchor_tmpl, anchor_bounds).is_none() {
                    window_closed = true;
                    break;
                }

                if hpage < max_hpage {
                    let mut swiped = false;
                    let want_troop_swipe = plan.has_remaining_troop_or_siege();
                    if want_troop_swipe {
                        if let Some(tr) = troop_rect {
                            swipe_category_horizontal(bot, tr).await;
                            swiped = true;
                        }
                    }
                    if hpage == 0 {
                        let want_spell_swipe = plan.has_remaining_spell();
                        if want_spell_swipe {
                            if let Some(sr) = spell_rect {
                                swipe_category_horizontal(bot, sr).await;
                                swiped = true;
                            }
                        }
                    }
                    if swiped {
                        crate::control::sleep_control(Duration::from_millis(450)).await?;
                    } else {
                        break;
                    }
                }
            }

            let total_clicks = plan.total_clicks;
            if total_clicks > 0 {
                requests_served += 1;
                bot.record_donate_items(total_clicks as u64);
                tracing::info!("donate: sent {} clicks on this request", total_clicks);
            }

            if !window_closed {
                window_closed = close_donate_window_by_retap(
                    bot,
                    &cfg,
                    &roi,
                    (bx, by),
                    &anchor_tmpl,
                    anchor_bounds,
                )
                .await?;
            }

            // Jika window auto-close (request penuh / hilang), kartu di bawah bergeser naik -> scan ulang dari prev_min_y
            if window_closed {
                min_y = prev_min_y;
            }
        }

        if page < MAX_CHAT_SCROLL_PAGES {
            let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(ref down_tmpl) = scroll_down_tmpl {
                if let Some(hit) = m.find_best_region(&s, down_tmpl, roi.chat_scroll_down_rect) {
                    let (dx, dy) = hit.center();
                    tracing::info!("donate: clicking scroll_down at ({}, {}) conf={:.2}", dx, dy, hit.confidence);
                    tap(&*bot.emulator, dx, dy).await?;
                    crate::control::sleep_control(Duration::from_millis(500)).await?;
                    continue;
                }
            }
            break;
        }
    }

    Ok(requests_served)
}

fn resolve_elixir_for_donate(
    bot: &mut Bot,
    screen_opt: Option<&Image>,
) -> Option<u64> {
    if let Some(screen) = screen_opt {
        let analyzer = ColorAnalyzer::new();
        let is_normal = crate::screen::check_main_screen(&analyzer, screen, &bot.screen_cfg)
            == Some(crate::screen::MainKind::Normal);
        if is_normal {
            let vcfg = crate::village::report::VillageConfig::default();
            let read = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                crate::village::report::read_main_elixir_from_image(
                    screen,
                    &ocr,
                    &vcfg,
                    &bot.screen_cfg,
                )
            };
            if let Some(el) = read {
                bot.update_cached_elixir(el);
                return Some(el);
            }
        }
    }
    bot.last_village_report.as_ref().map(|r| r.elixir)
}

/// Open chat, donate all pending requests, then close chat.
pub async fn run_donate_cc(bot: &mut Bot) -> Result<usize> {
    if !bot.config.donate.donate_enabled {
        return Ok(0);
    }
    let min_elixir = bot.config.donate.min_elixir_to_donate;
    if min_elixir > 0 {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(el) = resolve_elixir_for_donate(bot, Some(&screen)) {
            if el < min_elixir {
                tracing::info!(
                    "donate: skipping donate because Elixir ({}) < min_elixir_to_donate ({})",
                    el,
                    min_elixir
                );
                return Ok(0);
            }
        }
    }
    if !open_clan_chat(bot).await? {
        return Ok(0);
    }
    let res = run_donate_cc_in_open_chat(bot).await;
    let _ = close_clan_chat(bot).await;
    res
}

/// Periodic hook called from `Bot::main_loop_iteration`:
/// - Checks red badge on MainScreen (free pixel check) when `donate_enabled`.
/// - If badge is present & Elixir allows -> donate first, then piggyback CC request.
pub async fn maybe_run_chat_routine(bot: &mut Bot) -> Result<()> {
    maybe_run_chat_routine_opts(bot, false).await
}

/// Pre-switch chat hook called right before rotating to the next account:
/// always opens Clan Chat blindly (without requiring a red badge) when `request_enabled`
/// is on, while still handling donations first if the red badge is active and Elixir allows.
pub async fn run_pre_switch_chat_routine(bot: &mut Bot) -> Result<()> {
    maybe_run_chat_routine_opts(bot, true).await
}

async fn maybe_run_chat_routine_opts(bot: &mut Bot, force_request: bool) -> Result<()> {
    if bot.in_chat_routine {
        return Ok(());
    }
    let donate_cfg = bot.config.donate.clone();
    if !donate_cfg.request_enabled && !donate_cfg.donate_enabled {
        return Ok(());
    }
    bot.in_chat_routine = true;
    let res = maybe_run_chat_routine_inner(bot, &donate_cfg, force_request).await;
    bot.in_chat_routine = false;
    res
}

async fn maybe_run_chat_routine_inner(
    bot: &mut Bot,
    donate_cfg: &xbemod_common::config::DonateConfig,
    force_request: bool,
) -> Result<()> {
    let want_blind_request = force_request && donate_cfg.request_enabled;
    if !donate_cfg.donate_enabled && !want_blind_request {
        return Ok(());
    }

    let main_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let main_kind = {
        let analyzer = ColorAnalyzer::new();
        crate::screen::check_main_screen(&analyzer, &main_screen, &bot.screen_cfg)
    };
    if main_kind.is_none() {
        tracing::debug!("donate: skip chat check (screen is not MainScreen Normal/BuilderBase)");
        return Ok(());
    }

    let mut donate_allowed = donate_cfg.donate_enabled;
    if donate_allowed && donate_cfg.min_elixir_to_donate > 0 {
        if let Some(el) = resolve_elixir_for_donate(bot, Some(&main_screen)) {
            if el < donate_cfg.min_elixir_to_donate {
                tracing::info!(
                    "donate: skipping donate because Elixir ({}) < min_elixir_to_donate ({}) [kind={:?}]",
                    el,
                    donate_cfg.min_elixir_to_donate,
                    main_kind
                );
                donate_allowed = false;
            }
        }
    }

    let has_active_badge = if donate_allowed {
        let badge_state = check_chat_badge(&main_screen, &bot.screen_cfg);
        if badge_state != Some(true) {
            false
        } else {
            let badge_cooldown = bot
                .last_donate_empty
                .map(|t| t.elapsed() < Duration::from_secs(60))
                .unwrap_or(false);
            if badge_cooldown {
                tracing::debug!(
                    "donate: red badge active on {:?} but 60s empty-donate cooldown active, skip donate",
                    main_kind
                );
                false
            } else {
                true
            }
        }
    } else {
        false
    };

    if !has_active_badge && !want_blind_request {
        return Ok(());
    }

    if has_active_badge {
        tracing::info!(
            "donate: new chat red badge detected on {:?} -> prioritizing donatecc",
            main_kind
        );
    } else {
        tracing::info!(
            "request (pre-switch): opening Clan Chat blindly (no badge check) on {:?} before switching account",
            main_kind
        );
    }

    if !open_clan_chat(bot).await? {
        return Ok(());
    }

    if has_active_badge {
        let served = run_donate_cc_in_open_chat(bot).await?;
        bot.last_donate = Some(Instant::now());
        bot.last_donate_empty = if served == 0 { Some(Instant::now()) } else { None };
    }
    if donate_cfg.request_enabled {
        let _ = run_request_cc_in_open_chat(bot).await?;
    }

    close_clan_chat(bot).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_relative_rect_clamps_to_screen() {
        let r = resolve_relative_rect((450, 200), (20, 30, 300, 200), 1080, 760).unwrap();
        assert_eq!(r, (470, 230, 300, 200));
        assert!(resolve_relative_rect((450, 200), (0, 0, 0, 0), 1080, 760).is_none());
    }
}
