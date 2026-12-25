//! Super Troop barrel detection, scanning, timer checking, and boost activation helpers.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{click_away, click_drag, rand_range, tap};
use crate::helpers::pixels::{draw_rect, draw_text_5x7};
use crate::screen::{
    capture_screen, check_main_screen, detect_screen, is_boost_supertroop_window,
    wait_main_screen_kind, MainKind, ScreenStep,
};
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

/// Search ROI `(x, y, w, h)` for `barrel.png` at top-left of the converged Home Village (`1080x760`).
pub const SUPER_TROOP_BARREL_ROI_XYWH: (i32, i32, u32, u32) = (50, 100, 300, 200);
pub const SUPER_TROOP_BARREL_DIR: &str = "assets/templates/super_troop";
pub const SUPER_TROOP_BARREL_TEMPLATE_PATH: &str = "assets/templates/super_troop/barrel.png";
pub const SUPER_TROOP_BARREL_MIN_CONF: f32 = 0.78;
pub const SUPER_TROOP_BARREL_MAX_RGB_DIFF: f32 = 35.0;
pub const SUPER_TROOP_BARREL_DIAG_CONF: f32 = 0.40;

pub const SUPER_TROOP_OPEN_TIMEOUT: Duration = Duration::from_secs(3);
pub const SUPER_TROOP_OPEN_POLL: Duration = Duration::from_millis(400);

/// Scan ROI `(x, y, w, h)` for Super Troop cards (Rows 1-4) inside `BoostSupertroopWindow`.
pub const SUPER_TROOP_LIST_ROI_XYWH: (i32, i32, u32, u32) = (125, 285, 830, 300);
/// Special lower ROI for Row 5 (`SuperHogRider`), which stays at the bottom after scrolling.
pub const SUPER_TROOP_HOG_ROI_XYWH: (i32, i32, u32, u32) = (120, 460, 800, 200);
pub const SUPER_TROOP_TROOPS_DIR: &str = "assets/templates/super_troop/troops";
pub const SUPER_TROOP_SCROLL_START: (i32, i32) = (535, 510);
pub const SUPER_TROOP_SCROLL_END: (i32, i32) = (535, 300);
pub const SUPER_TROOP_SCROLL_DURATION_MS: u32 = 500;
pub const SUPER_TROOP_SCROLL_SETTLE: Duration = Duration::from_millis(800);
pub const SUPER_TROOP_MAX_SCROLL_PAGES: usize = 25;
pub const SUPER_TROOP_END_DIFF_THRESHOLD: f32 = 1.0;
pub const SUPER_TROOP_CARD_MIN_CONF: f32 = 0.80;
pub const SUPER_TROOP_CARD_DIAG_CONF: f32 = 0.45;
pub const SUPER_TROOP_MAX_SLOTS: usize = 1;

/// Timer suffix glyph templates (`d.png`, `h.png`, `m.png`) inside offset `(cx-50, cy+50, 100, 100)`.
pub const SUPER_TROOP_TIMER_DIR: &str = "assets/templates/super_troop/timer";
pub const SUPER_TROOP_TIMER_ROI_OFFSET: (i32, i32, u32, u32) = (-50, 50, 100, 100);
pub const SUPER_TROOP_TIMER_MIN_CONF: f32 = 0.80;
pub const SUPER_TROOP_TIMER_DIAG_CONF: f32 = 0.50;
pub const SUPER_TROOP_REMAIN_2D_SECS: u64 = 2 * 86_400;
pub const SUPER_TROOP_REMAIN_1D_SECS: u64 = 86_400;

/// Upgrade/boost detail window button ROIs and confirmation pixel checks (`1080x760`).
pub const SUPER_TROOP_UPGRADE_BTNS_ROI_XYWH: (i32, i32, u32, u32) = (500, 600, 400, 100);
pub const SUPER_TROOP_POTION_BTN_ROI_XYWH: (i32, i32, u32, u32) = (510, 610, 160, 70);
pub const SUPER_TROOP_DE_BTN_ROI_XYWH: (i32, i32, u32, u32) = (700, 610, 160, 70);
pub const SUPER_TROOP_POTION_MIN_CHROMA: f32 = 28.0;
pub const SUPER_TROOP_UPGRADE_WAIT_TIMEOUT: Duration = Duration::from_secs(4);
pub const SUPER_TROOP_UPGRADE_WAIT_POLL: Duration = Duration::from_millis(350);
pub const SUPER_TROOP_STEP_DELAY: Duration = Duration::from_secs(1);

pub const SUPER_TROOP_CONFIRM_PIXEL: (i32, i32) = (525, 565);
pub const SUPER_TROOP_CONFIRM_DE_RGB: [u8; 3] = [0x85, 0xCD, 0x2B];
pub const SUPER_TROOP_CONFIRM_POTION_RGB: [u8; 3] = [0x2E, 0x93, 0xD0];
pub const SUPER_TROOP_CONFIRM_TOLERANCE: u8 = 25;
pub const SUPER_TROOP_CONFIRM_CLICK_ROI_XYWH: (i32, i32, u32, u32) = (435, 500, 190, 80);

/// Super Troop template names ordered to match the in-game Clash of Clans list.
pub const SUPER_TROOP_NAMES: &[&str] = &[
    // Row 1
    "SuperBarbarian",
    "SuperArcher",
    "SneakyGoblin",
    "SuperWallBreaker",
    // Row 2
    "SuperGiant",
    "RocketBalloon",
    "SuperWizard",
    "SuperDragon",
    // Row 3
    "InfernoDragon",
    "SuperMinion",
    "SuperValkyrie",
    "SuperWitch",
    // Row 4
    "IceHound",
    "SuperBowler",
    "SuperMiner",
    "SuperYeti",
    // Row 5
    "SuperHogRider",
];

#[inline]
pub fn scan_roi_for_troop(name: &str) -> (i32, i32, u32, u32) {
    if name.eq_ignore_ascii_case("SuperHogRider") {
        SUPER_TROOP_HOG_ROI_XYWH
    } else {
        SUPER_TROOP_LIST_ROI_XYWH
    }
}

