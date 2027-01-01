//! Free Magic Items (24h expiring bonus items):
//! 1. Ensure `MainScreen` with `MainKind::Normal`.
//! 2. Scan `assets/templates/collect/free_magic_box.png` in ROI `(630, 685, 200, 60)` -> `(bx, by)`.
//! 3. Check red badge pixel at `(bx + 35, by - 8)` == `#CB1D36` (±20).
//! 4. Tap box rect `(bx - 15, by - 20, 60, 55)` and wait 1s for popup.
//! 5. Scan ALL matches of `assets/templates/collect/use_free_magic.png` (2D NMS)
//!    inside rect `(bx - 330, by - 188, 380, 50)`, sorted by `x` DESC (rightmost first).
//! 6. Tap item rect `(u.x, u.y + 18, 75, 52)` and wait 1s for confirm popup.
//! 7. Scan `assets/templates/collect/use_free_magic_confirm.png` in ROI `(635, 545, 200, 70)`.
//!    - Dry-run: skip final confirm tap.
//!    - Live: tap confirm when matched, or notify Discord `ManualAction` if unavailable.
//! 8. Dismiss popup with `click_away`.

use crate::bot::Bot;
use crate::control::sleep_control;
use crate::helpers::click::{click_away, tap_rect_random};
use crate::helpers::pixels::draw_rect;
use crate::notify::{save_temp_image_png, NotifyEvent, NotifyMessage, NotifySeverity};
use crate::screen::{capture_screen, check_main_screen, MainKind};
use anyhow::{Context, Result};
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const FREE_MAGIC_BOX_ROI: (i32, i32, i32, i32) = (630, 685, 200, 60);
pub const FREE_MAGIC_BOX_TEMPLATE_PATH: &str = "assets/templates/collect/free_magic_box.png";
pub const FREE_MAGIC_BOX_MIN_CONF: f32 = 0.75;
pub const FREE_MAGIC_BOX_DIAG_CONF: f32 = 0.40;

// Relative to matched box top-left `(bx, by)`
pub const BADGE_OFFSET_X: i32 = 35;
pub const BADGE_OFFSET_Y: i32 = -8;
pub const BADGE_RGB: [u8; 3] = [0xCB, 0x1D, 0x36];
pub const BADGE_COLOR_TOL: u8 = 20;

pub const BOX_CLICK_OFFSET_X: i32 = -15;
pub const BOX_CLICK_OFFSET_Y: i32 = -20;
pub const BOX_CLICK_W: u32 = 60;
pub const BOX_CLICK_H: u32 = 55;
pub const POPUP_OPEN_DELAY: Duration = Duration::from_secs(1);

// Relative to `(bx, by)` — stored as `(dx, dy, w, h)` covering all 4 tray cards.
pub const USE_BTN_REL_ROI: (i32, i32, i32, i32) = (-440, -188, 500, 55);
pub const USE_BTN_TEMPLATE_PATH: &str = "assets/templates/collect/use_free_magic.png";
pub const USE_BTN_MIN_CONF: f32 = 0.80;
pub const USE_BTN_DIAG_CONF: f32 = 0.50;

// `Full!` ribbon template inside the same tray scan rect.
pub const FULL_BTN_TEMPLATE_PATH: &str = "assets/templates/collect/full_free_magic.png";
pub const FULL_BTN_MIN_CONF: f32 = 0.80;
pub const FULL_BTN_DIAG_CONF: f32 = 0.50;

// Relative to matched `full_free_magic.png` top-left (card body below the `Full!` ribbon).
pub const FULL_ITEM_CLICK_OFFSET_X: i32 = 0;
pub const FULL_ITEM_CLICK_OFFSET_Y: i32 = 20;
pub const FULL_ITEM_CLICK_W: u32 = 70;
pub const FULL_ITEM_CLICK_H: u32 = 55;
pub const FULL_OPEN_DELAY: Duration = Duration::from_secs(1);

// Item detail modal red `Sell` button (`#F61E22`, probed 8664/10000 = 86.64% at tol=15).
pub const SELL_BTN_ROI: (i32, i32, i32, i32) = (240, 560, 200, 50);
pub const SELL_BTN_RGB: [u8; 3] = [0xF6, 0x1E, 0x22];
pub const SELL_BTN_TOL: u8 = 20;
pub const SELL_BTN_MIN_RATIO: f32 = 0.60;
pub const SELL_CONFIRM_OPEN_DELAY: Duration = Duration::from_secs(1);

// `Sell Magic Item` confirm popup green `Okay` button (`#6DBC20`, probed 4498/4500 = 99.96% at tol=15).
pub const SELL_OKAY_ROI: (i32, i32, i32, i32) = (570, 500, 180, 25);
pub const SELL_OKAY_RGB: [u8; 3] = [0x6D, 0xBC, 0x20];
pub const SELL_OKAY_TOL: u8 = 20;
pub const SELL_OKAY_MIN_RATIO: f32 = 0.60;
const SOLD_NOTIFY_COOLDOWN: Duration = Duration::from_secs(60);

// Relative to matched `use_free_magic.png` top-left `(u.x, u.y)` (centered inside card icon body, clear of left/right card gaps & top/bottom edges)
pub const USE_ITEM_CLICK_OFFSET_X: i32 = 0;
pub const USE_ITEM_CLICK_OFFSET_Y: i32 = 18;
pub const USE_ITEM_CLICK_W: u32 = 75;
pub const USE_ITEM_CLICK_H: u32 = 52;
pub const CONFIRM_OPEN_DELAY: Duration = Duration::from_secs(1);

// Confirm popup final button scan ROI (`xywh`)
pub const CONFIRM_SCAN_ROI: (i32, i32, i32, i32) = (635, 545, 200, 70);
pub const CONFIRM_TEMPLATE_PATH: &str = "assets/templates/collect/use_free_magic_confirm.png";
pub const CONFIRM_MIN_CONF: f32 = 0.80;
pub const CONFIRM_DIAG_CONF: f32 = 0.50;

