//! Daily / Season Challenges automation (Stage 1 & 2: open window -> rewind -> detect claims):
//! 1. If already on `DailyChallengeWindow`, jump straight to step 4 (handy for Vision Tester).
//!    Otherwise ensure `MainScreen` with `MainKind::Normal`.
//! 2. Search `assets/templates/daily_challenge/badge_daily_challenge.png` inside `(158, 686, 60, 60)` (`xywh`).
//! 3. From matched badge center `(cx, cy)`:
//!    - Check pixel #3 `(cx + 22, cy - 18)` == `#C81936` (new red badge, right side).
//!    - If not matched, check pixel #4 `(cx - 23, cy - 17)` == `#916349` (brownish badge, left side).
//!    If neither matches -> return `false`.
//!    Otherwise tap random inside `(158, 686, 60, 60)` and wait for `DailyChallengeWindow`.
//! 4. Wait 3s for window opening animation.
//! 5. Repeatedly scan `assets/templates/daily_challenge/check_mark.png` in `(310, 285, 60, 60)` (`xywh`):
//!    tap -> delay 1s -> rescan until gone (max 15 clicks) so we reach the leftmost reward tier.
//! 6. Scan all `assets/templates/daily_challenge/badge_info.png` in `(285, 390, 640, 50)` (`xywh`),
//!    dedupe within 20px, sort ascending by `x`.
//! 7. For each `badge_info` match `(x, y)`, scan `assets/templates/daily_challenge/claim.png`
//!    in `(x, y - 40, 120, 100)` (`xywh`). Save diagnostic overlay to
//!    `Logs/village_crops/daily_bonus_window_overlay.png`.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::{click_away, rand_range, tap};
use crate::notify::{save_temp_image_png, NotifyEvent, NotifyMessage, NotifySeverity};
use crate::helpers::pixels::{draw_line, draw_rect};
use crate::screen::{
    capture_screen, check_main_screen, is_chest_page, is_chest_page_collect,
    is_dailychallenge_window, wait_main_screen_kind, MainKind,
};
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

/// Scan & click ROI `(x, y, w, h)` for `badge_daily_challenge.png` on `1080x760`.
pub const DAILY_BADGE_ROI_XYWH: (i32, i32, i32, i32) = (158, 686, 60, 60);
/// Clean diagnostic crop `(x, y, w, h)` saved without overlay annotations for pixel calibration.
pub const DAILY_AREA_CROP_XYWH: (i32, i32, i32, i32) = (115, 645, 145, 110);

/// Scan ROI `(x, y, w, h)` for `check_mark.png` inside `DailyChallengeWindow`.
pub const DAILY_CHECK_MARK_ROI_XYWH: (i32, i32, i32, i32) = (310, 285, 60, 60);
/// Scan ROI `(x, y, w, h)` for `badge_info.png` inside `DailyChallengeWindow`.
pub const DAILY_BADGE_INFO_ROI_XYWH: (i32, i32, i32, i32) = (285, 390, 640, 50);

/// Relative sub-ROI `(dx, dy, w, h)` around each `badge_info` top-left `(x, y)` to scan `claim.png`.
pub const DAILY_CLAIM_SUB_ROI_OFFSET: (i32, i32, i32, i32) = (0, -40, 120, 100);
/// Tighter click rect on the reward card body `(dx, dy, w, h)` relative to `badge_info (x, y)`
/// when opening "Choose Your Reward!" popup (avoids tapping empty sky above the card).
pub const DAILY_CHOOSE_OPEN_CLICK_OFFSET: (i32, i32, i32, i32) = (20, -10, 100, 80);

pub const DAILY_BADGE_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/badge_daily_challenge.png";
pub const DAILY_CHECK_MARK_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/check_mark.png";
pub const DAILY_BADGE_INFO_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/badge_info.png";
pub const DAILY_CLAIM_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/claim.png";
pub const DAILY_CHEST_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/bonus/chest.png";

pub const DAILY_BADGE_MIN_CONF: f32 = 0.75;
pub const DAILY_BADGE_DIAG_CONF: f32 = 0.40;

pub const DAILY_CHECK_MARK_MIN_CONF: f32 = 0.78;
pub const DAILY_CHECK_MARK_DIAG_CONF: f32 = 0.45;
pub const DAILY_CHECK_MARK_MAX_CLICKS: usize = 15;

pub const DAILY_BADGE_INFO_MIN_CONF: f32 = 0.72;
pub const DAILY_BADGE_INFO_DIAG_CONF: f32 = 0.30;

/// Popup "Choose Your Reward!" OCR regions (`xywh`) and close button center.
pub const DAILY_REWARD_OCR_LEFT_XYWH: (i32, i32, u32, u32) = (215, 195, 290, 33);
pub const DAILY_REWARD_OCR_RIGHT_XYWH: (i32, i32, u32, u32) = (565, 195, 290, 33);
pub const DAILY_REWARD_CLOSE_XY: (i32, i32) = (910, 105);
pub const DAILY_REWARD_CLOSE_ROI_XYWH: (i32, i32, i32, i32) = (885, 80, 50, 50);
pub const DAILY_REWARD_CLOSE_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/choose_reward_close.png";
pub const DAILY_REWARD_CLOSE_MIN_CONF: f32 = 0.80;
pub const DAILY_REWARD_CLOSE_DIAG_CONF: f32 = 0.45;
pub const DAILY_REWARD_CHOOSE_LEFT_XYWH: (i32, i32, i32, i32) = (305, 590, 115, 40);
pub const DAILY_REWARD_CHOOSE_RIGHT_XYWH: (i32, i32, i32, i32) = (650, 590, 115, 40);

/// Popup "Storage Full" detection after tapping Claim! or CHOOSE!.
pub const DAILY_STORAGE_FULL_ROI_XYWH: (i32, i32, i32, i32) = (560, 120, 120, 120);
pub const DAILY_STORAGE_FULL_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/storage_full.png";
pub const DAILY_STORAGE_FULL_MIN_CONF: f32 = 0.80;
pub const DAILY_STORAGE_FULL_DIAG_CONF: f32 = 0.45;
pub const DAILY_STORAGE_FULL_CHECK_DELAY: Duration = Duration::from_secs(2);

/// "Sell / Exchange for Gems" button inside Storage Full popup (`(400, 470, 270, 130)`).
pub const DAILY_SELL_ROI_XYWH: (i32, i32, i32, i32) = (400, 470, 270, 130);
pub const DAILY_SELL_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/sell_for_gems.png";
pub const DAILY_SELL_MIN_CONF: f32 = 0.78;
pub const DAILY_SELL_DIAG_CONF: f32 = 0.40;
pub const DAILY_SELL_SETTLE_DELAY: Duration = Duration::from_millis(800);
pub const DAILY_REWARD_OCR_FONT: &str = "coc-daily-reward";
pub const DAILY_REWARD_WHITE_MIN_CHAN: u8 = 215;
pub const DAILY_REWARD_WHITE_MAX_CHROMA: u8 = 25;
pub const DAILY_BADGE_INFO_DEDUPE_PX: i32 = 20;

pub const DAILY_CLAIM_MIN_CONF: f32 = 0.78;
pub const DAILY_CLAIM_DIAG_CONF: f32 = 0.45;

pub const DAILY_CHEST_MIN_CONF: f32 = 0.75;
pub const DAILY_CHEST_DIAG_CONF: f32 = 0.40;
pub const CHEST_PAGE_INTRO_DELAY: Duration = Duration::from_secs(5);
pub const CHEST_OPEN_TAP_COUNT: usize = 5;
pub const CHEST_OPEN_TAP_DELAY: Duration = Duration::from_millis(500);
pub const CHEST_COLLECT_WAIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const CHEST_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Pixel #3 offset relative to matched badge center `(cx, cy)` and target RGB `#C81936`.
pub const DAILY_PIXEL_3_OFFSET: (i32, i32) = (22, -18);
pub const DAILY_PIXEL_3_RGB: [u8; 3] = [0xC8, 0x19, 0x36];

/// Pixel #4 offset relative to matched badge center `(cx, cy)` and target RGB `#916349`.
pub const DAILY_PIXEL_4_OFFSET: (i32, i32) = (-23, -17);
pub const DAILY_PIXEL_4_RGB: [u8; 3] = [0x91, 0x63, 0x49];

/// Max per-channel tolerance for pixel #3 and #4 checks.
pub const DAILY_PIXEL_TOLERANCE: u8 = 20;

pub const DAILY_WINDOW_OPEN_POLL: Duration = Duration::from_millis(500);
pub const DAILY_WINDOW_OPEN_TIMEOUT: Duration = Duration::from_secs(5);
pub const DAILY_WINDOW_ANIM_WAIT: Duration = Duration::from_secs(3);
pub const DAILY_CHECK_MARK_CLICK_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelProbe {
    pub x: i32,
    pub y: i32,
    pub actual: Option<[u8; 3]>,
    pub target: [u8; 3],
    pub max_diff: Option<u8>,
    pub matched: bool,
}

#[derive(Debug, Clone)]
pub struct DailyBadgeScan {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub cx: i32,
    pub cy: i32,
    pub confidence: f32,
    pub matched: bool,
    pub p3: PixelProbe,
    pub p4: PixelProbe,
    pub trigger: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct MatchBox {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub cx: i32,
    pub cy: i32,
    pub confidence: f32,
    pub matched: bool,
}

#[derive(Debug, Clone)]
pub struct ClaimSlotScan {
    pub badge_info: MatchBox,
    pub sub_roi: (i32, i32, i32, i32),
    pub claim: Option<MatchBox>,
    pub chest: Option<MatchBox>,
}

#[inline]
pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

#[inline]
pub fn pixel_max_diff(actual: [u8; 3], target: [u8; 3]) -> u8 {
    actual[0]
        .abs_diff(target[0])
        .max(actual[1].abs_diff(target[1]))
        .max(actual[2].abs_diff(target[2]))
}

#[inline]
pub fn daily_pixel_coords(badge_cx: i32, badge_cy: i32) -> ((i32, i32), (i32, i32)) {
    (
        (badge_cx + DAILY_PIXEL_3_OFFSET.0, badge_cy + DAILY_PIXEL_3_OFFSET.1),
        (badge_cx + DAILY_PIXEL_4_OFFSET.0, badge_cy + DAILY_PIXEL_4_OFFSET.1),
    )
}

#[inline]
pub fn claim_sub_roi_xywh(badge_info_x: i32, badge_info_y: i32) -> (i32, i32, i32, i32) {
    (
        badge_info_x + DAILY_CLAIM_SUB_ROI_OFFSET.0,
        badge_info_y + DAILY_CLAIM_SUB_ROI_OFFSET.1,
        DAILY_CLAIM_SUB_ROI_OFFSET.2,
        DAILY_CLAIM_SUB_ROI_OFFSET.3,
    )
}

#[inline]
pub fn choose_open_click_rect(badge_info_x: i32, badge_info_y: i32) -> (i32, i32, i32, i32) {
    (
        badge_info_x + DAILY_CHOOSE_OPEN_CLICK_OFFSET.0,
        badge_info_y + DAILY_CHOOSE_OPEN_CLICK_OFFSET.1,
        DAILY_CHOOSE_OPEN_CLICK_OFFSET.2,
        DAILY_CHOOSE_OPEN_CLICK_OFFSET.3,
    )
}

pub fn dedupe_and_sort_by_x(mut hits: Vec<MatchBox>, min_dist_px: i32) -> Vec<MatchBox> {
    hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut kept: Vec<MatchBox> = Vec::new();
    let min_d2 = min_dist_px * min_dist_px;
    for h in hits {
        let too_close = kept.iter().any(|k| {
            let dx = h.cx - k.cx;
            let dy = h.cy - k.cy;
            dx * dx + dy * dy < min_d2
        });
        if !too_close {
            kept.push(h);
        }
    }
    kept.sort_by_key(|m| m.x);
    kept
}

pub fn probe_pixel(img: &Image, x: i32, y: i32, target: [u8; 3], tol: u8) -> PixelProbe {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return PixelProbe {
            x,
            y,
            actual: None,
            target,
            max_diff: None,
            matched: false,
        };
    }
    let p = img.get_pixel(x as u32, y as u32);
    let actual = [p[0], p[1], p[2]];
    let diff = pixel_max_diff(actual, target);
    PixelProbe {
        x,
        y,
        actual: Some(actual),
        target,
        max_diff: Some(diff),
        matched: diff <= tol,
    }
}

