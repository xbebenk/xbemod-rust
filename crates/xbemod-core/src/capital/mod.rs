//! Clan Capital navigation & raid orchestration (Home Village <-> Capital Map).

pub mod attack;
pub mod roi;
pub mod scenery;

use self::roi::{asset_paths, CapitalRoiConfig};
use crate::bot::Bot;
use crate::helpers::click::{random_center_drag, tap_rect_random};
use crate::helpers::image_search::{rect_bounds, Rect, RectBounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{
    check_main_screen, detect_screen, is_capital_raid_map, is_clan_capital, is_next_raid_capital,
    wait_for_main_kind, wait_main_screen_kind, MainKind, ScreenStep,
};
use crate::village::view::converge_view;
use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, Match, SymbolOcr, Template, TemplateMatcher};

const MAX_AIRSHIP_ATTEMPTS: usize = 3;
const MAX_RETURN_ATTEMPTS: usize = 3;
const MAX_NEXT_RAID_DISMISS: usize = 3;
const NEXT_RAID_CAPITAL_BTN_RECT: Rect = (460, 650, 160, 55);

/// Detection result for the Clan Capital Airship on Home Village.
#[derive(Debug, Clone)]
pub struct AirshipDetection {
    pub target: Option<(i32, i32)>,
    pub confidence: f32,
    pub search_rect: RectBounds,
    pub template_path: &'static str,
    pub template_exists: bool,
    pub template_match: Option<Match>,
}

/// Detect the Airship inside `roi.airship_search_rect` (`(120, 520, 310, 240)`).
pub fn detect_airship(screen: &Image, roi: &CapitalRoiConfig) -> AirshipDetection {
    let bounds = rect_bounds(roi.airship_search_rect);
    let path = Path::new(asset_paths::AIRSHIP);
    let template_exists = xbemod_vision::assets::exists(path);
    let matcher = TemplateMatcher {
        min_confidence: roi.airship_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    let matched = if template_exists {
        Template::load(path)
            .ok()
            .and_then(|tmpl| matcher.find_best_region(screen, &tmpl, bounds))
    } else {
        None
    };

    if let Some(m) = matched {
        let (cx, cy) = m.center();
        AirshipDetection {
            target: Some((cx, cy)),
            confidence: m.confidence,
            search_rect: bounds,
            template_path: asset_paths::AIRSHIP,
            template_exists,
            template_match: Some(m),
        }
    } else {
        AirshipDetection {
            target: None,
            confidence: 0.0,
            search_rect: bounds,
            template_path: asset_paths::AIRSHIP,
            template_exists,
            template_match: None,
        }
    }
}

/// Detection result for `start_raid.png` in `(960, 645, 95, 95)` on Clan Capital Map.
#[derive(Debug, Clone)]
pub struct RaidButtonDetection {
    pub matched: bool,
    pub target: Option<(i32, i32)>,
    pub confidence: f32,
    pub search_rect: RectBounds,
    pub tap_rect: Rect,
    pub template_path: &'static str,
    pub template_exists: bool,
    pub template_match: Option<Match>,
}

/// Raid Weekend status inferred from the bottom-right button `(960, 645, 95, 95)` on Clan Capital Map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapitalRaidState {
    /// `start_raid.png` matched -> Raid Weekend hasn't been started by Leader/Co-leader (bot must NOT tap).
    NeedsStart,
    /// `raid_map.png` matched -> Raid Weekend is active; tapping `(960, 645, 95, 95)` opens `CapitalRaidMap`.
    Ready,
    /// Neither `start_raid.png` nor `raid_map.png` matched.
    Unknown,
}

/// Outcome of attempting to enter `ScreenStep::CapitalRaidMap` from `ScreenStep::ClanCapital`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterRaidOutcome {
    Entered,
    NeedsStart,
    NotReady,
}

fn detect_raid_corner_template(
    screen: &Image,
    roi: &CapitalRoiConfig,
    tmpl_path: &'static str,
) -> RaidButtonDetection {
    let bounds = rect_bounds(roi.start_raid_rect);
    let path = Path::new(tmpl_path);
    let template_exists = xbemod_vision::assets::exists(path);
    let matcher = TemplateMatcher {
        min_confidence: roi.raid_button_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    let matched = if template_exists {
        Template::load(path)
            .ok()
            .and_then(|tmpl| matcher.find_best_region(screen, &tmpl, bounds))
    } else {
        None
    };

    if let Some(m) = matched {
        let (cx, cy) = m.center();
        RaidButtonDetection {
            matched: true,
            target: Some((cx, cy)),
            confidence: m.confidence,
            search_rect: bounds,
            tap_rect: roi.start_raid_rect,
            template_path: tmpl_path,
            template_exists,
            template_match: Some(m),
        }
    } else {
        RaidButtonDetection {
            matched: false,
            target: None,
            confidence: 0.0,
            search_rect: bounds,
            tap_rect: roi.start_raid_rect,
            template_path: tmpl_path,
            template_exists,
            template_match: None,
        }
    }
}

/// Detect `start_raid.png` inside `roi.start_raid_rect` (`(960, 645, 95, 95)`).
pub fn detect_start_raid_button(screen: &Image, roi: &CapitalRoiConfig) -> RaidButtonDetection {
    detect_raid_corner_template(screen, roi, asset_paths::START_RAID)
}

/// Detect `raid_map.png` inside `roi.start_raid_rect` (`(960, 645, 95, 95)`).
pub fn detect_raid_map_button(screen: &Image, roi: &CapitalRoiConfig) -> RaidButtonDetection {
    detect_raid_corner_template(screen, roi, asset_paths::RAID_MAP)
}

/// Inspect `(960, 645, 95, 95)` on Clan Capital Map to check whether Raid is unstarted (`start_raid.png`)
/// or ready to enter Raid Map (`raid_map.png`).
pub fn detect_capital_raid_state(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> (CapitalRaidState, RaidButtonDetection, RaidButtonDetection) {
    let start_det = detect_start_raid_button(screen, roi);
    let raid_det = detect_raid_map_button(screen, roi);
    let state = match (start_det.matched, raid_det.matched) {
        (true, false) => CapitalRaidState::NeedsStart,
        (false, true) => CapitalRaidState::Ready,
        (true, true) => {
            if raid_det.confidence > start_det.confidence {
                CapitalRaidState::Ready
            } else {
                CapitalRaidState::NeedsStart
            }
        }
        (false, false) => CapitalRaidState::Unknown,
    };
    (state, start_det, raid_det)
}

/// Tap randomly inside `roi.start_raid_rect` (`(960, 645, 95, 95)`) to open Raid Map.
pub async fn tap_raid_button(bot: &Bot, roi: &CapitalRoiConfig) -> Result<()> {
    tracing::info!("Capital: tap random Raid Map rect {:?}", roi.start_raid_rect);
    tap_rect_random(&*bot.emulator, roi.start_raid_rect).await?;
    Ok(())
}

/// Detect `return_to_capital.png` inside `(25, 640, 94, 95)` on Capital Raid Map.
pub fn detect_return_to_capital(screen: &Image, roi: &CapitalRoiConfig) -> Option<Match> {
    let bounds = rect_bounds(roi.return_to_capital_search_rect);
    let path = Path::new(asset_paths::RETURN_TO_CAPITAL);
    if !xbemod_vision::assets::exists(path) {
        return None;
    }
    let matcher = TemplateMatcher {
        min_confidence: roi.button_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };
    Template::load(path)
        .ok()
        .and_then(|tmpl| matcher.find_best_region(screen, &tmpl, bounds))
}

/// Poll every ~250ms until `ScreenStep::CapitalRaidMap` is detected, or return `Ok(None)` on timeout.
pub async fn wait_for_capital_raid_map(bot: &mut Bot, timeout: Duration) -> Result<Option<Image>> {
    let analyzer = ColorAnalyzer::new();
    let deadline = Instant::now() + timeout;

    loop {
        crate::control::check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        crate::control::check_control().await?;

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_capital_raid_map(&analyzer, &img, &bot.screen_cfg)
        {
            return Ok(Some(img));
        }

        if Instant::now() >= deadline {
            return Ok(None);
        }

        crate::control::sleep_control(Duration::from_millis(250)).await?;
    }
}

/// From `ClanCapital`, safely enter `CapitalRaidMap` ONLY when `raid_map.png` is present.
///
/// If `start_raid.png` is detected, Raid Weekend has not been started by a Leader/Co-leader;
/// returns `EnterRaidOutcome::NeedsStart` without tapping.
pub async fn enter_raid_map(bot: &mut Bot, timeout: Duration) -> Result<EnterRaidOutcome> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();
    let mut dismissed_next_raid = 0usize;
    let screen = loop {
        crate::control::check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_capital_raid_map(&analyzer, &img, &bot.screen_cfg)
        {
            return Ok(EnterRaidOutcome::Entered);
        }

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_next_raid_capital(&analyzer, &img, &bot.screen_cfg)
            && dismissed_next_raid < MAX_NEXT_RAID_DISMISS
        {
            dismissed_next_raid += 1;
            tracing::info!(
                "Capital: NextRaidCapital covering Capital Map ({}/{}) -> tapping dismiss {:?} & rescanning Raid button",
                dismissed_next_raid,
                MAX_NEXT_RAID_DISMISS,
                NEXT_RAID_CAPITAL_BTN_RECT
            );
            tap_rect_random(&*bot.emulator, NEXT_RAID_CAPITAL_BTN_RECT).await?;
            crate::control::sleep_control(Duration::from_millis(800)).await?;
            continue;
        }

        let on_capital = !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_clan_capital(&analyzer, &img, &bot.screen_cfg);
        if on_capital {
            break img;
        }

        if dismissed_next_raid > 0 && dismissed_next_raid < MAX_NEXT_RAID_DISMISS + 2 {
            // Give the map a brief moment to settle after dismissing NextRaidCapital.
            dismissed_next_raid += 1;
            crate::control::sleep_control(Duration::from_millis(400)).await?;
            continue;
        }

        tracing::warn!("Capital: enter_raid_map called outside ClanCapital");
        return Ok(EnterRaidOutcome::NotReady);
    };

    let (state, start_det, raid_det) = detect_capital_raid_state(&screen, &roi);
    match state {
        CapitalRaidState::NeedsStart => {
            tracing::info!(
                "Capital: start_raid.png detected (conf={:.2}) — Raid Weekend not started by Leader/Co-leader; skipping without click",
                start_det.confidence
            );
            Ok(EnterRaidOutcome::NeedsStart)
        }
        CapitalRaidState::Unknown => {
            tracing::warn!("Capital: Raid Map / Start Raid button not detected in {:?}", roi.start_raid_rect);
            Ok(EnterRaidOutcome::NotReady)
        }
        CapitalRaidState::Ready => {
            tracing::info!(
                "Capital: raid_map.png detected (conf={:.2}) -> tapping random {:?} to enter CapitalRaidMap",
                raid_det.confidence,
                roi.start_raid_rect
            );
            tap_raid_button(bot, &roi).await?;
            crate::control::sleep_control(Duration::from_millis(1200)).await?;
            if wait_for_capital_raid_map(bot, timeout).await?.is_some() {
                tracing::info!("Capital: entered ScreenStep::CapitalRaidMap");
                Ok(EnterRaidOutcome::Entered)
            } else {
                tracing::warn!("Capital: timeout waiting for ScreenStep::CapitalRaidMap");
                Ok(EnterRaidOutcome::NotReady)
            }
        }
    }
}

/// Return from `CapitalRaidMap` back to `ClanCapital` via `return_to_capital.png` in `(25, 640, 94, 95)`.
pub async fn return_from_raid_map_to_capital(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();

    for attempt in 1..=MAX_RETURN_ATTEMPTS {
        crate::control::check_control().await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
            && is_clan_capital(&analyzer, &screen, &bot.screen_cfg)
        {
            return Ok(true);
        }

        let on_raid_map = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
            && is_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);

        if let Some(m) = detect_return_to_capital(&screen, &roi) {
            let (cx, cy) = m.center();
            tracing::info!(
                "Capital: return_to_capital.png found at ({},{}) conf={:.2} -> tapping",
                cx,
                cy,
                m.confidence
            );
            tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        } else if on_raid_map {
            tracing::info!(
                "Capital: return_to_capital.png missed on CapitalRaidMap, using fallback rect {:?}",
                roi.return_home_fallback_rect
            );
            tap_rect_random(&*bot.emulator, roi.return_home_fallback_rect).await?;
        } else {
            tracing::warn!(
                "Capital: RaidMap->Capital attempt {}/{} not on CapitalRaidMap",
                attempt,
                MAX_RETURN_ATTEMPTS
            );
        }

        crate::control::sleep_control(Duration::from_millis(1200)).await?;
        if wait_for_clan_capital(bot, timeout.min(Duration::from_secs(8)))
            .await?
            .is_some()
        {
            tracing::info!(
                "Capital: returned to ClanCapital (attempt {}/{})",
                attempt,
                MAX_RETURN_ATTEMPTS
            );
            return Ok(true);
        }
    }

    Ok(false)
}