const MANUAL_NOTIFY_COOLDOWN: Duration = Duration::from_secs(4 * 3600);
const DISMISS_DELAY: Duration = Duration::from_millis(450);

#[inline]
fn rect_xywh_to_xyxy(r: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    (r.0, r.1, r.0 + r.2, r.1 + r.3)
}

fn pixel_hex(img: &Image, x: i32, y: i32) -> String {
    if x < 0 || y < 0 || x as u32 >= img.width() || y as u32 >= img.height() {
        return "OOB".to_string();
    }
    let p = img.get_pixel(x as u32, y as u32);
    format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
}

#[derive(Debug, Clone, Copy)]
pub struct FreeMagicBoxHit {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub confidence: f32,
    pub matched: bool,
}

impl FreeMagicBoxHit {
    pub fn center(&self) -> (i32, i32) {
        (self.x + (self.w as i32) / 2, self.y + (self.h as i32) / 2)
    }

    pub fn badge_point(&self) -> (i32, i32) {
        (self.x + BADGE_OFFSET_X, self.y + BADGE_OFFSET_Y)
    }

    pub fn click_rect(&self) -> (i32, i32, u32, u32) {
        (
            self.x + BOX_CLICK_OFFSET_X,
            self.y + BOX_CLICK_OFFSET_Y,
            BOX_CLICK_W,
            BOX_CLICK_H,
        )
    }

    pub fn use_btn_scan_rect(&self) -> (i32, i32, i32, i32) {
        (
            self.x + USE_BTN_REL_ROI.0,
            self.y + USE_BTN_REL_ROI.1,
            USE_BTN_REL_ROI.2,
            USE_BTN_REL_ROI.3,
        )
    }

    pub fn format_coords(&self) -> String {
        let (cx, cy) = self.center();
        let (rx, ry, _, _) = FREE_MAGIC_BOX_ROI;
        let status = if self.matched { "MATCH" } else { "NEAR-MISS" };
        format!(
            "{} pos=({}, {}) size={}x{} center=({}, {}) rel_roi=({}, {}) conf={:.3}",
            status,
            self.x,
            self.y,
            self.w,
            self.h,
            cx,
            cy,
            self.x - rx,
            self.y - ry,
            self.confidence
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UseButtonHit {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub confidence: f32,
}

impl UseButtonHit {
    pub fn center(&self) -> (i32, i32) {
        (self.x + (self.w as i32) / 2, self.y + (self.h as i32) / 2)
    }

    pub fn item_click_rect(&self) -> (i32, i32, u32, u32) {
        (
            self.x + USE_ITEM_CLICK_OFFSET_X,
            self.y + USE_ITEM_CLICK_OFFSET_Y,
            USE_ITEM_CLICK_W,
            USE_ITEM_CLICK_H,
        )
    }

    pub fn full_item_click_rect(&self) -> (i32, i32, u32, u32) {
        (
            self.x + FULL_ITEM_CLICK_OFFSET_X,
            self.y + FULL_ITEM_CLICK_OFFSET_Y,
            FULL_ITEM_CLICK_W,
            FULL_ITEM_CLICK_H,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ConfirmButtonHit {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub confidence: f32,
    pub matched: bool,
}

impl ConfirmButtonHit {
    pub fn click_rect(&self) -> (i32, i32, u32, u32) {
        (self.x, self.y, self.w, self.h)
    }

    pub fn center(&self) -> (i32, i32) {
        (self.x + (self.w as i32) / 2, self.y + (self.h as i32) / 2)
    }
}

/// Check red notification badge at `(box.x + 35, box.y - 8)` against `#CB1D36 ± 20`.
pub fn check_free_magic_badge(screen: &Image, box_hit: &FreeMagicBoxHit) -> (bool, (i32, i32), String) {
    let (px, py) = box_hit.badge_point();
    let hex = pixel_hex(screen, px, py);
    if px < 0 || py < 0 || px as u32 >= screen.width() || py as u32 >= screen.height() {
        return (false, (px, py), hex);
    }
    let analyzer = ColorAnalyzer::new();
    let target = Rgba([BADGE_RGB[0], BADGE_RGB[1], BADGE_RGB[2], 255]);
    let ok = analyzer.color_at(screen, px as u32, py as u32, target, BADGE_COLOR_TOL);
    (ok, (px, py), hex)
}

/// Scan `free_magic_box.png` inside `FREE_MAGIC_BOX_ROI`.
pub fn find_free_magic_box(screen: &Image, tmpl: &Template) -> Option<FreeMagicBoxHit> {
    let cache = TemplateMatcher::prepare_region_cache(screen, rect_xywh_to_xyxy(FREE_MAGIC_BOX_ROI))?;
    let matcher = TemplateMatcher {
        min_confidence: FREE_MAGIC_BOX_MIN_CONF,
        ..Default::default()
    };
    if let Some(m) = matcher.find_best_region_cached(&cache, tmpl) {
        return Some(FreeMagicBoxHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
            matched: true,
        });
    }
    let diag = TemplateMatcher {
        min_confidence: FREE_MAGIC_BOX_DIAG_CONF,
        ..Default::default()
    };
    diag.find_best_region_cached(&cache, tmpl).map(|m| FreeMagicBoxHit {
        x: m.x,
        y: m.y,
        w: tmpl.image.width(),
        h: tmpl.image.height(),
        confidence: m.confidence,
        matched: false,
    })
}

/// Scan ALL `use_free_magic.png` buttons inside `scan_rect` (`xywh`) using 2D NMS.
/// Hits are sorted by **`x` descending** (rightmost item first).
pub fn find_all_use_buttons(
    screen: &Image,
    scan_rect: (i32, i32, i32, i32),
    tmpl: &Template,
) -> (Vec<UseButtonHit>, Option<UseButtonHit>) {
    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, rect_xywh_to_xyxy(scan_rect)) else {
        return (Vec::new(), None);
    };
    let matcher = TemplateMatcher {
        min_confidence: USE_BTN_MIN_CONF,
        ..Default::default()
    };
    let mut hits: Vec<UseButtonHit> = matcher
        .find_all_region_cached_nms(&cache, tmpl)
        .into_iter()
        .map(|m| UseButtonHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
        })
        .collect();
    hits.sort_by(|a, b| b.x.cmp(&a.x));

    let diag_best = if hits.is_empty() {
        let diag = TemplateMatcher {
            min_confidence: USE_BTN_DIAG_CONF,
            ..Default::default()
        };
        diag.find_best_region_cached(&cache, tmpl).map(|m| UseButtonHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
        })
    } else {
        None
    };

    (hits, diag_best)
}

/// Compute fraction of pixels in `rect` (`xywh`) within Euclidean RGB distance `tol` of `rgb`.
pub fn color_ratio_in_rect(
    img: &Image,
    rect: (i32, i32, i32, i32),
    rgb: [u8; 3],
    tol: u8,
) -> (usize, usize, f32) {
    let (rx, ry, rw, rh) = rect;
    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    let x1 = rx.saturating_add(rw).min(img.width() as i32).max(0) as u32;
    let y1 = ry.saturating_add(rh).min(img.height() as i32).max(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return (0, 0, 0.0);
    }
    let tol_sq = (tol as i32) * (tol as i32);
    let mut matched = 0usize;
    let mut total = 0usize;
    for yy in y0..y1 {
        for xx in x0..x1 {
            let p = img.get_pixel(xx, yy);
            let dr = p[0] as i32 - rgb[0] as i32;
            let dg = p[1] as i32 - rgb[1] as i32;
            let db = p[2] as i32 - rgb[2] as i32;
            if dr * dr + dg * dg + db * db <= tol_sq {
                matched += 1;
            }
            total += 1;
        }
    }
    let ratio = if total > 0 { matched as f32 / total as f32 } else { 0.0 };
    (matched, total, ratio)
}

/// Scan ALL `full_free_magic.png` badges inside `scan_rect` (`xywh`) using 2D NMS, sorted by `x` DESC.
pub fn find_all_full_buttons(
    screen: &Image,
    scan_rect: (i32, i32, i32, i32),
    tmpl: &Template,
) -> (Vec<UseButtonHit>, Option<UseButtonHit>) {
    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, rect_xywh_to_xyxy(scan_rect)) else {
        return (Vec::new(), None);
    };
    let matcher = TemplateMatcher {
        min_confidence: FULL_BTN_MIN_CONF,
        ..Default::default()
    };
    let mut hits: Vec<UseButtonHit> = matcher
        .find_all_region_cached_nms(&cache, tmpl)
        .into_iter()
        .map(|m| UseButtonHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
        })
        .collect();
    hits.sort_by(|a, b| b.x.cmp(&a.x));