fn clamped_roi_xyxy(screen: &Image, roi_xywh: (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let (x, y, w, h) = roi_xywh;
    let cx0 = x.max(0);
    let cy0 = y.max(0);
    let cx1 = (x + w).min(screen.width() as i32);
    let cy1 = (y + h).min(screen.height() as i32);
    if cx1 <= cx0 || cy1 <= cy0 {
        None
    } else {
        Some((cx0, cy0, cx1, cy1))
    }
}

fn scan_roi_matches(
    screen: &Image,
    roi_xywh: (i32, i32, i32, i32),
    tmpl: &Template,
    min_conf: f32,
    diag_conf: f32,
) -> Vec<MatchBox> {
    let Some((rx0, ry0, rx1, ry1)) = clamped_roi_xyxy(screen, roi_xywh) else {
        return Vec::new();
    };
    let rw = (rx1 - rx0) as u32;
    let rh = (ry1 - ry0) as u32;
    let (tw, th) = (tmpl.image.width(), tmpl.image.height());
    if rw < tw || rh < th {
        tracing::warn!(
            "daily_bonus: template ({}x{}) larger than ROI {:?} (clamped {}x{})",
            tw,
            th,
            roi_xywh,
            rw,
            rh
        );
        return Vec::new();
    }
    let Some(cache) = TemplateMatcher::prepare_region_cache(screen, (rx0, ry0, rx1, ry1)) else {
        return Vec::new();
    };
    let matcher = TemplateMatcher {
        min_confidence: diag_conf,
        scales: vec![1.0],
        ..Default::default()
    };
    matcher
        .find_all_region_cached_nms(&cache, tmpl)
        .into_iter()
        .map(|m| {
            let (cx, cy) = m.center();
            MatchBox {
                x: m.x,
                y: m.y,
                w: tw,
                h: th,
                cx,
                cy,
                confidence: m.confidence,
                matched: m.confidence >= min_conf,
            }
        })
        .collect()
}

fn fmt_probe(label: &str, p: &PixelProbe) -> String {
    match (p.actual, p.max_diff) {
        (Some(rgb), Some(diff)) => format!(
            "{}({},{})={} vs {} diff={} [{}]",
            label,
            p.x,
            p.y,
            format_hex_rgb(rgb),
            format_hex_rgb(p.target),
            diff,
            if p.matched { "OK" } else { "MISS" }
        ),
        _ => format!(
            "{}({},{})=OOB vs {} [MISS]",
            label,
            p.x,
            p.y,
            format_hex_rgb(p.target)
        ),
    }
}

fn draw_crosshair(img: &mut Image, x: i32, y: i32, half: i32, color: (u8, u8, u8, u8)) {
    draw_line(img, (x - half, y), (x - 2, y), color, 1);
    draw_line(img, (x + 2, y), (x + half, y), color, 1);
    draw_line(img, (x, y - half), (x, y - 2), color, 1);
    draw_line(img, (x, y + 2), (x, y + half), color, 1);
}

fn save_daily_bonus_debug(screen: &Image, scan: Option<&DailyBadgeScan>) -> (bool, bool) {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return (false, false);
    }

    let saved_area = if let Some((x0, y0, x1, y1)) = clamped_roi_xyxy(screen, DAILY_AREA_CROP_XYWH)
    {
        image::imageops::crop_imm(
            screen,
            x0 as u32,
            y0 as u32,
            (x1 - x0) as u32,
            (y1 - y0) as u32,
        )
        .to_image()
        .save(dir.join("daily_bonus_area.png"))
        .is_ok()
    } else {
        false
    };

    let mut ov = screen.clone();
    let (rx, ry, rw, rh) = DAILY_BADGE_ROI_XYWH;
    draw_rect(&mut ov, rx, ry, rw.max(0) as u32, rh.max(0) as u32, (0, 220, 255, 255), 2);

    if let Some(s) = scan {
        let box_color = if s.matched {
            (0, 255, 0, 255)
        } else {
            (255, 200, 0, 255)
        };
        draw_rect(&mut ov, s.x, s.y, s.w, s.h, box_color, 2);

        let p3_color = if s.p3.matched {
            (0, 255, 0, 255)
        } else {
            (255, 50, 80, 255)
        };
        let p4_color = if s.p4.matched {
            (0, 255, 0, 255)
        } else {
            (255, 165, 0, 255)
        };
        draw_crosshair(&mut ov, s.p3.x, s.p3.y, 7, p3_color);
        draw_crosshair(&mut ov, s.p4.x, s.p4.y, 7, p4_color);
    }

    let saved_ov = ov.save(dir.join("daily_bonus_overlay.png")).is_ok();
    (saved_ov, saved_area)
}

fn save_daily_window_overlay(
    screen: &Image,
    check_mark: Option<&MatchBox>,
    slots: &[ClaimSlotScan],
    diag_badge_infos: &[MatchBox],
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }

    let mut ov = screen.clone();

    // check_mark ROI (magenta)
    let (cmx, cmy, cmw, cmh) = DAILY_CHECK_MARK_ROI_XYWH;
    draw_rect(&mut ov, cmx, cmy, cmw.max(0) as u32, cmh.max(0) as u32, (255, 0, 255, 255), 2);
    if let Some(cm) = check_mark {
        let c = if cm.matched { (0, 255, 0, 255) } else { (255, 200, 0, 255) };
        draw_rect(&mut ov, cm.x, cm.y, cm.w, cm.h, c, 2);
    }

    // badge_info ROI (cyan)
    let (bix, biy, biw, bih) = DAILY_BADGE_INFO_ROI_XYWH;
    draw_rect(&mut ov, bix, biy, biw.max(0) as u32, bih.max(0) as u32, (0, 220, 255, 255), 2);

    // Sub-threshold badge_info diagnostics (kuning tipis)
    for d in diag_badge_infos {
        if !d.matched {
            draw_rect(&mut ov, d.x, d.y, d.w, d.h, (255, 200, 0, 255), 1);
        }
    }

    // Matched badge_info slots + claim sub-ROI + claim hit
    for slot in slots {
        let b = &slot.badge_info;
        draw_rect(&mut ov, b.x, b.y, b.w, b.h, (60, 180, 255, 255), 2);

        let (sx, sy, sw, sh) = slot.sub_roi;
        let claim_ok = slot.claim.as_ref().is_some_and(|c| c.matched);
        let sub_color = if claim_ok {
            (0, 255, 0, 255)
        } else {
            (255, 165, 0, 255)
        };
        draw_rect(&mut ov, sx, sy, sw.max(0) as u32, sh.max(0) as u32, sub_color, 2);

        if let Some(cl) = &slot.claim {
            let cl_color = if cl.matched {
                (255, 40, 40, 255)
            } else {
                (255, 220, 0, 255)
            };
            draw_rect(&mut ov, cl.x, cl.y, cl.w, cl.h, cl_color, 3);
        }
        if let Some(ch) = &slot.chest {
            if ch.matched {
                draw_rect(&mut ov, ch.x, ch.y, ch.w, ch.h, (255, 215, 0, 255), 3);
            }
        }
    }

    ov.save(dir.join("daily_bonus_window_overlay.png")).is_ok()
}

fn load_template_opt(path_str: &str) -> Result<Option<Template>> {
    let p = Path::new(path_str);
    if !xbemod_vision::assets::exists(p) {
        return Ok(None);
    }
    Ok(Some(Template::load(p)?))
}