/// Detect `return_home.png` on the bottom-left of Clan Capital Map.
pub fn detect_capital_return_home(screen: &Image, roi: &CapitalRoiConfig) -> Option<Match> {
    let bounds = rect_bounds(roi.return_home_search_rect);
    let path = Path::new(asset_paths::RETURN_HOME);
    if !xbemod_vision::assets::exists(path) {
        return None;
    }
    let matcher = TemplateMatcher {
        min_confidence: roi.button_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };
    Template::load(path)
        .ok()
        .and_then(|tmpl| matcher.find_best_region(screen, &tmpl, bounds))
}

/// Pan Home Village camera toward bottom-left (swipe from center upward) so Airship clears event buttons.
pub async fn pan_camera_for_airship(
    bot: &Bot,
    sw: u32,
    sh: u32,
    roi: &CapitalRoiConfig,
) -> Result<()> {
    crate::control::check_control().await?;
    tracing::info!(
        "Capital: panning camera bottom-left (swipe mid->top dx={}, dy={})",
        roi.camera_pan_dx,
        roi.camera_pan_dy
    );
    random_center_drag(&*bot.emulator, roi.camera_pan_dx, roi.camera_pan_dy, sw, sh).await;
    crate::control::sleep_control(Duration::from_millis(500)).await?;
    Ok(())
}

/// Poll every ~250ms until `ScreenStep::ClanCapital` is detected, or return `Ok(None)` on timeout.
pub async fn wait_for_clan_capital(bot: &mut Bot, timeout: Duration) -> Result<Option<Image>> {
    let analyzer = ColorAnalyzer::new();
    let deadline = Instant::now() + timeout;
    let mut dismissed_next_raid = 0usize;

    loop {
        crate::control::check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        crate::control::check_control().await?;

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_clan_capital(&analyzer, &img, &bot.screen_cfg)
        {
            return Ok(Some(img));
        }

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg)
            && is_next_raid_capital(&analyzer, &img, &bot.screen_cfg)
            && dismissed_next_raid < MAX_NEXT_RAID_DISMISS
        {
            dismissed_next_raid += 1;
            tracing::info!(
                "Capital: NextRaidCapital detected while waiting for ClanCapital ({}/{}) -> tapping dismiss {:?}",
                dismissed_next_raid,
                MAX_NEXT_RAID_DISMISS,
                NEXT_RAID_CAPITAL_BTN_RECT
            );
            tap_rect_random(&*bot.emulator, NEXT_RAID_CAPITAL_BTN_RECT).await?;
            crate::control::sleep_control(Duration::from_millis(800)).await?;
            continue;
        }

        if Instant::now() >= deadline {
            return Ok(None);
        }

        crate::control::sleep_control(Duration::from_millis(250)).await?;
    }
}

/// Poll until either `ClanCapital` or `CapitalRaidMap` is reached, dismissing `NextRaidCapital` if shown.
/// Returns `Ok(Some((img, is_raid_map)))` on success.
async fn wait_for_capital_entry(bot: &mut Bot, timeout: Duration) -> Result<Option<(Image, bool)>> {
    let analyzer = ColorAnalyzer::new();
    let deadline = Instant::now() + timeout;
    let mut dismissed_next_raid = 0usize;

    loop {
        crate::control::check_control().await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        crate::control::check_control().await?;

        if !crate::screen::is_main_screen(&analyzer, &img, &bot.screen_cfg) {
            if is_clan_capital(&analyzer, &img, &bot.screen_cfg) {
                return Ok(Some((img, false)));
            }
            if is_capital_raid_map(&analyzer, &img, &bot.screen_cfg) {
                return Ok(Some((img, true)));
            }
            if is_next_raid_capital(&analyzer, &img, &bot.screen_cfg)
                && dismissed_next_raid < MAX_NEXT_RAID_DISMISS
            {
                dismissed_next_raid += 1;
                tracing::info!(
                    "Capital: NextRaidCapital detected while entering Capital ({}/{}) -> tapping dismiss {:?}",
                    dismissed_next_raid,
                    MAX_NEXT_RAID_DISMISS,
                    NEXT_RAID_CAPITAL_BTN_RECT
                );
                tap_rect_random(&*bot.emulator, NEXT_RAID_CAPITAL_BTN_RECT).await?;
                crate::control::sleep_control(Duration::from_millis(800)).await?;
                continue;
            }
        }

        if Instant::now() >= deadline {
            return Ok(None);
        }

        crate::control::sleep_control(Duration::from_millis(250)).await?;
    }
}

/// Switch from Normal Home Village (`MainKind::Normal`) to the Clan Capital Map (`ScreenStep::ClanCapital`).
///
/// Steps:
/// 1. Verify current state (returns `Ok(true)` immediately if already on `ClanCapital`).
/// 2. Ensure `MainKind::Normal`, then run `converge_view` (zoom-out + center).
/// 3. Pan camera downward (swipe center -> top) so the Airship clears bottom-left event buttons.
/// 4. Detect `airship.png` in `(120, 520, 310, 240)`, tap it, wait 2s, and poll `ClanCapital`.
pub async fn switch_to_capital_map(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();
    let initial = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;

    if !crate::screen::is_main_screen(&analyzer, &initial, &bot.screen_cfg)
        && (is_clan_capital(&analyzer, &initial, &bot.screen_cfg)
            || is_capital_raid_map(&analyzer, &initial, &bot.screen_cfg))
    {
        return Ok(true);
    }

    let kind = match check_main_screen(&analyzer, &initial, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                timeout,
            )
            .await?
        }
    };

    if kind != MainKind::Normal {
        tracing::warn!(
            "switch_to_capital_map: expected MainKind::Normal, read {:?}; aborting switch",
            kind
        );
        return Ok(false);
    }

    tracing::info!("Capital: converge_view before panning camera to Airship...");
    let _ = converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
    bot.needs_converge = false;

    for attempt in 1..=MAX_AIRSHIP_ATTEMPTS {
        crate::control::check_control().await?;
        let pre = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if !crate::screen::is_main_screen(&analyzer, &pre, &bot.screen_cfg)
            && (is_clan_capital(&analyzer, &pre, &bot.screen_cfg)
                || is_capital_raid_map(&analyzer, &pre, &bot.screen_cfg))
        {
            return Ok(true);
        }

        if attempt > 1 {
            let _ = converge_view(bot, 4, 30, 0.9, 1.2, false).await?;
        }

        pan_camera_for_airship(bot, pre.width(), pre.height(), &roi).await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let det = detect_airship(&screen, &roi);

        let Some(m) = det.template_match else {
            tracing::warn!(
                "Capital: airship.png not found in {:?} (attempt {}/{}, tmpl_exists={})",
                roi.airship_search_rect,
                attempt,
                MAX_AIRSHIP_ATTEMPTS,
                det.template_exists
            );
            continue;
        };

        let (cx, cy) = m.center();
        tracing::info!(
            "Capital: Airship found at ({},{}) conf={:.2} -> tapping & waiting for ClanCapital",
            cx,
            cy,
            m.confidence
        );
        tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;

        crate::control::sleep_control(Duration::from_millis(roi.airship_initial_wait_ms)).await?;
        if let Some((_, is_raid_map)) =
            wait_for_capital_entry(bot, Duration::from_millis(roi.airship_poll_timeout_ms)).await?
        {
            tracing::info!(
                "Capital: entered {} (attempt {}/{})",
                if is_raid_map { "CapitalRaidMap" } else { "Clan Capital Map" },
                attempt,
                MAX_AIRSHIP_ATTEMPTS
            );
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }

        let after = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen(&analyzer, &after, &bot.screen_cfg);
        if step == ScreenStep::CapitalRaidMap || step == ScreenStep::ClanCapital {
            tracing::info!(
                "Capital: entered {:?} after Airship tap (attempt {}/{})",
                step,
                attempt,
                MAX_AIRSHIP_ATTEMPTS
            );
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }
        tracing::warn!(
            "Capital: not in ClanCapital yet after Airship tap (attempt {}/{}, step={:?})",
            attempt,
            MAX_AIRSHIP_ATTEMPTS,
            step
        );
        if step == ScreenStep::Loading {
            if wait_for_capital_entry(bot, Duration::from_secs(6))
                .await?
                .is_some()
            {
                bot.needs_converge = true;
                bot.village_diamond = None;
                return Ok(true);
            }
        }
    }

    tracing::warn!(
        "Capital: failed to enter Clan Capital Map after {} attempts",
        MAX_AIRSHIP_ATTEMPTS
    );
    Ok(false)
}

/// Switch from Clan Capital Map (`ScreenStep::ClanCapital`) back to Normal Home Village (`MainKind::Normal`).
pub async fn switch_to_normal_village(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();

    for attempt in 1..=MAX_RETURN_ATTEMPTS {
        crate::control::check_control().await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if check_main_screen(&analyzer, &screen, &bot.screen_cfg) == Some(MainKind::Normal) {
            return Ok(true);
        }

        let on_capital = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
            && is_clan_capital(&analyzer, &screen, &bot.screen_cfg);

        if let Some(m) = detect_capital_return_home(&screen, &roi) {
            let (cx, cy) = m.center();
            tracing::info!(
                "Capital: return_home.png found at ({},{}) conf={:.2} -> tapping",
                cx,
                cy,
                m.confidence
            );
            tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        } else if on_capital {
            tracing::info!(
                "Capital: return_home.png did not match, using fallback rect {:?}",
                roi.return_home_fallback_rect
            );
            tap_rect_random(&*bot.emulator, roi.return_home_fallback_rect).await?;
        } else {
            let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
            tracing::warn!(
                "Capital->Normal attempt {}/{}: screen is not ClanCapital (step={:?})",
                attempt,
                MAX_RETURN_ATTEMPTS,
                step
            );
        }

        crate::control::sleep_control(Duration::from_millis(1500)).await?;
        let outcome = wait_for_main_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            MainKind::Normal,
            timeout.min(Duration::from_secs(8)),
        )
        .await?;

        if outcome.matched_image.is_some() {
            tracing::info!(
                "Capital: returned to MainKind::Normal (attempt {}/{})",
                attempt,
                MAX_RETURN_ATTEMPTS
            );
            bot.needs_converge = true;
bot.force_zoomout_on_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }
    }

    tracing::warn!(
        "Capital: failed to return to MainKind::Normal after {} attempts",
        MAX_RETURN_ATTEMPTS
    );
    Ok(false)
}

/// Candidate district detected via `percent.png` on `CapitalRaidMap` + destruction `%` OCR.
#[derive(Debug, Clone)]
pub struct CapitalDistrictCandidate {
    pub percent_match: Match,
    pub cx: i32,
    pub cy: i32,
    pub ocr_rect: (i32, i32, u32, u32),
    pub white_ocr_text: String,
    pub raw_ocr_text: String,
    pub ocr_confidence: f32,
    pub destruction_pct: Option<u8>,
    pub attackable: bool,
}

/// Detect all `percent.png` markers inside `roi.raid_percent_roi` (`(160, 160, 700, 520)`),
/// preserving horizontally aligned districts via 2D NMS and sorting by `y` descending (bottom-first).
pub fn detect_raid_percent_hits(screen: &Image, roi: &CapitalRoiConfig) -> Vec<Match> {
    let path = Path::new(asset_paths::PERCENT);
    if !xbemod_vision::assets::exists(path) {
        return Vec::new();
    }
    let Ok(tmpl) = Template::load(path) else {
        return Vec::new();
    };
    let bounds = rect_bounds(roi.raid_percent_roi);
    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, bounds) else {
        return Vec::new();
    };
    let matcher = TemplateMatcher {
        min_confidence: roi.percent_min_confidence,
        ..Default::default()
    };
    let mut hits = matcher.find_all_region_cached_nms(&cache, &tmpl);
    hits.sort_by(|a, b| {
        b.center()
            .1
            .cmp(&a.center().1)
            .then_with(|| b.center().0.cmp(&a.center().0))
    });
    hits
}

