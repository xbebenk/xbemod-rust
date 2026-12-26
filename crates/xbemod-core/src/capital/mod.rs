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
                "Capital: NextRaidCapital menutupi Capital Map ({}/{}) -> tap dismiss {:?} & re-scan tombol Raid",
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

        tracing::warn!("Capital: enter_raid_map dipanggil di luar ClanCapital");
        return Ok(EnterRaidOutcome::NotReady);
    };

    let (state, start_det, raid_det) = detect_capital_raid_state(&screen, &roi);
    match state {
        CapitalRaidState::NeedsStart => {
            tracing::info!(
                "Capital: start_raid.png terdeteksi (conf={:.2}) — Raid Weekend belum di-start Leader/Co-leader; skip tanpa klik",
                start_det.confidence
            );
            Ok(EnterRaidOutcome::NeedsStart)
        }
        CapitalRaidState::Unknown => {
            tracing::warn!("Capital: tombol Raid Map / Start Raid tidak terdeteksi di {:?}", roi.start_raid_rect);
            Ok(EnterRaidOutcome::NotReady)
        }
        CapitalRaidState::Ready => {
            tracing::info!(
                "Capital: raid_map.png terdeteksi (conf={:.2}) -> tap random {:?} masuk CapitalRaidMap",
                raid_det.confidence,
                roi.start_raid_rect
            );
            tap_raid_button(bot, &roi).await?;
            crate::control::sleep_control(Duration::from_millis(1200)).await?;
            if wait_for_capital_raid_map(bot, timeout).await?.is_some() {
                tracing::info!("Capital: berhasil masuk ScreenStep::CapitalRaidMap");
                Ok(EnterRaidOutcome::Entered)
            } else {
                tracing::warn!("Capital: timeout menunggu ScreenStep::CapitalRaidMap");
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
                "Capital: return_to_capital.png ditemukan di ({},{}) conf={:.2} -> tap",
                cx,
                cy,
                m.confidence
            );
            tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        } else if on_raid_map {
            tracing::info!(
                "Capital: return_to_capital.png miss di CapitalRaidMap, gunakan fallback rect {:?}",
                roi.return_home_fallback_rect
            );
            tap_rect_random(&*bot.emulator, roi.return_home_fallback_rect).await?;
        } else {
            tracing::warn!(
                "Capital: RaidMap->Capital attempt {}/{} bukan CapitalRaidMap",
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
                "Capital: berhasil kembali ke ClanCapital (attempt {}/{})",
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
        "Capital: pan kamera ke kiri-bawah (swipe tengah->atas dx={}, dy={})",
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
                "Capital: NextRaidCapital terdeteksi saat menunggu ClanCapital ({}/{}) -> tap dismiss {:?}",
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
                    "Capital: NextRaidCapital terdeteksi saat masuk Capital ({}/{}) -> tap dismiss {:?}",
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
            "switch_to_capital_map: diharapkan MainKind::Normal, terbaca {:?}; batal switch",
            kind
        );
        return Ok(false);
    }

    tracing::info!("Capital: converge_view sebelum pan kamera ke Airship...");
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
                "Capital: airship.png tidak ditemukan di {:?} (attempt {}/{}, tmpl_exists={})",
                roi.airship_search_rect,
                attempt,
                MAX_AIRSHIP_ATTEMPTS,
                det.template_exists
            );
            continue;
        };

        let (cx, cy) = m.center();
        tracing::info!(
            "Capital: Airship ditemukan di ({},{}) conf={:.2} -> tap & tunggu ClanCapital",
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
                "Capital: berhasil masuk {} (attempt {}/{})",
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
                "Capital: berhasil masuk {:?} setelah tap Airship (attempt {}/{})",
                step,
                attempt,
                MAX_AIRSHIP_ATTEMPTS
            );
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }
        tracing::warn!(
            "Capital: belum masuk ClanCapital setelah tap Airship (attempt {}/{}, step={:?})",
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
        "Capital: gagal masuk Clan Capital Map setelah {} percobaan",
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
                "Capital: return_home.png ditemukan di ({},{}) conf={:.2} -> tap",
                cx,
                cy,
                m.confidence
            );
            tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        } else if on_capital {
            tracing::info!(
                "Capital: return_home.png belum match, gunakan fallback rect {:?}",
                roi.return_home_fallback_rect
            );
            tap_rect_random(&*bot.emulator, roi.return_home_fallback_rect).await?;
        } else {
            let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
            tracing::warn!(
                "Capital->Normal attempt {}/{}: layar bukan ClanCapital (step={:?})",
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
                "Capital: berhasil pulang ke MainKind::Normal (attempt {}/{})",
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
        "Capital: gagal pulang ke MainKind::Normal setelah {} percobaan",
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
    for font_name in ["coc-capital", "coc-ms", "coc-Builders"] {
        if !ocr.fonts.contains_key(font_name) {
            let dir = Path::new("assets").join("ocr_symbols").join(font_name);
            if xbemod_vision::assets::is_dir(&dir) {
                if let Err(e) = ocr.load_font(font_name, &dir) {
                    tracing::warn!("Capital: gagal load OCR font {}: {}", font_name, e);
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
        "Capital: attack_1.png ditemukan (conf={:.2}) -> tap random {:?}",
        atk1_hit.as_ref().map(|m| m.confidence).unwrap_or(0.0),
        roi.attack_1_rect
    );
    tap_rect_random(&*bot.emulator, roi.attack_1_rect).await?;
    crate::control::sleep_control(Duration::from_millis(1000)).await?;

    // Wait for AttackNow window via close_attacknow.png in (940, 120, 75, 75),
    // and catch ConfirmAttackWindow ("Capital Gold storage is almost full") before tapping Cancel.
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
        if detect_screen(&analyzer, &attack_now_screen, &bot.screen_cfg) == ScreenStep::ConfirmAttackWindow {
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
                "Capital: ConfirmAttackWindow (Capital Gold almost full) terdeteksi | saved={:?} -> tap Cancel {:?}",
                saved_path,
                bot.screen_cfg.confirm_attack_close
            );
            res.confirm_popup_path = saved_path;
            tap_rect_random(&*bot.emulator, bot.screen_cfg.confirm_attack_close).await?;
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
        tracing::warn!("Capital: super_miner.png TIDAK ditemukan di {:?} -> cancel attack via close_attacknow", roi.super_miner_rect);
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
    /// `ConfirmAttackWindow` ("Capital Gold storage is almost full") appeared after `attack_1.png`;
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
        tracing::warn!("Capital routine: gagal masuk ke Clan Capital Map.");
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
                tracing::info!("Capital routine: langsung di luar ClanCapital (mis. CapitalRaidMap) -> skip HUD awal");
                None
            }
        }
        Err(e) => {
            tracing::warn!("Capital routine: gagal capture HUD awal: {}", e);
            None
        }
    };

    if let Some(ref r) = report_before {
        bot.record_capital_hud(r);
        tracing::info!(
            "Capital routine HUD (awal): gold={:?} medal={:?} trophy={:?}",
            r.cc_gold.value,
            r.cc_medal.value,
            r.cc_trophy.value
        );
    }

    match enter_raid_map(bot, Duration::from_secs(12)).await? {
        EnterRaidOutcome::NeedsStart => {
            tracing::info!("Capital routine: start_raid.png terdeteksi (belum dimulai Leader/Co-leader) -> batal klik & pulang.");
            let _ = switch_to_normal_village(bot, Duration::from_secs(30)).await;
            return Ok(CapitalRoutineOutcome::RaidNeedsStart {
                report: report_before,
            });
        }
        EnterRaidOutcome::NotReady => {
            tracing::info!("Capital routine: raid_map.png tidak siap (di luar Raid Weekend?) -> pulang.");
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
                    "Capital routine: battle #{} selesai | executed={} miners={} frosts={} returned={} ({:.1}s) note={}",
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
                    tracing::warn!("Capital routine: Capital Gold hampir penuh (ConfirmAttackWindow setelah attack_2) -> Cancel & pulang.");
                    storage_almost_full = true;
                    let shot = xbemod_common::logs_path("capital_crops").join("capital_gold_almost_full.png");
                    if shot.exists() {
                        storage_full_screenshot = Some(shot);
                    }
                    break;
                }
                if !battle.returned_to_raid_map {
                    tracing::warn!("Capital routine: tidak kembali ke CapitalRaidMap setelah battle -> stop loop.");
                    break;
                }
                if last_remain == Some(0) {
                    tracing::info!("Capital routine: sisa serangan sudah 0 -> selesai.");
                    break;
                }
            }
            "no_super_miner" => {
                tracing::warn!("Capital routine: super_miner.png tidak tersedia -> tandai NoSuperMiner & keluar.");
                no_super_miner = true;
                break;
            }
            "storage_almost_full" => {
                tracing::warn!("Capital routine: Capital Gold hampir penuh (ConfirmAttackWindow) -> Cancel & pulang.");
                storage_almost_full = true;
                storage_full_screenshot = entry.confirm_popup_path;
                break;
            }
            "no_attacks_left" => {
                tracing::info!("Capital routine: RemainAtk=0 (tidak ada serangan tersisa).");
                last_remain = Some(0);
                break;
            }
            "no_attackable_district" => {
                tracing::info!("Capital routine: tidak ada district attackable (<100%).");
                break;
            }
            other => {
                tracing::warn!("Capital routine: berhenti pada pre-attack stage={}", other);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