async fn ensure_normal_main(bot: &mut Bot) -> Result<Option<MainKind>> {
    let analyzer = ColorAnalyzer::new();
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let kind = match check_main_screen(&analyzer, &screen, &bot.screen_cfg) {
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
    Ok(Some(kind))
}

async fn wait_for_dailychallenge_window(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let analyzer = ColorAnalyzer::new();
    let start = Instant::now();
    loop {
        let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if is_dailychallenge_window(&analyzer, &screen, &bot.screen_cfg) {
            return Ok(true);
        }
        if start.elapsed() >= timeout {
            return Ok(false);
        }
        sleep_control(DAILY_WINDOW_OPEN_POLL).await?;
    }
}

async fn rewind_and_scan_claims(
    bot: &mut Bot,
    dry_run: bool,
    force_save_overlay: bool,
    prefix: &str,
) -> Result<(bool, String)> {
    let Some(check_tmpl) = load_template_opt(DAILY_CHECK_MARK_TEMPLATE_PATH)? else {
        let msg = format!(
            "{} | template tidak ditemukan: {}",
            prefix, DAILY_CHECK_MARK_TEMPLATE_PATH
        );
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    };
    let Some(info_tmpl) = load_template_opt(DAILY_BADGE_INFO_TEMPLATE_PATH)? else {
        let msg = format!(
            "{} | template tidak ditemukan: {}",
            prefix, DAILY_BADGE_INFO_TEMPLATE_PATH
        );
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    };
    let Some(claim_tmpl) = load_template_opt(DAILY_CLAIM_TEMPLATE_PATH)? else {
        let msg = format!(
            "{} | template tidak ditemukan: {}",
            prefix, DAILY_CLAIM_TEMPLATE_PATH
        );
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    };
    let chest_tmpl = load_template_opt(DAILY_CHEST_TEMPLATE_PATH)?;
    if chest_tmpl.is_none() {
        tracing::warn!(
            "daily_bonus: optional chest template not found: {}",
            DAILY_CHEST_TEMPLATE_PATH
        );
    }

    tracing::info!(
        "daily_bonus: window opened, waiting {}s for animation...",
        DAILY_WINDOW_ANIM_WAIT.as_secs()
    );
    sleep_control(DAILY_WINDOW_ANIM_WAIT).await?;

    // Step 5: klik check_mark sampai hilang (paling kiri), maksimal DAILY_CHECK_MARK_MAX_CLICKS.
    let mut check_clicks = 0usize;
    let mut last_check_hit: Option<MatchBox> = None;
    let mut reached_limit = false;

    for i in 0..DAILY_CHECK_MARK_MAX_CLICKS {
        check_control().await?;
        let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let best = scan_roi_matches(
            &screen,
            DAILY_CHECK_MARK_ROI_XYWH,
            &check_tmpl,
            DAILY_CHECK_MARK_MIN_CONF,
            DAILY_CHECK_MARK_DIAG_CONF,
        )
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence));

        let Some(hit) = best else {
            tracing::info!("daily_bonus: check_mark missing (iter={}) -> already leftmost", i + 1);
            last_check_hit = None;
            break;
        };

        last_check_hit = Some(hit.clone());
        if !hit.matched {
            tracing::info!(
                "daily_bonus: check_mark below threshold (conf={:.3} < {:.2}) -> already leftmost",
                hit.confidence,
                DAILY_CHECK_MARK_MIN_CONF
            );
            break;
        }

        if dry_run {
            tracing::info!(
                "daily_bonus (dry-run): check_mark@({},{}) center=({},{}) conf={:.3} -> skipping tap & continuing scan",
                hit.x,
                hit.y,
                hit.cx,
                hit.cy,
                hit.confidence
            );
            break;
        }

        check_clicks += 1;
        tracing::info!(
            "daily_bonus: tapping check_mark #{}/{} at ({},{}) conf={:.3}",
            check_clicks,
            DAILY_CHECK_MARK_MAX_CLICKS,
            hit.cx,
            hit.cy,
            hit.confidence
        );
        tap(&*bot.emulator, hit.cx, hit.cy).await?;
        sleep_control(DAILY_CHECK_MARK_CLICK_DELAY).await?;

        if i + 1 == DAILY_CHECK_MARK_MAX_CLICKS {
            reached_limit = true;
            tracing::warn!(
                "daily_bonus: check_mark still visible after {}x clicks, continuing scan",
                DAILY_CHECK_MARK_MAX_CLICKS
            );
        }
    }

    // Step 6: scan semua badge_info di (285, 390, 640, 50), sort by x.
    let final_screen =
        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let raw_infos = scan_roi_matches(
        &final_screen,
        DAILY_BADGE_INFO_ROI_XYWH,
        &info_tmpl,
        DAILY_BADGE_INFO_MIN_CONF,
        DAILY_BADGE_INFO_DIAG_CONF,
    );
    let diag_infos = dedupe_and_sort_by_x(raw_infos, DAILY_BADGE_INFO_DEDUPE_PX);
    let matched_infos: Vec<MatchBox> = diag_infos.iter().filter(|m| m.matched).cloned().collect();

    // Step 7: untuk tiap badge_info matched, scan claim.png di (x, y - 40, 120, 100).
    let mut slots: Vec<ClaimSlotScan> = Vec::with_capacity(matched_infos.len());
    let mut claim_found = 0usize;
    let mut chest_found = 0usize;
    for info in matched_infos {
        let sub_roi = claim_sub_roi_xywh(info.x, info.y);
        let best_claim = scan_roi_matches(
            &final_screen,
            sub_roi,
            &claim_tmpl,
            DAILY_CLAIM_MIN_CONF,
            DAILY_CLAIM_DIAG_CONF,
        )
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence));

        let best_chest = chest_tmpl.as_ref().and_then(|ct| {
            scan_roi_matches(
                &final_screen,
                sub_roi,
                ct,
                DAILY_CHEST_MIN_CONF,
                DAILY_CHEST_DIAG_CONF,
            )
            .into_iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
        });

        if best_claim.as_ref().is_some_and(|c| c.matched) {
            claim_found += 1;
        }
        if best_chest.as_ref().is_some_and(|c| c.matched) {
            chest_found += 1;
        }
        slots.push(ClaimSlotScan {
            badge_info: info,
            sub_roi,
            claim: best_claim,
            chest: best_chest,
        });
    }

    let save_dbg = dry_run
        || force_save_overlay
        || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let saved_win_ov =
        save_dbg && save_daily_window_overlay(&final_screen, last_check_hit.as_ref(), &slots, &diag_infos);

    let slot_desc = if slots.is_empty() {
        let best_diag = diag_infos
            .iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            .map(|d| format!("best_diag@({},{})={:.3}", d.x, d.y, d.confidence))
            .unwrap_or_else(|| "none".to_string());
        format!("badge_info=0 ({})", best_diag)
    } else {
        let items: Vec<String> = slots
            .iter()
            .enumerate()
            .map(|(idx, sl)| {
                let c_str = match &sl.claim {
                    Some(c) if c.matched => {
                        format!("CLAIM@({},{}) c=({},{}) {:.3}", c.x, c.y, c.cx, c.cy, c.confidence)
                    }
                    Some(c) => format!("no-claim (best {:.3}@({},{}) )", c.confidence, c.x, c.y),
                    None => "no-claim".to_string(),
                };
                let ch_str = match &sl.chest {
                    Some(ch) if ch.matched => {
                        format!(" [CHEST@({},{}) {:.3}]", ch.x, ch.y, ch.confidence)
                    }
                    Some(ch) => format!(" [no-chest {:.3}]", ch.confidence),
                    None => String::new(),
                };
                format!(
                    "#{}:info@({},{}) {:.3} sub={:?} -> {}{}",
                    idx + 1,
                    sl.badge_info.x,
                    sl.badge_info.y,
                    sl.badge_info.confidence,
                    sl.sub_roi,
                    c_str,
                    ch_str
                )
            })
            .collect();
        let missed_diag: Vec<String> = diag_infos
            .iter()
            .filter(|d| !d.matched)
            .take(5)
            .map(|d| format!("@({},{})={:.3}", d.x, d.y, d.confidence))
            .collect();
        let diag_suffix = if missed_diag.is_empty() {
            String::new()
        } else {
            format!(" | below_thresh_info=[{}]", missed_diag.join(", "))
        };
        format!(
            "badge_info={} claim_match={} chest_match={} [{}]{}",
            slots.len(),
            claim_found,
            chest_found,
            items.join(" | "),
            diag_suffix
        )
    };

    let ov_note = if saved_win_ov {
        " | saved Logs/village_crops/daily_bonus_window_overlay.png"
    } else {
        ""
    };
    let cm_note = format!(
        "check_mark_clicks={}{}",
        check_clicks,
        if reached_limit { "(limit)" } else { "" }
    );

    let msg = format!("{} | {} | {}{}", prefix, cm_note, slot_desc, ov_note);
    tracing::info!("{}", msg);
    Ok((claim_found > 0, msg))
}