/// Isolate crisp white percentage text onto a black background for `coc-capital`.
pub fn isolate_capital_white_text(img: &ImageBuf) -> ImageBuf {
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

/// Extract tight-cropped glyph images (`maxRGB >= 230` vertical projection, trimmed vertically)
/// matching `SymbolOcr::recognize` segmentation so they can be saved directly into `assets/ocr_symbols/coc-capital/`.
pub fn extract_tight_glyph_crops(white_img: &ImageBuf) -> Vec<ImageBuf> {
    let (w, h) = white_img.dimensions();
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let is_fg = |x: u32, y: u32| -> bool {
        let p = white_img.get_pixel(x, y);
        p[0].max(p[1]).max(p[2]) >= 230
    };

    let mut segments: Vec<(u32, u32)> = Vec::new();
    let mut in_char = false;
    let mut start_x = 0u32;
    for x in 0..=w {
        let has_col = x < w && (0..h).any(|y| is_fg(x, y));
        if has_col && !in_char {
            in_char = true;
            start_x = x;
        } else if !has_col && in_char {
            in_char = false;
            if x > start_x {
                segments.push((start_x, x - 1));
            }
        }
    }

    let mut out = Vec::with_capacity(segments.len());
    for (x0, x1) in segments {
        let mut min_y = h;
        let mut max_y = 0u32;
        for y in 0..h {
            if (x0..=x1).any(|x| is_fg(x, y)) {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        if min_y <= max_y {
            let gw = x1 - x0 + 1;
            let gh = max_y - min_y + 1;
            out.push(image::imageops::crop_imm(white_img, x0, min_y, gw, gh).to_image());
        }
    }
    out
}

/// Parse OCR text into a valid district destruction percentage (`0..=100`).
/// Handles occluded `100%` readings like `"?00"` or `"00"` as `Some(100)` so a destroyed
/// district is never mistaken for `0%`. Rejects other strings containing `'?'`.
pub fn parse_destruction_pct(raw: &str) -> Option<u8> {
    let trimmed = raw.trim().trim_end_matches('%').trim();
    if trimmed.is_empty() {
        return None;
    }
    // Truncated/occluded "100" where leading '1' is hidden or read as '?'
    if trimmed == "00" || (trimmed.len() >= 3 && trimmed.ends_with("00") && trimmed.chars().all(|c| c == '0' || c == '?' || c == '1')) {
        return Some(100);
    }
    if trimmed.contains('?') {
        return None;
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    if digits == "00" {
        return Some(100);
    }
    let val = digits.parse::<u16>().ok()?;
    if val <= 100 {
        Some(val as u8)
    } else {
        None
    }
}

/// Scan `CapitalRaidMap` for `percent.png` markers (sorted `y` descending) and read each district's
/// destruction percentage (`< 100` => `attackable`) using `roi.percent_ocr_font` (`coc-ms`).
pub fn scan_raid_districts(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &CapitalRoiConfig,
    dump_dir: Option<&Path>,
) -> Vec<CapitalDistrictCandidate> {
    let hits = detect_raid_percent_hits(screen, roi);
    let (iw, ih) = screen.dimensions();
    let active_font = if ocr.fonts.contains_key(&roi.percent_ocr_font) {
        Some(roi.percent_ocr_font.as_str())
    } else if ocr.fonts.contains_key("coc-ms") {
        Some("coc-ms")
    } else {
        None
    };
    let (dx, dy, ow, oh) = roi.percent_ocr_offset;

    hits.into_iter()
        .enumerate()
        .map(|(_idx, m)| {
            let (cx, cy) = m.center();
            let rx = cx + dx;
            let ry = cy + dy;
            let x0 = rx.max(0).min(iw as i32) as u32;
            let y0 = ry.max(0).min(ih as i32) as u32;
            let x1 = (rx + ow as i32).max(0).min(iw as i32) as u32;
            let y1 = (ry + oh as i32).max(0).min(ih as i32) as u32;
            let cw = x1.saturating_sub(x0);
            let ch = y1.saturating_sub(y0);

            let mut white_ocr_text = String::new();
            let mut raw_ocr_text = String::new();
            let mut ocr_confidence = 0.0f32;
            let mut destruction_pct = None;

            if cw > 0 && ch > 0 {
                let raw_crop = image::imageops::crop_imm(screen, x0, y0, cw, ch).to_image();
                let white_crop = isolate_capital_white_text(&raw_crop);
                let _ = dump_dir;

                if let Some(font_name) = active_font {
                    if let Ok(res) = ocr.recognize(&white_crop, font_name) {
                        white_ocr_text = res.text.trim().to_string();
                        ocr_confidence = res.confidence;
                        destruction_pct = parse_destruction_pct(&white_ocr_text);
                    }
                    if let Ok(res_raw) = ocr.recognize(&raw_crop, font_name) {
                        raw_ocr_text = res_raw.text.trim().to_string();
                        if destruction_pct.is_none() {
                            if let Some(p) = parse_destruction_pct(&raw_ocr_text) {
                                destruction_pct = Some(p);
                                ocr_confidence = res_raw.confidence;
                            }
                        }
                    }
                }
            }

            let attackable = matches!(destruction_pct, Some(p) if p < 100);
            CapitalDistrictCandidate {
                percent_match: m,
                cx,
                cy,
                ocr_rect: (x0 as i32, y0 as i32, cw, ch),
                white_ocr_text,
                raw_ocr_text,
                ocr_confidence,
                destruction_pct,
                attackable,
            }
        })
        .collect()
}

/// Result of reading remaining Capital Raid attacks at `(985, 603, 20, 24)`.
#[derive(Debug, Clone)]
pub struct RemainAttackOcr {
    pub remaining: Option<u8>,
    pub white_text: String,
    pub raw_text: String,
    pub confidence: f32,
    pub font_used: String,
}

/// Ensure `"coc-capital"`, `"coc-ms"`, and `"coc-Builders"` fonts are loaded on `bot.auto_upgrade_ocr`.
pub fn ensure_capital_ocr_fonts(bot: &Bot) {
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    for font_name in ["coc-capital", "coc-ms", "coc-Builders", CAPITAL_BUILDER_MENU_OCR_FONT] {
        if !ocr.fonts.contains_key(font_name) {
            let dir = Path::new("assets").join("ocr_symbols").join(font_name);
            if xbemod_vision::assets::is_dir(&dir) {
                if let Err(e) = ocr.load_font(font_name, &dir) {
                    tracing::warn!("Capital: failed to load OCR font {}: {}", font_name, e);
                }
            }
        }
    }
}

/// Parse remaining attack count (`0..=99`) from OCR output.
pub fn parse_remain_attacks(raw: &str) -> Option<u8> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let val = digits.parse::<u16>().ok()?;
    if val <= 99 {
        Some(val as u8)
    } else {
        None
    }
}

/// Read remaining attacks from `roi.remain_attack_ocr_rect` (`(985, 603, 20, 24)`).
pub fn read_remain_attacks(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &CapitalRoiConfig,
    dump_dir: Option<&Path>,
) -> RemainAttackOcr {
    let (rx, ry, rw, rh) = roi.remain_attack_ocr_rect;
    let (iw, ih) = screen.dimensions();
    let x0 = rx.max(0).min(iw as i32) as u32;
    let y0 = ry.max(0).min(ih as i32) as u32;
    let x1 = (rx + rw as i32).max(0).min(iw as i32) as u32;
    let y1 = (ry + rh as i32).max(0).min(ih as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return RemainAttackOcr {
            remaining: None,
            white_text: String::new(),
            raw_text: String::new(),
            confidence: 0.0,
            font_used: roi.remain_attack_ocr_font.clone(),
        };
    }

    let raw_crop = image::imageops::crop_imm(screen, x0, y0, x1 - x0, y1 - y0).to_image();
    let white_crop = isolate_capital_white_text(&raw_crop);
    let _ = dump_dir;


    let mut best_font = roi.remain_attack_ocr_font.clone();
    let mut white_text = String::new();
    let mut raw_text = String::new();
    let mut confidence = 0.0f32;
    let mut remaining = None;

    for font_name in [roi.remain_attack_ocr_font.as_str(), "coc-capital"] {
        if !ocr.fonts.contains_key(font_name) {
            continue;
        }
        let mut wt = String::new();
        let mut rt = String::new();
        let mut conf = 0.0f32;
        let mut parsed = None;

        if let Ok(res) = ocr.recognize(&white_crop, font_name) {
            wt = res.text.trim().to_string();
            conf = res.confidence;
            parsed = parse_remain_attacks(&wt);
        }
        if let Ok(res_raw) = ocr.recognize(&raw_crop, font_name) {
            rt = res_raw.text.trim().to_string();
            if parsed.is_none() {
                if let Some(p) = parse_remain_attacks(&rt) {
                    parsed = Some(p);
                    conf = res_raw.confidence;
                }
            }
        }

        if font_name == roi.remain_attack_ocr_font || (remaining.is_none() && parsed.is_some()) {
            best_font = font_name.to_string();
            white_text = wt;
            raw_text = rt;
            confidence = conf;
            remaining = parsed;
        }
        if remaining.is_some() {
            break;
        }
    }

    RemainAttackOcr {
        remaining,
        white_text,
        raw_text,
        confidence,
        font_used: best_font,
    }
}

/// Detect a template inside `roi_rect` at `[0.95, 1.0, 1.05]` scales,
/// returning `(accepted_match, near_miss_probe_match)`.
pub fn detect_template_in_roi(
    screen: &Image,
    tmpl_path: &str,
    roi_rect: Rect,
    min_confidence: f32,
) -> (Option<Match>, Option<Match>) {
    let path = Path::new(tmpl_path);
    if !xbemod_vision::assets::exists(path) {
        return (None, None);
    }
    let Ok(tmpl) = Template::load(path) else {
        return (None, None);
    };
    let bounds = rect_bounds(roi_rect);
    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };
    if let Some(hit) = matcher.find_best_region(screen, &tmpl, bounds) {
        return (Some(hit), None);
    }
    let probe = TemplateMatcher {
        min_confidence: 0.0,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };
    let near = probe.find_best_region(screen, &tmpl, bounds);
    (None, near)
}

/// Template path for the Capital Map builder/upgrade menu button.
pub const CAPITAL_BUILDER_BTN_TEMPLATE: &str = "assets/templates/capital/auto_upgrade/builder.png";
/// Template path for the Capital Gold icon rows inside the Capital Builder Menu popup.
pub const CAPITAL_CC_GOLD_MENU_TEMPLATE: &str = "assets/templates/capital/auto_upgrade/cc_gold_menu.png";
/// Template path for the district Upgrade button at the bottom of the screen.
pub const CAPITAL_UPGRADE_BTN_TEMPLATE: &str = "assets/templates/capital/auto_upgrade/upgrade_button.png";
/// Template path for the Contribute button icon inside the Capital Upgrade Window.
pub const CAPITAL_CC_GOLD_UPGRADE_TEMPLATE: &str = "assets/templates/capital/auto_upgrade/cc_gold_upgrade.png";
/// Minimum confidence for `cc_gold_menu.png` (probed: 0.926..1.000 real, 0 hits >= 0.70 when closed).
pub const CAPITAL_CC_GOLD_MENU_MIN_CONF: f32 = 0.80;
/// Minimum confidence for unlocked district name templates on `ClanCapital` Map.
pub const CAPITAL_DISTRICT_MAP_NAME_MIN_CONF: f32 = 0.85;

/// Default building/decoration keywords excluded from Capital Auto-Upgrade.
pub const DEFAULT_CAPITAL_EXCLUDE_KEYWORDS: [&str; 14] = [
    "Ruined",
    "Big Barbarian",
    "Pyre",
    "Boulder",
    "Bonfire",
    "Grove",
    "Tree",
    "Forest",
    "Campsite",
    "Stone",
    "Pillar",
    "The First",
    "Tombs",
    "Wall",
];

/// Unlocked Capital District label match found on `ClanCapital` Map.
#[derive(Debug, Clone)]
pub struct CapitalDistrictMapHit {
    pub name: String,
    pub filename: String,
    pub m: Match,
}

/// Result of scanning `asset_paths::DISTRICT_MAP_NAMES_DIR` inside `roi.district_map_names_rect`.
#[derive(Debug, Clone, Default)]
pub struct CapitalDistrictMapScan {
    pub template_count: usize,
    pub hits: Vec<CapitalDistrictMapHit>,
    pub misses: Vec<(String, Option<Match>)>,
}

/// Scan all `map-name/*.png` templates inside `roi.district_map_names_rect` using one shared `RegionCache`.
/// Returned `hits` are sorted ascending by `(y, x)` (top-to-bottom on `ClanCapital` Map).
pub fn scan_unlocked_capital_districts(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> CapitalDistrictMapScan {
    let mut out = CapitalDistrictMapScan::default();
    let dir = Path::new(asset_paths::DISTRICT_MAP_NAMES_DIR);
    let Ok(mut files) = xbemod_vision::assets::list_files(dir) else {
        return out;
    };
    files.retain(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    });
    files.sort();
    out.template_count = files.len();
    if files.is_empty() {
        return out;
    }

    let Some(cache) =
        TemplateMatcher::prepare_region_cache(screen, rect_bounds(roi.district_map_names_rect))
    else {
        return out;
    };
    let matcher = TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    };

    for path in files {
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let Ok(tmpl) = Template::load(&path) else {
            out.misses.push((name, None));
            continue;
        };
        if let Some(m) = matcher.find_best_cached(&cache, &tmpl) {
            if m.confidence >= CAPITAL_DISTRICT_MAP_NAME_MIN_CONF {
                out.hits.push(CapitalDistrictMapHit { name, filename: fname, m });
            } else {
                out.misses.push((name, Some(m)));
            }
        } else {
            out.misses.push((name, None));
        }
    }

    out.hits.sort_by_key(|h| (h.m.y, h.m.x));
    out
}

/// Tap target rect for entering an unlocked Capital District from its matched map-name label.
/// Targets just below the district label (`Level X` / roof center) inside screen bounds.
pub fn capital_district_tap_rect(hit: &CapitalDistrictMapHit, screen_w: u32, screen_h: u32) -> Rect {
    let sw = screen_w.max(1) as i32;
    let sh = screen_h.max(1) as i32;
    let x = hit.m.x.clamp(0, sw - 1);
    let y = (hit.m.y + hit.m.h as i32 + 4).clamp(0, sh - 1);
    let w = (hit.m.w.max(36) as i32).min(sw - x).max(1) as u32;
    let h = 22i32.min(sh - y).max(1) as u32;
    (x, y, w, h)
}

/// Probed dark-navy backdrop pixels of the Capital `Upgrades in progress` popup (tol=30).
/// Closed sky-blue values at the same spots are ~`(75, 141, 246)`.
pub const CAPITAL_BUILDER_MENU_PIXELS: [(u32, u32, [u8; 3]); 3] = [
    (538, 82, [35, 64, 113]), // #234071
    (400, 92, [34, 64, 112]), // #224070
    (660, 92, [34, 65, 112]), // #224170
];

/// Detect `capital/auto_upgrade/builder.png` inside `roi.builder_btn_rect` on `ClanCapital` Map.
/// Returns `(hit, near_miss)` reusing `detect_template_in_roi`.
pub fn detect_capital_builder_btn(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> (Option<Match>, Option<Match>) {
    detect_template_in_roi(
        screen,
        CAPITAL_BUILDER_BTN_TEMPLATE,
        roi.builder_btn_rect,
        roi.button_min_confidence,
    )
}

/// Check if the Capital Builder Menu popup is open either via Capital Peak's navy pixels
/// OR by detecting at least one `cc_gold_menu.png` row (works inside Districts whose grass backdrop
/// shifts the semi-transparent popup pixels away from navy).
pub fn is_capital_builder_menu_open_any(screen: &Image, roi: &CapitalRoiConfig) -> bool {
    is_capital_builder_menu_open(screen) || !detect_capital_builder_menu_gold_rows(screen, roi).is_empty()
}

/// Check if the Capital `Upgrades in progress` popup is open using the 3 probed backdrop pixels.
pub fn is_capital_builder_menu_open(screen: &Image) -> bool {
    const TOL: i32 = 30;
    let (w, h) = (screen.width(), screen.height());
    CAPITAL_BUILDER_MENU_PIXELS.iter().all(|&(x, y, [er, eg, eb])| {
        if x >= w || y >= h {
            return false;
        }
        let px = screen.get_pixel(x, y);
        (px[0] as i32 - er as i32).abs() <= TOL
            && (px[1] as i32 - eg as i32).abs() <= TOL
            && (px[2] as i32 - eb as i32).abs() <= TOL
    })
}

/// Format raw RGB values of `CAPITAL_BUILDER_MENU_PIXELS` for diagnostic logging.
pub fn probe_capital_builder_menu_pixels(screen: &Image) -> String {
    let (w, h) = (screen.width(), screen.height());
    let parts: Vec<String> = CAPITAL_BUILDER_MENU_PIXELS
        .iter()
        .map(|&(x, y, _)| {
            if x >= w || y >= h {
                return format!("({},{})=oob", x, y);
            }
            let px = screen.get_pixel(x, y);
            format!("({},{})=#{:02X}{:02X}{:02X}", x, y, px[0], px[1], px[2])
        })
        .collect();
    parts.join(" ")
}

/// OCR font used to read building/item names inside the Capital Builder Menu popup.
pub const CAPITAL_BUILDER_MENU_OCR_FONT: &str = "coc-capitalmenu-name";
/// Minimum acceptable average confidence for Capital Builder Menu row OCR.
pub const CAPITAL_BUILDER_MENU_MIN_CONF: f32 = 0.80;

/// OCR result for one row inside the Capital Builder Menu popup.
#[derive(Debug, Clone)]
pub struct CapitalBuilderMenuRowOcr {
    pub name_rect: Rect,
    pub text: String,
    pub confidence: f32,
    pub color_tag: &'static str,
}

/// Compute the building-name OCR crop rect relative to a matched `cc_gold_menu.png` icon.
pub fn capital_builder_menu_row_name_rect(row: &Match, screen_w: u32, screen_h: u32) -> Rect {
    let sw = screen_w.max(1) as i32;
    let sh = screen_h.max(1) as i32;
    let x = (row.x - 260).clamp(0, sw - 1);
    let y = (row.y - 8).clamp(0, sh - 1);
    let x1 = (row.x - 8).max(x + 40).min(sw);
    let y1 = (y + 18).min(sh);
    (x, y, (x1 - x).max(1) as u32, (y1 - y).max(1) as u32)
}

/// Remove the thin full-height vertical popup left border (and anything outside to its left)
/// so it does not appear as a leading `?` segment in OCR. Normal glyphs are <= 11px tall,
/// whereas the popup border spans >= `h - 2` rows inside the 18px crop.
fn strip_left_popup_border(crop: &mut ImageBuf) {
    let (cw, ch) = crop.dimensions();
    if cw < 4 || ch < 12 {
        return;
    }
    let min_border_rows = ch - 2;
    let search_max_x = (cw / 2).min(cw.saturating_sub(2));
    let mut border_x: Option<u32> = None;
    for x in 0..search_max_x {
        let mut bright_rows = 0u32;
        for y in 0..ch {
            let p = crop.get_pixel(x, y);
            if p[0].max(p[1]).max(p[2]) >= 140 {
                bright_rows += 1;
            }
        }
        if bright_rows >= min_border_rows {
            border_x = Some(x);
        }
    }
    if let Some(bx) = border_x {
        let clear_until = (bx + 2).min(cw);
        for y in 0..ch {
            for x in 0..clear_until {
                crop.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
    }
}

fn score_menu_ocr_result(res: &xbemod_vision::ocr::OcrResult) -> (usize, f32) {
    let alnum = res
        .text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .count();
    (alnum, res.confidence)
}

/// Read the building/item name for a Capital Builder Menu row using `coc-capitalmenu-name`.
/// Tries standard white text (`#FFFFFF`) first and falls back to cyan (`#CDF8F8`, e.g. `Ruins`).
pub fn read_capital_builder_menu_row_name(
    screen: &Image,
    row: &Match,
    ocr: &SymbolOcr,
) -> CapitalBuilderMenuRowOcr {
    let name_rect = capital_builder_menu_row_name_rect(row, screen.width(), screen.height());
    if !ocr.fonts.contains_key(CAPITAL_BUILDER_MENU_OCR_FONT) {
        return CapitalBuilderMenuRowOcr {
            name_rect,
            text: String::new(),
            confidence: 0.0,
            color_tag: "no_font",
        };
    }

    let mut crop = image::imageops::crop_imm(
        screen,
        name_rect.0 as u32,
        name_rect.1 as u32,
        name_rect.2,
        name_rect.3,
    )
    .to_image();
    strip_left_popup_border(&mut crop);

    let white_mask = xbemod_vision::ocr::isolate_target_color(
        &crop,
        [0xFF, 0xFF, 0xFF],
        45,
        2,
        false,
        120,
    );
    let white_res = ocr
        .recognize(&white_mask, CAPITAL_BUILDER_MENU_OCR_FONT)
        .ok();
    let white_score = white_res
        .as_ref()
        .map(score_menu_ocr_result)
        .unwrap_or((0, 0.0));

    if white_score.0 >= 2 && white_score.1 >= CAPITAL_BUILDER_MENU_MIN_CONF {
        let r = white_res.unwrap();
        return CapitalBuilderMenuRowOcr {
            name_rect,
            text: r.text,
            confidence: r.confidence,
            color_tag: "white",
        };
    }

    let cyan_mask = xbemod_vision::ocr::isolate_target_color(
        &crop,
        [0xCD, 0xF8, 0xF8],
        45,
        2,
        false,
        120,
    );
    let cyan_res = ocr
        .recognize(&cyan_mask, CAPITAL_BUILDER_MENU_OCR_FONT)
        .ok();
    let cyan_score = cyan_res
        .as_ref()
        .map(score_menu_ocr_result)
        .unwrap_or((0, 0.0));

    let use_cyan = cyan_score.0 > white_score.0
        || (cyan_score.0 == white_score.0 && cyan_score.1 > white_score.1);

    if use_cyan {
        if let Some(r) = cyan_res {
            return CapitalBuilderMenuRowOcr {
                name_rect,
                text: r.text,
                confidence: r.confidence,
                color_tag: "cyan",
            };
        }
    }
    if let Some(r) = white_res {
        return CapitalBuilderMenuRowOcr {
            name_rect,
            text: r.text,
            confidence: r.confidence,
            color_tag: "white",
        };
    }

    CapitalBuilderMenuRowOcr {
        name_rect,
        text: String::new(),
        confidence: 0.0,
        color_tag: "none",
    }
}

fn normalize_capital_exclude_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| {
            let lc = c.to_ascii_lowercase();
            // Treat 'l' and 'i' as equivalent only during exclude matching so thin white glyphs
            // (e.g. "Plllar", "TheFlrst", "Rulned") still match keywords like Pillar / The First / Ruined.
            if lc == 'l' { 'i' } else { lc }
        })
        .collect()
}

/// Parse comma/newline-separated Capital exclude keywords from config into clean trimmed entries.
pub fn parse_capital_exclude_keywords(raw: &str) -> Vec<String> {
    raw.split(|c| c == ',' || c == '\n' || c == '\r')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Check if an OCR-read Capital Builder Menu item matches any keyword in `exclude_keywords`
/// (case-insensitive, ignores spaces/punctuation, treats `i` and `l` as equivalent).
pub fn is_capital_builder_row_excluded(ocr_text: &str, exclude_keywords: &[&str]) -> bool {
    let norm_name = normalize_capital_exclude_token(ocr_text);
    if norm_name.is_empty() {
        return false;
    }
    exclude_keywords.iter().any(|kw| {
        let norm_kw = normalize_capital_exclude_token(kw);
        !norm_kw.is_empty() && norm_name.contains(&norm_kw)
    })
}

/// Pick the first visible Capital Builder Menu row whose OCR name is not in `exclude_keywords`.
pub fn pick_first_allowed_builder_row(
    screen: &Image,
    rows: &[Match],
    ocr: &SymbolOcr,
    exclude_keywords: &[&str],
    context: &str,
) -> Option<(Match, CapitalBuilderMenuRowOcr)> {
    for (idx, row) in rows.iter().enumerate() {
        let res = read_capital_builder_menu_row_name(screen, row, ocr);
        let excluded = is_capital_builder_row_excluded(&res.text, exclude_keywords);
        tracing::info!(
            "Capital Contribute [{}]: row #{}/{} [{}] {:?} (conf={:.2}, color={})",
            context,
            idx + 1,
            rows.len(),
            if excluded { "EXCL" } else { "KEEP" },
            res.text,
            res.confidence,
            res.color_tag
        );
        if !excluded {
            return Some((row.clone(), res));
        }
    }
    None
}

/// Find all `cc_gold_menu.png` rows inside `roi.builder_menu_gold_rect`, sorted ascending by `y` (topmost first).
pub fn detect_capital_builder_menu_gold_rows(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> Vec<Match> {
    let path = Path::new(CAPITAL_CC_GOLD_MENU_TEMPLATE);
    if !xbemod_vision::assets::exists(path) {
        return Vec::new();
    }
    let Ok(tmpl) = Template::load(path) else {
        return Vec::new();
    };
    let matcher = TemplateMatcher {
        min_confidence: CAPITAL_CC_GOLD_MENU_MIN_CONF,
        ..Default::default()
    };
    let mut hits = matcher.find_all_region(screen, &tmpl, rect_bounds(roi.builder_menu_gold_rect));
    hits.sort_by_key(|m| m.y);
    hits
}

/// Reference pixels verifying the Capital Upgrade Window is open (tol=25).
pub const CAPITAL_UPGRADE_WINDOW_PIXELS: [(u32, u32, [u8; 3]); 2] = [
    (950, 77, [0xDF, 0x21, 0x25]),  // #DF2125
    (143, 660, [0xA7, 0x0C, 0xD3]), // #A70CD3
];

const CAPITAL_AUTO_UPGRADE_DIR: &str = "assets/templates/capital/auto_upgrade";

fn is_capital_upgrade_btn_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("upgrade_button") && lower.ends_with(".png")
}

/// Detect any `capital/auto_upgrade/upgrade_button*.png` inside `roi.upgrade_btn_rect`
/// on a Capital district map using a single shared `RegionCache`.
pub fn detect_capital_upgrade_btn(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> (Option<Match>, Option<Match>) {
    let dir = Path::new(CAPITAL_AUTO_UPGRADE_DIR);
    let Ok(mut files) = xbemod_vision::assets::list_files(dir) else {
        return (None, None);
    };
    files.retain(|p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(is_capital_upgrade_btn_filename)
    });
    files.sort();
    if files.is_empty() {
        return (None, None);
    }

    let Some(cache) =
        TemplateMatcher::prepare_region_cache(screen, rect_bounds(roi.upgrade_btn_rect))
    else {
        return (None, None);
    };
    let matcher = TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    };

    let mut best_hit: Option<Match> = None;
    let mut best_near: Option<Match> = None;
    for path in files {
        let Ok(tmpl) = Template::load(&path) else {
            continue;
        };
        if let Some(m) = matcher.find_best_cached(&cache, &tmpl) {
            if m.confidence >= roi.button_min_confidence {
                if best_hit.as_ref().is_none_or(|b| m.confidence > b.confidence) {
                    best_hit = Some(m);
                }
            } else if best_near.as_ref().is_none_or(|b| m.confidence > b.confidence) {
                best_near = Some(m);
            }
        }
    }
    (best_hit, best_near)
}

/// Check if the Capital Upgrade Window is open using the 2 reference pixels (`tol=25`).
pub fn is_capital_upgrade_window(screen: &Image) -> bool {
    const TOL: i32 = 25;
    let (w, h) = (screen.width(), screen.height());
    CAPITAL_UPGRADE_WINDOW_PIXELS.iter().all(|&(x, y, [er, eg, eb])| {
        if x >= w || y >= h {
            return false;
        }
        let px = screen.get_pixel(x, y);
        (px[0] as i32 - er as i32).abs() <= TOL
            && (px[1] as i32 - eg as i32).abs() <= TOL
            && (px[2] as i32 - eb as i32).abs() <= TOL
    })
}

/// Format raw hex RGB values of `CAPITAL_UPGRADE_WINDOW_PIXELS` for diagnostic logging.
pub fn probe_capital_upgrade_window_pixels(screen: &Image) -> String {
    let (w, h) = (screen.width(), screen.height());
    let parts: Vec<String> = CAPITAL_UPGRADE_WINDOW_PIXELS
        .iter()
        .map(|&(x, y, _)| {
            if x >= w || y >= h {
                return format!("({},{})=oob", x, y);
            }
            let px = screen.get_pixel(x, y);
            format!("({},{})=#{:02X}{:02X}{:02X}", x, y, px[0], px[1], px[2])
        })
        .collect();
    parts.join(" ")
}

/// Detect `capital/auto_upgrade/cc_gold_upgrade.png` inside `roi.upgrade_window_contribute_rect`.
pub fn detect_capital_contribute_btn(
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> (Option<Match>, Option<Match>) {
    detect_template_in_roi(
        screen,
        CAPITAL_CC_GOLD_UPGRADE_TEMPLATE,
        roi.upgrade_window_contribute_rect,
        roi.button_min_confidence,
    )
}

/// Summary returned by `run_capital_auto_upgrade`.
#[derive(Debug, Clone, Default)]
pub struct CapitalContributeOutcome {
    pub contributions: u32,
    pub start_gold: Option<u64>,
    pub end_gold: Option<u64>,
    pub returned_home: bool,
    pub reason: String,
}

/// Maximum number of contribute iterations per visit to prevent infinite loops.
pub const MAX_CAPITAL_CONTRIBUTE_LOOPS: u32 = 10;

/// Return from a Capital District map (`UNKNOWN` screen) back to `ClanCapital` Map
/// by tapping `return_to_capital.png`.
pub async fn return_from_district_to_capital(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();

    for attempt in 1..=MAX_RETURN_ATTEMPTS {
        crate::control::check_control().await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
            && is_clan_capital(&analyzer, &screen, &bot.screen_cfg)
        {
            return Ok(true);
        }

        if let Some(m) = detect_return_to_capital(&screen, &roi) {
            let (cx, cy) = m.center();
            tracing::info!(
                "Capital Contribute: return_to_capital.png found at ({},{}) conf={:.2} -> tapping",
                cx,
                cy,
                m.confidence
            );
            tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        } else {
            tracing::info!(
                "Capital Contribute: District->Capital attempt {}/{} return_to_capital.png miss, fallback rect {:?}",
                attempt,
                MAX_RETURN_ATTEMPTS,
                roi.return_home_fallback_rect
            );
            tap_rect_random(&*bot.emulator, roi.return_home_fallback_rect).await?;
        }

        crate::control::sleep_control(Duration::from_millis(1200)).await?;
        if wait_for_clan_capital(bot, timeout.min(Duration::from_secs(8)))
            .await?
            .is_some()
        {
            tracing::info!(
                "Capital Contribute: returned to ClanCapital (attempt {}/{})",
                attempt,
                MAX_RETURN_ATTEMPTS
            );
            return Ok(true);
        }
    }

    Ok(false)
}

async fn wait_capital_builder_menu_open(
    bot: &mut Bot,
    roi: &CapitalRoiConfig,
    max_wait: Duration,
) -> Result<(bool, Image)> {
    let menu_deadline = Instant::now() + max_wait;
    loop {
        crate::control::check_control().await?;
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if is_capital_builder_menu_open_any(&img, roi) {
            return Ok((true, img));
        }
        if Instant::now() >= menu_deadline {
            return Ok((false, img));
        }
    }
}

enum ContributeRowStep {
    Continue,
    Stop(&'static str),
}

async fn contribute_selected_builder_row(
    bot: &mut Bot,
    analyzer: &ColorAnalyzer,
    roi: &CapitalRoiConfig,
    out: &mut CapitalContributeOutcome,
    selected: &Match,
    selected_name: &str,
    context: &str,
    min_cc_gold: u64,
    wait_clouds: bool,
) -> Result<ContributeRowStep> {
    let top_click = ((selected.x - 60).max(0), (selected.y - 4).max(0), 70u32, 18u32);
    tracing::info!(
        "Capital Contribute [{}]: tapping row {:?} rect {:?}",
        context,
        selected_name,
        top_click
    );
    tap_rect_random(&*bot.emulator, top_click).await?;

    // Wait for clouds when jumping from Capital Map; shorter settle when already inside the same district.
    let initial_wait = if wait_clouds {
        Duration::from_secs(3)
    } else {
        Duration::from_millis(900)
    };
    crate::control::sleep_control(initial_wait).await?;

    let mut upg_deadline = Instant::now() + Duration::from_secs(5);
    let (upg_hit, upg_near) = loop {
        crate::control::check_control().await?;
        crate::control::sleep_control(Duration::from_millis(300)).await?;
        let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if crate::screen::is_left_chat_popup(analyzer, &img, &bot.screen_cfg) {
            tracing::info!("Capital Contribute [{}]: LeftChatPopup -> dismiss", context);
            tap_rect_random(&*bot.emulator, bot.screen_cfg.left_chat_popup_close).await?;
            crate::control::sleep_control(Duration::from_millis(500)).await?;
            upg_deadline = Instant::now() + Duration::from_secs(5);
            continue;
        }
        if crate::screen::is_left_chat_popup_gatcha(analyzer, &img, &bot.screen_cfg) {
            tracing::info!("Capital Contribute [{}]: LeftChatPopupGatcha -> dismiss", context);
            tap_rect_random(&*bot.emulator, bot.screen_cfg.left_chat_popup_gatcha_close).await?;
            crate::control::sleep_control(Duration::from_millis(500)).await?;
            upg_deadline = Instant::now() + Duration::from_secs(5);
            continue;
        }
        let (h, n) = detect_capital_upgrade_btn(&img, roi);
        if h.is_some() || Instant::now() >= upg_deadline {
            break (h, n);
        }
    };

    let Some(u_m) = upg_hit else {
        tracing::warn!(
            "Capital Contribute [{}]: upgrade_button.png missed in {:?} (near={:?})",
            context,
            roi.upgrade_btn_rect,
            upg_near.map(|n| (n.x, n.y, n.confidence))
        );
        return Ok(ContributeRowStep::Stop("upgrade_btn_not_found"));
    };

    tap_rect_random(&*bot.emulator, (u_m.x, u_m.y, u_m.w, u_m.h)).await?;
    crate::control::sleep_control(Duration::from_secs(1)).await?;
    let win_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let win_open = is_capital_upgrade_window(&win_img);
    let (c_hit, c_near) = detect_capital_contribute_btn(&win_img, roi);
    if !win_open || c_hit.is_none() {
        tracing::warn!(
            "Capital Contribute [{}]: win_open={} px=[{}] contrib_miss={:?}",
            context,
            win_open,
            probe_capital_upgrade_window_pixels(&win_img),
            c_near.map(|n| (n.x, n.y, n.confidence))
        );
        return Ok(ContributeRowStep::Stop("upgrade_window_or_contrib_miss"));
    }

    tap_rect_random(&*bot.emulator, roi.upgrade_window_contribute_rect).await?;
    out.contributions += 1;
    // Wait 3s for UpgradeWindow to auto-close and cc_gold count-down animation (~2.5s) to settle.
    crate::control::sleep_control(Duration::from_secs(3)).await?;
    let post_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let post_report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_capital_report(&post_img, &ocr, roi, None)
    };
    bot.record_capital_hud(&post_report);
    if let Some(pg) = post_report.cc_gold.value {
        bot.last_cc_gold = Some(pg);
        out.end_gold = Some(pg);
    }
    tracing::info!(
        "Capital Contribute [{}]: contributed #{} ({:?}), post cc_gold={:?} [w={:?} oc={:.2}]",
        context,
        out.contributions,
        selected_name,
        post_report.cc_gold.value,
        post_report.cc_gold.white_text,
        post_report.cc_gold.confidence
    );

    let Some(pg) = post_report.cc_gold.value else {
        return Ok(ContributeRowStep::Stop("post_gold_ocr_none"));
    };
    if pg == 0 || pg < min_cc_gold {
        return Ok(ContributeRowStep::Stop("done_below_min"));
    }
    if out.contributions >= MAX_CAPITAL_CONTRIBUTE_LOOPS {
        return Ok(ContributeRowStep::Stop("max_loops_reached"));
    }
    Ok(ContributeRowStep::Continue)
}

/// Production routine: switch to Capital Map -> contribute Capital Gold to the topmost non-excluded
/// row in Capital Peak's Builder Menu; when Capital Peak has no allowed rows left on page 1, close
/// the menu and walk unlocked Capital Districts (`map-name/*.png`) -> return to Home Village.
pub async fn run_capital_auto_upgrade(
    bot: &mut Bot,
    min_cc_gold: u64,
) -> Result<CapitalContributeOutcome> {
    let roi = CapitalRoiConfig::default();
    let analyzer = ColorAnalyzer::new();
    let mut out = CapitalContributeOutcome::default();
    ensure_capital_ocr_fonts(bot);

    let exclude_owned = parse_capital_exclude_keywords(&bot.config.village.clan_capital_exclude);
    let exclude_refs: Vec<&str> = exclude_owned.iter().map(String::as_str).collect();
    tracing::info!(
        "Capital Contribute START: min_cc_gold={} excludes={:?}",
        min_cc_gold,
        exclude_refs
    );

    if !switch_to_capital_map(bot, Duration::from_secs(20)).await? {
        out.reason = "switch_to_capital_failed".to_string();
        tracing::warn!("Capital Contribute: failed to enter ClanCapital Map");
        return Ok(out);
    }

    let mut capital_peak_exhausted = false;
    let mut active_district: Option<String> = None;
    let mut exhausted_districts = std::collections::HashSet::<String>::new();
    const MAX_CONTRIBUTE_STEPS: u32 = 30;

    for step in 1..=MAX_CONTRIBUTE_STEPS {
        crate::control::check_control().await?;
        if out.contributions >= MAX_CAPITAL_CONTRIBUTE_LOOPS {
            out.reason = "max_loops_reached".to_string();
            break;
        }

        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let report = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            read_capital_report(&screen, &ocr, &roi, None)
        };
        bot.record_capital_hud(&report);
        if let Some(g) = report.cc_gold.value {
            bot.last_cc_gold = Some(g);
            if out.start_gold.is_none() {
                out.start_gold = Some(g);
            }
            out.end_gold = Some(g);
        }

        let Some(gold) = report.cc_gold.value else {
            tracing::warn!(
                "Capital Contribute (step {}): failed to read cc_gold OCR [w={:?} r={:?} oc={:.2}] -> stop",
                step,
                report.cc_gold.white_text,
                report.cc_gold.raw_text,
                report.cc_gold.confidence
            );
            out.reason = "gold_ocr_none".to_string();
            break;
        };

        if gold == 0 || gold < min_cc_gold {
            tracing::info!(
                "Capital Contribute (step {}): cc_gold={} < min={} (or 0) -> done",
                step,
                gold,
                min_cc_gold
            );
            out.reason = if out.contributions > 0 {
                "done_below_min".to_string()
            } else {
                "below_min_gold".to_string()
            };
            break;
        }

        // Phase 1: Capital Peak Builder Menu on ClanCapital Map
        if !capital_peak_exhausted {
            let (b_hit, b_near) = detect_capital_builder_btn(&screen, &roi);
            let Some(b_m) = b_hit else {
                tracing::warn!(
                    "Capital Contribute [CapitalPeak]: builder.png not found in {:?} (near={:?})",
                    roi.builder_btn_rect,
                    b_near.map(|n| (n.x, n.y, n.confidence))
                );
                out.reason = "builder_btn_not_found".to_string();
                break;
            };
            tap_rect_random(&*bot.emulator, (b_m.x, b_m.y, b_m.w, b_m.h)).await?;

            let (menu_open, menu_screen) =
                wait_capital_builder_menu_open(bot, &roi, Duration::from_secs(3)).await?;
            if !menu_open {
                tracing::warn!(
                    "Capital Contribute [CapitalPeak]: Builder Menu failed to open [{}]",
                    probe_capital_builder_menu_pixels(&menu_screen)
                );
                out.reason = "builder_menu_not_open".to_string();
                break;
            }

            let rows = detect_capital_builder_menu_gold_rows(&menu_screen, &roi);
            let picked = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                pick_first_allowed_builder_row(&menu_screen, &rows, &ocr, &exclude_refs, "CapitalPeak")
            };
            let Some((sel_row, sel_ocr)) = picked else {
                tracing::info!(
                    "Capital Contribute [CapitalPeak]: no allowed rows (total={}) -> closing menu & switching to unlocked districts",
                    rows.len()
                );
                tap_rect_random(&*bot.emulator, (b_m.x, b_m.y, b_m.w, b_m.h)).await?;
                crate::control::sleep_control(Duration::from_millis(500)).await?;
                capital_peak_exhausted = true;
                continue;
            };

            match contribute_selected_builder_row(
                bot,
                &analyzer,
                &roi,
                &mut out,
                &sel_row,
                &sel_ocr.text,
                "CapitalPeak",
                min_cc_gold,
                true,
            )
            .await?
            {
                ContributeRowStep::Continue => {
                    if !return_from_district_to_capital(bot, Duration::from_secs(10)).await? {
                        out.reason = "return_to_capital_failed".to_string();
                        break;
                    }
                    continue;
                }
                ContributeRowStep::Stop(reason) => {
                    out.reason = reason.to_string();
                    break;
                }
            }
        }

        // Phase 2: Unlocked Capital Districts (when Capital Peak has no allowed page-1 rows left)
        if active_district.is_none() {
            let scan = scan_unlocked_capital_districts(&screen, &roi);
            let Some(next_d) = scan
                .hits
                .iter()
                .find(|h| !exhausted_districts.contains(&h.name))
            else {
                tracing::info!(
                    "Capital Contribute: all unlocked districts exhausted (checked={})",
                    exhausted_districts.len()
                );
                out.reason = if out.contributions > 0 {
                    "done_all_exhausted".to_string()
                } else {
                    "no_allowed_upgrades".to_string()
                };
                break;
            };

            let d_name = next_d.name.clone();
            let tap_rect = capital_district_tap_rect(next_d, screen.width(), screen.height());
            tracing::info!(
                "Capital Contribute: entering unlocked district '{}' rect {:?}",
                d_name,
                tap_rect
            );
            tap_rect_random(&*bot.emulator, tap_rect).await?;
            crate::control::sleep_control(Duration::from_secs(3)).await?;

            let mut enter_deadline = Instant::now() + Duration::from_secs(6);
            let b_hit = loop {
                crate::control::check_control().await?;
                let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if crate::screen::is_left_chat_popup(&analyzer, &img, &bot.screen_cfg) {
                    tap_rect_random(&*bot.emulator, bot.screen_cfg.left_chat_popup_close).await?;
                    crate::control::sleep_control(Duration::from_millis(500)).await?;
                    enter_deadline = Instant::now() + Duration::from_secs(5);
                    continue;
                }
                if crate::screen::is_left_chat_popup_gatcha(&analyzer, &img, &bot.screen_cfg) {
                    tap_rect_random(&*bot.emulator, bot.screen_cfg.left_chat_popup_gatcha_close).await?;
                    crate::control::sleep_control(Duration::from_millis(500)).await?;
                    enter_deadline = Instant::now() + Duration::from_secs(5);
                    continue;
                }
                let (bh, _) = detect_capital_builder_btn(&img, &roi);
                if bh.is_some() || Instant::now() >= enter_deadline {
                    break bh;
                }
                crate::control::sleep_control(Duration::from_millis(300)).await?;
            };

            if b_hit.is_none() {
                tracing::warn!(
                    "Capital Contribute [{}]: builder.png not found after entering -> skipping district",
                    d_name
                );
                exhausted_districts.insert(d_name);
                let _ = return_from_district_to_capital(bot, Duration::from_secs(10)).await?;
                continue;
            }
            active_district = Some(d_name);
        }

        let d_name = active_district.clone().unwrap_or_else(|| "district".to_string());
        let d_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (b_hit, _) = detect_capital_builder_btn(&d_screen, &roi);
        let Some(b_m) = b_hit else {
            tracing::warn!(
                "Capital Contribute [{}]: builder.png lost -> returning to Capital Map",
                d_name
            );
            exhausted_districts.insert(d_name);
            active_district = None;
            if !return_from_district_to_capital(bot, Duration::from_secs(10)).await? {
                out.reason = "return_to_capital_failed".to_string();
                break;
            }
            continue;
        };

        tap_rect_random(&*bot.emulator, (b_m.x, b_m.y, b_m.w, b_m.h)).await?;
        let (menu_open, menu_screen) =
            wait_capital_builder_menu_open(bot, &roi, Duration::from_secs(3)).await?;
        if !menu_open {
            tracing::warn!(
                "Capital Contribute [{}]: Builder Menu did not open -> skipping district",
                d_name
            );
            exhausted_districts.insert(d_name);
            active_district = None;
            if !return_from_district_to_capital(bot, Duration::from_secs(10)).await? {
                out.reason = "return_to_capital_failed".to_string();
                break;
            }
            continue;
        }

        let rows = detect_capital_builder_menu_gold_rows(&menu_screen, &roi);
        let picked = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            pick_first_allowed_builder_row(&menu_screen, &rows, &ocr, &exclude_refs, &d_name)
        };
        let Some((sel_row, sel_ocr)) = picked else {
            tracing::info!(
                "Capital Contribute [{}]: no allowed rows (total={}) -> closing menu & returning to Capital Map",
                d_name,
                rows.len()
            );
            tap_rect_random(&*bot.emulator, (b_m.x, b_m.y, b_m.w, b_m.h)).await?;
            crate::control::sleep_control(Duration::from_millis(500)).await?;
            exhausted_districts.insert(d_name);
            active_district = None;
            if !return_from_district_to_capital(bot, Duration::from_secs(10)).await? {
                out.reason = "return_to_capital_failed".to_string();
                break;
            }
            continue;
        };

        match contribute_selected_builder_row(
            bot,
            &analyzer,
            &roi,
            &mut out,
            &sel_row,
            &sel_ocr.text,
            &d_name,
            min_cc_gold,
            false,
        )
        .await?
        {
            ContributeRowStep::Continue => {
                // Stay in the same district for the next contribution (fast path, no clouds).
                continue;
            }
            ContributeRowStep::Stop(reason) => {
                out.reason = reason.to_string();
                break;
            }
        }
    }

    if out.reason.is_empty() {
        out.reason = "max_steps_reached".to_string();
    }

    // Ensure we return to ClanCapital Map first if still on a district map, then back to Main Village.
    let check_img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let on_capital = !crate::screen::is_main_screen(&analyzer, &check_img, &bot.screen_cfg)
        && is_clan_capital(&analyzer, &check_img, &bot.screen_cfg);
    if !on_capital && !crate::screen::is_main_screen(&analyzer, &check_img, &bot.screen_cfg) {
        let _ = return_from_district_to_capital(bot, Duration::from_secs(10)).await?;
    }
    out.returned_home = switch_to_normal_village(bot, Duration::from_secs(20)).await?;
    tracing::info!(
        "Capital Contribute done: count={} gold={:?}->{:?} returned_home={} reason={}",
        out.contributions,
        out.start_gold,
        out.end_gold,
        out.returned_home,
        out.reason
    );
    Ok(out)
}