    let diag_best = if hits.is_empty() {
        let diag = TemplateMatcher {
            min_confidence: FULL_BTN_DIAG_CONF,
            ..Default::default()
        };
        diag.find_best_region_cached(&cache, tmpl).map(|m| UseButtonHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
        })
    } else {
        None
    };

    (hits, diag_best)
}

/// Scan `use_free_magic_confirm.png` inside `CONFIRM_SCAN_ROI` (`(635, 545, 200, 70)` xywh).
pub fn find_use_confirm_button(screen: &Image, tmpl: &Template) -> Option<ConfirmButtonHit> {
    let cache = TemplateMatcher::prepare_region_cache(screen, rect_xywh_to_xyxy(CONFIRM_SCAN_ROI))?;
    let matcher = TemplateMatcher {
        min_confidence: CONFIRM_MIN_CONF,
        ..Default::default()
    };
    if let Some(m) = matcher.find_best_region_cached(&cache, tmpl) {
        return Some(ConfirmButtonHit {
            x: m.x,
            y: m.y,
            w: tmpl.image.width(),
            h: tmpl.image.height(),
            confidence: m.confidence,
            matched: true,
        });
    }
    let diag = TemplateMatcher {
        min_confidence: CONFIRM_DIAG_CONF,
        ..Default::default()
    };
    diag.find_best_region_cached(&cache, tmpl).map(|m| ConfirmButtonHit {
        x: m.x,
        y: m.y,
        w: tmpl.image.width(),
        h: tmpl.image.height(),
        confidence: m.confidence,
        matched: false,
    })
}

fn save_free_magic_box_overlay(
    screen: &Image,
    hit: Option<&FreeMagicBoxHit>,
    badge_ok: Option<bool>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = FREE_MAGIC_BOX_ROI;
    draw_rect(&mut ov, rx, ry, rw.max(0) as u32, rh.max(0) as u32, (0, 220, 255, 255), 2);
    if let Some(h) = hit {
        let color = if h.matched {
            (0, 255, 120, 255)
        } else {
            (255, 140, 0, 255)
        };
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, color, 2);

        let (cx0, cy0, cw, ch) = h.click_rect();
        draw_rect(&mut ov, cx0, cy0, cw, ch, (220, 80, 255, 255), 1);

        let (bx, by) = h.badge_point();
        let bcol = match badge_ok {
            Some(true) => (0, 255, 0, 255),
            Some(false) => (255, 50, 50, 255),
            None => (255, 255, 0, 255),
        };
        draw_rect(&mut ov, bx - 3, by - 3, 7, 7, bcol, 2);
    }
    ov.save(dir.join("free_magic_box_overlay.png")).is_ok()
}