/// Vision test & opener + claim detector for Daily / Season Challenges.
///
/// Returns `(detected_claim_or_triggered, summary)`.
pub async fn check_daily_bonus_with_options(
    bot: &mut Bot,
    dry_run: bool,
    force_save_overlay: bool,
) -> Result<(bool, String)> {
    // Jika DailyChallengeWindow sudah terbuka (mis. re-test di Vision Tester), langsung masuk tahap 2.
    let analyzer = ColorAnalyzer::new();
    let initial = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_dailychallenge_window(&analyzer, &initial, &bot.screen_cfg) {
        let mode = if dry_run { "dry-run" } else { "live" };
        let prefix = format!("daily_bonus ({}, already-open)", mode);
        if dry_run {
            return rewind_and_scan_claims(bot, true, force_save_overlay, &prefix).await;
        }
        let (claimed, msg) = execute_live_claim_passes(bot, force_save_overlay, &prefix).await?;
        return Ok((claimed > 0, msg));
    }

    let Some(kind) = ensure_normal_main(bot).await? else {
        return Ok((false, "daily_bonus: gagal mendeteksi MainScreen".to_string()));
    };
    if kind != MainKind::Normal {
        let msg = format!("daily_bonus: harus di MainKind::Normal (saat ini {:?})", kind);
        tracing::info!("{}", msg);
        return Ok((false, msg));
    }

    let Some(tmpl) = load_template_opt(DAILY_BADGE_TEMPLATE_PATH)? else {
        let msg = format!("daily_bonus: template tidak ditemukan: {}", DAILY_BADGE_TEMPLATE_PATH);
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    };

    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let best = scan_roi_matches(
        &screen,
        DAILY_BADGE_ROI_XYWH,
        &tmpl,
        DAILY_BADGE_MIN_CONF,
        DAILY_BADGE_DIAG_CONF,
    )
    .into_iter()
    .max_by(|a, b| a.confidence.total_cmp(&b.confidence));

    let (tw, th) = (tmpl.image.width(), tmpl.image.height());
    let scan = best.map(|m| {
        let ((p3x, p3y), (p4x, p4y)) = daily_pixel_coords(m.cx, m.cy);
        let p3 = probe_pixel(&screen, p3x, p3y, DAILY_PIXEL_3_RGB, DAILY_PIXEL_TOLERANCE);
        let p4 = probe_pixel(&screen, p4x, p4y, DAILY_PIXEL_4_RGB, DAILY_PIXEL_TOLERANCE);
        let trigger = if p3.matched {
            Some("p3")
        } else if p4.matched {
            Some("p4")
        } else {
            None
        };
        DailyBadgeScan {
            x: m.x,
            y: m.y,
            w: m.w,
            h: m.h,
            cx: m.cx,
            cy: m.cy,
            confidence: m.confidence,
            matched: m.matched,
            p3,
            p4,
            trigger,
        }
    });

    let save_dbg = dry_run
        || force_save_overlay
        || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let (saved_ov, saved_area) = if save_dbg {
        save_daily_bonus_debug(&screen, scan.as_ref())
    } else {
        (false, false)
    };
    let dbg_note = if saved_ov || saved_area {
        format!(
            " | saved {}",
            [
                if saved_ov {
                    Some("Logs/village_crops/daily_bonus_overlay.png")
                } else {
                    None
                },
                if saved_area {
                    Some("Logs/village_crops/daily_bonus_area.png")
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
        )
    } else {
        String::new()
    };

    let Some(s) = scan else {
        let msg = format!(
            "daily_bonus: badge tidak ditemukan di ROI {:?} (tmpl {}x{}, diag_conf>={:.2}){}",
            DAILY_BADGE_ROI_XYWH, tw, th, DAILY_BADGE_DIAG_CONF, dbg_note
        );
        tracing::info!("{}", msg);
        return Ok((false, msg));
    };

    let detail = format!(
        "badge@({},{}) center=({},{}) {}x{} conf={:.3} (min={:.2}) | {} | {}",
        s.x,
        s.y,
        s.cx,
        s.cy,
        s.w,
        s.h,
        s.confidence,
        DAILY_BADGE_MIN_CONF,
        fmt_probe("p3", &s.p3),
        fmt_probe("p4", &s.p4)
    );

    if !s.matched {
        let msg = format!("daily_bonus: badge di bawah threshold | {}{}", detail, dbg_note);
        tracing::info!("{}", msg);
        return Ok((false, msg));
    }

    let Some(trig) = s.trigger else {
        let msg = format!(
            "daily_bonus: badge match tapi pixel #3 & #4 tidak cocok -> return | {}{}",
            detail, dbg_note
        );
        tracing::info!("{}", msg);
        return Ok((false, msg));
    };

    if dry_run {
        let msg = format!(
            "daily_bonus (dry-run): trigger={} -> skip tap rect {:?} | {}{}",
            trig, DAILY_BADGE_ROI_XYWH, detail, dbg_note
        );
        tracing::info!("{}", msg);
        return Ok((true, msg));
    }

    let (rx, ry, rw, rh) = DAILY_BADGE_ROI_XYWH;
    let tx = rand_range(rx, rx + rw - 1);
    let ty = rand_range(ry, ry + rh - 1);
    tracing::info!(
        "daily_bonus: trigger={} -> tap random ({},{}) in rect {:?} | {}",
        trig,
        tx,
        ty,
        DAILY_BADGE_ROI_XYWH,
        detail
    );
    tap(&*bot.emulator, tx, ty).await?;

    sleep_control(DAILY_WINDOW_OPEN_POLL).await?;
    let opened = wait_for_dailychallenge_window(bot, DAILY_WINDOW_OPEN_TIMEOUT).await?;
    if !opened {
        let msg = format!(
            "daily_bonus: trigger={} tap=({},{}) window_opened=false | {}{}",
            trig, tx, ty, detail, dbg_note
        );
        tracing::warn!("{}", msg);
        return Ok((false, msg));
    }

    let prefix = format!("daily_bonus: trigger={} tap=({},{}) window_opened=true", trig, tx, ty);
    let (claimed, msg) = execute_live_claim_passes(bot, force_save_overlay, &prefix).await?;
    Ok((claimed > 0, msg))
}

fn dump_reward_ocr_side(
    screen: &Image,
    roi: (i32, i32, u32, u32),
    side: &str,
    out_dir: &Path,
) -> (usize, Option<String>) {
    let (x, y, w, h) = roi;
    let cx = x.max(0) as u32;
    let cy = y.max(0) as u32;
    let cw = w.min(screen.width().saturating_sub(cx));
    let ch = h.min(screen.height().saturating_sub(cy));
    if cw == 0 || ch == 0 {
        return (0, None);
    }

    let raw = image::imageops::crop_imm(screen, cx, cy, cw, ch).to_image();
    let bin = crate::village::clan_capital::isolate_forge_white_text(
        &raw,
        DAILY_REWARD_WHITE_MIN_CHAN,
        DAILY_REWARD_WHITE_MAX_CHROMA,
    );
    let _ = raw.save(out_dir.join(format!("{}_raw.png", side)));
    let _ = bin.save(out_dir.join(format!("{}_bin.png", side)));

    let boxes = crate::village::clan_capital::segment_glyph_boxes(&bin);
    for (idx, &(gx, gy, gw, gh)) in boxes.iter().enumerate() {
        let g = image::imageops::crop_imm(&bin, gx, gy, gw, gh).to_image();
        let _ = g.save(out_dir.join(format!("{}_g{:02}_{}x{}.png", side, idx, gw, gh)));
    }

    // Jika font assets/ocr_symbols/coc-daily-reward sudah tersedia, coba baca teksnya.
    let font_dir = Path::new("assets").join("ocr_symbols").join(DAILY_REWARD_OCR_FONT);
    let text = if xbemod_vision::assets::is_dir(&font_dir) {
        let mut engine = xbemod_vision::SymbolOcr::new();
        if engine.load_font(DAILY_REWARD_OCR_FONT, &font_dir).is_ok() {
            engine
                .recognize(&bin, DAILY_REWARD_OCR_FONT)
                .ok()
                .map(|r| r.text.trim().to_string())
        } else {
            None
        }
    } else {
        None
    };

    (boxes.len(), text)
}

/// Manual Vision Tester helper: open "Choose Your Reward!" popup manually, then run this
/// to dump left/right title OCR crops & segmented glyphs to `Logs/village_crops/daily_reward_glyphs/`.
pub async fn test_dump_reward_choice_ocr_manual(bot: &mut Bot) -> Result<String> {
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let out_dir = xbemod_common::logs_path("village_crops").join("daily_reward_glyphs");
    std::fs::create_dir_all(&out_dir)?;

    let (lg, ltxt) = dump_reward_ocr_side(&screen, DAILY_REWARD_OCR_LEFT_XYWH, "left", &out_dir);
    let (rg, rtxt) = dump_reward_ocr_side(&screen, DAILY_REWARD_OCR_RIGHT_XYWH, "right", &out_dir);

    let mut ov = screen.clone();
    let (lx, ly, lw, lh) = DAILY_REWARD_OCR_LEFT_XYWH;
    let (rx, ry, rw, rh) = DAILY_REWARD_OCR_RIGHT_XYWH;
    draw_rect(&mut ov, lx, ly, lw, lh, (0, 255, 0, 255), 2);
    draw_rect(&mut ov, rx, ry, rw, rh, (0, 220, 255, 255), 2);
        draw_crosshair(&mut ov, DAILY_REWARD_CLOSE_XY.0, DAILY_REWARD_CLOSE_XY.1, 10, (255, 40, 40, 255));
    let (clx, cly, clw, clh) = DAILY_REWARD_CHOOSE_LEFT_XYWH;
    let (crx, cry, crw, crh) = DAILY_REWARD_CHOOSE_RIGHT_XYWH;
    let (sfx, sfy, sfw, sfh) = DAILY_STORAGE_FULL_ROI_XYWH;
    draw_rect(&mut ov, clx, cly, clw as u32, clh as u32, (0, 255, 0, 255), 2);
    draw_rect(&mut ov, crx, cry, crw as u32, crh as u32, (0, 220, 255, 255), 2);
    draw_rect(&mut ov, sfx, sfy, sfw as u32, sfh as u32, (255, 165, 0, 255), 2);
    let ov_saved = ov.save(out_dir.join("daily_reward_ocr_overlay.png")).is_ok();

    let font_note = if ltxt.is_some() || rtxt.is_some() {
        format!(
            " | ocr=[L='{}', R='{}']",
            ltxt.unwrap_or_default(),
            rtxt.unwrap_or_default()
        )
    } else {
        format!(" | font '{}' belum ada (glyph dump saja)", DAILY_REWARD_OCR_FONT)
    };
    let msg = format!(
        "daily_reward_ocr: left_glyphs={} right_glyphs={}{} | saved Logs/village_crops/daily_reward_glyphs/ (overlay={})",
        lg, rg, font_note, ov_saved
    );
    tracing::info!("{}", msg);
    Ok(msg)
}
/// After tapping a Chest reward `Claim!` button:
/// 1. Wait up to 5s for `ChestPage` (fallback: still proceed if animation hides anchors).
/// 2. Tap `cfg.chestpage_ok` (default `(355, 430)`) 5 times with 500ms delay.
/// 3. Poll up to 10s for `ChestPageCollect`.
/// 4. If `ChestPageCollect` appears, tap `cfg.chestpage_collect_ok` (default `(550, 610)`) to dismiss.
pub async fn handle_chest_page_sequence(bot: &mut Bot) -> Result<bool> {
    let analyzer = ColorAnalyzer::new();
    let open_start = Instant::now();
    let mut saw_chest_page = false;
    while open_start.elapsed() < DAILY_WINDOW_OPEN_TIMEOUT {
        let scr = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if is_chest_page(&analyzer, &scr, &bot.screen_cfg) {
            saw_chest_page = true;
            break;
        }
        sleep_control(CHEST_POLL_INTERVAL).await?;
    }
    if !saw_chest_page {
        tracing::warn!(
            "daily_bonus [chest]: ChestPage not detected within {}s -> aborting blind chest open taps",
            DAILY_WINDOW_OPEN_TIMEOUT.as_secs()
        );
        return Ok(false);
    }
    tracing::info!(
        "daily_bonus [chest]: ChestPage detected -> waiting {}s for entry animation",
        CHEST_PAGE_INTRO_DELAY.as_secs()
    );
    sleep_control(CHEST_PAGE_INTRO_DELAY).await?;

    let (tx, ty, _, _) = bot.screen_cfg.chestpage_ok;
    for i in 0..CHEST_OPEN_TAP_COUNT {
        check_control().await?;
        tracing::info!(
            "daily_bonus [chest]: tap open #{}/{} at ({},{})",
            i + 1,
            CHEST_OPEN_TAP_COUNT,
            tx,
            ty
        );
        tap(&*bot.emulator, tx, ty).await?;
        sleep_control(CHEST_OPEN_TAP_DELAY).await?;
    }

    let collect_start = Instant::now();
    let mut saw_collect = false;
    while collect_start.elapsed() < CHEST_COLLECT_WAIT_TIMEOUT {
        let scr = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if is_chest_page_collect(&analyzer, &scr, &bot.screen_cfg) {
            saw_collect = true;
            break;
        }
        sleep_control(CHEST_POLL_INTERVAL).await?;
    }

    if saw_collect {
        let (rx, ry, rw, rh) = bot.screen_cfg.chestpage_collect_ok;
        let cx = if rw > 0 { rand_range(rx, rx + rw as i32 - 1) } else { rx };
        let cy = if rh > 0 { rand_range(ry, ry + rh as i32 - 1) } else { ry };
        tracing::info!(
            "daily_bonus [chest]: ChestPageCollect detected -> tap dismiss random ({},{}) in rect {:?}",
            cx,
            cy,
            bot.screen_cfg.chestpage_collect_ok
        );
        tap(&*bot.emulator, cx, cy).await?;
        sleep_control(Duration::from_millis(500)).await?;
    } else {
        tracing::warn!(
            "daily_bonus [chest]: ChestPageCollect did not appear within {}s",
            CHEST_COLLECT_WAIT_TIMEOUT.as_secs()
        );
    }
    let back = wait_for_dailychallenge_window(bot, DAILY_WINDOW_OPEN_TIMEOUT).await?;
    tracing::debug!("daily_bonus [chest]: back to DailyChallengeWindow={}", back);
    Ok(saw_collect)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardSide {
    Left,
    Right,
}

/// Normalize OCR reward title (lowercase, keep ASCII alnum only so spaces/dashes don't matter).
pub fn normalize_reward_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Built-in smart reward priority score (higher = more desirable).
/// Books > Runes > Shovel/WallRing > Potions > Home Loot > Capital Gold > Builder Loot.
pub fn default_reward_priority_score(norm: &str) -> i32 {
    if norm.contains("bookofeverything") {
        1000
    } else if norm.contains("bookofheroes") {
        980
    } else if norm.contains("bookofbuilding") {
        960
    } else if norm.contains("bookoffighting") {
        940
    } else if norm.contains("bookofspells") {
        920
    } else if norm.contains("runeofdarkelixir") {
        860
    } else if norm.contains("runeofgold") && !norm.contains("builder") {
        840
    } else if norm.contains("runeofelixir") && !norm.contains("builder") {
        830
    } else if norm.contains("runeofbuilder") {
        760
    } else if norm.contains("shovel") {
        720
    } else if norm.contains("builderpotion") {
        680
    } else if norm.contains("researchpotion") {
        660
    } else if norm.contains("petpotion") {
        640
    } else if norm.contains("wallring") {
        600
    } else if norm.contains("chest") {
        580
    } else if norm.contains("clocktowerpotion") {
        560
    } else if norm.contains("resourcepotion") {
        540
    } else if norm.contains("heropotion") || norm.contains("powerpotion") {
        520
    } else if norm.contains("superpotion") || norm.contains("trainingpotion") {
        500
    } else if norm.contains("darkelixir") {
        420
    } else if norm.contains("capitalgold") {
        340
    } else if norm.contains("gold") && !norm.contains("builder") {
        320
    } else if norm.contains("elixir") && !norm.contains("builder") {
        310
    } else if norm.contains("buildergold") || norm.contains("builderelixir") {
        260
    } else if norm.contains("potion") {
        450
    } else if norm.contains("book") {
        900
    } else if norm.contains("rune") {
        800
    } else {
        100
    }
}

/// Decide which card to choose in "Choose Your Reward!" popup.
/// Returns `None` if either side is empty or contains `'?'` (unknown glyph), so caller safely closes X.
pub fn choose_reward_side(
    left_raw: &str,
    right_raw: &str,
    custom_priority: &[String],
) -> Option<RewardSide> {
    let lt = left_raw.trim();
    let rt = right_raw.trim();
    if lt.is_empty() || rt.is_empty() || lt.contains('?') || rt.contains('?') {
        return None;
    }
    let ln = normalize_reward_name(lt);
    let rn = normalize_reward_name(rt);
    if ln.is_empty() || rn.is_empty() {
        return None;
    }

    if !custom_priority.is_empty() {
        let custom_rank = |norm: &str| -> Option<usize> {
            custom_priority
                .iter()
                .map(|p| normalize_reward_name(p))
                .position(|p| !p.is_empty() && norm.contains(&p))
        };
        match (custom_rank(&ln), custom_rank(&rn)) {
            (Some(lr), Some(rr)) if lr != rr => {
                return Some(if lr < rr {
                    RewardSide::Left
                } else {
                    RewardSide::Right
                });
            }
            (Some(_), None) => return Some(RewardSide::Left),
            (None, Some(_)) => return Some(RewardSide::Right),
            _ => {}
        }
    }

    let ls = default_reward_priority_score(&ln);
    let rs = default_reward_priority_score(&rn);
    Some(if rs > ls {
        RewardSide::Right
    } else {
        RewardSide::Left
    })
}

/// Check if the Storage Full popup is currently visible in `(560, 120, 120, 120)`.
pub async fn check_storage_full_popup(bot: &mut Bot) -> Result<Option<MatchBox>> {
    let Some(tmpl) = load_template_opt(DAILY_STORAGE_FULL_TEMPLATE_PATH)? else {
        tracing::debug!(
            "daily_bonus: optional template missing: {}",
            DAILY_STORAGE_FULL_TEMPLATE_PATH
        );
        return Ok(None);
    };
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let hit = scan_roi_matches(
        &screen,
        DAILY_STORAGE_FULL_ROI_XYWH,
        &tmpl,
        DAILY_STORAGE_FULL_MIN_CONF,
        DAILY_STORAGE_FULL_DIAG_CONF,
    )
    .into_iter()
    .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
    if let Some(ref h) = hit {
        tracing::info!(
            "daily_bonus: storage_full probe @({},{}) conf={:.3} matched={}",
            h.x,
            h.y,
            h.confidence,
            h.matched
        );
    }
    Ok(hit.filter(|h| h.matched))
}
pub const DAILY_MAX_CLAIM_PASSES: usize = 8;
pub const DAILY_MAX_SWIPE_PAGES: usize = 10;
pub const DAILY_REWARD_SWIPE_START: (i32, i32) = (870, 365);
pub const DAILY_REWARD_SWIPE_END: (i32, i32) = (300, 365);
pub const DAILY_REWARD_SWIPE_DURATION_MS: u32 = 600;
pub const DAILY_REWARD_SWIPE_SETTLE: Duration = Duration::from_millis(800);
/// Region covering the reward cards strip used to detect when swiping reached the rightmost end.
pub const DAILY_TRACK_DIFF_ROI_XYWH: (i32, i32, u32, u32) = (285, 350, 640, 120);
pub const DAILY_TRACK_MOVED_MIN_DIFF: f32 = 3.0;
/// Rightmost track indicator (`last_page.png`) checked before swiping again.
pub const DAILY_LAST_PAGE_ROI_XYWH: (i32, i32, i32, i32) = (930, 300, 100, 70);
pub const DAILY_LAST_PAGE_TEMPLATE_PATH: &str =
    "assets/templates/daily_challenge/last_page.png";
pub const DAILY_LAST_PAGE_MIN_CONF: f32 = 0.80;
pub const DAILY_LAST_PAGE_DIAG_CONF: f32 = 0.45;
pub const DAILY_SKIP_DIST_PX: i32 = 28;
pub const DAILY_CHOOSE_POPUP_WAIT: Duration = Duration::from_millis(1000);
pub const DAILY_CLOSE_DELAY: Duration = Duration::from_millis(500);
pub const DAILY_MANUAL_NOTIFY_COOLDOWN: Duration = Duration::from_secs(4 * 3600);

fn tap_rect_rand_coords(r: (i32, i32, i32, i32)) -> (i32, i32) {
    let (rx, ry, rw, rh) = r;
    let tx = if rw > 0 { rand_range(rx, rx + rw - 1) } else { rx };
    let ty = if rh > 0 { rand_range(ry, ry + rh - 1) } else { ry };
    (tx, ty)
}

/// Detect close 'X' button of "Choose Your Reward!" popup:
/// template-first (`choose_reward_close.png` in `(885,80,50,50)`), fallback to red cluster near `(910,105)`.
/// Returns `Some((click_x, click_y))` when popup is visible.
fn find_reward_choice_close_button(screen: &Image, close_tmpl: Option<&Template>) -> Option<(i32, i32)> {
    if let Some(tmpl) = close_tmpl {
        if let Some(hit) = scan_roi_matches(
            screen,
            DAILY_REWARD_CLOSE_ROI_XYWH,
            tmpl,
            DAILY_REWARD_CLOSE_MIN_CONF,
            DAILY_REWARD_CLOSE_DIAG_CONF,
        )
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
        {
            if hit.matched {
                tracing::debug!(
                    "daily_bonus: choose_reward_close matched @({},{}) conf={:.3}",
                    hit.x,
                    hit.y,
                    hit.confidence
                );
                return Some((hit.cx, hit.cy));
            }
        }
        // Template ada tapi tidak cocok -> jangan false-positive dari background merah
        return None;
    }

    let (cx, cy) = DAILY_REWARD_CLOSE_XY;
    let mut red_hits = 0usize;
    for dy in -10..=10 {
        for dx in -10..=10 {
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= screen.width() as i32 || y >= screen.height() as i32 {
                continue;
            }
            let p = screen.get_pixel(x as u32, y as u32);
            if p[0] >= 170 && p[1] <= 60 && p[2] <= 70 {
                red_hits += 1;
                if red_hits >= 12 {
                    return Some(DAILY_REWARD_CLOSE_XY);
                }
            }
        }
    }
    None
}

fn read_reward_title_ocr(screen: &Image, roi: (i32, i32, u32, u32)) -> Option<String> {
    let (x, y, w, h) = roi;
    let cx = x.max(0) as u32;
    let cy = y.max(0) as u32;
    let cw = w.min(screen.width().saturating_sub(cx));
    let ch = h.min(screen.height().saturating_sub(cy));
    if cw == 0 || ch == 0 {
        return None;
    }
    let font_dir = Path::new("assets").join("ocr_symbols").join(DAILY_REWARD_OCR_FONT);
    if !xbemod_vision::assets::is_dir(&font_dir) {
        return None;
    }
    let raw = image::imageops::crop_imm(screen, cx, cy, cw, ch).to_image();
    let bin = crate::village::clan_capital::isolate_forge_white_text(
        &raw,
        DAILY_REWARD_WHITE_MIN_CHAN,
        DAILY_REWARD_WHITE_MAX_CHROMA,
    );
    let mut engine = xbemod_vision::SymbolOcr::new();
    engine.load_font(DAILY_REWARD_OCR_FONT, &font_dir).ok()?;
    let res = engine.recognize(&bin, DAILY_REWARD_OCR_FONT).ok()?;
    Some(res.text.trim().to_string())
}

enum StorageFullOutcome {
    NotFull,
    Skipped { note: String, screen: Image },
    Sold { note: String, screen: Image },
}

fn notify_daily_storage_full(bot: &mut Bot, screen: &Image, detail: &str, auto_sell_sold: bool) {
    let shot = if bot.notifier.is_enabled(NotifyEvent::ManualAction) {
        save_temp_image_png(screen)
    } else {
        None
    };
    let (title, description, cooldown_prefix) = if auto_sell_sold {
        (
            xbemod_common::tr("notify.daily_sold_title"),
            xbemod_common::tr_fmt("notify.daily_sold_desc", &[("detail", detail)]),
            "daily_bonus_sell",
        )
    } else {
        (
            xbemod_common::tr("notify.daily_full_title"),
            xbemod_common::tr_fmt("notify.daily_full_desc", &[("detail", detail)]),
            "daily_bonus_full",
        )
    };
    bot.notifier.send(NotifyMessage {
        event: NotifyEvent::ManualAction,
        severity: NotifySeverity::Warning,
        title: title.to_string(),
        description,
        fields: Vec::new(),
        screenshot_path: shot,
        ping: true,
        delete_screenshot_after_send: true,
        cooldown_key: Some(format!("{}:{}", cooldown_prefix, bot.notifier.account_key())),
        cooldown: DAILY_MANUAL_NOTIFY_COOLDOWN,
    });
}

fn scan_sell_for_gems_button(screen: &Image, sell_tmpl: Option<&Template>) -> Option<MatchBox> {
    let tmpl = sell_tmpl?;
    scan_roi_matches(
        screen,
        DAILY_SELL_ROI_XYWH,
        tmpl,
        DAILY_SELL_MIN_CONF,
        DAILY_SELL_DIAG_CONF,
    )
    .into_iter()
    .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
}

async fn handle_storage_full_after_tap(
    bot: &mut Bot,
    label: &str,
    close_tmpl: Option<&Template>,
    sell_tmpl: Option<&Template>,
) -> Result<StorageFullOutcome> {
    sleep_control(DAILY_STORAGE_FULL_CHECK_DELAY).await?;
    let Some(hit) = check_storage_full_popup(bot).await? else {
        // Jika DailyChallengeWindow tertutup padahal storage_full tidak match -> simpan diagnostic overlay!
        let check_scr = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let analyzer = ColorAnalyzer::new();
        if !is_dailychallenge_window(&analyzer, &check_scr, &bot.screen_cfg) {
            let dir = xbemod_common::logs_path("village_crops");
            let _ = std::fs::create_dir_all(&dir);
            let mut ov = check_scr.clone();
            let (sfx, sfy, sfw, sfh) = DAILY_STORAGE_FULL_ROI_XYWH;
            draw_rect(&mut ov, sfx, sfy, sfw as u32, sfh as u32, (0, 220, 255, 255), 2);
            let saved = ov.save(dir.join("daily_storage_full_check.png")).is_ok();
            tracing::warn!(
                "daily_bonus: '{}' closed DailyChallengeWindow but storage_full.png did not match (overlay saved={})",
                label,
                saved
            );
        }
        return Ok(StorageFullOutcome::NotFull);
    };

    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let auto_sell = bot.config.village.daily_bonus_sell_when_full;
    let sell_hit = scan_sell_for_gems_button(&screen, sell_tmpl);
    let matched_sell = sell_hit.as_ref().filter(|s| s.matched);

    if let Some(sh) = matched_sell {
        if auto_sell {
            let detail = format!(
                "{} (storage_full conf={:.2}, tap Sell @({},{}) conf={:.3})",
                label, hit.confidence, sh.cx, sh.cy, sh.confidence
            );
            tracing::warn!("daily_bonus: {} [auto-sell ON] -> tap Sell for Gems", detail);
            tap(&*bot.emulator, sh.cx, sh.cy).await?;
            sleep_control(DAILY_SELL_SETTLE_DELAY).await?;

            // Pastikan popup sisa (Choose Your Reward / storage_full jika ada) ikut tertutup rapi.
            let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some((cx, cy)) = find_reward_choice_close_button(&after, close_tmpl) {
                tap(&*bot.emulator, cx, cy).await?;
                sleep_control(DAILY_CLOSE_DELAY).await?;
            }
            return Ok(StorageFullOutcome::Sold { note: detail, screen });
        }

        let detail = format!(
            "{} (storage_full conf={:.2}; sell_for_gems tersedia @({},{}) rect=({},{},{},{}) conf={:.3} [auto-sell OFF])",
            label, hit.confidence, sh.cx, sh.cy, sh.x, sh.y, sh.w, sh.h, sh.confidence
        );
        tracing::warn!("daily_bonus: {} -> skipped + recorded for Discord summary", detail);
        click_away(&*bot.emulator).await?;
        sleep_control(DAILY_CLOSE_DELAY).await?;
        let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some((cx, cy)) = find_reward_choice_close_button(&after, close_tmpl) {
            tap(&*bot.emulator, cx, cy).await?;
            sleep_control(DAILY_CLOSE_DELAY).await?;
        }
        return Ok(StorageFullOutcome::Skipped { note: detail, screen });
    }

    let sell_diag = match sell_hit {
        Some(sh) => format!("no sell_for_gems (best {:.3} @({},{}))", sh.confidence, sh.cx, sh.cy),
        None => "no sell_for_gems".to_string(),
    };
    let detail = format!("{} (storage_full conf={:.2}, {})", label, hit.confidence, sell_diag);
    tracing::warn!("daily_bonus: {} -> skipped + recorded for Discord summary", detail);

    click_away(&*bot.emulator).await?;
    sleep_control(DAILY_CLOSE_DELAY).await?;
    let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if let Some((cx, cy)) = find_reward_choice_close_button(&after, close_tmpl) {
        tap(&*bot.emulator, cx, cy).await?;
        sleep_control(DAILY_CLOSE_DELAY).await?;
    }
    Ok(StorageFullOutcome::Skipped { note: detail, screen })
}
async fn close_daily_challenge_window(bot: &mut Bot) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_dailychallenge_window(&analyzer, &screen, &bot.screen_cfg) {
        let (cx, cy, cw, ch) = bot.screen_cfg.dailychallenge_window_close;
        let (tx, ty) = tap_rect_rand_coords((cx, cy, cw as i32, ch as i32));
        tracing::info!("daily_bonus: closing DailyChallengeWindow at ({},{})", tx, ty);
        tap(&*bot.emulator, tx, ty).await?;
        sleep_control(DAILY_CLOSE_DELAY).await?;
    }
    Ok(())
}

async fn rewind_check_marks_live(bot: &mut Bot, check_tmpl: &Template) -> Result<(usize, bool)> {
    let mut clicks = 0usize;
    let mut limit_hit = false;
    for i in 0..DAILY_CHECK_MARK_MAX_CLICKS {
        check_control().await?;
        let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let best = scan_roi_matches(
            &screen,
            DAILY_CHECK_MARK_ROI_XYWH,
            check_tmpl,
            DAILY_CHECK_MARK_MIN_CONF,
            DAILY_CHECK_MARK_DIAG_CONF,
        )
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence));

        let Some(hit) = best else {
            tracing::info!("daily_bonus: check_mark missing (iter={}) -> already leftmost", i + 1);
            break;
        };
        if !hit.matched {
            tracing::info!(
                "daily_bonus: check_mark below threshold (conf={:.3} < {:.2}) -> already leftmost",
                hit.confidence,
                DAILY_CHECK_MARK_MIN_CONF
            );
            break;
        }
        clicks += 1;
        tracing::info!(
            "daily_bonus: tapping check_mark #{}/{} at ({},{}) conf={:.3}",
            clicks,
            DAILY_CHECK_MARK_MAX_CLICKS,
            hit.cx,
            hit.cy,
            hit.confidence
        );
        tap(&*bot.emulator, hit.cx, hit.cy).await?;
        sleep_control(DAILY_CHECK_MARK_CLICK_DELAY).await?;
        if i + 1 == DAILY_CHECK_MARK_MAX_CLICKS {
            limit_hit = true;
            tracing::warn!(
                "daily_bonus: check_mark still visible after {}x clicks",
                DAILY_CHECK_MARK_MAX_CLICKS
            );
        }
    }
    Ok((clicks, limit_hit))
}