/// Outcome of entering a Capital District up to the `AttackNow` window (and optionally clicking `attack_2`).
#[derive(Debug, Clone)]
pub struct PreAttackEntryResult {
    pub remain_attacks: Option<u8>,
    pub remain_ocr_raw: String,
    pub picked_district: Option<(i32, i32, u8)>,
    pub district_tap_rect: Option<Rect>,
    pub attack_1_hit: Option<Match>,
    pub attack_1_near: Option<Match>,
    pub close_attacknow_hit: Option<Match>,
    pub close_attacknow_near: Option<Match>,
    pub has_super_miner: bool,
    pub super_miner_hit: Option<Match>,
    pub super_miner_near: Option<Match>,
    pub attack_2_hit: Option<Match>,
    pub attack_2_near: Option<Match>,
    pub attack_2_clicked: bool,
    pub confirm_popup_path: Option<std::path::PathBuf>,
    pub stage_reached: &'static str,
}

fn clamp_rect_to_screen(rect: Rect, sw: u32, sh: u32) -> Rect {
    let x0 = rect.0.max(0).min(sw.saturating_sub(1) as i32);
    let y0 = rect.1.max(0).min(sh.saturating_sub(1) as i32);
    let max_w = (sw as i32 - x0).max(1) as u32;
    let max_h = (sh as i32 - y0).max(1) as u32;
    (x0, y0, rect.2.max(1).min(max_w), rect.3.max(1).min(max_h))
}