fn save_free_magic_popup_overlay(
    screen: &Image,
    scan_rect: (i32, i32, i32, i32),
    hits: &[UseButtonHit],
    full_hits: &[UseButtonHit],
    diag: Option<&UseButtonHit>,
    full_diag: Option<&UseButtonHit>,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = scan_rect;
    draw_rect(&mut ov, rx, ry, rw.max(0) as u32, rh.max(0) as u32, (0, 220, 255, 255), 2);
    for (idx, h) in hits.iter().enumerate() {
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, (0, 255, 120, 255), 2);
        let (ix, iy, iw, ih) = h.item_click_rect();
        let col = if idx == 0 {
            (255, 230, 0, 255)
        } else {
            (210, 90, 255, 255)
        };
        draw_rect(&mut ov, ix, iy, iw, ih, col, 2);
    }
    for (idx, f) in full_hits.iter().enumerate() {
        draw_rect(&mut ov, f.x, f.y, f.w, f.h, (255, 60, 60, 255), 2);
        let (ix, iy, iw, ih) = f.full_item_click_rect();
        let col = if idx == 0 {
            (255, 120, 0, 255)
        } else {
            (200, 60, 120, 255)
        };
        draw_rect(&mut ov, ix, iy, iw, ih, col, 2);
    }
    if let Some(d) = diag {
        draw_rect(&mut ov, d.x, d.y, d.w, d.h, (255, 140, 0, 255), 2);
    }
    if let Some(fd) = full_diag {
        draw_rect(&mut ov, fd.x, fd.y, fd.w, fd.h, (255, 80, 180, 255), 2);
    }
    ov.save(dir.join("free_magic_popup_overlay.png")).is_ok()
}

fn save_color_box_overlay(
    screen: &Image,
    rect: (i32, i32, i32, i32),
    matched: bool,
    filename: &str,
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = rect;
    let color = if matched {
        (0, 255, 120, 255)
    } else {
        (255, 140, 0, 255)
    };
    draw_rect(&mut ov, rx, ry, rw.max(0) as u32, rh.max(0) as u32, color, 2);
    ov.save(dir.join(filename)).is_ok()
}

fn save_free_magic_confirm_overlay(screen: &Image, hit: Option<&ConfirmButtonHit>) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = CONFIRM_SCAN_ROI;
    draw_rect(&mut ov, rx, ry, rw.max(0) as u32, rh.max(0) as u32, (0, 220, 255, 255), 2);
    if let Some(h) = hit {
        let color = if h.matched {
            (0, 255, 120, 255)
        } else {
            (255, 140, 0, 255)
        };
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, color, 2);
    }
    ov.save(dir.join("free_magic_confirm_overlay.png")).is_ok()
}

/// Full flow (also used by Vision Tester):
/// Normal MainScreen -> find box -> check red badge `#CB1D36` -> tap box ->
/// scan `use_free_magic.png` sorted by `x` DESC -> tap rightmost item `(x, y+18, 75, 52)` ->
/// scan `use_free_magic_confirm.png` in `(635, 545, 200, 70)` ->
/// skip final click in `dry_run` (or tap confirm in live; send Discord `ManualAction` if missing) ->
/// dismiss popup via `click_away`.
const MAX_ITEMS_PER_RUN: u32 = 6;
const NEXT_ITEM_SETTLE_DELAY: Duration = Duration::from_millis(800);

/// Main-loop entry: auto-use expiring Free Magic Items (live, loops up to `MAX_ITEMS_PER_RUN`).
pub async fn collect_free_magic_items(bot: &mut Bot) -> Result<u32> {
    let (used, _msg) = collect_free_magic_items_with_mode(bot, false).await?;
    Ok(used)
}

/// Full flow (also used by Vision Tester):
/// Dry-run inspects only the rightmost item (skips final confirm tap).
/// Live loops up to `MAX_ITEMS_PER_RUN` while badge remains and confirm succeeds.
pub async fn collect_free_magic_items_with_mode(
    bot: &mut Bot,
    dry_run: bool,
) -> Result<(u32, String)> {
    if dry_run {
        return run_free_magic_once(bot, true).await;
    }
    let mut total_used = 0u32;
    let mut last_msg = String::new();
    let mut retried_after_empty_popup = false;
    for attempt in 0..MAX_ITEMS_PER_RUN {
        let (used, msg) = run_free_magic_once(bot, false).await?;
        last_msg = msg;
        if used == 0 {
            // Double-check once if a previous item was already used and the popup read 0 HIT
            // (e.g. tray closing animation raced with the box tap).
            if total_used > 0
                && !retried_after_empty_popup
                && last_msg.contains("popup 0 HIT")
                && attempt + 1 < MAX_ITEMS_PER_RUN
            {
                retried_after_empty_popup = true;
                tracing::info!(
                    "free_magic_box: double-check retry after popup 0 HIT (total_used={})",
                    total_used
                );
                sleep_control(Duration::from_millis(500)).await?;
                continue;
            }
            break;
        }
        retried_after_empty_popup = false;
        total_used += used;
        if attempt + 1 < MAX_ITEMS_PER_RUN {
            sleep_control(NEXT_ITEM_SETTLE_DELAY).await?;
        }
    }
    if total_used > 0 {
        click_away(&*bot.emulator).await?;
        sleep_control(DISMISS_DELAY).await?;
        tracing::info!(
            "free_magic_box: {} item(s) used -> click_away (close tray)",
            total_used
        );
    }
    if total_used > 1 {
        last_msg = format!("free_magic_box: {} items used | last: {}", total_used, last_msg);
        tracing::info!("{}", last_msg);
    }
    Ok((total_used, last_msg))
}