fn region_mean_abs_diff(a: &Image, b: &Image, roi: (i32, i32, u32, u32)) -> f32 {
    let (x, y, w, h) = roi;
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = (x0 + w).min(a.width()).min(b.width());
    let y1 = (y0 + h).min(a.height()).min(b.height());
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    let mut py = y0;
    while py < y1 {
        let mut px = x0;
        while px < x1 {
            let pa = a.get_pixel(px, py);
            let pb = b.get_pixel(px, py);
            sum += pa[0].abs_diff(pb[0]) as u64
                + pa[1].abs_diff(pb[1]) as u64
                + pa[2].abs_diff(pb[2]) as u64;
            count += 3;
            px += 4;
        }
        py += 4;
    }
    if count == 0 {
        0.0
    } else {
        sum as f32 / count as f32
    }
}
async fn execute_live_claim_passes(bot: &mut Bot, force_save_overlay: bool, prefix: &str) -> Result<(usize, String)> {
    let Some(check_tmpl) = load_template_opt(DAILY_CHECK_MARK_TEMPLATE_PATH)? else {
        return Ok((0, format!("{} | template tidak ada: {}", prefix, DAILY_CHECK_MARK_TEMPLATE_PATH)));
    };
    let Some(info_tmpl) = load_template_opt(DAILY_BADGE_INFO_TEMPLATE_PATH)? else {
        return Ok((0, format!("{} | template tidak ada: {}", prefix, DAILY_BADGE_INFO_TEMPLATE_PATH)));
    };
    let Some(claim_tmpl) = load_template_opt(DAILY_CLAIM_TEMPLATE_PATH)? else {
        return Ok((0, format!("{} | template tidak ada: {}", prefix, DAILY_CLAIM_TEMPLATE_PATH)));
    };
    let chest_tmpl = load_template_opt(DAILY_CHEST_TEMPLATE_PATH)?;
    let close_tmpl = load_template_opt(DAILY_REWARD_CLOSE_TEMPLATE_PATH)?;
    let last_page_tmpl = load_template_opt(DAILY_LAST_PAGE_TEMPLATE_PATH)?;
    let sell_tmpl = load_template_opt(DAILY_SELL_TEMPLATE_PATH)?;

    tracing::info!(
        "daily_bonus: window opened, waiting {}s for animation...",
        DAILY_WINDOW_ANIM_WAIT.as_secs()
    );
    sleep_control(DAILY_WINDOW_ANIM_WAIT).await?;

    let (cm_clicks, cm_limit) = rewind_check_marks_live(bot, &check_tmpl).await?;

    let mut claimed = 0usize;
    let mut chests = 0usize;
    let mut choices = 0usize;
    let mut sold = 0usize;
    let mut storage_full_notes: Vec<String> = Vec::new();
    let mut last_full_screen: Option<Image> = None;
    let mut sold_notes: Vec<String> = Vec::new();
    let mut last_sold_screen: Option<Image> = None;
    let mut unknown_choices = 0usize;
    let mut pages_visited = 0usize;
    let mut saved_ov = false;

    for page in 0..DAILY_MAX_SWIPE_PAGES {
        pages_visited = page + 1;
        let mut skipped_x: Vec<i32> = Vec::new();
        let mut window_closed = false;

        for pass in 0..DAILY_MAX_CLAIM_PASSES {
            check_control().await?;
            let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let analyzer = ColorAnalyzer::new();
            if !is_dailychallenge_window(&analyzer, &screen, &bot.screen_cfg) {
                tracing::warn!(
                    "daily_bonus: no longer on DailyChallengeWindow (page {}, pass {}), stopping",
                    page + 1,
                    pass + 1
                );
                window_closed = true;
                break;
            }

            let raw_infos = scan_roi_matches(
                &screen,
                DAILY_BADGE_INFO_ROI_XYWH,
                &info_tmpl,
                DAILY_BADGE_INFO_MIN_CONF,
                DAILY_BADGE_INFO_DIAG_CONF,
            );
            let diag_infos = dedupe_and_sort_by_x(raw_infos, DAILY_BADGE_INFO_DEDUPE_PX);
            let matched_infos: Vec<MatchBox> = diag_infos.iter().filter(|m| m.matched).cloned().collect();

            if page == 0
                && pass == 0
                && (force_save_overlay || xbemod_common::save_debug_images(bot.config.advanced.debug_images))
            {
                let mut preview_slots = Vec::with_capacity(matched_infos.len());
                for info in &matched_infos {
                    let sub_roi = claim_sub_roi_xywh(info.x, info.y);
                    let best_claim = scan_roi_matches(&screen, sub_roi, &claim_tmpl, DAILY_CLAIM_MIN_CONF, DAILY_CLAIM_DIAG_CONF)
                        .into_iter()
                        .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
                    let best_chest = chest_tmpl.as_ref().and_then(|ct| {
                        scan_roi_matches(&screen, sub_roi, ct, DAILY_CHEST_MIN_CONF, DAILY_CHEST_DIAG_CONF)
                            .into_iter()
                            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
                    });
                    preview_slots.push(ClaimSlotScan {
                        badge_info: info.clone(),
                        sub_roi,
                        claim: best_claim,
                        chest: best_chest,
                    });
                }
                saved_ov = save_daily_window_overlay(&screen, None, &preview_slots, &diag_infos);
            }

            let Some(target) = matched_infos
                .into_iter()
                .find(|info| !skipped_x.iter().any(|sx| (sx - info.x).abs() <= DAILY_SKIP_DIST_PX))
            else {
                tracing::info!(
                    "daily_bonus: page {} finished (no badge_info slots left on pass {})",
                    page + 1,
                    pass + 1
                );
                break;
            };

            let sub_roi = claim_sub_roi_xywh(target.x, target.y);
            let best_claim = scan_roi_matches(&screen, sub_roi, &claim_tmpl, DAILY_CLAIM_MIN_CONF, DAILY_CLAIM_DIAG_CONF)
                .into_iter()
                .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
            let best_chest = chest_tmpl.as_ref().and_then(|ct| {
                scan_roi_matches(&screen, sub_roi, ct, DAILY_CHEST_MIN_CONF, DAILY_CHEST_DIAG_CONF)
                    .into_iter()
                    .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            });

            if let Some(cl) = best_claim.filter(|c| c.matched) {
                if let Some(ch) = best_chest.filter(|c| c.matched) {
                    tracing::info!(
                        "daily_bonus: page {} pass #{} CHEST (conf={:.3}) -> tap Claim ({},{})",
                        page + 1,
                        pass + 1,
                        ch.confidence,
                        cl.cx,
                        cl.cy
                    );
                    tap(&*bot.emulator, cl.cx, cl.cy).await?;
                    let _ = handle_chest_page_sequence(bot).await?;
                    claimed += 1;
                    chests += 1;
                    sleep_control(DAILY_CLOSE_DELAY).await?;
                } else {
                    tracing::info!(
                        "daily_bonus: page {} pass #{} CLAIM biasa -> tap ({},{})",
                        page + 1,
                        pass + 1,
                        cl.cx,
                        cl.cy
                    );
                    tap(&*bot.emulator, cl.cx, cl.cy).await?;
                    match handle_storage_full_after_tap(
                        bot,
                        &format!("Page {} Claim slot x={}", page + 1, target.x),
                        close_tmpl.as_ref(),
                        sell_tmpl.as_ref(),
                    )
                    .await?
                    {
                        StorageFullOutcome::NotFull => {
                            claimed += 1;
                        }
                        StorageFullOutcome::Sold { note, screen } => {
                            claimed += 1;
                            sold += 1;
                            sold_notes.push(note);
                            last_sold_screen = Some(screen);
                        }
                        StorageFullOutcome::Skipped { note, screen } => {
                            storage_full_notes.push(note);
                            last_full_screen = Some(screen);
                            skipped_x.push(target.x);
                        }
                    }
                }
                continue;
            }

            // Tidak ada claim.png -> kemungkinan "Choose Your Reward!" popup.
            let open_rect = choose_open_click_rect(target.x, target.y);
            let (tx, ty) = tap_rect_rand_coords(open_rect);
            tracing::info!(
                "daily_bonus: page {} pass #{} without Claim -> tapping card ({},{}) {:?}",
                page + 1,
                pass + 1,
                tx,
                ty,
                open_rect
            );
            tap(&*bot.emulator, tx, ty).await?;
            sleep_control(DAILY_CHOOSE_POPUP_WAIT).await?;

            let pop_screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let Some((close_x, close_y)) = find_reward_choice_close_button(&pop_screen, close_tmpl.as_ref()) else {
                tracing::info!(
                    "daily_bonus: Choose Your Reward popup did not open at slot x={} -> skip",
                    target.x
                );
                skipped_x.push(target.x);
                continue;
            };

            let left_opt = read_reward_title_ocr(&pop_screen, DAILY_REWARD_OCR_LEFT_XYWH);
            let right_opt = read_reward_title_ocr(&pop_screen, DAILY_REWARD_OCR_RIGHT_XYWH);
            let l_str = left_opt.clone().unwrap_or_default();
            let r_str = right_opt.clone().unwrap_or_default();
            tracing::info!("daily_bonus [choice]: L='{}' vs R='{}'", l_str, r_str);

            let Some(side) = choose_reward_side(&l_str, &r_str, &bot.config.village.daily_bonus_reward_priority) else {
                tracing::warn!(
                    "daily_bonus [choice]: OCR incomplete ('{}' vs '{}') -> dumping glyphs & closing X ({},{})",
                    l_str,
                    r_str,
                    close_x,
                    close_y
                );
                let out_dir = xbemod_common::logs_path("village_crops").join("daily_reward_glyphs");
                let _ = std::fs::create_dir_all(&out_dir);
                let _ = dump_reward_ocr_side(&pop_screen, DAILY_REWARD_OCR_LEFT_XYWH, "left", &out_dir);
                let _ = dump_reward_ocr_side(&pop_screen, DAILY_REWARD_OCR_RIGHT_XYWH, "right", &out_dir);
                tap(&*bot.emulator, close_x, close_y).await?;
                sleep_control(DAILY_CLOSE_DELAY).await?;
                unknown_choices += 1;
                skipped_x.push(target.x);
                continue;
            };

            let (btn_rect, picked_name) = match side {
                RewardSide::Left => (DAILY_REWARD_CHOOSE_LEFT_XYWH, l_str.as_str()),
                RewardSide::Right => (DAILY_REWARD_CHOOSE_RIGHT_XYWH, r_str.as_str()),
            };
            let (bx, by) = tap_rect_rand_coords(btn_rect);
            tracing::info!(
                "daily_bonus [choice]: pilih {:?} ('{}') -> tap random ({},{}) in {:?}",
                side,
                picked_name,
                bx,
                by,
                btn_rect
            );
            tap(&*bot.emulator, bx, by).await?;
            if normalize_reward_name(picked_name).contains("chest") {
                tracing::info!("daily_bonus [choice]: reward '{}' adalah Chest -> jalankan ChestPage sequence", picked_name);
                let _ = handle_chest_page_sequence(bot).await?;
                claimed += 1;
                chests += 1;
                choices += 1;
                sleep_control(DAILY_CLOSE_DELAY).await?;
            } else {
                match handle_storage_full_after_tap(
                    bot,
                    &format!("Page {} Choice '{}'", page + 1, picked_name),
                    close_tmpl.as_ref(),
                    sell_tmpl.as_ref(),
                )
                .await?
                {
                    StorageFullOutcome::NotFull => {
                        claimed += 1;
                        choices += 1;
                    }
                    StorageFullOutcome::Sold { note, screen } => {
                        claimed += 1;
                        choices += 1;
                        sold += 1;
                        sold_notes.push(note);
                        last_sold_screen = Some(screen);
                    }
                    StorageFullOutcome::Skipped { note, screen } => {
                        storage_full_notes.push(note);
                        last_full_screen = Some(screen);
                        skipped_x.push(target.x);
                    }
                }
            }
        }

        if window_closed || page + 1 >= DAILY_MAX_SWIPE_PAGES {
            break;
        }

        // Cek apakah sudah berada di halaman paling kanan (`last_page.png` di 930,300,100,70).
        let before_swipe = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(ref lp_tmpl) = last_page_tmpl {
            if let Some(hit) = scan_roi_matches(
                &before_swipe,
                DAILY_LAST_PAGE_ROI_XYWH,
                lp_tmpl,
                DAILY_LAST_PAGE_MIN_CONF,
                DAILY_LAST_PAGE_DIAG_CONF,
            )
            .into_iter()
            .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            {
                if hit.matched {
                    tracing::info!(
                        "daily_bonus: last_page.png detected @({},{}) conf={:.3} -> already rightmost, done",
                        hit.x,
                        hit.y,
                        hit.confidence
                    );
                    break;
                }
                tracing::debug!(
                    "daily_bonus: last_page diag @({},{}) conf={:.3} (not rightmost yet)",
                    hit.x,
                    hit.y,
                    hit.confidence
                );
            }
        }

        // Swipe ke halaman reward berikutnya (870,365 -> 300,365) & cek apakah track benar-benar bergeser.
        tracing::info!(
            "daily_bonus: swiping page track {}/{} ({},{}) -> ({},{})",
            page + 1,
            DAILY_MAX_SWIPE_PAGES,
            DAILY_REWARD_SWIPE_START.0,
            DAILY_REWARD_SWIPE_START.1,
            DAILY_REWARD_SWIPE_END.0,
            DAILY_REWARD_SWIPE_END.1
        );
        bot.emulator
            .swipe(
                DAILY_REWARD_SWIPE_START.0,
                DAILY_REWARD_SWIPE_START.1,
                DAILY_REWARD_SWIPE_END.0,
                DAILY_REWARD_SWIPE_END.1,
                DAILY_REWARD_SWIPE_DURATION_MS,
            )
            .await?;
        sleep_control(DAILY_REWARD_SWIPE_SETTLE).await?;

        let after_swipe = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let diff = region_mean_abs_diff(&before_swipe, &after_swipe, DAILY_TRACK_DIFF_ROI_XYWH);
        tracing::info!("daily_bonus: track diff after swipe = {:.2} (min={:.1})", diff, DAILY_TRACK_MOVED_MIN_DIFF);
        if diff < DAILY_TRACK_MOVED_MIN_DIFF {
            tracing::info!("daily_bonus: track did not shift -> already at rightmost end");
            break;
        }
    }

    close_daily_challenge_window(bot).await?;

    let storage_full_count = storage_full_notes.len();
    if let Some(ref full_scr) = last_full_screen {
        let cnt_str = storage_full_count.to_string();
        let notes_str = storage_full_notes.join(" | ");
        let summary = xbemod_common::tr_fmt(
            "notify.daily_full_summary",
            &[("count", &cnt_str), ("notes", &notes_str)],
        );
        notify_daily_storage_full(bot, full_scr, &summary, false);
    }
    if let Some(ref sold_scr) = last_sold_screen {
        let cnt_str = sold_notes.len().to_string();
        let notes_str = sold_notes.join(" | ");
        let summary = xbemod_common::tr_fmt(
            "notify.daily_sold_summary",
            &[("count", &cnt_str), ("notes", &notes_str)],
        );
        notify_daily_storage_full(bot, sold_scr, &summary, true);
    }

    let ov_note = if saved_ov {
        " | saved Logs/village_crops/daily_bonus_window_overlay.png"
    } else {
        ""
    };
    let msg = format!(
        "{} | check_mark_clicks={}{} | pages={} | claimed={} (chests={}, choices={}, sold={}) storage_full={} unknown_ocr={}{}",
        prefix,
        cm_clicks,
        if cm_limit { "(limit)" } else { "" },
        pages_visited,
        claimed,
        chests,
        choices,
        sold,
        storage_full_count,
        unknown_choices,
        ov_note
    );
    tracing::info!("{}", msg);
    Ok((claimed, msg))
}
/// Entrypoint for `Bot::check_daily_bonus` in the main loop.
/// Returns number of rewards claimed.
pub async fn claim_daily_bonus(bot: &mut Bot) -> Result<usize> {
    let (_ok, msg) = check_daily_bonus_with_options(bot, false, false).await?;
    tracing::debug!("claim_daily_bonus done: {}", msg);
    // Parse claimed=N hanya untuk nilai balik ringkas (semua detail sudah ter-log).
    let n = msg
        .split("claimed=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    Ok(n)
}
/// Manual Vision Tester helper: open Storage Full popup manually, then run this to verify
/// `storage_full.png` in `(560,120,120,120)` and `sell_for_gems.png` in `(400,470,270,130)`.
/// Saves `Logs/village_crops/daily_sell_overlay.png`. If `!dry_run && daily_bonus_sell_when_full`,
/// taps the matched `sell_for_gems` button center.
pub async fn test_storage_full_sell_manual(bot: &mut Bot, dry_run: bool) -> Result<String> {
    let screen = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let sf_tmpl = load_template_opt(DAILY_STORAGE_FULL_TEMPLATE_PATH)?;
    let sell_tmpl = load_template_opt(DAILY_SELL_TEMPLATE_PATH)?;

    let sf_hit = sf_tmpl.as_ref().and_then(|t| {
        scan_roi_matches(
            &screen,
            DAILY_STORAGE_FULL_ROI_XYWH,
            t,
            DAILY_STORAGE_FULL_MIN_CONF,
            DAILY_STORAGE_FULL_DIAG_CONF,
        )
        .into_iter()
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
    });
    let sell_hit = scan_sell_for_gems_button(&screen, sell_tmpl.as_ref());

    let dir = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dir);
    let mut ov = screen.clone();
    let (sfx, sfy, sfw, sfh) = DAILY_STORAGE_FULL_ROI_XYWH;
    let (slx, sly, slw, slh) = DAILY_SELL_ROI_XYWH;
    draw_rect(&mut ov, sfx, sfy, sfw as u32, sfh as u32, (0, 220, 255, 255), 2);
    draw_rect(&mut ov, slx, sly, slw as u32, slh as u32, (255, 215, 0, 255), 2);
    if let Some(ref h) = sf_hit {
        let c = if h.matched { (0, 255, 0, 255) } else { (255, 165, 0, 255) };
        draw_rect(&mut ov, h.x, h.y, h.w, h.h, c, 2);
    }
    if let Some(ref sh) = sell_hit {
        let c = if sh.matched { (0, 255, 0, 255) } else { (255, 80, 80, 255) };
        draw_rect(&mut ov, sh.x, sh.y, sh.w, sh.h, c, 3);
        draw_crosshair(&mut ov, sh.cx, sh.cy, 8, c);
    }
    let ov_saved = ov.save(dir.join("daily_sell_overlay.png")).is_ok();

    let sf_desc = match &sf_hit {
        Some(h) => format!("storage_full@({},{}) conf={:.3} [{}]", h.x, h.y, h.confidence, if h.matched { "OK" } else { "LOW" }),
        None if sf_tmpl.is_none() => "storage_full=MISSING_TMPL".to_string(),
        None => "storage_full=MISS".to_string(),
    };
    let sell_desc = match &sell_hit {
        Some(sh) => format!(
            "sell_for_gems@({},{}) center=({},{}) {}x{} conf={:.3} [{}]",
            sh.x, sh.y, sh.cx, sh.cy, sh.w, sh.h, sh.confidence,
            if sh.matched { "OK" } else { "LOW" }
        ),
        None if sell_tmpl.is_none() => "sell_for_gems=MISSING_TMPL".to_string(),
        None => "sell_for_gems=MISS".to_string(),
    };

    let auto_sell = bot.config.village.daily_bonus_sell_when_full;
    let action = if let Some(sh) = sell_hit.as_ref().filter(|s| s.matched) {
        if dry_run {
            format!("dry-run: skip tap ({},{})", sh.cx, sh.cy)
        } else if !auto_sell {
            format!("auto-sell OFF -> coord=({},{}) rect=({},{},{},{}) (tidak diklik)", sh.cx, sh.cy, sh.x, sh.y, sh.w, sh.h)
        } else {
            tap(&*bot.emulator, sh.cx, sh.cy).await?;
            sleep_control(DAILY_SELL_SETTLE_DELAY).await?;
            format!("auto-sell ON -> TAPPED ({},{})", sh.cx, sh.cy)
        }
    } else {
        "no sell tap".to_string()
    };

    let msg = format!(
        "daily_sell_test: {} | {} | {} | saved=Logs/village_crops/daily_sell_overlay.png ({})",
        sf_desc, sell_desc, action, ov_saved
    );
    tracing::info!("{}", msg);
    Ok(msg)
}
#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    #[test]
    fn pixel_coords_offsets() {
        let (p3, p4) = daily_pixel_coords(188, 718);
        assert_eq!(p3, (210, 700));
        assert_eq!(p4, (165, 701));
    }

    #[test]
    fn claim_sub_roi_offset_calc() {
        assert_eq!(claim_sub_roi_xywh(350, 410), (350, 370, 120, 100));
    }

    #[test]
    fn dedupe_and_sort_keeps_strongest_sorted_by_x() {
        let mk = |x: i32, y: i32, conf: f32| MatchBox {
            x,
            y,
            w: 16,
            h: 16,
            cx: x + 8,
            cy: y + 8,
            confidence: conf,
            matched: conf >= 0.78,
        };
        let out = dedupe_and_sort_by_x(
            vec![mk(500, 400, 0.90), mk(310, 400, 0.85), mk(315, 402, 0.95)],
            20,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].x, 315);
        assert_eq!(out[1].x, 500);
    }

    #[test]
    fn hex_and_diff() {
        assert_eq!(format_hex_rgb(DAILY_PIXEL_3_RGB), "#C81936");
        assert_eq!(format_hex_rgb(DAILY_PIXEL_4_RGB), "#916349");
        assert_eq!(pixel_max_diff([0xC8, 0x19, 0x36], [0xC8, 0x19, 0x36]), 0);
        assert_eq!(pixel_max_diff([0xD0, 0x10, 0x30], [0xC8, 0x19, 0x36]), 9);
    }

    #[test]
    fn probe_pixel_cases() {
        let mut img = ImageBuf::from_pixel(10, 10, Rgba([0, 0, 0, 255]));
        img.put_pixel(3, 4, Rgba([0xC8, 0x19, 0x36, 255]));

        let ok = probe_pixel(&img, 3, 4, DAILY_PIXEL_3_RGB, 20);
        assert!(ok.matched);
        assert_eq!(ok.max_diff, Some(0));

        let miss = probe_pixel(&img, 0, 0, DAILY_PIXEL_3_RGB, 20);
        assert!(!miss.matched);
        assert_eq!(miss.actual, Some([0, 0, 0]));

        let oob = probe_pixel(&img, -1, 4, DAILY_PIXEL_3_RGB, 20);
        assert!(!oob.matched);
        assert_eq!(oob.actual, None);
    }

    #[test]
    fn reward_choice_priority_and_unknown_guard() {
        assert_eq!(choose_reward_side("Capital Gold", "Builder Gold", &[]), Some(RewardSide::Left));
        assert_eq!(choose_reward_side("Research Potion", "Book of Heroes", &[]), Some(RewardSide::Right));
        assert_eq!(choose_reward_side("Pet Potion", "Research Potion", &[]), Some(RewardSide::Right));
        assert_eq!(choose_reward_side("Wall Ring", "Chest", &[]), Some(RewardSide::Left));
        assert_eq!(choose_reward_side("Clock Tower Potion", "Chest", &[]), Some(RewardSide::Right));
        assert_eq!(choose_reward_side("Re?earchPotion", "PetPotion", &[]), None);
        assert_eq!(
            choose_reward_side(
                "Book of Heroes",
                "Capital Gold",
                &["capital gold".to_string()]
            ),
            Some(RewardSide::Right)
        );
    }

    #[test]
    fn choose_open_click_rect_hits_card_body() {
        assert_eq!(choose_open_click_rect(625, 405), (645, 395, 100, 80));
    }

    #[test]
    fn track_diff_detects_movement() {
        let a = ImageBuf::from_pixel(1000, 500, Rgba([10, 20, 30, 255]));
        let b = a.clone();
        assert_eq!(region_mean_abs_diff(&a, &b, DAILY_TRACK_DIFF_ROI_XYWH), 0.0);

        let c = ImageBuf::from_pixel(1000, 500, Rgba([40, 50, 60, 255]));
        let diff = region_mean_abs_diff(&a, &c, DAILY_TRACK_DIFF_ROI_XYWH);
        assert!(diff > DAILY_TRACK_MOVED_MIN_DIFF);
    }
}