/// From `CapitalRaidMap`, pick the bottom-most attackable district (`< 100%`), tap it,
/// tap `attack_1.png`, wait for `AttackNow` (`close_attacknow.png`), verify `super_miner.png`
/// (cancelling via `close_attacknow` if absent), and scan `attack_2.png`.
pub async fn prepare_capital_attack_to_attack_now(
    bot: &mut Bot,
    click_attack_2: bool,
    dump_dir: Option<&Path>,
) -> Result<PreAttackEntryResult> {
    let roi = CapitalRoiConfig::default();
    ensure_capital_ocr_fonts(bot);
    let analyzer = ColorAnalyzer::new();

    let mut res = PreAttackEntryResult {
        remain_attacks: None,
        remain_ocr_raw: String::new(),
        picked_district: None,
        district_tap_rect: None,
        attack_1_hit: None,
        attack_1_near: None,
        close_attacknow_hit: None,
        close_attacknow_near: None,
        has_super_miner: false,
        super_miner_hit: None,
        super_miner_near: None,
        attack_2_hit: None,
        attack_2_near: None,
        attack_2_clicked: false,
        confirm_popup_path: None,
        stage_reached: "init",
    };

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let on_raid_map = !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
        && is_capital_raid_map(&analyzer, &screen, &bot.screen_cfg);
    if !on_raid_map {
        res.stage_reached = "not_on_raid_map";
        return Ok(res);
    }

    let (ra, candidates) = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        let ra = read_remain_attacks(&screen, &ocr, &roi, dump_dir);
        let cands = scan_raid_districts(&screen, &ocr, &roi, dump_dir);
        (ra, cands)
    };
    res.remain_attacks = ra.remaining;
    res.remain_ocr_raw = format!("{:?}/{:?}", ra.white_text, ra.raw_text);
    if ra.remaining == Some(0) {
        res.stage_reached = "no_attacks_left";
        return Ok(res);
    }

    let Some(picked) = candidates.into_iter().find(|c| c.attackable) else {
        res.stage_reached = "no_attackable_district";
        return Ok(res);
    };
    let pct_val = picked.destruction_pct.unwrap_or(0);
    res.picked_district = Some((picked.cx, picked.cy, pct_val));

    let (dx, dy, dw, dh) = roi.district_tap_offset;
    let tap_rect = clamp_rect_to_screen(
        (picked.percent_match.x + dx, picked.percent_match.y + dy, dw, dh),
        screen.width(),
        screen.height(),
    );
    res.district_tap_rect = Some(tap_rect);
    tracing::info!(
        "Capital: pilih district terbawah @({},{}) {}% -> tap random {:?}",
        picked.cx,
        picked.cy,
        pct_val,
        tap_rect
    );
    tap_rect_random(&*bot.emulator, tap_rect).await?;
    crate::control::sleep_control(Duration::from_millis(1000)).await?;

    // Scan attack_1.png inside (595, 670, 95, 38)
    let mut scout_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (mut atk1_hit, mut atk1_near) = detect_template_in_roi(
        &scout_screen,
        asset_paths::ATTACK_1,
        roi.attack_1_rect,
        roi.attack_min_confidence,
    );
    if atk1_hit.is_none() {
        crate::control::sleep_control(Duration::from_millis(500)).await?;
        scout_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let retry = detect_template_in_roi(
            &scout_screen,
            asset_paths::ATTACK_1,
            roi.attack_1_rect,
            roi.attack_min_confidence,
        );
        atk1_hit = retry.0;
        atk1_near = retry.1;
    }

    if let Some(dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
        let _ = scout_screen.save(dir.join("district_scout_raw.png"));
        let mut ov = scout_screen.clone();
        crate::helpers::pixels::draw_rect(
            &mut ov,
            roi.attack_1_rect.0,
            roi.attack_1_rect.1,
            roi.attack_1_rect.2,
            roi.attack_1_rect.3,
            (255, 165, 0, 255),
            2,
        );
        if let Some(m) = &atk1_hit {
            crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
        } else if let Some(nm) = &atk1_near {
            crate::helpers::pixels::draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 70, 70, 255), 2);
        }
        let _ = ov.save(dir.join("district_scout_overlay.png"));
    }

    res.attack_1_hit = atk1_hit.clone();
    res.attack_1_near = atk1_near;
    if atk1_hit.is_none() {
        res.stage_reached = "attack_1_miss";
        return Ok(res);
    }

    tracing::info!(
        "Capital: attack_1.png found (conf={:.2}) -> tapping random {:?}",
        atk1_hit.as_ref().map(|m| m.confidence).unwrap_or(0.0),
        roi.attack_1_rect
    );
    tap_rect_random(&*bot.emulator, roi.attack_1_rect).await?;
    crate::control::sleep_control(Duration::from_millis(1000)).await?;

    // Wait for AttackNow window via close_attacknow.png in (940, 120, 75, 75),
    // and catch OkCancelPage ("Capital Gold storage is almost full") before tapping Cancel.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut attack_now_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (mut close_hit, mut close_near) = detect_template_in_roi(
        &attack_now_screen,
        asset_paths::CLOSE_ATTACKNOW,
        roi.close_attacknow_rect,
        roi.attack_min_confidence,
    );
    loop {
        if close_hit.is_some() {
            break;
        }
        if detect_screen(&analyzer, &attack_now_screen, &bot.screen_cfg) == ScreenStep::OkCancelPage {
            let crops_dir = dump_dir
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| xbemod_common::logs_path("capital_crops"));
            let shot_path = crops_dir.join("capital_gold_almost_full.png");
            let saved_path = if std::fs::create_dir_all(&crops_dir).is_ok()
                && attack_now_screen.save(&shot_path).is_ok()
            {
                Some(shot_path)
            } else {
                None
            };
            tracing::warn!(
                "Capital: OkCancelPage (Capital Gold almost full) detected | saved={:?} -> tapping Cancel {:?}",
                saved_path,
                bot.screen_cfg.ok_cancel_close
            );
            res.confirm_popup_path = saved_path;
            tap_rect_random(&*bot.emulator, bot.screen_cfg.ok_cancel_close).await?;
            crate::control::sleep_control(Duration::from_millis(800)).await?;
            res.stage_reached = "storage_almost_full";
            return Ok(res);
        }
        if Instant::now() >= deadline {
            break;
        }
        crate::control::sleep_control(Duration::from_millis(250)).await?;
        attack_now_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let pair = detect_template_in_roi(
            &attack_now_screen,
            asset_paths::CLOSE_ATTACKNOW,
            roi.close_attacknow_rect,
            roi.attack_min_confidence,
        );
        close_hit = pair.0;
        close_near = pair.1;
    }

    res.close_attacknow_hit = close_hit.clone();
    res.close_attacknow_near = close_near;
    if close_hit.is_none() {
        if let Some(dir) = dump_dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = attack_now_screen.save(dir.join("attack_now_raw.png"));
        }
        res.stage_reached = "attacknow_miss";
        return Ok(res);
    }

    // Verify Super Miner in (89, 263, 87, 87) & scan attack_2.png in (830, 405, 145, 45)
    let (sm_hit, sm_near) = detect_template_in_roi(
        &attack_now_screen,
        asset_paths::SUPER_MINER,
        roi.super_miner_rect,
        roi.attack_min_confidence,
    );
    let (atk2_hit, atk2_near) = detect_template_in_roi(
        &attack_now_screen,
        asset_paths::ATTACK_2,
        roi.attack_2_rect,
        roi.attack_min_confidence,
    );

    if let Some(dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
        let _ = attack_now_screen.save(dir.join("attack_now_raw.png"));
        let mut ov = attack_now_screen.clone();
        for (r, col) in [
            (roi.close_attacknow_rect, (0, 220, 255, 255)),
            (roi.super_miner_rect, (255, 200, 0, 255)),
            (roi.attack_2_rect, (255, 140, 0, 255)),
        ] {
            crate::helpers::pixels::draw_rect(&mut ov, r.0, r.1, r.2, r.3, col, 2);
        }
        for (h, n) in [(&close_hit, &res.close_attacknow_near), (&sm_hit, &sm_near), (&atk2_hit, &atk2_near)] {
            if let Some(m) = h {
                crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 255, 0, 255), 2);
            } else if let Some(nm) = n {
                crate::helpers::pixels::draw_rect(&mut ov, nm.x, nm.y, nm.w, nm.h, (255, 70, 70, 255), 2);
            }
        }
        let _ = ov.save(dir.join("attack_now_overlay.png"));
    }

    res.has_super_miner = sm_hit.is_some();
    res.super_miner_hit = sm_hit;
    res.super_miner_near = sm_near;
    res.attack_2_hit = atk2_hit.clone();
    res.attack_2_near = atk2_near;

    if !res.has_super_miner {
        tracing::warn!("Capital: super_miner.png NOT found in {:?} -> cancelling attack via close_attacknow", roi.super_miner_rect);
        let close_rect = close_hit
            .map(|m| (m.x, m.y, m.w, m.h))
            .unwrap_or(roi.close_attacknow_rect);
        tap_rect_random(&*bot.emulator, close_rect).await?;
        crate::control::sleep_control(Duration::from_millis(800)).await?;
        res.stage_reached = "no_super_miner";
        return Ok(res);
    }

    if atk2_hit.is_none() {
        res.stage_reached = "attack_2_miss";
        return Ok(res);
    }

    if click_attack_2 {
        tracing::info!(
            "Capital: super_miner OK & attack_2.png OK -> tap random {:?}",
            roi.attack_2_rect
        );
        tap_rect_random(&*bot.emulator, roi.attack_2_rect).await?;
        res.attack_2_clicked = true;
        res.stage_reached = "attack_2_clicked";
    } else {
        res.stage_reached = "ready_for_attack_2";
    }

    Ok(res)
}