#[inline]
pub fn timer_roi_for_center(center: (i32, i32)) -> (i32, i32, u32, u32) {
    (
        center.0 + SUPER_TROOP_TIMER_ROI_OFFSET.0,
        center.1 + SUPER_TROOP_TIMER_ROI_OFFSET.1,
        SUPER_TROOP_TIMER_ROI_OFFSET.2,
        SUPER_TROOP_TIMER_ROI_OFFSET.3,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoostTimerState {
    /// Found `d`, `h`, and `m` -> boosted, record remaining `2d`.
    Days,
    /// Found `h` and `m` (no `d`) -> boosted, record remaining `1d`.
    Hours,
    /// Found `m` only -> boosted, do not record cooldown (re-check next cycle).
    MinutesOnly,
    /// Not detected as boosted.
    NotBoosted,
}

impl BoostTimerState {
    pub fn is_boosted(self) -> bool {
        !matches!(self, BoostTimerState::NotBoosted)
    }

    pub fn record_secs(self) -> Option<u64> {
        match self {
            BoostTimerState::Days => Some(SUPER_TROOP_REMAIN_2D_SECS),
            BoostTimerState::Hours => Some(SUPER_TROOP_REMAIN_1D_SECS),
            BoostTimerState::MinutesOnly | BoostTimerState::NotBoosted => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BoostTimerState::Days => "DAYS(2d)",
            BoostTimerState::Hours => "HOURS(1d)",
            BoostTimerState::MinutesOnly => "MINUTES(recheck)",
            BoostTimerState::NotBoosted => "NOT_BOOSTED",
        }
    }
}

pub fn classify_boost_timer(has_d: bool, has_h: bool, has_m: bool) -> BoostTimerState {
    if has_d && has_h && has_m {
        BoostTimerState::Days
    } else if !has_d && has_h && has_m {
        BoostTimerState::Hours
    } else if !has_d && !has_h && has_m {
        BoostTimerState::MinutesOnly
    } else {
        BoostTimerState::NotBoosted
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoostTimerProbe {
    pub state: BoostTimerState,
    pub roi: (i32, i32, u32, u32),
    pub d_conf: Option<f32>,
    pub h_conf: Option<f32>,
    pub m_conf: Option<f32>,
}

pub struct TimerTemplates {
    pub d: Template,
    pub h: Template,
    pub m: Template,
}

pub fn load_timer_templates() -> Result<std::result::Result<TimerTemplates, String>> {
    let dir = Path::new(SUPER_TROOP_TIMER_DIR);
    let dp = dir.join("d.png");
    let hp = dir.join("h.png");
    let mp = dir.join("m.png");
    for p in [&dp, &hp, &mp] {
        if !xbemod_vision::assets::exists(p) {
            return Ok(Err(p.to_string_lossy().to_string()));
        }
    }
    Ok(Ok(TimerTemplates {
        d: Template::load(&dp)?,
        h: Template::load(&hp)?,
        m: Template::load(&mp)?,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoostMethod {
    Potion,
    DarkElixir,
}

impl BoostMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            BoostMethod::Potion => "Potion",
            BoostMethod::DarkElixir => "DarkElixir",
        }
    }

    pub fn expected_confirm_rgb(self) -> [u8; 3] {
        match self {
            BoostMethod::Potion => SUPER_TROOP_CONFIRM_POTION_RGB,
            BoostMethod::DarkElixir => SUPER_TROOP_CONFIRM_DE_RGB,
        }
    }

    pub fn button_roi(self) -> (i32, i32, u32, u32) {
        match self {
            BoostMethod::Potion => SUPER_TROOP_POTION_BTN_ROI_XYWH,
            BoostMethod::DarkElixir => SUPER_TROOP_DE_BTN_ROI_XYWH,
        }
    }
}

pub const SUPER_TROOP_BAR1_DX: i32 = -8;
pub const SUPER_TROOP_BAR1_DY: i32 = -30;
pub const SUPER_TROOP_BAR_BOX: i32 = 3;
pub const SUPER_TROOP_BAR_TOLERANCE: u8 = 35;
pub const SUPER_TROOP_BAR_COLORS: [[u8; 3]; 3] = [
    [0xF1, 0x61, 0x00], // dy = -28 orange pekat
    [0xF7, 0x79, 0x00], // dy = -29 orange muda
    [0xF7, 0xCB, 0x29], // dy = -30 kuning
];

/// Probe a 3x3 pixel box `(cx - 8, cy - 30)` above the barrel center for an active boost timer bar.
/// Returns `(bar_detected, center_pixel_rgb)`.
pub fn probe_barrel_boost_bar(screen: &Image, cx: i32, cy: i32) -> (bool, Option<[u8; 3]>) {
    let x0 = cx + SUPER_TROOP_BAR1_DX;
    let y0 = cy + SUPER_TROOP_BAR1_DY;
    let center_rgb = pixel_rgb_opt(screen, x0 + 1, y0 + 1);
    let mut found = false;
    for dy in 0..SUPER_TROOP_BAR_BOX {
        for dx in 0..SUPER_TROOP_BAR_BOX {
            if let Some(rgb) = pixel_rgb_opt(screen, x0 + dx, y0 + dy) {
                if SUPER_TROOP_BAR_COLORS
                    .iter()
                    .any(|&ref_rgb| rgb_max_diff(rgb, ref_rgb) <= SUPER_TROOP_BAR_TOLERANCE)
                {
                    found = true;
                    break;
                }
            }
        }
        if found {
            break;
        }
    }
    (found, center_rgb)
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenBarrelOutcome {
    AlreadyOpen,
    AlreadyBoostedByBar {
        template: String,
        barrel_pos: (i32, i32),
        conf: f32,
        bar1_rgb: Option<[u8; 3]>,
    },
    Opened {
        template: String,
        barrel_pos: (i32, i32),
        conf: f32,
        waited_ms: u64,
        bar1_present: bool,
        diag_bar1: Option<[u8; 3]>,
    },
    WindowTimeout {
        template: String,
        barrel_pos: (i32, i32),
        conf: f32,
        waited_ms: u64,
        last_step: ScreenStep,
        px1: Option<[u8; 3]>,
        px2: Option<[u8; 3]>,
    },
    BarrelNotFound {
        best_template: Option<String>,
        best_conf: Option<f32>,
    },
    MissingTemplate(String),
    NotMainNormal(ScreenStep),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SuperTroopMatch {
    pub name: String,
    pub page: usize,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub conf: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlreadyBoostedEntry {
    pub name: String,
    pub page: usize,
    pub timer: BoostTimerProbe,
    pub recorded_expiry: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScanTroopsOutcome {
    Done {
        found: Vec<SuperTroopMatch>,
        missing: Vec<(String, Option<f32>)>,
        pages_scanned: usize,
        reached_end: bool,
    },
    WindowNotOpen(ScreenStep),
    NoTargetsSelected,
    MissingTemplate(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActivateOutcome {
    Activated {
        slot: u32,
        matched: SuperTroopMatch,
        method: BoostMethod,
        potion_avail: bool,
        potion_avg_chroma: f32,
        confirm_rgb: [u8; 3],
        after_step: ScreenStep,
        recorded_expiry: u64,
        already_boosted: Vec<AlreadyBoostedEntry>,
    },
    AllAlreadyBoosted {
        slot: u32,
        already_boosted: Vec<AlreadyBoostedEntry>,
    },
    UpgradeWindowTimeout {
        matched: SuperTroopMatch,
        last_step: ScreenStep,
    },
    ConfirmPixelMismatch {
        matched: SuperTroopMatch,
        method: BoostMethod,
        potion_avail: bool,
        potion_avg_chroma: f32,
        expected: [u8; 3],
        actual: Option<[u8; 3]>,
        max_diff: Option<u8>,
    },
    TroopNotFound {
        missing: Vec<(String, Option<f32>)>,
        already_boosted: Vec<AlreadyBoostedEntry>,
        pages_scanned: usize,
        reached_end: bool,
    },
    WindowNotOpen(ScreenStep),
    NoTargetsSelected,
    MissingTemplate(String),
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn record_boost_expiry(bot: &mut Bot, troop: &str, remain_secs: u64) -> (u32, u64) {
    let slot = bot.current_snapshot_slot();
    let expiry = now_unix_secs().saturating_add(remain_secs);
    bot.config
        .general
        .set_super_troop_boost_expiry(slot, troop, Some(expiry));
    if let Ok(mut t) = bot.telemetry.lock() {
        t.account_super_troop_boosts
            .entry(slot)
            .or_default()
            .insert(troop.to_string(), expiry);
    }
    (slot, expiry)
}

fn pixel_rgb_opt(img: &Image, x: i32, y: i32) -> Option<[u8; 3]> {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return None;
    }
    let p = img.get_pixel(x as u32, y as u32);
    Some([p[0], p[1], p[2]])
}

pub fn fmt_rgb_hex(rgb: Option<[u8; 3]>) -> String {
    match rgb {
        Some([r, g, b]) => format!("#{:02X}{:02X}{:02X}", r, g, b),
        None => "OUT_OF_BOUNDS".to_string(),
    }
}

pub fn rgb_max_diff(a: [u8; 3], b: [u8; 3]) -> u8 {
    let dr = (a[0] as i32 - b[0] as i32).unsigned_abs() as u8;
    let dg = (a[1] as i32 - b[1] as i32).unsigned_abs() as u8;
    let db = (a[2] as i32 - b[2] as i32).unsigned_abs() as u8;
    dr.max(dg).max(db)
}

fn tap_rect_rand_inset(roi: (i32, i32, u32, u32), inset: i32) -> (i32, i32) {
    let x0 = roi.0 + inset;
    let y0 = roi.1 + inset;
    let x1 = roi.0 + roi.2 as i32 - inset;
    let y1 = roi.1 + roi.3 as i32 - inset;
    if x1 <= x0 || y1 <= y0 {
        (roi.0 + roi.2 as i32 / 2, roi.1 + roi.3 as i32 / 2)
    } else {
        (rand_range(x0, x1), rand_range(y0, y1))
    }
}

/// Inspect the Super Potion button ROI `(510, 610, 160, 70)` to detect grey (unavailable) vs colored.
pub fn is_potion_button_available(screen: &Image) -> (bool, f32) {
    let (rx, ry, rw, rh) = SUPER_TROOP_POTION_BTN_ROI_XYWH;
    let inset = 14i32;
    let x0 = (rx + inset).max(0) as u32;
    let y0 = (ry + inset).max(0) as u32;
    let x1 = (rx + rw as i32 - inset).min(screen.width() as i32).max(x0 as i32) as u32;
    let y1 = (ry + rh as i32 - inset).min(screen.height() as i32).max(y0 as i32) as u32;

    let mut chroma_sum = 0u64;
    let mut count = 0u64;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = screen.get_pixel(x, y);
            let max_c = p[0].max(p[1]).max(p[2]);
            let min_c = p[0].min(p[1]).min(p[2]);
            chroma_sum += (max_c - min_c) as u64;
            count += 1;
            x += 2;
        }
        y += 2;
    }
    let avg_chroma = if count == 0 { 0.0 } else { chroma_sum as f32 / count as f32 };
    (avg_chroma >= SUPER_TROOP_POTION_MIN_CHROMA, avg_chroma)
}

fn save_debug_png(img: &Image, filename: &str) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    img.save(dir.join(filename)).is_ok()
}

fn crop_roi(screen: &Image, roi: (i32, i32, u32, u32)) -> (Image, i32, i32) {
    let x0 = roi.0.max(0) as u32;
    let y0 = roi.1.max(0) as u32;
    let x1 = (roi.0 + roi.2 as i32).min(screen.width() as i32).max(x0 as i32) as u32;
    let y1 = (roi.1 + roi.3 as i32).min(screen.height() as i32).max(y0 as i32) as u32;
    (
        image::imageops::crop_imm(screen, x0, y0, x1 - x0, y1 - y0).to_image(),
        x0 as i32,
        y0 as i32,
    )
}

/// Detect `d.png`, `h.png`, `m.png` inside `(cx-50, cy+50, 100, 100)` relative to troop center.
pub fn check_troop_boost_timer(
    screen: &Image,
    troop_name: &str,
    center: (i32, i32),
    tmpls: &TimerTemplates,
    save_overlay: bool,
) -> BoostTimerProbe {
    let roi = timer_roi_for_center(center);
    let (roi_img, ox, oy) = crop_roi(screen, roi);
    let matcher = TemplateMatcher {
        min_confidence: SUPER_TROOP_TIMER_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };

    let scan_glyph = |tmpl: &Template| -> Option<((i32, i32, u32, u32), f32, bool)> {
        matcher
            .find_all(&roi_img, tmpl)
            .into_iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            .map(|m| {
                let rect = (m.x + ox, m.y + oy, m.w, m.h);
                (rect, m.confidence, m.confidence >= SUPER_TROOP_TIMER_MIN_CONF)
            })
    };

    let d_hit = scan_glyph(&tmpls.d);
    let h_hit = scan_glyph(&tmpls.h);
    let m_hit = scan_glyph(&tmpls.m);

    let has_d = d_hit.map(|h| h.2).unwrap_or(false);
    let has_h = h_hit.map(|h| h.2).unwrap_or(false);
    let has_m = m_hit.map(|h| h.2).unwrap_or(false);
    let state = classify_boost_timer(has_d, has_h, has_m);

    let probe = BoostTimerProbe {
        state,
        roi,
        d_conf: d_hit.map(|h| h.1),
        h_conf: h_hit.map(|h| h.1),
        m_conf: m_hit.map(|h| h.1),
    };

    if save_overlay {
        let mut ov = screen.clone();
        draw_rect(&mut ov, roi.0, roi.1, roi.2, roi.3, (0, 220, 255, 255), 2);
        for (ch, hit) in [('d', d_hit), ('h', h_hit), ('m', m_hit)] {
            if let Some(((mx, my, mw, mh), conf, ok)) = hit {
                let col = if ok { (0, 255, 90, 255) } else { (255, 190, 40, 255) };
                draw_rect(&mut ov, mx, my, mw, mh, col, 1);
                draw_text_5x7(&mut ov, mx, (my - 9).max(2), &format!("{}{:.2}", ch, conf), 1, col);
            }
        }
        let lbl = format!("{} {}", troop_name, state.label());
        let lcol = if state.is_boosted() { (0, 255, 90, 255) } else { (255, 100, 100, 255) };
        draw_text_5x7(&mut ov, roi.0, (roi.1 - 10).max(2), &lbl, 1, lcol);
        let _ = save_debug_png(&ov, "super_troop_timer_overlay.png");
    }

    probe
}

fn save_barrel_overlay(
    screen: &Image,
    roi: (i32, i32, u32, u32),
    hit: Option<((i32, i32, u32, u32), f32, bool)>,
) -> bool {
    let mut ov = screen.clone();
    draw_rect(&mut ov, roi.0, roi.1, roi.2, roi.3, (0, 220, 255, 255), 2);
    if let Some(((mx, my, mw, mh), conf, matched)) = hit {
        let col = if matched { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
        draw_rect(&mut ov, mx, my, mw, mh, col, 2);
        let lbl = format!("barrel {:.2}", conf);
        draw_text_5x7(&mut ov, mx, (my - 10).max(2), &lbl, 1, col);
    } else {
        draw_text_5x7(&mut ov, roi.0, (roi.1 - 10).max(2), "barrel MISS", 1, (255, 70, 70, 255));
    }
    save_debug_png(&ov, "super_troop_barrel_overlay.png")
}

fn save_upgrade_overlay(screen: &Image, potion_avail: bool, avg_chroma: f32) -> bool {
    let mut ov = screen.clone();
    let r_all = SUPER_TROOP_UPGRADE_BTNS_ROI_XYWH;
    let r_pot = SUPER_TROOP_POTION_BTN_ROI_XYWH;
    let r_de = SUPER_TROOP_DE_BTN_ROI_XYWH;
    draw_rect(&mut ov, r_all.0, r_all.1, r_all.2, r_all.3, (0, 220, 255, 255), 2);
    let pot_col = if potion_avail { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
    draw_rect(&mut ov, r_pot.0, r_pot.1, r_pot.2, r_pot.3, pot_col, 2);
    draw_text_5x7(
        &mut ov,
        r_pot.0,
        (r_pot.1 - 10).max(2),
        &format!("POT {} ch={:.1}", if potion_avail { "ON" } else { "GREY" }, avg_chroma),
        1,
        pot_col,
    );
    draw_rect(&mut ov, r_de.0, r_de.1, r_de.2, r_de.3, (220, 90, 255, 255), 2);
    draw_text_5x7(&mut ov, r_de.0, (r_de.1 - 10).max(2), "DE", 1, (220, 90, 255, 255));
    save_debug_png(&ov, "super_troop_upgrade_overlay.png")
}

fn mean_abs_rgb_diff(a: &Image, b: &Image) -> f32 {
    if a.width() != b.width() || a.height() != b.height() || a.width() == 0 || a.height() == 0 {
        return f32::MAX;
    }
    let mut sum = 0u64;
    let mut count = 0u64;
    let step = 4usize;
    let mut y = 0u32;
    while y < a.height() {
        let mut x = 0u32;
        while x < a.width() {
            let pa = a.get_pixel(x, y);
            let pb = b.get_pixel(x, y);
            sum += (pa[0] as i32 - pb[0] as i32).unsigned_abs() as u64;
            sum += (pa[1] as i32 - pb[1] as i32).unsigned_abs() as u64;
            sum += (pa[2] as i32 - pb[2] as i32).unsigned_abs() as u64;
            count += 3;
            x += step as u32;
        }
        y += step as u32;
    }
    if count == 0 { 0.0 } else { sum as f32 / count as f32 }
}

fn save_scan_overlay(
    screen: &Image,
    draw_list_roi: bool,
    draw_hog_roi: bool,
    hits: &[(String, (i32, i32, u32, u32), f32, bool)],
    page: usize,
) -> bool {
    let mut ov = screen.clone();
    if draw_list_roi {
        let r = SUPER_TROOP_LIST_ROI_XYWH;
        draw_rect(&mut ov, r.0, r.1, r.2, r.3, (0, 220, 255, 255), 2);
    }
    if draw_hog_roi {
        let r = SUPER_TROOP_HOG_ROI_XYWH;
        draw_rect(&mut ov, r.0, r.1, r.2, r.3, (255, 140, 0, 255), 2);
    }
    for (name, (mx, my, mw, mh), conf, matched) in hits {
        let col = if *matched { (0, 255, 90, 255) } else { (255, 190, 40, 255) };
        draw_rect(&mut ov, *mx, *my, *mw, *mh, col, 2);
        let lbl = format!("{} {:.2}", name, conf);
        draw_text_5x7(&mut ov, *mx, (*my - 10).max(2), &lbl, 1, col);
    }
    save_debug_png(&ov, &format!("super_troop_scan_p{}.png", page))
}

/// Converge (with forced zoom-out) -> locate `barrel.png` in ROI -> tap -> verify `BoostSupertroopWindow`.
fn load_barrel_templates() -> Result<Vec<(String, Template)>> {
    let dir = Path::new(SUPER_TROOP_BARREL_DIR);
    let mut paths: Vec<std::path::PathBuf> = xbemod_vision::assets::list_files(dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|n| {
                    let lower = n.to_ascii_lowercase();
                    lower.starts_with("barrel") && lower.ends_with(".png")
                })
                .unwrap_or(false)
        })
        .collect();
    paths.sort();
    if paths.is_empty() {
        let fallback = Path::new(SUPER_TROOP_BARREL_TEMPLATE_PATH);
        if xbemod_vision::assets::exists(fallback) {
            paths.push(fallback.to_path_buf());
        }
    }
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("barrel.png")
            .to_string();
        out.push((name, Template::load(&p)?));
    }
    Ok(out)
}

pub async fn open_super_troop_window(
    bot: &mut Bot,
    force_save_overlay: bool,
) -> Result<OpenBarrelOutcome> {
    let barrel_tmpls = load_barrel_templates()?;
    if barrel_tmpls.is_empty() {
        return Ok(OpenBarrelOutcome::MissingTemplate(
            SUPER_TROOP_BARREL_TEMPLATE_PATH.to_string(),
        ));
    }

    let analyzer = ColorAnalyzer::new();
    let initial = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_boost_supertroop_window(&analyzer, &initial, &bot.screen_cfg) {
        return Ok(OpenBarrelOutcome::AlreadyOpen);
    }

    let step = detect_screen(&analyzer, &initial, &bot.screen_cfg);
    if step != ScreenStep::MainScreen {
        if let Ok(kind) = wait_main_screen_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(15),
        )
        .await
        {
            if kind != MainKind::Normal {
                return Ok(OpenBarrelOutcome::NotMainNormal(step));
            }
        } else {
            return Ok(OpenBarrelOutcome::NotMainNormal(step));
        }
    } else if check_main_screen(&analyzer, &initial, &bot.screen_cfg) != Some(MainKind::Normal) {
        return Ok(OpenBarrelOutcome::NotMainNormal(step));
    }

    bot.force_zoomout_on_converge = true;
    let cv = crate::village::view::converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    bot.needs_converge = false;
    if !cv.scenery.is_empty() {
        if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&cv.scenery)
            .map(crate::village::scenery::resolve_ref_1080)
        {
            bot.village_diamond = Some(diamond);
        }
    }

    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (roi_img, x0, y0) = crop_roi(&screen, SUPER_TROOP_BARREL_ROI_XYWH);

    let matcher = TemplateMatcher {
        min_confidence: SUPER_TROOP_BARREL_DIAG_CONF,
        scales: vec![0.92, 0.96, 1.0, 1.04],
        ..Default::default()
    };
    let mut scores_dbg: Vec<String> = Vec::with_capacity(barrel_tmpls.len());
    let mut best: Option<(&str, xbemod_vision::Match)> = None;
    let mut best_rejected: Option<(&str, xbemod_vision::Match)> = None;
    let (rw_img, rh_img) = roi_img.dimensions();
    for (name, tmpl) in &barrel_tmpls {
        let (tw, th) = tmpl.image.dimensions();
        let mut raw_hits = matcher.find_all(&roi_img, tmpl);
        raw_hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        if raw_hits.is_empty() {
            scores_dbg.push(format!("{}:none", name));
            continue;
        }
        let mut best_ok_for_tpl: Option<(xbemod_vision::Match, f32)> = None;
        let mut top_rej_for_tpl: Option<(xbemod_vision::Match, f32)> = None;
        for m in raw_hits {
            let cx0 = m.x.max(0) as u32;
            let cy0 = m.y.max(0) as u32;
            let cw = m.w.min(rw_img.saturating_sub(cx0));
            let ch = m.h.min(rh_img.saturating_sub(cy0));
            if cw == 0 || ch == 0 {
                continue;
            }
            let mut patch = image::imageops::crop_imm(&roi_img, cx0, cy0, cw, ch).to_image();
            if cw != tw || ch != th {
                patch = image::imageops::resize(&patch, tw, th, image::imageops::FilterType::Nearest);
            }
            let diff = mean_abs_rgb_diff(&patch, &tmpl.image);
            if diff <= SUPER_TROOP_BARREL_MAX_RGB_DIFF {
                if best_ok_for_tpl.as_ref().map_or(true, |(bm, _)| m.confidence > bm.confidence) {
                    best_ok_for_tpl = Some((m, diff));
                }
            } else if top_rej_for_tpl.as_ref().map_or(true, |(bm, _)| m.confidence > bm.confidence) {
                top_rej_for_tpl = Some((m, diff));
            }
        }
        match (best_ok_for_tpl, top_rej_for_tpl) {
            (Some((m, diff)), _) => {
                scores_dbg.push(format!(
                    "{}:{:.3}@({},{}) diff={:.1}",
                    name, m.confidence, m.x + x0, m.y + y0, diff
                ));
                if best.as_ref().map_or(true, |(_, bm)| m.confidence > bm.confidence) {
                    best = Some((name.as_str(), m));
                }
            }
            (None, Some((m, diff))) => {
                scores_dbg.push(format!(
                    "{}:{:.3}@({},{}) diff={:.1}[REJ-RGB]",
                    name, m.confidence, m.x + x0, m.y + y0, diff
                ));
                if best_rejected.as_ref().map_or(true, |(_, bm)| m.confidence > bm.confidence) {
                    best_rejected = Some((name.as_str(), m));
                }
            }
            (None, None) => scores_dbg.push(format!("{}:none", name)),
        }
    }
    tracing::info!("super_troop: barrel scan zoom={:.3} -> [{}]", cv.zoom, scores_dbg.join(", "));
    let _ = best_rejected;

    let save_dbg =
        force_save_overlay || xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let Some((best_name, m)) = best else {
        if save_dbg {
            let _ = save_barrel_overlay(&screen, SUPER_TROOP_BARREL_ROI_XYWH, None);
        }
        return Ok(OpenBarrelOutcome::BarrelNotFound { best_template: None, best_conf: None });
    };

    let matched = m.confidence >= SUPER_TROOP_BARREL_MIN_CONF;
    let abs_rect = (m.x + x0, m.y + y0, m.w, m.h);
    let (cx, cy) = (abs_rect.0 + abs_rect.2 as i32 / 2, abs_rect.1 + abs_rect.3 as i32 / 2);

    if save_dbg {
        let _ = save_barrel_overlay(
            &screen,
            SUPER_TROOP_BARREL_ROI_XYWH,
            Some((abs_rect, m.confidence, matched)),
        );
    }

    if !matched {
        return Ok(OpenBarrelOutcome::BarrelNotFound {
            best_template: Some(best_name.to_string()),
            best_conf: Some(m.confidence),
        });
    }

    let (bar1_present, bar1_rgb) = probe_barrel_boost_bar(&screen, cx, cy);
    if !force_save_overlay && bar1_present {
        tracing::info!(
            "super_troop: {} at ({},{}) conf={:.3} | bar1_3x3({},{})=true ({}) -> skip opening window",
            best_name,
            cx,
            cy,
            m.confidence,
            cx + SUPER_TROOP_BAR1_DX,
            cy + SUPER_TROOP_BAR1_DY,
            fmt_rgb_hex(bar1_rgb)
        );
        return Ok(OpenBarrelOutcome::AlreadyBoostedByBar {
            template: best_name.to_string(),
            barrel_pos: (cx, cy),
            conf: m.confidence,
            bar1_rgb,
        });
    }
    check_control().await?;
    tracing::info!(
        "super_troop: tap {} at ({},{}) conf={:.3} | bar1_3x3({},{})={} ({})",
        best_name,
        cx,
        cy,
        m.confidence,
        cx + SUPER_TROOP_BAR1_DX,
        cy + SUPER_TROOP_BAR1_DY,
        bar1_present,
        fmt_rgb_hex(bar1_rgb)
    );
    tap(&*bot.emulator, cx, cy).await?;

    let start = Instant::now();
    loop {
        sleep_control(SUPER_TROOP_OPEN_POLL).await?;
        let s = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let waited_ms = start.elapsed().as_millis() as u64;
        if is_boost_supertroop_window(&analyzer, &s, &bot.screen_cfg) {
            if save_dbg {
                let _ = save_debug_png(&s, "super_troop_window_raw.png");
            }
            return Ok(OpenBarrelOutcome::Opened {
                template: best_name.to_string(),
                barrel_pos: (cx, cy),
                conf: m.confidence,
                waited_ms,
                bar1_present,
                diag_bar1: bar1_rgb,
            });
        }
        if start.elapsed() >= SUPER_TROOP_OPEN_TIMEOUT {
            let last_step = detect_screen(&analyzer, &s, &bot.screen_cfg);
            if save_dbg {
                let _ = save_debug_png(&s, "super_troop_window_raw.png");
            }
            let p1 = bot.screen_cfg.boost_supertroop_window[0];
            let p2 = bot.screen_cfg.boost_supertroop_window[1];
            return Ok(OpenBarrelOutcome::WindowTimeout {
                template: best_name.to_string(),
                barrel_pos: (cx, cy),
                conf: m.confidence,
                waited_ms,
                last_step,
                px1: pixel_rgb_opt(&s, p1.x as i32, p1.y as i32),
                px2: pixel_rgb_opt(&s, p2.x as i32, p2.y as i32),
            });
        }
    }
}

/// With `BoostSupertroopWindow` already open, scan for configured Super Troops across scroll pages.
pub async fn scan_super_troops_in_open_window(
    bot: &mut Bot,
    targets: &[String],
    stop_on_first: bool,
    force_save_overlay: bool,
) -> Result<ScanTroopsOutcome> {
    let clean_targets: Vec<String> = targets
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(SUPER_TROOP_MAX_SLOTS)
        .collect();
    if clean_targets.is_empty() {
        return Ok(ScanTroopsOutcome::NoTargetsSelected);
    }

    let mut loaded: Vec<(String, Template)> = Vec::with_capacity(clean_targets.len());
    for name in &clean_targets {
        let rel = format!("{}/{}.png", SUPER_TROOP_TROOPS_DIR, name);
        let path = Path::new(&rel);
        if !xbemod_vision::assets::exists(path) {
            return Ok(ScanTroopsOutcome::MissingTemplate(rel));
        }
        loaded.push((name.clone(), Template::load(path)?));
    }

    let analyzer = ColorAnalyzer::new();
    let matcher = TemplateMatcher {
        min_confidence: SUPER_TROOP_CARD_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let save_dbg =
        force_save_overlay || xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let mut found: Vec<SuperTroopMatch> = Vec::new();
    let mut best_seen: std::collections::HashMap<String, f32> = std::collections::HashMap::new();
    let mut prev_diff_roi: Option<Image> = None;
    let mut pages_scanned = 0usize;
    let mut reached_end = false;

    for page_idx in 0..SUPER_TROOP_MAX_SCROLL_PAGES {
        check_control().await?;
        let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if !is_boost_supertroop_window(&analyzer, &screen, &bot.screen_cfg) {
            return Ok(ScanTroopsOutcome::WindowNotOpen(detect_screen(
                &analyzer,
                &screen,
                &bot.screen_cfg,
            )));
        }

        let (list_roi_img, list_ox, list_oy) = crop_roi(&screen, SUPER_TROOP_LIST_ROI_XYWH);
        if let Some(prev) = &prev_diff_roi {
            let diff = mean_abs_rgb_diff(prev, &list_roi_img);
            if diff < SUPER_TROOP_END_DIFF_THRESHOLD {
                reached_end = true;
                break;
            }
        }
        prev_diff_roi = Some(list_roi_img.clone());
        pages_scanned = page_idx + 1;

        let need_hog = loaded
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("SuperHogRider") && !found.iter().any(|f| f.name == *n));
        let need_list = loaded
            .iter()
            .any(|(n, _)| !n.eq_ignore_ascii_case("SuperHogRider") && !found.iter().any(|f| f.name == *n));
        let hog_crop = if need_hog { Some(crop_roi(&screen, SUPER_TROOP_HOG_ROI_XYWH)) } else { None };

        let mut overlay_hits: Vec<(String, (i32, i32, u32, u32), f32, bool)> = Vec::new();
        for (name, tmpl) in &loaded {
            if found.iter().any(|f| f.name == *name) {
                continue;
            }
            let (roi_ref, ox, oy) = if name.eq_ignore_ascii_case("SuperHogRider") {
                let (ref img, hx, hy) = hog_crop.as_ref().expect("hog crop present");
                (img, *hx, *hy)
            } else {
                (&list_roi_img, list_ox, list_oy)
            };
            if let Some(m) = matcher
                .find_all(roi_ref, tmpl)
                .into_iter()
                .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            {
                let entry = best_seen.entry(name.clone()).or_insert(0.0);
                if m.confidence > *entry {
                    *entry = m.confidence;
                }
                let abs_rect = (m.x + ox, m.y + oy, m.w, m.h);
                let cx = abs_rect.0 + abs_rect.2 as i32 / 2;
                let cy = abs_rect.1 + abs_rect.3 as i32 / 2;
                let matched = m.confidence >= SUPER_TROOP_CARD_MIN_CONF;
                overlay_hits.push((name.clone(), abs_rect, m.confidence, matched));
                if matched {
                    found.push(SuperTroopMatch {
                        name: name.clone(),
                        page: pages_scanned,
                        center: (cx, cy),
                        rect: abs_rect,
                        conf: m.confidence,
                    });
                    if stop_on_first {
                        break;
                    }
                }
            }
        }

        if save_dbg && (pages_scanned == 1 || !overlay_hits.is_empty()) {
            let _ = save_scan_overlay(&screen, need_list, need_hog, &overlay_hits, pages_scanned);
        }
        if (stop_on_first && !found.is_empty()) || found.len() >= loaded.len() {
            break;
        }
        if page_idx + 1 >= SUPER_TROOP_MAX_SCROLL_PAGES {
            break;
        }

        click_drag(
            bot,
            SUPER_TROOP_SCROLL_START.0,
            SUPER_TROOP_SCROLL_START.1,
            SUPER_TROOP_SCROLL_END.0,
            SUPER_TROOP_SCROLL_END.1,
            SUPER_TROOP_SCROLL_DURATION_MS,
        )
        .await;
        sleep_control(SUPER_TROOP_SCROLL_SETTLE).await?;
    }

    let missing: Vec<(String, Option<f32>)> = clean_targets
        .into_iter()
        .filter(|name| !found.iter().any(|f| f.name == *name))
        .map(|name| (name.clone(), best_seen.get(&name).copied()))
        .collect();

    Ok(ScanTroopsOutcome::Done {
        found,
        missing,
        pages_scanned,
        reached_end,
    })
}

/// Full Vision Tester activation flow starting inside `BoostSupertroopWindow`:
/// - Loads `d/h/m` timer templates.
/// - Scans configured troop(s) across scroll pages.
/// - For each matched troop, checks timer in `(cx-50, cy+50, 100, 100)`:
///   - `d+h+m` -> already boosted, record `2d`, skip.
///   - `h+m` -> already boosted, record `1d`, skip.
///   - `m` only -> already boosted, skip (do not record cooldown).
///   - otherwise -> tap troop, wait `UpgradeWindow`, pick Potion/DE, verify `(525,565)`,
///     confirm `(435,500,190,80)`, and record `2d` expiry in config & telemetry.
pub async fn activate_super_troop_from_open_window(
    bot: &mut Bot,
    targets: &[String],
    priority: xbemod_common::config::SuperTroopBoostPriority,
    force_save_overlay: bool,
) -> Result<ActivateOutcome> {
    let clean_targets: Vec<String> = targets
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(SUPER_TROOP_MAX_SLOTS)
        .collect();
    if clean_targets.is_empty() {
        return Ok(ActivateOutcome::NoTargetsSelected);
    }

    let timer_tmpls = match load_timer_templates()? {
        Ok(t) => t,
        Err(missing_path) => return Ok(ActivateOutcome::MissingTemplate(missing_path)),
    };

    let mut loaded: Vec<(String, Template)> = Vec::with_capacity(clean_targets.len());
    for name in &clean_targets {
        let rel = format!("{}/{}.png", SUPER_TROOP_TROOPS_DIR, name);
        let path = Path::new(&rel);
        if !xbemod_vision::assets::exists(path) {
            return Ok(ActivateOutcome::MissingTemplate(rel));
        }
        loaded.push((name.clone(), Template::load(path)?));
    }

    let save_dbg =
        force_save_overlay || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let analyzer = ColorAnalyzer::new();
    let matcher = TemplateMatcher {
        min_confidence: SUPER_TROOP_CARD_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut handled: Vec<String> = Vec::new();
    let mut already_boosted: Vec<AlreadyBoostedEntry> = Vec::new();
    let mut best_seen: std::collections::HashMap<String, f32> = std::collections::HashMap::new();
    let mut prev_diff_roi: Option<Image> = None;
    let mut pages_scanned = 0usize;
    let mut reached_end = false;
    let mut to_activate: Option<SuperTroopMatch> = None;

    for page_idx in 0..SUPER_TROOP_MAX_SCROLL_PAGES {
        check_control().await?;
        let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if !is_boost_supertroop_window(&analyzer, &screen, &bot.screen_cfg) {
            return Ok(ActivateOutcome::WindowNotOpen(detect_screen(
                &analyzer,
                &screen,
                &bot.screen_cfg,
            )));
        }

        let (list_roi_img, list_ox, list_oy) = crop_roi(&screen, SUPER_TROOP_LIST_ROI_XYWH);
        if let Some(prev) = &prev_diff_roi {
            let diff = mean_abs_rgb_diff(prev, &list_roi_img);
            if diff < SUPER_TROOP_END_DIFF_THRESHOLD {
                tracing::info!(
                    "super_troop: reached end of list after page {} (roi_diff={:.2})",
                    pages_scanned,
                    diff
                );
                reached_end = true;
                break;
            }
        }
        prev_diff_roi = Some(list_roi_img.clone());
        pages_scanned = page_idx + 1;

        let need_hog = loaded
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("SuperHogRider") && !handled.contains(n));
        let need_list = loaded
            .iter()
            .any(|(n, _)| !n.eq_ignore_ascii_case("SuperHogRider") && !handled.contains(n));
        let hog_crop = if need_hog { Some(crop_roi(&screen, SUPER_TROOP_HOG_ROI_XYWH)) } else { None };

        let mut overlay_hits: Vec<(String, (i32, i32, u32, u32), f32, bool)> = Vec::new();
        for (name, tmpl) in &loaded {
            if handled.contains(name) {
                continue;
            }
            let (roi_ref, ox, oy) = if name.eq_ignore_ascii_case("SuperHogRider") {
                let (ref img, hx, hy) = hog_crop.as_ref().expect("hog crop present");
                (img, *hx, *hy)
            } else {
                (&list_roi_img, list_ox, list_oy)
            };

            if let Some(m) = matcher
                .find_all(roi_ref, tmpl)
                .into_iter()
                .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            {
                let entry = best_seen.entry(name.clone()).or_insert(0.0);
                if m.confidence > *entry {
                    *entry = m.confidence;
                }
                let abs_rect = (m.x + ox, m.y + oy, m.w, m.h);
                let cx = abs_rect.0 + abs_rect.2 as i32 / 2;
                let cy = abs_rect.1 + abs_rect.3 as i32 / 2;
                let matched_ok = m.confidence >= SUPER_TROOP_CARD_MIN_CONF;
                overlay_hits.push((name.clone(), abs_rect, m.confidence, matched_ok));
                if matched_ok {
                    let hit = SuperTroopMatch {
                        name: name.clone(),
                        page: pages_scanned,
                        center: (cx, cy),
                        rect: abs_rect,
                        conf: m.confidence,
                    };
                    let probe = check_troop_boost_timer(&screen, name, (cx, cy), &timer_tmpls, save_dbg);
                    tracing::info!(
                        "super_troop: {} on page {} @ ({},{}) conf={:.3} | timer d={:?} h={:?} m={:?} => {}",
                        name,
                        pages_scanned,
                        cx,
                        cy,
                        m.confidence,
                        probe.d_conf,
                        probe.h_conf,
                        probe.m_conf,
                        probe.state.label()
                    );
                    handled.push(name.clone());
                    if probe.state.is_boosted() {
                        let recorded_expiry = probe.state.record_secs().map(|secs| {
                            let (slot, exp) = record_boost_expiry(bot, name, secs);
                            tracing::info!(
                                "super_troop: {} already boosted ({}) -> cached slot={} expiry={}",
                                name,
                                probe.state.label(),
                                slot,
                                exp
                            );
                            exp
                        });
                        already_boosted.push(AlreadyBoostedEntry {
                            name: name.clone(),
                            page: pages_scanned,
                            timer: probe,
                            recorded_expiry,
                        });
                    } else {
                        to_activate = Some(hit);
                        break;
                    }
                }
            }
        }

        if save_dbg && (pages_scanned == 1 || !overlay_hits.is_empty()) {
            let _ = save_scan_overlay(&screen, need_list, need_hog, &overlay_hits, pages_scanned);
        }

        if to_activate.is_some() || handled.len() >= loaded.len() {
            break;
        }
        if page_idx + 1 >= SUPER_TROOP_MAX_SCROLL_PAGES {
            break;
        }

        tracing::info!(
            "super_troop: scrolling page {} -> {} ({},{}) -> ({},{})",
            pages_scanned,
            pages_scanned + 1,
            SUPER_TROOP_SCROLL_START.0,
            SUPER_TROOP_SCROLL_START.1,
            SUPER_TROOP_SCROLL_END.0,
            SUPER_TROOP_SCROLL_END.1
        );
        click_drag(
            bot,
            SUPER_TROOP_SCROLL_START.0,
            SUPER_TROOP_SCROLL_START.1,
            SUPER_TROOP_SCROLL_END.0,
            SUPER_TROOP_SCROLL_END.1,
            SUPER_TROOP_SCROLL_DURATION_MS,
        )
        .await;
        sleep_control(SUPER_TROOP_SCROLL_SETTLE).await?;
    }

    let Some(matched) = to_activate else {
        if !already_boosted.is_empty() && handled.len() >= loaded.len() {
            return Ok(ActivateOutcome::AllAlreadyBoosted {
                slot: bot.current_snapshot_slot(),
                already_boosted,
            });
        }
        let missing: Vec<(String, Option<f32>)> = clean_targets
            .into_iter()
            .filter(|name| !handled.contains(name))
            .map(|name| (name.clone(), best_seen.get(&name).copied()))
            .collect();
        return Ok(ActivateOutcome::TroopNotFound {
            missing,
            already_boosted,
            pages_scanned,
            reached_end,
        });
    };

    check_control().await?;
    tracing::info!(
        "super_troop: tap {} at ({},{}) conf={:.3}",
        matched.name,
        matched.center.0,
        matched.center.1,
        matched.conf
    );
    tap(&*bot.emulator, matched.center.0, matched.center.1).await?;
    sleep_control(SUPER_TROOP_STEP_DELAY).await?;

    let start = Instant::now();
    let upgrade_screen = loop {
        let s = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen(&analyzer, &s, &bot.screen_cfg);
        if step == ScreenStep::UpgradeWindow {
            break s;
        }
        if start.elapsed() >= SUPER_TROOP_UPGRADE_WAIT_TIMEOUT {
            if save_dbg {
                let _ = save_debug_png(&s, "super_troop_upgrade_overlay.png");
            }
            return Ok(ActivateOutcome::UpgradeWindowTimeout {
                matched,
                last_step: step,
            });
        }
        sleep_control(SUPER_TROOP_UPGRADE_WAIT_POLL).await?;
    };

    let (potion_avail, potion_avg_chroma) = is_potion_button_available(&upgrade_screen);
    if save_dbg {
        let _ = save_upgrade_overlay(&upgrade_screen, potion_avail, potion_avg_chroma);
    }

    use xbemod_common::config::SuperTroopBoostPriority;
    let (mut method, allow_potion_fallback) = match priority {
        SuperTroopBoostPriority::PotionFirst => {
            if potion_avail {
                (BoostMethod::Potion, false)
            } else {
                tracing::info!(
                    "super_troop: Potion button is grey (avg_chroma={:.1} < {:.1}), falling back to Dark Elixir",
                    potion_avg_chroma,
                    SUPER_TROOP_POTION_MIN_CHROMA
                );
                (BoostMethod::DarkElixir, false)
            }
        }
        SuperTroopBoostPriority::DarkElixirFirst => (BoostMethod::DarkElixir, potion_avail),
    };

    let (bx, by) = tap_rect_rand_inset(method.button_roi(), 12);
    check_control().await?;
    tracing::info!(
        "super_troop: tap {} button at ({},{}) (priority={:?}, potion_avail={}, avg_chroma={:.1})",
        method.as_str(),
        bx,
        by,
        priority,
        potion_avail,
        potion_avg_chroma
    );
    tap(&*bot.emulator, bx, by).await?;
    sleep_control(SUPER_TROOP_STEP_DELAY).await?;

    let mut confirm_screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if save_dbg {
        let _ = save_debug_png(&confirm_screen, "super_troop_confirm_raw.png");
    }

    let mut actual = pixel_rgb_opt(&confirm_screen, SUPER_TROOP_CONFIRM_PIXEL.0, SUPER_TROOP_CONFIRM_PIXEL.1);
    let mut expected = method.expected_confirm_rgb();
    let mut max_diff = actual.map(|rgb| rgb_max_diff(rgb, expected));
    let mut ok = max_diff.map(|d| d <= SUPER_TROOP_CONFIRM_TOLERANCE).unwrap_or(false);

    if !ok && allow_potion_fallback && method == BoostMethod::DarkElixir {
        let retry_step = detect_screen(&analyzer, &confirm_screen, &bot.screen_cfg);
        if retry_step == ScreenStep::UpgradeWindow {
            tracing::info!(
                "super_troop: DE confirm pixel mismatch (actual={} exp={}) while still in UpgradeWindow -> falling back to Potion (avg_chroma={:.1})",
                fmt_rgb_hex(actual),
                fmt_rgb_hex(Some(expected)),
                potion_avg_chroma
            );
            method = BoostMethod::Potion;
            let (px, py) = tap_rect_rand_inset(method.button_roi(), 12);
            check_control().await?;
            tracing::info!("super_troop: tap Potion fallback button at ({},{})", px, py);
            tap(&*bot.emulator, px, py).await?;
            sleep_control(SUPER_TROOP_STEP_DELAY).await?;
            confirm_screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if save_dbg {
                let _ = save_debug_png(&confirm_screen, "super_troop_confirm_raw.png");
            }
            actual = pixel_rgb_opt(&confirm_screen, SUPER_TROOP_CONFIRM_PIXEL.0, SUPER_TROOP_CONFIRM_PIXEL.1);
            expected = method.expected_confirm_rgb();
            max_diff = actual.map(|rgb| rgb_max_diff(rgb, expected));
            ok = max_diff.map(|d| d <= SUPER_TROOP_CONFIRM_TOLERANCE).unwrap_or(false);
        } else {
            tracing::warn!(
                "super_troop: DE confirm pixel mismatch and screen is {:?} (not UpgradeWindow) -> skipping automatic Potion fallback",
                retry_step
            );
        }
    }

    if !ok {
        tracing::warn!(
            "super_troop: confirm pixel ({},{}) mismatch for {} (actual={} exp={} max_diff={:?})",
            SUPER_TROOP_CONFIRM_PIXEL.0,
            SUPER_TROOP_CONFIRM_PIXEL.1,
            method.as_str(),
            fmt_rgb_hex(actual),
            fmt_rgb_hex(Some(expected)),
            max_diff
        );
        return Ok(ActivateOutcome::ConfirmPixelMismatch {
            matched,
            method,
            potion_avail,
            potion_avg_chroma,
            expected,
            actual,
            max_diff,
        });
    }

    let (cx, cy) = tap_rect_rand_inset(SUPER_TROOP_CONFIRM_CLICK_ROI_XYWH, 12);
    check_control().await?;
    tracing::info!(
        "super_troop: confirm pixel OK ({}) -> tap confirm at ({},{})",
        fmt_rgb_hex(actual),
        cx,
        cy
    );
    tap(&*bot.emulator, cx, cy).await?;
    sleep_control(SUPER_TROOP_STEP_DELAY).await?;

    let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if save_dbg {
        let _ = save_debug_png(&after, "super_troop_after_confirm.png");
    }
    let after_step = detect_screen(&analyzer, &after, &bot.screen_cfg);
    let (slot, recorded_expiry) = record_boost_expiry(bot, &matched.name, SUPER_TROOP_REMAIN_2D_SECS);
    tracing::info!(
        "super_troop: ACTIVATED {} -> cached slot={} expiry={} (+2d)",
        matched.name,
        slot,
        recorded_expiry
    );

    Ok(ActivateOutcome::Activated {
        slot,
        matched,
        method,
        potion_avail,
        potion_avg_chroma,
        confirm_rgb: actual.unwrap_or(expected),
        after_step,
        recorded_expiry,
        already_boosted,
    })
}

pub const SUPER_TROOP_CLOSE_XY: (i32, i32) = (940, 125);

/// Close `BoostSupertroopWindow` via close button `(940, 125)` with `click_away` fallback.
pub async fn close_super_troop_window(bot: &mut Bot) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let s = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if !is_boost_supertroop_window(&analyzer, &s, &bot.screen_cfg) {
        return Ok(());
    }
    tracing::info!(
        "super_troop: closing BoostSupertroopWindow at ({},{})",
        SUPER_TROOP_CLOSE_XY.0,
        SUPER_TROOP_CLOSE_XY.1
    );
    tap(&*bot.emulator, SUPER_TROOP_CLOSE_XY.0, SUPER_TROOP_CLOSE_XY.1).await?;
    sleep_control(Duration::from_millis(600)).await?;
    let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_boost_supertroop_window(&analyzer, &after, &bot.screen_cfg) {
        tracing::info!("super_troop: BoostSupertroopWindow still open -> click_away fallback");
        let _ = click_away(&*bot.emulator).await;
        sleep_control(Duration::from_millis(500)).await?;
    }
    Ok(())
}

/// Main-loop routine executed before MV attack:
/// 1. Skips immediately if disabled, empty list, or all selected troops (max 2) have unexpired cache.
/// 2. Opens barrel -> checks `d/h/m` timer -> activates unboosted troop(s) up to 2 -> closes window.
pub async fn ensure_super_troop_boosted_for_bot(bot: &mut Bot) -> Result<()> {
    if !bot.config.village.boost_super_troop {
        return Ok(());
    }
    let targets: Vec<String> = bot
        .config
        .village
        .boost_super_troop_list
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(SUPER_TROOP_MAX_SLOTS)
        .collect();
    if targets.is_empty() {
        return Ok(());
    }

    let slot = bot.current_snapshot_slot();
    let now = now_unix_secs();
    let uncached: Vec<String> = targets
        .iter()
        .filter(|name| !bot.config.general.is_super_troop_boost_cached_active(slot, name, now))
        .cloned()
        .collect();
    if uncached.is_empty() {
        tracing::debug!(
            "super_troop: slot={} all configured troops still cached active ({:?}), skipping barrel",
            slot,
            targets
        );
        return Ok(());
    }

    let priority = bot.config.village.effective_super_troop_priority();
    tracing::info!(
        "super_troop: slot={} checking/boosting {:?} (priority={:?})",
        slot,
        uncached,
        priority
    );
    bot.set_telemetry_step(xbemod_common::tr("step.boost_super_troop"));

    match open_super_troop_window(bot, false).await? {
        OpenBarrelOutcome::AlreadyOpen => {}
        OpenBarrelOutcome::AlreadyBoostedByBar { template, barrel_pos, conf, bar1_rgb } => {
            tracing::info!(
                "super_troop: slot={} already has active boost bar on {} ({},{}) conf={:.3} rgb={} -> skip boost",
                slot,
                template,
                barrel_pos.0,
                barrel_pos.1,
                conf,
                fmt_rgb_hex(bar1_rgb)
            );
            return Ok(());
        }
        OpenBarrelOutcome::Opened { template, barrel_pos, conf, waited_ms, .. } => {
            tracing::info!(
                "super_troop: opened window via {} ({},{}) conf={:.3} in {}ms",
                template, barrel_pos.0, barrel_pos.1, conf, waited_ms
            );
        }
        other => {
            tracing::warn!("super_troop: failed to open BoostSupertroopWindow: {:?}", other);
            return Ok(());
        }
    }

    let mut attempted: Vec<String> = Vec::new();
    for _pass in 0..SUPER_TROOP_MAX_SLOTS {
        let now_loop = now_unix_secs();
        let remaining: Vec<String> = uncached
            .iter()
            .filter(|name| {
                !attempted.contains(name)
                    && !bot
                        .config
                        .general
                        .is_super_troop_boost_cached_active(slot, name, now_loop)
            })
            .cloned()
            .collect();
        if remaining.is_empty() {
            break;
        }
        match activate_super_troop_from_open_window(bot, &remaining, priority, false).await? {
            ActivateOutcome::Activated {
                matched,
                method,
                recorded_expiry,
                after_step,
                already_boosted,
                ..
            } => {
                tracing::info!(
                    "super_troop: activated {} via {} (slot={}, expiry={}, after_step={:?})",
                    matched.name,
                    method.as_str(),
                    slot,
                    recorded_expiry,
                    after_step
                );
                attempted.push(matched.name);
                for b in already_boosted {
                    attempted.push(b.name);
                }
                if after_step != ScreenStep::BoostSupertroopWindow {
                    break;
                }
            }
            ActivateOutcome::AllAlreadyBoosted { already_boosted, .. } => {
                tracing::info!(
                    "super_troop: slot={} remaining targets already boosted ({:?})",
                    slot,
                    already_boosted
                        .iter()
                        .map(|e| format!("{}:{}", e.name, e.timer.state.label()))
                        .collect::<Vec<_>>()
                );
                break;
            }
            other => {
                tracing::warn!("super_troop: activation stopped safely: {:?}", other);
                break;
            }
        }
    }

    if let Err(e) = close_super_troop_window(bot).await {
        tracing::warn!("super_troop: close_super_troop_window error: {}", e);
    }
    Ok(())
}

/// ArmyOverview expired Super Troop `Activate` button template & ROI (`1080x760`).
pub const ARMY_OVERVIEW_ACTIVATE_TEMPLATE: &str = "assets/templates/super_troop/activate.png";
pub const ARMY_OVERVIEW_ACTIVATE_ROI_XYWH: (i32, i32, u32, u32) = (470, 290, 545, 45);
pub const ARMY_OVERVIEW_ACTIVATE_MIN_CONF: f32 = 0.80;
pub const ARMY_OVERVIEW_ACTIVATE_DIAG_CONF: f32 = 0.45;

/// Boost popup window opened from ArmyOverview `Activate` button.
pub const ARMY_OVERVIEW_BOOST_CHECK_PIXEL: (i32, i32) = (820, 180);
pub const ARMY_OVERVIEW_BOOST_CHECK_RGB: [u8; 3] = [0xEB, 0x11, 0x15];
pub const ARMY_OVERVIEW_BOOST_CHECK_TOLERANCE: u8 = 25;

/// Payment template search ROI and tap ROIs inside the ArmyOverview boost popup.
pub const ARMY_OVERVIEW_PAY_SEARCH_ROI_XYWH: (i32, i32, u32, u32) = (325, 500, 420, 90);
pub const ARMY_OVERVIEW_POTION_TEMPLATE: &str = "assets/templates/super_troop/potion_activate_1.png";
pub const ARMY_OVERVIEW_DE_TEMPLATE: &str = "assets/templates/super_troop/dark_elixir_activate_1.png";
pub const ARMY_OVERVIEW_PAY_BTN_MIN_CONF: f32 = 0.78;
pub const ARMY_OVERVIEW_PAY_BTN_DIAG_CONF: f32 = 0.40;
pub const ARMY_OVERVIEW_POTION_CLICK_ROI_XYWH: (i32, i32, u32, u32) = (340, 505, 170, 65);
pub const ARMY_OVERVIEW_DE_CLICK_ROI_XYWH: (i32, i32, u32, u32) = (565, 505, 170, 65);

#[derive(Debug, Clone, PartialEq)]
pub enum ArmyOverviewBoostOutcome {
    ActivateButtonNotFound {
        best_conf: Option<f32>,
    },
    BoostWindowNotOpened {
        activate_pos: (i32, i32),
        activate_conf: f32,
        actual_rgb: Option<[u8; 3]>,
        expected_rgb: [u8; 3],
        max_diff: Option<u8>,
    },
    PaymentButtonNotFound {
        activate_pos: (i32, i32),
        priority: xbemod_common::config::SuperTroopBoostPriority,
        potion_conf: Option<f32>,
        de_conf: Option<f32>,
    },
    PaymentClicked {
        activate_pos: (i32, i32),
        activate_conf: f32,
        check_rgb: [u8; 3],
        method: BoostMethod,
        priority: xbemod_common::config::SuperTroopBoostPriority,
        potion_conf: Option<f32>,
        de_conf: Option<f32>,
        clicked_pos: (i32, i32),
        after_step: ScreenStep,
    },
    MissingTemplate(String),
}

pub fn pick_army_overview_pay_method(
    priority: xbemod_common::config::SuperTroopBoostPriority,
    potion_ok: bool,
    de_ok: bool,
) -> Option<BoostMethod> {
    use xbemod_common::config::SuperTroopBoostPriority;
    match priority {
        SuperTroopBoostPriority::PotionFirst => {
            if potion_ok {
                Some(BoostMethod::Potion)
            } else if de_ok {
                Some(BoostMethod::DarkElixir)
            } else {
                None
            }
        }
        SuperTroopBoostPriority::DarkElixirFirst => {
            if de_ok {
                Some(BoostMethod::DarkElixir)
            } else if potion_ok {
                Some(BoostMethod::Potion)
            } else {
                None
            }
        }
    }
}

fn army_overview_click_roi(method: BoostMethod) -> (i32, i32, u32, u32) {
    match method {
        BoostMethod::Potion => ARMY_OVERVIEW_POTION_CLICK_ROI_XYWH,
        BoostMethod::DarkElixir => ARMY_OVERVIEW_DE_CLICK_ROI_XYWH,
    }
}

fn save_army_activate_overlay(
    screen: &Image,
    hit: Option<((i32, i32, u32, u32), f32, bool)>,
) -> bool {
    let mut ov = screen.clone();
    let r = ARMY_OVERVIEW_ACTIVATE_ROI_XYWH;
    draw_rect(&mut ov, r.0, r.1, r.2, r.3, (0, 220, 255, 255), 2);
    if let Some(((mx, my, mw, mh), conf, ok)) = hit {
        let col = if ok { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
        draw_rect(&mut ov, mx, my, mw, mh, col, 2);
        draw_text_5x7(&mut ov, mx, (my - 10).max(2), &format!("act {:.2}", conf), 1, col);
    } else {
        draw_text_5x7(&mut ov, r.0, (r.1 - 10).max(2), "activate MISS", 1, (255, 70, 70, 255));
    }
    save_debug_png(&ov, "army_st_activate_overlay.png")
}

fn save_army_pay_overlay(
    screen: &Image,
    potion_hit: Option<((i32, i32, u32, u32), f32, bool)>,
    de_hit: Option<((i32, i32, u32, u32), f32, bool)>,
) -> bool {
    let mut ov = screen.clone();
    let rs = ARMY_OVERVIEW_PAY_SEARCH_ROI_XYWH;
    let rp = ARMY_OVERVIEW_POTION_CLICK_ROI_XYWH;
    let rd = ARMY_OVERVIEW_DE_CLICK_ROI_XYWH;
    draw_rect(&mut ov, rs.0, rs.1, rs.2, rs.3, (0, 220, 255, 255), 2);
    draw_rect(&mut ov, rp.0, rp.1, rp.2, rp.3, (70, 170, 255, 255), 1);
    draw_rect(&mut ov, rd.0, rd.1, rd.2, rd.3, (220, 90, 255, 255), 1);
    if let Some(((mx, my, mw, mh), conf, ok)) = potion_hit {
        let col = if ok { (0, 255, 90, 255) } else { (255, 190, 40, 255) };
        draw_rect(&mut ov, mx, my, mw, mh, col, 2);
        draw_text_5x7(&mut ov, rp.0, (rp.1 - 10).max(2), &format!("POT {:.2}", conf), 1, col);
    } else {
        draw_text_5x7(&mut ov, rp.0, (rp.1 - 10).max(2), "POT MISS", 1, (255, 70, 70, 255));
    }
    if let Some(((mx, my, mw, mh), conf, ok)) = de_hit {
        let col = if ok { (0, 255, 90, 255) } else { (255, 190, 40, 255) };
        draw_rect(&mut ov, mx, my, mw, mh, col, 2);
        draw_text_5x7(&mut ov, rd.0, (rd.1 - 10).max(2), &format!("DE {:.2}", conf), 1, col);
    } else {
        draw_text_5x7(&mut ov, rd.0, (rd.1 - 10).max(2), "DE MISS", 1, (255, 70, 70, 255));
    }
    save_debug_png(&ov, "army_st_pay_overlay.png")
}

/// Detect expired Super Troop `Activate` button in `ArmyOverviewWindow`, tap it, wait 1s,
/// verify popup pixel `(820,180) == #EB1115`, scan `potion_activate_1.png` / `dark_elixir_activate_1.png`
/// inside `(325,500,420,90)`, and tap the chosen button ROI (returns directly to ArmyOverviewWindow once boosted).
pub async fn try_boost_super_troop_in_army_overview(
    bot: &mut Bot,
    priority: xbemod_common::config::SuperTroopBoostPriority,
    force_save_overlay: bool,
) -> Result<ArmyOverviewBoostOutcome> {
    for rel in [
        ARMY_OVERVIEW_ACTIVATE_TEMPLATE,
        ARMY_OVERVIEW_POTION_TEMPLATE,
        ARMY_OVERVIEW_DE_TEMPLATE,
    ] {
        if !xbemod_vision::assets::exists(Path::new(rel)) {
            return Ok(ArmyOverviewBoostOutcome::MissingTemplate(rel.to_string()));
        }
    }

    let activate_tmpl = Template::load(Path::new(ARMY_OVERVIEW_ACTIVATE_TEMPLATE))?;
    let potion_tmpl = Template::load(Path::new(ARMY_OVERVIEW_POTION_TEMPLATE))?;
    let de_tmpl = Template::load(Path::new(ARMY_OVERVIEW_DE_TEMPLATE))?;

    let save_dbg =
        force_save_overlay || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (act_roi, act_ox, act_oy) = crop_roi(&screen, ARMY_OVERVIEW_ACTIVATE_ROI_XYWH);

    let act_matcher = TemplateMatcher {
        min_confidence: ARMY_OVERVIEW_ACTIVATE_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let act_hit = act_matcher
        .find_all(&act_roi, &activate_tmpl)
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
        .map(|m| {
            let rect = (m.x + act_ox, m.y + act_oy, m.w, m.h);
            (rect, m.confidence, m.confidence >= ARMY_OVERVIEW_ACTIVATE_MIN_CONF)
        });

    if save_dbg {
        let _ = save_army_activate_overlay(&screen, act_hit);
    }

    let Some(((ax, ay, aw, ah), activate_conf, true)) = act_hit else {
        let best_conf = act_hit.map(|h| h.1);
        tracing::debug!(
            "super_troop: army overview activate.png not found (best_conf={:?})",
            best_conf
        );
        return Ok(ArmyOverviewBoostOutcome::ActivateButtonNotFound { best_conf });
    };

    let activate_pos = (ax + aw as i32 / 2, ay + ah as i32 / 2);
    check_control().await?;
    tracing::info!(
        "super_troop: army overview tap activate.png at ({},{}) conf={:.3}",
        activate_pos.0,
        activate_pos.1,
        activate_conf
    );
    tap(&*bot.emulator, activate_pos.0, activate_pos.1).await?;
    sleep_control(SUPER_TROOP_STEP_DELAY).await?;

    let popup = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if save_dbg {
        let _ = save_debug_png(&popup, "army_st_popup_raw.png");
    }

    let actual_rgb = pixel_rgb_opt(
        &popup,
        ARMY_OVERVIEW_BOOST_CHECK_PIXEL.0,
        ARMY_OVERVIEW_BOOST_CHECK_PIXEL.1,
    );
    let expected_rgb = ARMY_OVERVIEW_BOOST_CHECK_RGB;
    let max_diff = actual_rgb.map(|rgb| rgb_max_diff(rgb, expected_rgb));
    let popup_ok = max_diff
        .map(|d| d <= ARMY_OVERVIEW_BOOST_CHECK_TOLERANCE)
        .unwrap_or(false);
    if !popup_ok {
        tracing::warn!(
            "super_troop: army overview popup pixel ({},{}) mismatch (actual={} exp={} max_diff={:?})",
            ARMY_OVERVIEW_BOOST_CHECK_PIXEL.0,
            ARMY_OVERVIEW_BOOST_CHECK_PIXEL.1,
            fmt_rgb_hex(actual_rgb),
            fmt_rgb_hex(Some(expected_rgb)),
            max_diff
        );
        return Ok(ArmyOverviewBoostOutcome::BoostWindowNotOpened {
            activate_pos,
            activate_conf,
            actual_rgb,
            expected_rgb,
            max_diff,
        });
    }

    let (pay_roi, pay_ox, pay_oy) = crop_roi(&popup, ARMY_OVERVIEW_PAY_SEARCH_ROI_XYWH);
    let pay_matcher = TemplateMatcher {
        min_confidence: ARMY_OVERVIEW_PAY_BTN_DIAG_CONF,
        scales: vec![1.0],
        ..Default::default()
    };
    let scan_pay = |tmpl: &Template| -> Option<((i32, i32, u32, u32), f32, bool)> {
        pay_matcher
            .find_all(&pay_roi, tmpl)
            .into_iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            .map(|m| {
                let rect = (m.x + pay_ox, m.y + pay_oy, m.w, m.h);
                (rect, m.confidence, m.confidence >= ARMY_OVERVIEW_PAY_BTN_MIN_CONF)
            })
    };

    let potion_hit = scan_pay(&potion_tmpl);
    let de_hit = scan_pay(&de_tmpl);
    let potion_conf = potion_hit.map(|h| h.1);
    let de_conf = de_hit.map(|h| h.1);
    let potion_ok = potion_hit.map(|h| h.2).unwrap_or(false);
    let de_ok = de_hit.map(|h| h.2).unwrap_or(false);

    if save_dbg {
        let _ = save_army_pay_overlay(&popup, potion_hit, de_hit);
    }

    tracing::info!(
        "super_troop: army overview popup OK ({}) | priority={:?} potion_conf={:?}({}) de_conf={:?}({})",
        fmt_rgb_hex(actual_rgb),
        priority,
        potion_conf,
        potion_ok,
        de_conf,
        de_ok
    );

    let Some(method) = pick_army_overview_pay_method(priority, potion_ok, de_ok) else {
        return Ok(ArmyOverviewBoostOutcome::PaymentButtonNotFound {
            activate_pos,
            priority,
            potion_conf,
            de_conf,
        });
    };

    let clicked_pos = tap_rect_rand_inset(army_overview_click_roi(method), 10);
    check_control().await?;
    tracing::info!(
        "super_troop: army overview tap {} ROI at ({},{})",
        method.as_str(),
        clicked_pos.0,
        clicked_pos.1
    );
    tap(&*bot.emulator, clicked_pos.0, clicked_pos.1).await?;
    sleep_control(SUPER_TROOP_STEP_DELAY).await?;

    let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if save_dbg {
        let _ = save_debug_png(&after, "army_st_after_pay.png");
    }
    let analyzer = ColorAnalyzer::new();
    let after_step = detect_screen(&analyzer, &after, &bot.screen_cfg);

    Ok(ArmyOverviewBoostOutcome::PaymentClicked {
        activate_pos,
        activate_conf,
        check_rgb: actual_rgb.unwrap_or(expected_rgb),
        method,
        priority,
        potion_conf,
        de_conf,
        clicked_pos,
        after_step,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn army_overview_pay_method_respects_priority() {
        use xbemod_common::config::SuperTroopBoostPriority as P;
        assert_eq!(pick_army_overview_pay_method(P::PotionFirst, true, true), Some(BoostMethod::Potion));
        assert_eq!(pick_army_overview_pay_method(P::PotionFirst, false, true), Some(BoostMethod::DarkElixir));
        assert_eq!(pick_army_overview_pay_method(P::PotionFirst, false, false), None);

        assert_eq!(pick_army_overview_pay_method(P::DarkElixirFirst, true, true), Some(BoostMethod::DarkElixir));
        assert_eq!(pick_army_overview_pay_method(P::DarkElixirFirst, true, false), Some(BoostMethod::Potion));
        assert_eq!(pick_army_overview_pay_method(P::DarkElixirFirst, false, false), None);
    }

    #[test]
    fn fmt_rgb_hex_formats_values() {
        assert_eq!(fmt_rgb_hex(Some([0xBD, 0x23, 0x24])), "#BD2324");
        assert_eq!(fmt_rgb_hex(Some([0xD0, 0x19, 0x1D])), "#D0191D");
        assert_eq!(fmt_rgb_hex(None), "OUT_OF_BOUNDS");
    }

    #[test]
    fn coc_order_and_rois() {
        assert_eq!(SUPER_TROOP_NAMES.len(), 17);
        assert_eq!(SUPER_TROOP_NAMES[0], "SuperBarbarian");
        assert_eq!(SUPER_TROOP_NAMES[16], "SuperHogRider");
        assert_eq!(scan_roi_for_troop("SuperHogRider"), SUPER_TROOP_HOG_ROI_XYWH);
        assert_eq!(scan_roi_for_troop("SuperBowler"), SUPER_TROOP_LIST_ROI_XYWH);
        assert_eq!(timer_roi_for_center((251, 416)), (201, 466, 100, 100));
    }

    #[test]
    fn boost_timer_classification_rules() {
        let s_days = classify_boost_timer(true, true, true);
        assert_eq!(s_days, BoostTimerState::Days);
        assert!(s_days.is_boosted());
        assert_eq!(s_days.record_secs(), Some(2 * 86_400));

        let s_hours = classify_boost_timer(false, true, true);
        assert_eq!(s_hours, BoostTimerState::Hours);
        assert!(s_hours.is_boosted());
        assert_eq!(s_hours.record_secs(), Some(86_400));

        let s_mins = classify_boost_timer(false, false, true);
        assert_eq!(s_mins, BoostTimerState::MinutesOnly);
        assert!(s_mins.is_boosted());
        assert_eq!(s_mins.record_secs(), None);

        let s_none = classify_boost_timer(false, false, false);
        assert_eq!(s_none, BoostTimerState::NotBoosted);
        assert!(!s_none.is_boosted());
        assert_eq!(s_none.record_secs(), None);
    }

    #[test]
    fn potion_button_grey_vs_colored() {
        let mut grey = Image::new(1080, 760);
        for p in grey.pixels_mut() {
            *p = Rgba([120, 120, 120, 255]);
        }
        assert!(!is_potion_button_available(&grey).0);

        let mut blue = Image::new(1080, 760);
        for p in blue.pixels_mut() {
            *p = Rgba([0x2E, 0x93, 0xD0, 255]);
        }
        assert!(is_potion_button_available(&blue).0);
    }

    #[test]
    fn barrel_boost_bar_3x3_probe_detects_orange_yellow_and_ignores_grass() {
        let grass = Image::from_pixel(300, 300, Rgba([0x8F, 0xA8, 0x51, 255]));
        assert!(!probe_barrel_boost_bar(&grass, 197, 217).0);

        let mut active = grass.clone();
        for dx in 0..3 {
            active.put_pixel((197 - 8 + dx) as u32, (217 - 30) as u32, Rgba([0xF7, 0xCB, 0x29, 255]));
            active.put_pixel((197 - 8 + dx) as u32, (217 - 29) as u32, Rgba([0xF7, 0x79, 0x00, 255]));
            active.put_pixel((197 - 8 + dx) as u32, (217 - 28) as u32, Rgba([0xF1, 0x61, 0x00, 255]));
        }
        let (ok, center) = probe_barrel_boost_bar(&active, 197, 217);
        assert!(ok);
        assert_eq!(center, Some([0xF7, 0x79, 0x00]));
    }
}