async fn run_free_magic_once(
    bot: &mut Bot,
    dry_run: bool,
) -> Result<(u32, String)> {
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            let msg = "free_magic_box: bukan MainScreen (lewati scan)".to_string();
            tracing::warn!("{}", msg);
            return Ok((0, msg));
        }
    };
    if kind != MainKind::Normal {
        let msg = format!("free_magic_box: butuh MainKind::Normal, terbaca {:?}", kind);
        tracing::warn!("{}", msg);
        return Ok((0, msg));
    }

    let box_tmpl = Template::load(Path::new(FREE_MAGIC_BOX_TEMPLATE_PATH))
        .with_context(|| format!("Gagal load template {}", FREE_MAGIC_BOX_TEMPLATE_PATH))?;
    let hit = find_free_magic_box(&img, &box_tmpl);

    let Some(h) = hit else {
        let saved = save_free_magic_box_overlay(&img, None, None);
        let msg = format!(
            "free_magic_box [Normal] ROI{:?} -> NOT FOUND (best < {:.2}){}",
            FREE_MAGIC_BOX_ROI,
            FREE_MAGIC_BOX_DIAG_CONF,
            if saved { " | overlay: Logs/village_crops/free_magic_box_overlay.png" } else { "" }
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    };

    let (badge_ok, (badge_x, badge_y), badge_hex) = check_free_magic_badge(&img, &h);
    let _ = save_free_magic_box_overlay(&img, Some(&h), Some(badge_ok));

    if !h.matched || !badge_ok {
        let msg = format!(
            "free_magic_box [Normal] -> {} | badge=({}, {}) {} (want #CB1D36±{}, ok={}) | overlay: Logs/village_crops/free_magic_box_overlay.png",
            h.format_coords(),
            badge_x,
            badge_y,
            badge_hex,
            BADGE_COLOR_TOL,
            badge_ok
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    }

    let use_rect = h.use_btn_scan_rect();
    let use_tmpl = Template::load(Path::new(USE_BTN_TEMPLATE_PATH))
        .with_context(|| format!("Gagal load template {}", USE_BTN_TEMPLATE_PATH))?;
    let full_tmpl = match Template::load(Path::new(FULL_BTN_TEMPLATE_PATH)) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!(
                "free_magic_box: failed to load {} ({}), Full! detection disabled",
                FULL_BTN_TEMPLATE_PATH, e
            );
            None
        }
    };

    // Check if the popup tray is already open (common on iteration 2+ right after confirming an item);
    // tapping the box again while open would close the tray and produce `popup 0 HIT`.
    let (pre_hits, _) = find_all_use_buttons(&img, use_rect, &use_tmpl);
    let (pre_full_hits, _) = match full_tmpl.as_ref() {
        Some(ft) => find_all_full_buttons(&img, use_rect, ft),
        None => (Vec::new(), None),
    };
    let (popup_img, use_hits, diag_best, full_hits, full_diag) =
        if !pre_hits.is_empty() || !pre_full_hits.is_empty() {
            tracing::info!(
                "free_magic_box: tray already open (use={} full={}) | badge=({}, {}) {} OK -> skip tap box",
                pre_hits.len(),
                pre_full_hits.len(),
                badge_x,
                badge_y,
                badge_hex
            );
            let _ = save_free_magic_popup_overlay(&img, use_rect, &pre_hits, &pre_full_hits, None, None);
            (img, pre_hits, None, pre_full_hits, None)
        } else {
            // Badge merah valid -> klik box untuk buka popup
            let (bx_click, by_click, bw_click, bh_click) = h.click_rect();
            tracing::info!(
                "free_magic_box: {} | badge=({}, {}) {} OK -> tap box rect=({}, {}, {}, {})",
                h.format_coords(),
                badge_x,
                badge_y,
                badge_hex,
                bx_click,
                by_click,
                bw_click,
                bh_click
            );
            tap_rect_random(&*bot.emulator, (bx_click, by_click, bw_click, bh_click)).await?;
            sleep_control(POPUP_OPEN_DELAY).await?;

            let pimg = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let (hits, diag) = find_all_use_buttons(&pimg, use_rect, &use_tmpl);
            let (fhits, fdiag) = match full_tmpl.as_ref() {
                Some(ft) => find_all_full_buttons(&pimg, use_rect, ft),
                None => (Vec::new(), None),
            };
            let _ = save_free_magic_popup_overlay(&pimg, use_rect, &hits, &fhits, diag.as_ref(), fdiag.as_ref());
            (pimg, hits, diag, fhits, fdiag)
        };

    let Some(target) = use_hits.first().copied() else {
        if let Some(full_target) = full_hits.first().copied() {
            let sell_enabled = bot.config.village.free_magic_sell_when_full;
            if !sell_enabled {
                if !dry_run {
                    let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
                        save_temp_image_png(&popup_img)
                    } else {
                        None
                    };
                    bot.notifier.send(NotifyMessage {
                        event: NotifyEvent::ManualAction,
                        severity: NotifySeverity::Warning,
                        title: "Free Magic Item Full! (Perlu Manual)".to_string(),
                        description: format!(
                            "Terdeteksi {} item Free Magic Box bertanda Full! (auto-sell nonaktif). Silakan pakai/jual manual sebelum hangus.",
                            full_hits.len()
                        ),
                        fields: vec![
                            ("Full Detected".to_string(), full_hits.len().to_string(), true),
                            ("Auto-Sell".to_string(), "Disabled".to_string(), true),
                        ],
                        ping: true,
                        screenshot_path: shot,
                        delete_screenshot_after_send: true,
                        cooldown_key: Some(format!("free_magic_full:{}", bot.notifier.account_key())),
                        cooldown: MANUAL_NOTIFY_COOLDOWN,
                    });
                }
                click_away(&*bot.emulator).await?;
                let msg = format!(
                    "free_magic_box: {} Full! HIT (rightmost pos=({}, {}) conf={:.3}) | auto-sell OFF -> click_away{} | overlay: Logs/village_crops/free_magic_popup_overlay.png",
                    full_hits.len(),
                    full_target.x,
                    full_target.y,
                    full_target.confidence,
                    if dry_run { "" } else { " + Discord ManualAction" }
                );
                tracing::info!("{}", msg);
                return Ok((0, msg));
            }

            // Auto-sell enabled: tap Full! card -> wait 1s -> verify red Sell -> tap -> wait 1s -> verify green Okay -> tap.
            let (fx, fy, fw, fh) = full_target.full_item_click_rect();
            tracing::info!(
                "free_magic_box: {} Full! HIT (x desc), picking rightmost pos=({}, {}) conf={:.3} -> tap card rect=({}, {}, {}, {}) + delay 1s",
                full_hits.len(),
                full_target.x,
                full_target.y,
                full_target.confidence,
                fx, fy, fw, fh
            );
            tap_rect_random(&*bot.emulator, (fx, fy, fw, fh)).await?;
            sleep_control(FULL_OPEN_DELAY).await?;

            let modal_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let (sell_m, sell_tot, sell_ratio) = color_ratio_in_rect(&modal_img, SELL_BTN_ROI, SELL_BTN_RGB, SELL_BTN_TOL);
            let sell_ok = sell_ratio >= SELL_BTN_MIN_RATIO;
            let _ = save_color_box_overlay(&modal_img, SELL_BTN_ROI, sell_ok, "free_magic_sell_overlay.png");
            tracing::info!(
                "free_magic_box: Sell btn probe roi={:?} #F61E22 tol={} matched={}/{} ({:.2}%) -> {}",
                SELL_BTN_ROI, SELL_BTN_TOL, sell_m, sell_tot, sell_ratio * 100.0, sell_ok
            );

            if !sell_ok {
                if !dry_run {
                    let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
                        save_temp_image_png(&modal_img)
                    } else {
                        None
                    };
                    bot.notifier.send(NotifyMessage {
                        event: NotifyEvent::ManualAction,
                        severity: NotifySeverity::Warning,
                        title: "Free Magic Item Full! (Sell Gagal Terdeteksi)".to_string(),
                        description: format!(
                            "Kartu Full! sudah diklik, tetapi tombol Sell merah tidak cocok ({}/{} = {:.2}%). Silakan cek manual.",
                            sell_m, sell_tot, sell_ratio * 100.0
                        ),
                        fields: vec![
                            ("Full Detected".to_string(), full_hits.len().to_string(), true),
                            ("Auto-Sell".to_string(), "Enabled".to_string(), true),
                        ],
                        ping: true,
                        screenshot_path: shot,
                        delete_screenshot_after_send: true,
                        cooldown_key: Some(format!("free_magic_sell_miss:{}", bot.notifier.account_key())),
                        cooldown: MANUAL_NOTIFY_COOLDOWN,
                    });
                }
                click_away(&*bot.emulator).await?;
                sleep_control(DISMISS_DELAY).await?;
                let msg = format!(
                    "free_magic_box: Full! Sell btn NOT FOUND ({}/{} = {:.2}%) -> click_away | overlay: Logs/village_crops/free_magic_sell_overlay.png",
                    sell_m, sell_tot, sell_ratio * 100.0
                );
                tracing::info!("{}", msg);
                return Ok((0, msg));
            }

            if dry_run {
                click_away(&*bot.emulator).await?;
                sleep_control(DISMISS_DELAY).await?;
                let msg = format!(
                    "free_magic_box [DRY-RUN]: Full! Sell btn MATCH ({}/{} = {:.2}%) -> SKIP tap Sell, click_away | overlay: Logs/village_crops/free_magic_sell_overlay.png",
                    sell_m, sell_tot, sell_ratio * 100.0
                );
                tracing::info!("{}", msg);
                return Ok((0, msg));
            }

            let (sx, sy, sw, sh) = (SELL_BTN_ROI.0, SELL_BTN_ROI.1, SELL_BTN_ROI.2 as u32, SELL_BTN_ROI.3 as u32);
            tap_rect_random(&*bot.emulator, (sx, sy, sw, sh)).await?;
            sleep_control(SELL_CONFIRM_OPEN_DELAY).await?;

            let confirm_sell_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let (ok_m, ok_tot, ok_ratio) = color_ratio_in_rect(&confirm_sell_img, SELL_OKAY_ROI, SELL_OKAY_RGB, SELL_OKAY_TOL);
            let okay_ok = ok_ratio >= SELL_OKAY_MIN_RATIO;
            let _ = save_color_box_overlay(&confirm_sell_img, SELL_OKAY_ROI, okay_ok, "free_magic_sell_confirm_overlay.png");
            tracing::info!(
                "free_magic_box: Sell Okay probe roi={:?} #6DBC20 tol={} matched={}/{} ({:.2}%) -> {}",
                SELL_OKAY_ROI, SELL_OKAY_TOL, ok_m, ok_tot, ok_ratio * 100.0, okay_ok
            );

            if !okay_ok {
                let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
                    save_temp_image_png(&confirm_sell_img)
                } else {
                    None
                };
                bot.notifier.send(NotifyMessage {
                    event: NotifyEvent::ManualAction,
                    severity: NotifySeverity::Warning,
                    title: "Free Magic Item Full! (Confirm Okay Tidak Muncul)".to_string(),
                    description: format!(
                        "Tombol Sell sudah diklik, tetapi tombol Okay hijau tidak cocok ({}/{} = {:.2}%). Silakan cek manual.",
                        ok_m, ok_tot, ok_ratio * 100.0
                    ),
                    fields: vec![
                        ("Full Detected".to_string(), full_hits.len().to_string(), true),
                        ("Auto-Sell".to_string(), "Enabled".to_string(), true),
                    ],
                    ping: true,
                    screenshot_path: shot,
                    delete_screenshot_after_send: true,
                    cooldown_key: Some(format!("free_magic_sell_ok_miss:{}", bot.notifier.account_key())),
                    cooldown: MANUAL_NOTIFY_COOLDOWN,
                });
                click_away(&*bot.emulator).await?;
                sleep_control(DISMISS_DELAY).await?;
                let msg = format!(
                    "free_magic_box: Full! Sell Okay NOT FOUND ({}/{} = {:.2}%) -> click_away | overlay: Logs/village_crops/free_magic_sell_confirm_overlay.png",
                    ok_m, ok_tot, ok_ratio * 100.0
                );
                tracing::info!("{}", msg);
                return Ok((0, msg));
            }

            let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
                save_temp_image_png(&confirm_sell_img)
            } else {
                None
            };
            let (ox, oy, ow, oh) = (SELL_OKAY_ROI.0, SELL_OKAY_ROI.1, SELL_OKAY_ROI.2 as u32, SELL_OKAY_ROI.3 as u32);
            tap_rect_random(&*bot.emulator, (ox, oy, ow, oh)).await?;
            sleep_control(DISMISS_DELAY).await?;

            bot.notifier.send(NotifyMessage {
                event: NotifyEvent::ManualAction,
                severity: NotifySeverity::Info,
                title: xbemod_common::tr("notify.free_magic_sold_title").to_string(),
                description: xbemod_common::tr_fmt(
                    "notify.free_magic_sold_desc",
                    &[
                        ("sell_pct", &format!("{:.1}", sell_ratio * 100.0)),
                        ("ok_pct", &format!("{:.1}", ok_ratio * 100.0)),
                    ],
                ),
                fields: vec![
                    ("Full Detected".to_string(), full_hits.len().to_string(), true),
                    ("Auto-Sell".to_string(), "Sold".to_string(), true),
                ],
                ping: true,
                screenshot_path: shot,
                delete_screenshot_after_send: true,
                cooldown_key: Some(format!("free_magic_full_sold:{}", bot.notifier.account_key())),
                cooldown: SOLD_NOTIFY_COOLDOWN,
            });
            let msg = format!(
                "free_magic_box [LIVE]: SOLD Full! item (pos=({}, {}) sell={:.1}% okay={:.1}%) + Discord notify | overlay: Logs/village_crops/free_magic_sell_confirm_overlay.png",
                full_target.x, full_target.y, sell_ratio * 100.0, ok_ratio * 100.0
            );
            tracing::info!("{}", msg);
            return Ok((1, msg));
        }

        click_away(&*bot.emulator).await?;
        let diag_str = match diag_best {
            Some(d) => format!("use near-miss pos=({}, {}) conf={:.3}", d.x, d.y, d.confidence),
            None => format!("use best < {:.2}", USE_BTN_DIAG_CONF),
        };
        let full_diag_str = match full_diag {
            Some(fd) => format!("full near-miss pos=({}, {}) conf={:.3}", fd.x, fd.y, fd.confidence),
            None => format!("full best < {:.2}", FULL_BTN_DIAG_CONF),
        };
        let msg = format!(
            "free_magic_box: popup 0 HIT ({}, {}) -> click_away | overlay: Logs/village_crops/free_magic_popup_overlay.png",
            diag_str, full_diag_str
        );
        tracing::info!("{}", msg);
        return Ok((0, msg));
    };

    let (ix, iy, iw, ih) = target.item_click_rect();
    tracing::info!(
        "free_magic_box: {} HIT (x desc), picking rightmost pos=({}, {}) conf={:.3} -> tap item rect=({}, {}, {}, {})",
        use_hits.len(),
        target.x,
        target.y,
        target.confidence,
        ix,
        iy,
        iw,
        ih
    );
    tap_rect_random(&*bot.emulator, (ix, iy, iw, ih)).await?;
    sleep_control(CONFIRM_OPEN_DELAY).await?;

    let confirm_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let confirm_tmpl = Template::load(Path::new(CONFIRM_TEMPLATE_PATH))
        .with_context(|| format!("Gagal load template {}", CONFIRM_TEMPLATE_PATH))?;
    let confirm_hit = find_use_confirm_button(&confirm_img, &confirm_tmpl);
    let confirm_saved = save_free_magic_confirm_overlay(&confirm_img, confirm_hit.as_ref());
    let overlay_note = if confirm_saved {
        " | overlay: Logs/village_crops/free_magic_confirm_overlay.png"
    } else {
        ""
    };

    let mut used = 0u32;
    let action_desc = match confirm_hit {
        Some(c) if c.matched => {
            let (cx, cy) = c.center();
            if dry_run {
                tracing::info!(
                    "free_magic_box [DRY-RUN]: confirm MATCH pos=({}, {}) center=({}, {}) conf={:.3} -> SKIP tap confirm, click_away",
                    c.x,
                    c.y,
                    cx,
                    cy,
                    c.confidence
                );
                click_away(&*bot.emulator).await?;
                sleep_control(DISMISS_DELAY).await?;
                format!(
                    "[DRY-RUN] confirm MATCH pos=({}, {}) center=({}, {}) conf={:.3} (SKIP klik, click_away)",
                    c.x, c.y, cx, cy, c.confidence
                )
            } else {
                tracing::info!(
                    "free_magic_box [LIVE]: confirm MATCH pos=({}, {}) center=({}, {}) conf={:.3} -> TAP confirm",
                    c.x,
                    c.y,
                    cx,
                    cy,
                    c.confidence
                );
                tap_rect_random(&*bot.emulator, c.click_rect()).await?;
                used = 1;
                sleep_control(DISMISS_DELAY).await?;
                format!(
                    "[LIVE] USED! confirm pos=({}, {}) center=({}, {}) conf={:.3}",
                    c.x, c.y, cx, cy, c.confidence
                )
            }
        }
        other => {
            let miss_str = match other {
                Some(d) => format!("near-miss pos=({}, {}) conf={:.3}", d.x, d.y, d.confidence),
                None => format!("best < {:.2}", CONFIRM_DIAG_CONF),
            };
            if !dry_run {
                let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
                    save_temp_image_png(&confirm_img)
                } else {
                    None
                };
                bot.notifier.send(NotifyMessage {
                    event: NotifyEvent::ManualAction,
                    severity: NotifySeverity::Warning,
                    title: "Free Magic Item Perlu Manual".to_string(),
                    description: format!(
                        "Tombol konfirmasi Use tidak muncul ({}). Kemungkinan storage penuh / item duplikat — silakan pakai manual sebelum hangus 24 jam.",
                        miss_str
                    ),
                    fields: vec![
                        ("Items Detected".to_string(), use_hits.len().to_string(), true),
                        ("Mode".to_string(), "FreeMagicItems".to_string(), true),
                    ],
                    ping: true,
                    screenshot_path: shot,
                    delete_screenshot_after_send: true,
                    cooldown_key: Some(format!("free_magic_manual:{}", bot.notifier.account_key())),
                    cooldown: MANUAL_NOTIFY_COOLDOWN,
                });
            }
            click_away(&*bot.emulator).await?;
            sleep_control(DISMISS_DELAY).await?;
            format!(
                "[{}] confirm NOT FOUND ({}) -> click_away{}",
                if dry_run { "DRY-RUN" } else { "LIVE" },
                miss_str,
                if dry_run { "" } else { " + Discord ManualAction" }
            )
        }
    };

    let msg = format!(
        "free_magic_box pos=({}, {}) badge={} | {} use HIT (target x={} y={}) | {}{}",
        h.x, h.y, badge_hex, use_hits.len(), target.x, target.y, action_desc, overlay_note
    );
    tracing::info!("{}", msg);
    Ok((used, msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_coords_and_relative_geometry() {
        let hit = FreeMagicBoxHit {
            x: 788,
            y: 708,
            w: 20,
            h: 20,
            confidence: 1.0,
            matched: true,
        };
        assert_eq!(hit.badge_point(), (823, 700));
        assert_eq!(hit.click_rect(), (773, 688, 60, 55));
        assert_eq!(hit.use_btn_scan_rect(), (348, 520, 500, 55));

        let use_hit = UseButtonHit {
            x: 745,
            y: 537,
            w: 34,
            h: 10,
            confidence: 1.0,
        };
        assert_eq!(use_hit.item_click_rect(), (745, 555, 75, 52));
    }

    #[test]
    fn badge_check_matches_cb1d36_within_tolerance() {
        let mut screen = Image::new(1080, 760);
        screen.put_pixel(823, 700, Rgba([0xCB, 0x1D, 0x36, 255]));
        let hit = FreeMagicBoxHit {
            x: 788,
            y: 708,
            w: 20,
            h: 20,
            confidence: 1.0,
            matched: true,
        };
        let (ok, pt, hex) = check_free_magic_badge(&screen, &hit);
        assert!(ok);
        assert_eq!(pt, (823, 700));
        assert_eq!(hex, "#CB1D36");
    }

    #[test]
    fn find_all_use_buttons_finds_multiple_sorted_by_x_desc() {
        let mut screen = Image::new(1080, 760);
        for (x, y, px) in screen.enumerate_pixels_mut() {
            *px = Rgba([(x % 60) as u8, (y % 60) as u8, 30, 255]);
        }
        let mut pat = Image::new(20, 16);
        for (x, y, px) in pat.enumerate_pixels_mut() {
            let v = if (x + y) % 2 == 0 { 245 } else { 25 };
            *px = Rgba([v, (x * 10) as u8, (y * 12) as u8, 255]);
        }
        for &(ox, oy) in &[(510u32, 536u32), (680u32, 535u32)] {
            for (x, y, px) in pat.enumerate_pixels() {
                screen.put_pixel(ox + x, oy + y, *px);
            }
        }
        let tmpl = Template {
            name: Some("use_test".to_string()),
            image: pat,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };
        let (hits, _diag) = find_all_use_buttons(&screen, (458, 520, 380, 50), &tmpl);
        assert_eq!(hits.len(), 2);
        // Descending X: rightmost first!
        assert_eq!((hits[0].x, hits[0].y), (680, 535));
        assert_eq!((hits[1].x, hits[1].y), (510, 536));
    }

    #[test]
    fn find_use_confirm_button_matches_in_roi() {
        let mut screen = Image::new(1080, 760);
        for (x, y, px) in screen.enumerate_pixels_mut() {
            *px = Rgba([(x % 50) as u8, (y % 50) as u8, 25, 255]);
        }
        let mut pat = Image::new(42, 12);
        for (x, y, px) in pat.enumerate_pixels_mut() {
            let v = if (x + y) % 2 == 0 { 250 } else { 20 };
            *px = Rgba([v, (x * 5) as u8, (y * 18) as u8, 255]);
            screen.put_pixel(700 + x, 570 + y, *px);
        }
        let tmpl = Template {
            name: Some("confirm_test".to_string()),
            image: pat,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };
        let hit = find_use_confirm_button(&screen, &tmpl).expect("confirm harus ketemu");
        assert!(hit.matched);
        assert_eq!((hit.x, hit.y), (700, 570));
        assert_eq!(hit.click_rect(), (700, 570, 42, 12));
    }

    #[test]
    fn find_free_magic_box_uses_xy_end_region_and_finds_exact_pos() {
        let mut screen = Image::new(1080, 760);
        for (x, y, px) in screen.enumerate_pixels_mut() {
            *px = Rgba([(x % 90) as u8, (y % 90) as u8, 40, 255]);
        }
        let mut pat = Image::new(20, 20);
        for (x, y, px) in pat.enumerate_pixels_mut() {
            let v = if (x + y) % 3 == 0 { 250 } else { 30 };
            *px = Rgba([v, (x * 12) as u8, (y * 12) as u8, 255]);
            screen.put_pixel(712 + x, 704 + y, *px);
        }
        let tmpl = Template {
            name: Some("test_box".to_string()),
            image: pat,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };
        let hit = find_free_magic_box(&screen, &tmpl).expect("harus ketemu di ROI");
        assert!(hit.matched);
        assert_eq!((hit.x, hit.y), (712, 704));
        assert_eq!(hit.center(), (722, 714));
    }

    #[test]
    fn color_ratio_in_rect_matches_sell_and_okay_colors() {
        let mut screen = Image::new(1080, 760);
        for yy in 560..610u32 {
            for xx in 240..440u32 {
                screen.put_pixel(xx, yy, Rgba([0xF6, 0x1E, 0x22, 255]));
            }
        }
        let (m, t, r) = color_ratio_in_rect(&screen, SELL_BTN_ROI, SELL_BTN_RGB, SELL_BTN_TOL);
        assert_eq!((m, t), (10000, 10000));
        assert!(r >= SELL_BTN_MIN_RATIO);

        for yy in 500..525u32 {
            for xx in 570..750u32 {
                screen.put_pixel(xx, yy, Rgba([0x6D, 0xBC, 0x20, 255]));
            }
        }
        let (om, ot, oratio) = color_ratio_in_rect(&screen, SELL_OKAY_ROI, SELL_OKAY_RGB, SELL_OKAY_TOL);
        assert_eq!((om, ot), (4500, 4500));
        assert!(oratio >= SELL_OKAY_MIN_RATIO);
    }
}