/// Single HUD field OCR reading inside Clan Capital Report.
#[derive(Debug, Clone, Default)]
pub struct CapitalHudFieldOcr {
    pub value: Option<u64>,
    pub white_text: String,
    pub raw_text: String,
    pub confidence: f32,
}

/// Clan Capital Map HUD report (`cc_gold`, `cc_medal`, `cc_trophy`).
#[derive(Debug, Clone, Default)]
pub struct CapitalReport {
    pub cc_gold: CapitalHudFieldOcr,
    pub cc_medal: CapitalHudFieldOcr,
    pub cc_trophy: CapitalHudFieldOcr,
}

fn parse_hud_u64(raw: &str) -> Option<u64> {
    let d: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.is_empty() {
        None
    } else {
        d.parse::<u64>().ok()
    }
}

fn read_capital_hud_u64(
    screen: &Image,
    ocr: &SymbolOcr,
    rect: Rect,
    font_name: &str,
    strict_white: bool,
    dump_prefix: Option<(&Path, &str)>,
) -> CapitalHudFieldOcr {
    let (rx, ry, rw, rh) = rect;
    let (iw, ih) = screen.dimensions();
    let x0 = rx.max(0).min(iw as i32) as u32;
    let y0 = ry.max(0).min(ih as i32) as u32;
    let x1 = (rx + rw as i32).max(0).min(iw as i32) as u32;
    let y1 = (ry + rh as i32).max(0).min(ih as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return CapitalHudFieldOcr::default();
    }

    let raw_crop = image::imageops::crop_imm(screen, x0, y0, x1 - x0, y1 - y0).to_image();
    let white_crop = if strict_white {
        crate::village::clan_capital::isolate_forge_white_text(&raw_crop, 232, 18)
    } else {
        isolate_capital_white_text(&raw_crop)
    };

    if let Some((dir, tag)) = dump_prefix {
        let _ = std::fs::create_dir_all(dir);
        let _ = raw_crop.save(dir.join(format!("report_{}_raw.png", tag)));
        let _ = white_crop.save(dir.join(format!("report_{}_white.png", tag)));
    }

    let mut out = CapitalHudFieldOcr::default();
    if !ocr.fonts.contains_key(font_name) {
        return out;
    }

    if let Ok(res) = ocr.recognize(&white_crop, font_name) {
        out.white_text = res.text.trim().to_string();
        out.confidence = res.confidence;
        out.value = parse_hud_u64(&out.white_text);
    }
    if let Ok(res_raw) = ocr.recognize(&raw_crop, font_name) {
        out.raw_text = res_raw.text.trim().to_string();
        if out.value.is_none() {
            if let Some(v) = parse_hud_u64(&out.raw_text) {
                out.value = Some(v);
                out.confidence = res_raw.confidence;
            }
        }
    }
    out
}

/// Read Clan Capital HUD Report (`cc_gold`, `cc_medal`, `cc_trophy`) on `ScreenStep::ClanCapital`.
pub fn read_capital_report(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &CapitalRoiConfig,
    _dump_dir: Option<&Path>,
) -> CapitalReport {
    CapitalReport {
        cc_gold: read_capital_hud_u64(
            screen,
            ocr,
            roi.report_gold_rect,
            "coc-ms",
            false,
            None,
        ),
        cc_medal: read_capital_hud_u64(
            screen,
            ocr,
            roi.report_medal_rect,
            "coc-ms",
            false,
            None,
        ),
        cc_trophy: read_capital_hud_u64(
            screen,
            ocr,
            roi.report_trophy_rect,
            "coc-Builders",
            true,
            None,
        ),
    }
}


/// Max Clan Capital Raid battles attempted in a single visit.
pub const MAX_CAPITAL_BATTLES_PER_VISIT: u32 = 6;

/// Outcome returned by [`run_capital_routine`].
#[derive(Debug, Clone)]
pub enum CapitalRoutineOutcome {
    /// Entered Clan Capital, ran `0..=6` battles, and returned to Home Village.
    Completed {
        battles_run: u32,
        remain_attacks: Option<u8>,
        report_before: Option<CapitalReport>,
        report_after: Option<CapitalReport>,
    },
    /// `start_raid.png` matched — raid not started by Leader/Co-leader (NEVER tapped).
    RaidNeedsStart {
        report: Option<CapitalReport>,
    },
    /// Raid Weekend inactive or `raid_map.png` not available.
    NotReady {
        report: Option<CapitalReport>,
    },
    /// `super_miner.png` missing on AttackNow window — cancelled cleanly; caller should auto-disable & alert.
    NoSuperMiner {
        battles_run: u32,
        report: Option<CapitalReport>,
    },
    /// `OkCancelPage` ("Capital Gold storage is almost full") appeared after `attack_1.png`;
    /// screenshot captured before tapping Cancel.
    StorageAlmostFull {
        battles_run: u32,
        report: Option<CapitalReport>,
        screenshot_path: Option<std::path::PathBuf>,
    },
    /// Could not switch from Home Village to Clan Capital Map.
    SwitchFailed,
}

fn try_read_capital_report_and_cache(
    bot: &mut Bot,
    screen: &Image,
    roi: &CapitalRoiConfig,
) -> CapitalReport {
    ensure_capital_ocr_fonts(bot);
    let report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_capital_report(screen, &ocr, roi, None)
    };
    if let Some(gold) = report.cc_gold.value {
        bot.last_cc_gold = Some(gold);
    }
    report
}

/// Full Clan Capital Raid routine:
/// Home Village -> Clan Capital (HUD report) -> Raid Map safety guard ->
/// run up to 6 Super Miner + Frost battles -> return to Home Village.
pub async fn run_capital_routine(bot: &mut Bot) -> Result<CapitalRoutineOutcome> {
    let roi = CapitalRoiConfig::default();

    let entered_map = switch_to_capital_map(bot, Duration::from_secs(30)).await?;
    if !entered_map {
        tracing::warn!("Capital routine: failed to enter Clan Capital Map.");
        return Ok(CapitalRoutineOutcome::SwitchFailed);
    }

    let report_before = match grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
        Ok(screen) => {
            let analyzer = ColorAnalyzer::new();
            if !crate::screen::is_main_screen(&analyzer, &screen, &bot.screen_cfg)
                && is_clan_capital(&analyzer, &screen, &bot.screen_cfg)
            {
                Some(try_read_capital_report_and_cache(bot, &screen, &roi))
            } else {
                tracing::info!("Capital routine: already outside ClanCapital (e.g. CapitalRaidMap) -> skipping initial HUD");
                None
            }
        }
        Err(e) => {
            tracing::warn!("Capital routine: failed to capture initial HUD: {}", e);
            None
        }
    };

    if let Some(ref r) = report_before {
        bot.record_capital_hud(r);
        tracing::info!(
            "Capital routine HUD (initial): gold={:?} medal={:?} trophy={:?}",
            r.cc_gold.value,
            r.cc_medal.value,
            r.cc_trophy.value
        );
    }

    match enter_raid_map(bot, Duration::from_secs(12)).await? {
        EnterRaidOutcome::NeedsStart => {
            tracing::info!("Capital routine: start_raid.png detected (not started by Leader/Co-leader) -> aborting click & returning.");
            let _ = switch_to_normal_village(bot, Duration::from_secs(30)).await;
            return Ok(CapitalRoutineOutcome::RaidNeedsStart {
                report: report_before,
            });
        }
        EnterRaidOutcome::NotReady => {
            tracing::info!("Capital routine: raid_map.png not ready (outside Raid Weekend?) -> returning.");
            let _ = switch_to_normal_village(bot, Duration::from_secs(30)).await;
            return Ok(CapitalRoutineOutcome::NotReady {
                report: report_before,
            });
        }
        EnterRaidOutcome::Entered => {}
    }

    let assets = attack::load_capital_attack_assets();
    let mut battles_run = 0u32;
    let mut last_remain: Option<u8> = None;
    let mut no_super_miner = false;
    let mut storage_almost_full = false;
    let mut storage_full_screenshot: Option<std::path::PathBuf> = None;

    for idx in 1..=MAX_CAPITAL_BATTLES_PER_VISIT {
        crate::control::check_control().await?;
        tracing::info!("Capital routine: persiapan battle {}/{}", idx, MAX_CAPITAL_BATTLES_PER_VISIT);

        let entry = prepare_capital_attack_to_attack_now(bot, true, None).await?;
        if entry.remain_attacks.is_some() {
            last_remain = entry.remain_attacks;
        }

        match entry.stage_reached {
            "attack_2_clicked" => {
                crate::control::sleep_control(Duration::from_millis(1200)).await?;
                let battle = attack::run_capital_single_battle(bot, &roi, &assets, None).await?;
                tracing::info!(
                    "Capital routine: battle #{} finished | executed={} miners={} frosts={} returned={} ({:.1}s) note={}",
                    idx,
                    battle.executed,
                    battle.super_miners_deployed,
                    battle.frosts_cast,
                    battle.returned_to_raid_map,
                    battle.elapsed_secs,
                    battle.note
                );
                if battle.executed {
                    battles_run += 1;
                    if let Some(r) = last_remain {
                        last_remain = Some(r.saturating_sub(1));
                    }
                    bot.record_capital_battle(
                        battle.super_miners_deployed,
                        battle.frosts_cast,
                        last_remain,
                    );
                }
                if battle.note == "storage_almost_full" {
                    tracing::warn!("Capital routine: Capital Gold almost full (OkCancelPage after attack_2) -> Cancel & returning.");
                    storage_almost_full = true;
                    let shot = xbemod_common::logs_path("capital_crops").join("capital_gold_almost_full.png");
                    if shot.exists() {
                        storage_full_screenshot = Some(shot);
                    }
                    break;
                }
                if !battle.returned_to_raid_map {
                    tracing::warn!("Capital routine: did not return to CapitalRaidMap after battle -> stopping loop.");
                    break;
                }
                if last_remain == Some(0) {
                    tracing::info!("Capital routine: remaining attacks = 0 -> done.");
                    break;
                }
            }
            "no_super_miner" => {
                tracing::warn!("Capital routine: super_miner.png unavailable -> marking NoSuperMiner & exiting.");
                no_super_miner = true;
                break;
            }
            "storage_almost_full" => {
                tracing::warn!("Capital routine: Capital Gold almost full (OkCancelPage) -> Cancel & returning.");
                storage_almost_full = true;
                storage_full_screenshot = entry.confirm_popup_path;
                break;
            }
            "no_attacks_left" => {
                tracing::info!("Capital routine: RemainAtk=0 (no attacks remaining).");
                last_remain = Some(0);
                break;
            }
            "no_attackable_district" => {
                tracing::info!("Capital routine: no attackable districts (<100%).");
                break;
            }
            other => {
                tracing::warn!("Capital routine: stopped at pre-attack stage={}", other);
                break;
            }
        }
    }

    let mut report_after = None;
    if return_from_raid_map_to_capital(bot, Duration::from_secs(12))
        .await
        .unwrap_or(false)
    {
        if let Ok(screen) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
            let rep = try_read_capital_report_and_cache(bot, &screen, &roi);
            bot.record_capital_hud(&rep);
            report_after = Some(rep);
        }
    }

    let _ = switch_to_normal_village(bot, Duration::from_secs(30)).await;

    if no_super_miner {
        return Ok(CapitalRoutineOutcome::NoSuperMiner {
            battles_run,
            report: report_after.or(report_before),
        });
    }

    if storage_almost_full {
        return Ok(CapitalRoutineOutcome::StorageAlmostFull {
            battles_run,
            report: report_after.or(report_before),
            screenshot_path: storage_full_screenshot,
        });
    }

    Ok(CapitalRoutineOutcome::Completed {
        battles_run,
        remain_attacks: last_remain,
        report_before,
        report_after,
    })
}

#[inline]
pub(crate) fn is_fri_sat_sun(day_of_week: u16) -> bool {
    matches!(day_of_week, 0 | 5 | 6)
}

#[cfg(windows)]
fn local_day_of_week() -> u16 {
    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    st.w_day_of_week
}

#[cfg(not(windows))]
fn local_day_of_week() -> u16 {
    1
}

/// Returns `true` when local PC weekday is Friday (`5`), Saturday (`6`), or Sunday (`0`).
pub fn is_raid_weekend_notify_day() -> bool {
    is_fri_sat_sun(local_day_of_week())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekend_notify_day_matches_fri_sat_sun_only() {
        assert!(is_fri_sat_sun(0)); // Sunday
        assert!(!is_fri_sat_sun(1)); // Monday
        assert!(!is_fri_sat_sun(2)); // Tuesday
        assert!(!is_fri_sat_sun(3)); // Wednesday
        assert!(!is_fri_sat_sun(4)); // Thursday
        assert!(is_fri_sat_sun(5)); // Friday
        assert!(is_fri_sat_sun(6)); // Saturday
    }

    #[test]
    fn parse_destruction_pct_accepts_0_to_100_only() {
        assert_eq!(parse_destruction_pct("0"), Some(0));
        assert_eq!(parse_destruction_pct("42%"), Some(42));
        assert_eq!(parse_destruction_pct("100"), Some(100));
        assert_eq!(parse_destruction_pct("00"), Some(100));
        assert_eq!(parse_destruction_pct("?00"), Some(100));
        assert_eq!(parse_destruction_pct("?42"), None);
        assert_eq!(parse_destruction_pct("101"), None);
        assert_eq!(parse_destruction_pct(""), None);
    }

    #[test]
    fn capital_builder_menu_row_name_rect_tracks_icon_offset() {
        let row = Match {
            x: 623,
            y: 210,
            w: 15,
            h: 4,
            confidence: 0.99,
            scale: 1.0,
        };
        assert_eq!(capital_builder_menu_row_name_rect(&row, 1080, 760), (363, 202, 252, 18));
    }

    #[test]
    fn capital_builder_row_excluded_matches_case_and_space_insensitive() {
        let ex = ["wall", "tomb", "pillar", "ruin"];
        assert!(is_capital_builder_row_excluded("Ruins", &ex));
        assert!(is_capital_builder_row_excluded("Stone Wall", &ex));
        assert!(is_capital_builder_row_excluded("Tombs", &ex));
        assert!(is_capital_builder_row_excluded("AncientPillar", &ex));
        assert!(!is_capital_builder_row_excluded("BombTower", &ex));
        assert!(!is_capital_builder_row_excluded("SpellStorage", &ex));
        assert!(!is_capital_builder_row_excluded("", &ex));
    }

    #[test]
    fn strip_left_popup_border_removes_full_height_line_but_keeps_tall_glyph() {
        let mut img = ImageBuf::from_pixel(40, 18, Rgba([0, 0, 0, 255]));
        // Full-height 1px popup border at x=10
        for y in 0..18 {
            img.put_pixel(10, y, Rgba([220, 220, 220, 255]));
        }
        // 11px tall glyph stem at x=20 (y=3..14)
        for y in 3..14 {
            img.put_pixel(20, y, Rgba([255, 255, 255, 255]));
        }
        strip_left_popup_border(&mut img);
        assert_eq!(img.get_pixel(10, 9).0[0], 0);
        assert_eq!(img.get_pixel(20, 9).0[0], 255);
    }

    #[test]
    fn default_capital_exclude_keywords_skips_ruined_but_keeps_ruins() {
        assert!(is_capital_builder_row_excluded("RuinedWatchtower", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("BigBarbarianStatue", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("StoneWall", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("TheFirstTree", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("Tombs", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(!is_capital_builder_row_excluded("Ruins", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(!is_capital_builder_row_excluded("JumpSpellFactory", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        // i/l equivalence safety
        assert!(is_capital_builder_row_excluded("Plllar", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("TheFlrst", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
        assert!(is_capital_builder_row_excluded("Rulned", &DEFAULT_CAPITAL_EXCLUDE_KEYWORDS));
    }

    #[test]
    fn parse_capital_exclude_keywords_splits_comma_and_newline() {
        let parsed = parse_capital_exclude_keywords("Wall, Tombs,\n  Pillar , , Ruined\r\n");
        assert_eq!(parsed, vec!["Wall", "Tombs", "Pillar", "Ruined"]);
        assert!(parse_capital_exclude_keywords("  , \n ").is_empty());
    }

    #[test]
    fn capital_upgrade_btn_filename_matches_prefix() {
        assert!(is_capital_upgrade_btn_filename("upgrade_button.png"));
        assert!(is_capital_upgrade_btn_filename("upgrade_button_wall.png"));
        assert!(is_capital_upgrade_btn_filename("upgrade_button_2.PNG"));
        assert!(!is_capital_upgrade_btn_filename("cc_gold_upgrade.png"));
        assert!(!is_capital_upgrade_btn_filename("upgrade_button.txt"));
    }
}
