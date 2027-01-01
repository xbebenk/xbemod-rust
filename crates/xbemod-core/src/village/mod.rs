//! Village management: camera/size/scenery, TH detection, collect, CC wrappers, switch account, and reports.
//! (Auto-upgrade logic lives in `crate::auto_upgrade`.)

use self::scenery::is_inside_diamond;
use self::size::get_village_size;
use crate::bot::Bot;
use crate::screen::{check_main_screen, open_supercell_id_drawer, wait_main_screen_kind, MainKind};
use anyhow::{anyhow, Result};
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};
pub mod achievements;
pub mod clan_capital;
pub mod daily_bonus;
pub mod free_magic_items;
pub mod gembox;
pub mod loot_cart;
pub mod magic_items;
pub mod report;
pub mod tombstones;
pub mod size;
pub mod objects;
pub mod obstacles;
pub mod scenery;
pub mod townhall;
pub mod super_troop;
pub mod trader;
pub mod treasury;
pub mod view;

/// Zoom out the village view using a minitouch pinch-in script.
///
/// Generates a script file, pushes it to the device, and runs minitouch with
/// `-i -f`. Coordinates are scaled to the minitouch device resolution
/// (typically 760x1080 on MuMu).
pub async fn zoomout(bot: &mut Bot) -> Result<()> {
    bot.emulator.zoom_out(false).await?;
    crate::control::sleep_control(std::time::Duration::from_millis(600)).await?;
    Ok(())
}

/// Collect resources from the village.
///
/// Determine the village diamond via `get_village_size`, then for each resource
/// type (gold/elixir/dark) find all template matches, keep only those inside the
/// diamond, and tap the highest-confidence one (one per type, no double click).
pub async fn collect_resources(bot: &mut Bot) -> Result<()> {
    let _ = collect_resources_with_mode(bot, false).await?;
    Ok(())
}

fn save_collect_overlay(
    screen: &Image,
    roi: (i32, i32, i32, i32),
    targets: &[(String, i32, i32, f32)],
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = screen.clone();
    let (rx0, ry0, rx1, ry1) = roi;
    crate::helpers::pixels::draw_rect(
        &mut ov,
        rx0,
        ry0,
        (rx1 - rx0).max(0) as u32,
        (ry1 - ry0).max(0) as u32,
        (0, 220, 255, 255),
        2,
    );
    for (name, x, y, _conf) in targets {
        let color = match name.as_str() {
            "gold" => (255, 215, 0, 255),
            "elixir" => (230, 60, 255, 255),
            "dark" => (220, 220, 255, 255),
            _ => (0, 255, 0, 255),
        };
        crate::helpers::pixels::draw_rect(&mut ov, x - 22, y - 22, 44, 44, color, 3);
    }
    ov.save(dir.join("collect_overlay.png")).is_ok()
}

/// Collect resources with optional dry-run mode (no tap, saves overlay to `Logs/village_crops/collect_overlay.png`).
pub async fn collect_resources_with_mode(bot: &mut Bot, dry_run: bool) -> Result<String> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;

    // Pakai diamond cache hasil converge_view jika sudah ada; hitung hanya jika belum ada.
    let diamond = match bot.village_diamond {
        Some(d) => d,
        None => {
            let vs = get_village_size(&screen);
            match vs.diamond {
                Some(d) => {
                    bot.village_diamond = Some(d);
                    d
                }
                None => {
                    let msg = "collect: diamond tidak diketahui, batalkan collect".to_string();
                    tracing::warn!("{}", msg);
                    return Ok(msg);
                }
            }
        }
    };

    let (left, right, top, bottom) = diamond;
    let rx0 = left.max(0);
    let ry0 = top.max(0);
    let rx1 = right.min(screen.width() as i32);
    let ry1 = bottom.min(screen.height() as i32);
    if rx1 <= rx0 || ry1 <= ry0 {
        let msg = format!("collect: batas diamond tidak valid {:?}", diamond);
        tracing::warn!("{}", msg);
        return Ok(msg);
    }
    let roi_img = image::imageops::crop_imm(
        &screen,
        rx0 as u32,
        ry0 as u32,
        (rx1 - rx0) as u32,
        (ry1 - ry0) as u32,
    )
    .to_image();

    let dir = Path::new("assets").join("templates").join("collect");
    let types = [
        ("gold", "gold.png"),
        ("elixir", "elixir.png"),
        ("dark", "dark.png"),
    ];
    let matcher = TemplateMatcher {
        min_confidence: 0.80,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut targets: Vec<(String, i32, i32, f32)> = Vec::new();
    for (name, file) in types {
        let path = dir.join(file);
        if !xbemod_vision::assets::exists(&path) {
            tracing::warn!("collect: template {} missing", path.display());
            continue;
        }
        let tmpl = match Template::load(&path) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("collect: failed to load {}: {}", path.display(), e);
                continue;
            }
        };

        let pick = matcher
            .find_all(&roi_img, &tmpl)
            .into_iter()
            .map(|m| {
                let (cx, cy) = m.center();
                (cx + rx0, cy + ry0, m.confidence)
            })
            .filter(|&(cx, cy, _)| is_inside_diamond(cx, cy, diamond))
            .max_by(|a, b| a.2.total_cmp(&b.2));

        if let Some((cx, cy, conf)) = pick {
            tracing::info!(
                "collect: selected {} at ({},{}) conf={:.2}",
                name,
                cx,
                cy,
                conf
            );
            targets.push((name.to_string(), cx, cy, conf));
        } else {
            tracing::info!("collect: {} has no match inside diamond", name);
        }
    }

    let save_ov = dry_run || xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let saved_ov = save_ov && save_collect_overlay(&screen, (rx0, ry0, rx1, ry1), &targets);

    let detail = if targets.is_empty() {
        "none".to_string()
    } else {
        targets
            .iter()
            .map(|(n, x, y, c)| format!("{}@({},{}) {:.2}", n, x, y, c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let ov_suffix = if saved_ov {
        " | saved Logs/village_crops/collect_overlay.png"
    } else {
        ""
    };

    if dry_run {
        let msg = format!(
            "collect (dry-run): {} found [{}]{}",
            targets.len(),
            detail,
            ov_suffix
        );
        tracing::info!("{}", msg);
        return Ok(msg);
    }

    for (name, x, y, conf) in &targets {
        crate::control::check_control().await?;
        tracing::info!("collect: tapping {} at ({},{}) conf={:.2}", name, x, y, conf);
        bot.emulator.tap(*x, *y).await?;
        crate::control::sleep_control(std::time::Duration::from_millis(300)).await?;
    }
    let msg = format!(
        "collect: {} tapped [{}]{}",
        targets.len(),
        detail,
        ov_suffix
    );
    tracing::info!("{}", msg);
    Ok(msg)
}



/// Request clan castle troops.
pub async fn request_cc(bot: &mut Bot) -> Result<()> {
    let _ = crate::donate::run_request_cc(bot).await?;
    Ok(())
}

/// Donate troops to clan castle.
pub async fn donate_cc(bot: &mut Bot) -> Result<()> {
    let _ = crate::donate::run_donate_cc(bot).await?;
    Ok(())
}

/// Manage obstacles (remove normal/event/stone obstacles).
pub async fn clear_obstacles(bot: &mut Bot) -> Result<()> {
    let _ = obstacles::clear_obstacles(bot).await?;
    Ok(())
}

/// Manage shield state.
pub async fn manage_shield(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Managing shield");
    Ok(())
}

const ACCOUNT_MIN: u32 = 1;
const ACCOUNT_MAX: u32 = 16;

const WAIT_PIXEL_TIMEOUT: Duration = Duration::from_secs(8);
const POST_SWITCH_WAIT: Duration = Duration::from_secs(10);

// Pixel #F2F2F2 verifying the Supercell ID account list is scrolled to the top (1080x760).
const PIXEL_ACCOUNT_LIST_TOP: (u32, u32) = (885, 363);
const COLOR_ACCOUNT_LIST_TOP: [u8; 3] = [0xF2, 0xF2, 0xF2];
const ACCOUNT_LIST_TOP_TOLERANCE: u8 = 10;
const ACCOUNT_LIST_MAX_DRAGS: usize = 5;

// Koordinat swipe list akun (1080x760).
// Kalibrasi PAGE_DRAG_START_Y / PAGE_DRAG_END_Y / PAGE_DRAG_DURATION_MS
// supaya 1 swipe pas menggeser 3 baris akun (3 * 96px = 288px).
const LIST_SWIPE_X: i32 = 885;
const TOP_DRAG_START_Y: i32 = 330;
const TOP_DRAG_END_Y: i32 = 630;
const TOP_DRAG_DURATION_MS: u32 = 1000;

const PAGE_DRAG_START_Y: i32 = 624;
const PAGE_DRAG_END_Y: i32 = 320;
const PAGE_DRAG_DURATION_MS: u32 = 1200;
const PAGE_DRAG_SETTLE_MS: u64 = 1500;

const SPLITTER_ROI: (i32, i32, i32, i32) = (860, 420, 910, 690);
const SPLITTER_TEMPLATE_PATH: &str = "assets/templates/switchaccount/splitter.png";
const BOTTOM_PAGE_ROI: (i32, i32, i32, i32) = (800, 570, 960, 670);
const BOTTOM_PAGE_TEMPLATE_PATH: &str = "assets/templates/switchaccount/bottom_page.png";
const CLICK_Y_OFFSET: i32 = 30;

// Relative card fingerprint crop from each splitter center (avatar + ID name + in-game name).
const CARD_CROP_OFFSET_X: i32 = -195;
const CARD_CROP_OFFSET_Y: i32 = -70;
const CARD_CROP_W: u32 = 265;
const CARD_CROP_H: u32 = 52;
const PAGE_CHANGE_MIN_DIFF: f32 = 6.0;
const PAGE_CHANGE_POLL_SECS: usize = 5;
const PAGE_SWIPE_MAX_RETRIES: usize = 2;

fn target_rgba(rgb: [u8; 3]) -> Rgba<u8> {
    Rgba([rgb[0], rgb[1], rgb[2], 255])
}

/// Write a fresh screenshot, then read it back through the configured capture backend.
async fn capture_screen(bot: &mut Bot) -> Result<Image> {
    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    Ok(bot.capture.capture(None).await?)
}

async fn pixel_is(bot: &mut Bot, x: u32, y: u32, rgb: [u8; 3], tolerance: u8) -> Result<bool> {
    let screen = capture_screen(bot).await?;
    let analyzer = ColorAnalyzer::new();
    Ok(analyzer.color_at(&screen, x, y, target_rgba(rgb), tolerance))
}


/// Crop a grayscale fingerprint of the account card located above `splitter`.
fn crop_account_card_gray(screen: &Image, splitter: &xbemod_vision::Match) -> Vec<u8> {
    let (cx, cy) = splitter.center();
    let x0 = cx + CARD_CROP_OFFSET_X;
    let y0 = cy + CARD_CROP_OFFSET_Y;
    let max_x = screen.width().saturating_sub(1) as i32;
    let max_y = screen.height().saturating_sub(1) as i32;
    let mut out = Vec::with_capacity((CARD_CROP_W * CARD_CROP_H) as usize);
    for dy in 0..CARD_CROP_H as i32 {
        let py = (y0 + dy).clamp(0, max_y) as u32;
        for dx in 0..CARD_CROP_W as i32 {
            let px = (x0 + dx).clamp(0, max_x) as u32;
            let p = screen.get_pixel(px, py).0;
            let luma = ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
            out.push(luma);
        }
    }
    out
}

/// Mean absolute grayscale difference between two single card fingerprints.
fn card_mean_abs_diff(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return f32::MAX;
    }
    let mut total_diff = 0u64;
    for j in 0..n {
        total_diff += (a[j] as i32 - b[j] as i32).unsigned_abs() as u64;
    }
    total_diff as f32 / n as f32
}

/// Mean absolute grayscale difference across aligned card fingerprints (`0.0` = identical).
fn account_cards_mean_abs_diff(prev: &[Vec<u8>], cur: &[Vec<u8>]) -> f32 {
    let pairs = prev.len().min(cur.len());
    if pairs == 0 {
        return 0.0;
    }
    let mut total_diff = 0u64;
    let mut total_px = 0u64;
    for i in 0..pairs {
        let a = &prev[i];
        let b = &cur[i];
        let n = a.len().min(b.len());
        for j in 0..n {
            total_diff += (a[j] as i32 - b[j] as i32).unsigned_abs() as u64;
        }
        total_px += n as u64;
    }
    if total_px == 0 {
        0.0
    } else {
        total_diff as f32 / total_px as f32
    }
}

/// Detect how many trailing cards in `prev` repeat at the start of `cur` (last-page clamp / partial scroll).
/// Returns `(overlap_count, pair_diffs)` where `pair_diffs` holds the matched card diffs (or `[tail_vs_head]` when `0`).
fn detect_page_overlap(prev: &[Vec<u8>], cur: &[Vec<u8>]) -> (usize, Vec<f32>) {
    let max_k = prev.len().min(cur.len());
    if max_k == 0 {
        return (0, Vec::new());
    }
    for k in (1..=max_k).rev() {
        let mut diffs = Vec::with_capacity(k);
        let mut all_match = true;
        for i in 0..k {
            let d = card_mean_abs_diff(&prev[prev.len() - k + i], &cur[i]);
            if d >= PAGE_CHANGE_MIN_DIFF {
                all_match = false;
                break;
            }
            diffs.push(d);
        }
        if all_match {
            return (k, diffs);
        }
    }
    let tail_head = card_mean_abs_diff(&prev[prev.len() - 1], &cur[0]);
    (0, vec![tail_head])
}

fn draw_rect_outline(img: &mut Image, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgba<u8>) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    if w <= 0 || h <= 0 {
        return;
    }
    let lx = x0.clamp(0, w - 1);
    let rx = x1.clamp(0, w - 1);
    let ty = y0.clamp(0, h - 1);
    let by = y1.clamp(0, h - 1);
    for x in lx..=rx {
        img.put_pixel(x as u32, ty as u32, color);
        img.put_pixel(x as u32, by as u32, color);
    }
    for y in ty..=by {
        img.put_pixel(lx as u32, y as u32, color);
        img.put_pixel(rx as u32, y as u32, color);
    }
}

fn save_switch_account_debug(
    screen: &Image,
    splitters: &[xbemod_vision::Match],
    tap_pos: Option<(i32, i32)>,
    name: &str,
) {
    let dir = xbemod_common::logs_path("switch_account_debug");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!("switch-account: failed to create debug dir {}: {}", dir.display(), e);
        return;
    }
    let mut ov = screen.clone();
    // Yellow = SPLITTER_ROI, Magenta = BOTTOM_PAGE_ROI
    draw_rect_outline(
        &mut ov,
        SPLITTER_ROI.0,
        SPLITTER_ROI.1,
        SPLITTER_ROI.2,
        SPLITTER_ROI.3,
        Rgba([255, 220, 0, 255]),
    );
    draw_rect_outline(
        &mut ov,
        BOTTOM_PAGE_ROI.0,
        BOTTOM_PAGE_ROI.1,
        BOTTOM_PAGE_ROI.2,
        BOTTOM_PAGE_ROI.3,
        Rgba([255, 0, 220, 255]),
    );
    // Green = detected splitter box, Cyan = card fingerprint crop
    for s in splitters {
        draw_rect_outline(&mut ov, s.x, s.y, s.x + s.w as i32, s.y + s.h as i32, Rgba([0, 230, 80, 255]));
        let (cx, cy) = s.center();
        let cx0 = cx + CARD_CROP_OFFSET_X;
        let cy0 = cy + CARD_CROP_OFFSET_Y;
        draw_rect_outline(
            &mut ov,
            cx0,
            cy0,
            cx0 + CARD_CROP_W as i32,
            cy0 + CARD_CROP_H as i32,
            Rgba([0, 220, 255, 255]),
        );
    }
    // Red crosshair = target tap point
    if let Some((tx, ty)) = tap_pos {
        draw_rect_outline(&mut ov, tx - 8, ty - 8, tx + 8, ty + 8, Rgba([255, 40, 40, 255]));
        draw_rect_outline(&mut ov, tx - 2, ty - 2, tx + 2, ty + 2, Rgba([255, 40, 40, 255]));
    }
    let out_path = dir.join(format!("{}.png", name));
    if let Err(e) = ov.save(&out_path) {
        tracing::warn!("switch-account: failed to save debug image {}: {}", out_path.display(), e);
    } else {
        tracing::debug!("switch-account: saved debug image {}", out_path.display());
    }
}

/// Capture one frame, detect account splitters inside `SPLITTER_ROI`, and crop card fingerprints from the same frame.
async fn capture_account_page(
    bot: &mut Bot,
    template: &Template,
) -> Result<(Image, Vec<xbemod_vision::Match>, Vec<Vec<u8>>)> {
    let screen = capture_screen(bot).await?;
    let splitters = bot
        .template_matcher
        .find_all_region(&screen, template, SPLITTER_ROI);
    let cards: Vec<Vec<u8>> = splitters
        .iter()
        .map(|s| crop_account_card_gray(&screen, s))
        .collect();
    Ok((screen, splitters, cards))
}

/// Ensure the account list is scrolled to the top (account #1 on top).
async fn ensure_account_list_at_top(bot: &mut Bot) -> Result<()> {
    let (px, py) = PIXEL_ACCOUNT_LIST_TOP;

    for attempt in 0..ACCOUNT_LIST_MAX_DRAGS {
        if pixel_is(
            bot,
            px,
            py,
            COLOR_ACCOUNT_LIST_TOP,
            ACCOUNT_LIST_TOP_TOLERANCE,
        )
        .await?
        {
            tracing::info!("switch-account: first account at top verified");
            return Ok(());
        }

        tracing::info!(
            "switch-account: account list not at top (attempt {}/{}), dragging down",
            attempt + 1,
            ACCOUNT_LIST_MAX_DRAGS
        );

        crate::control::check_control().await?;
        bot.emulator
            .swipe(
                LIST_SWIPE_X,
                TOP_DRAG_START_Y,
                LIST_SWIPE_X,
                TOP_DRAG_END_Y,
                TOP_DRAG_DURATION_MS,
            )
            .await?;
        crate::control::sleep_control(Duration::from_millis(500)).await?;
    }

    if pixel_is(
        bot,
        px,
        py,
        COLOR_ACCOUNT_LIST_TOP,
        ACCOUNT_LIST_TOP_TOLERANCE,
    )
    .await?
    {
        tracing::info!("switch-account: first account at top verified");
    } else {
        tracing::warn!(
            "switch-account: top pixel ({}, {}) did not match #{:02X}{:02X}{:02X} after {} drags; continuing anyway",
            px,
            py,
            COLOR_ACCOUNT_LIST_TOP[0],
            COLOR_ACCOUNT_LIST_TOP[1],
            COLOR_ACCOUNT_LIST_TOP[2],
            ACCOUNT_LIST_MAX_DRAGS
        );
    }

    Ok(())
}

fn account_page_index(account_number: u32) -> u32 {
    (account_number - 1) / 3
}

fn account_splitter_index(account_number: u32) -> usize {
    ((account_number - 1) % 3) as usize
}

/// Apply the AutoIt bottom-page rule: for slots `1, 4, 7, 10, 13, 16` (default index `0`),
/// when only 2 splitters are visible at the bottom (`OTHER IDS`) and this is the last account
/// (`account_number == total_accounts`), pick index `1` (the bottom card).
fn resolve_splitter_index(
    account_number: u32,
    splitter_count: usize,
    is_bottom_page: bool,
    total_accounts: Option<u32>,
) -> (usize, bool) {
    let default_idx = account_splitter_index(account_number);
    let override_bottom = default_idx == 0
        && splitter_count == 2
        && is_bottom_page
        && total_accounts == Some(account_number);
    if override_bottom {
        (1, true)
    } else {
        (default_idx, false)
    }
}

fn is_bottom_page_visible(
    matcher: &xbemod_vision::TemplateMatcher,
    screen: &Image,
    bottom_template: Option<&Template>,
) -> bool {
    let Some(tmpl) = bottom_template else {
        return false;
    };
    !matcher
        .find_all_region(screen, tmpl, BOTTOM_PAGE_ROI)
        .is_empty()
}

/// Switch to a different Clash of Clans account (1-16).
pub async fn switch_account(bot: &mut Bot, account_number: u32) -> Result<()> {
    anyhow::ensure!(
        (ACCOUNT_MIN..=ACCOUNT_MAX).contains(&account_number),
        "switch-account: account number must be between {} and {} (got {})",
        ACCOUNT_MIN,
        ACCOUNT_MAX,
        account_number
    );

    // 1. Pastikan berada di normal village main screen (tunggu/dismiss obstacle bila sempat Unknown).
    let analyzer = ColorAnalyzer::new();
    let screen = capture_screen(bot).await?;
    let kind = match check_main_screen(&analyzer, &screen, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(30),
            )
            .await?
        }
    };
    anyhow::ensure!(
        kind == MainKind::Normal,
        "switch-account: expected Normal main screen, got {:?}",
        kind
    );

    // 2-4. Open Profile/Settings -> Settings tab -> Supercell ID Switch Account drawer.
    open_supercell_id_drawer(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        WAIT_PIXEL_TIMEOUT,
    )
    .await?;
    crate::control::sleep_control(Duration::from_millis(1500)).await?;

    // 5. Scroll the account list to the top before paging.
    ensure_account_list_at_top(bot).await?;

    let template = Template::load(Path::new(SPLITTER_TEMPLATE_PATH))?;
    let bottom_template = match Template::load(Path::new(BOTTOM_PAGE_TEMPLATE_PATH)) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!(
                "switch-account: bottom page template '{}' unavailable ({}); bottom-page detection disabled",
                BOTTOM_PAGE_TEMPLATE_PATH,
                e
            );
            None
        }
    };
    let page_index = account_page_index(account_number);
    let total_accounts = bot.total_registered_accounts;
    let save_dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    // 6. Detect splitters on page 0 first, then page down with card-fingerprint verification
    //    and stop early once `bottom_page.png` (`OTHER IDS`) is visible.
    let (last_screen, splitters, is_bottom_page) = if page_index == 0 {
        let (scr, sp, _) = capture_account_page(bot, &template).await?;
        let bottom = is_bottom_page_visible(&bot.template_matcher, &scr, bottom_template.as_ref());
        let ys: Vec<i32> = sp.iter().map(|s| s.y).collect();
        tracing::info!(
            "switch-account: page 0 splitters={} y={:?} bottom_page={} total_accounts={:?}",
            sp.len(),
            ys,
            bottom,
            total_accounts
        );
        if save_dbg {
            save_switch_account_debug(&scr, &sp, None, "page_0");
        }
        (scr, sp, bottom)
    } else {
        let (init_screen, initial, mut prev_cards) = capture_account_page(bot, &template).await?;
        let init_bottom =
            is_bottom_page_visible(&bot.template_matcher, &init_screen, bottom_template.as_ref());
        let init_ys: Vec<i32> = initial.iter().map(|s| s.y).collect();
        tracing::info!(
            "switch-account: page 0 splitters={} y={:?} bottom_page={} total_accounts={:?}",
            initial.len(),
            init_ys,
            init_bottom,
            total_accounts
        );
        if save_dbg {
            save_switch_account_debug(&init_screen, &initial, None, "page_0");
        }
        anyhow::ensure!(
            !initial.is_empty(),
            "switch-account: no splitters found on the initial page"
        );
        let mut current_screen = init_screen;
        let mut current_splitters = initial;
        let mut current_bottom = init_bottom;

        for page in 0..page_index {
            if current_bottom {
                tracing::info!(
                    "switch-account: bottom page already reached before swipe {}/{}; stopping early",
                    page + 1,
                    page_index
                );
                break;
            }

            let mut advanced = false;

            for retry in 0..=PAGE_SWIPE_MAX_RETRIES {
                crate::control::check_control().await?;
                tracing::info!(
                    "switch-account: swiping to page {}/{} (attempt {}/{}, dur={}ms)",
                    page + 1,
                    page_index,
                    retry + 1,
                    PAGE_SWIPE_MAX_RETRIES + 1,
                    PAGE_DRAG_DURATION_MS
                );
                bot.emulator
                    .swipe(
                        LIST_SWIPE_X,
                        PAGE_DRAG_START_Y,
                        LIST_SWIPE_X,
                        PAGE_DRAG_END_Y,
                        PAGE_DRAG_DURATION_MS,
                    )
                    .await?;
                crate::control::sleep_control(Duration::from_millis(PAGE_DRAG_SETTLE_MS)).await?;

                for poll in 1..=PAGE_CHANGE_POLL_SECS {
                    crate::control::check_control().await?;
                    let (cur_screen, cur_splitters, cur_cards) =
                        capture_account_page(bot, &template).await?;
                    if cur_splitters.is_empty() {
                        tracing::warn!(
                            "switch-account: no splitters visible waiting for page {}/{} (poll {}/{}), waiting 1s...",
                            page + 1,
                            page_index,
                            poll,
                            PAGE_CHANGE_POLL_SECS
                        );
                        if save_dbg && poll == PAGE_CHANGE_POLL_SECS {
                            save_switch_account_debug(
                                &cur_screen,
                                &cur_splitters,
                                None,
                                &format!("page_{}_try{}_empty", page + 1, retry + 1),
                            );
                        }
                    } else {
                        let diff = account_cards_mean_abs_diff(&prev_cards, &cur_cards);
                        if diff >= PAGE_CHANGE_MIN_DIFF {
                            let (overlap, overlap_diffs) =
                                detect_page_overlap(&prev_cards, &cur_cards);
                            let bottom = is_bottom_page_visible(
                                &bot.template_matcher,
                                &cur_screen,
                                bottom_template.as_ref(),
                            );
                            let ys: Vec<i32> = cur_splitters.iter().map(|s| s.y).collect();
                            let diff_desc = if overlap > 0 {
                                let items: Vec<String> = overlap_diffs
                                    .iter()
                                    .map(|d| format!("{:.2}", d))
                                    .collect();
                                format!("overlap_diffs=[{}]", items.join(","))
                            } else if let Some(th) = overlap_diffs.first() {
                                format!("tail_head_diff={:.2}", th)
                            } else {
                                "tail_head_diff=n/a".to_string()
                            };
                            tracing::info!(
                                "switch-account: page {}/{} OK | splitters={} y={:?} | bottom_page={} | diff={:.2} overlap={} ({}) poll={}/{}",
                                page + 1,
                                page_index,
                                cur_splitters.len(),
                                ys,
                                bottom,
                                diff,
                                overlap,
                                diff_desc,
                                poll,
                                PAGE_CHANGE_POLL_SECS
                            );
                            if save_dbg {
                                save_switch_account_debug(
                                    &cur_screen,
                                    &cur_splitters,
                                    None,
                                    &format!("page_{}_try{}", page + 1, retry + 1),
                                );
                            }
                            prev_cards = cur_cards;
                            current_screen = cur_screen;
                            current_splitters = cur_splitters;
                            current_bottom = bottom;
                            advanced = true;
                            break;
                        }
                        tracing::warn!(
                            "switch-account: page {}/{} still unchanged after swipe (diff={:.2} < {:.1}, poll {}/{}), waiting 1s...",
                            page + 1,
                            page_index,
                            diff,
                            PAGE_CHANGE_MIN_DIFF,
                            poll,
                            PAGE_CHANGE_POLL_SECS
                        );
                        if save_dbg && poll == PAGE_CHANGE_POLL_SECS {
                            save_switch_account_debug(
                                &cur_screen,
                                &cur_splitters,
                                None,
                                &format!("page_{}_try{}_unchanged", page + 1, retry + 1),
                            );
                        }
                    }
                    if poll < PAGE_CHANGE_POLL_SECS {
                        crate::control::sleep_control(Duration::from_secs(1)).await?;
                    }
                }

                if advanced {
                    break;
                }
                if retry < PAGE_SWIPE_MAX_RETRIES {
                    tracing::warn!(
                        "switch-account: page {}/{} unchanged after {}s, retrying swipe ({}/{})",
                        page + 1,
                        page_index,
                        PAGE_CHANGE_POLL_SECS,
                        retry + 1,
                        PAGE_SWIPE_MAX_RETRIES
                    );
                }
            }

            anyhow::ensure!(
                advanced,
                "switch-account: page {}/{} did not change after {} swipe attempts",
                page + 1,
                page_index,
                PAGE_SWIPE_MAX_RETRIES + 1
            );
        }

        (current_screen, current_splitters, current_bottom)
    };

    anyhow::ensure!(
        !splitters.is_empty(),
        "switch-account: no splitters found on target page {}",
        page_index
    );

    tracing::debug!(
        "switch-account: detected {} splitter(s) on page {} (bottom_page={}, total_accounts={:?}): {:?}",
        splitters.len(),
        page_index,
        is_bottom_page,
        total_accounts,
        splitters
            .iter()
            .map(|m| (m.x, m.y, m.confidence))
            .collect::<Vec<_>>()
    );

    // 7. Click the selected account above its splitter (AutoIt bottom-page override for 1,4,7,10,13,16).
    let (splitter_index, bottom_override) =
        resolve_splitter_index(account_number, splitters.len(), is_bottom_page, total_accounts);
    if bottom_override {
        tracing::info!(
            "switch-account: bottom-page override active for last account #{} (2 splitters + OTHER IDS) -> using splitter index 1 instead of 0",
            account_number
        );
    }

    let splitter = splitters.get(splitter_index).ok_or_else(|| {
        anyhow!(
            "switch-account: account {} needs splitter index {}, but only {} splitter(s) found on page {} (bottom_page={}, total_accounts={:?})",
            account_number,
            splitter_index,
            splitters.len(),
            page_index,
            is_bottom_page,
            total_accounts
        )
    })?;

    crate::control::check_control().await?;
    let click_x = splitter.x;
    let click_y = splitter.y - CLICK_Y_OFFSET;
    if save_dbg {
        save_switch_account_debug(&last_screen, &splitters, Some((click_x, click_y)), "final_tap");
    }
    tracing::info!(
        "switch-account: tapping account {} at ({}, {}) [splitter_idx={}/{}, bottom_page={}, override={}]",
        account_number,
        click_x,
        click_y,
        splitter_index,
        splitters.len(),
        is_bottom_page,
        bottom_override
    );
    bot.emulator.tap(click_x, click_y).await?;

    // 8. Wait for the game to reload into the switched account.
    tracing::info!(
        "switch-account: waiting {} s for game reload",
        POST_SWITCH_WAIT.as_secs()
    );
    crate::control::sleep_control(POST_SWITCH_WAIT).await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_module_present() {
        assert!(true);
    }

    #[test]
    fn account_page_and_splitter_indices() {
        assert_eq!((account_page_index(1), account_splitter_index(1)), (0, 0));
        assert_eq!((account_page_index(3), account_splitter_index(3)), (0, 2));
        assert_eq!((account_page_index(4), account_splitter_index(4)), (1, 0));
        assert_eq!((account_page_index(5), account_splitter_index(5)), (1, 1));
        assert_eq!((account_page_index(16), account_splitter_index(16)), (5, 0));
    }

    #[test]
    fn account_cards_diff_detects_same_vs_changed_cards() {
        let c1 = vec![240u8; 200];
        let c1_noisy = vec![238u8; 200];
        let mut c2 = vec![240u8; 200];
        for px in &mut c2[0..100] {
            *px = 40;
        }
        assert_eq!(account_cards_mean_abs_diff(&[c1.clone()], &[c1.clone()]), 0.0);
        assert!(account_cards_mean_abs_diff(&[c1.clone()], &[c1_noisy]) < PAGE_CHANGE_MIN_DIFF);
        assert!(account_cards_mean_abs_diff(&[c1], &[c2]) >= PAGE_CHANGE_MIN_DIFF);
    }

    #[test]
    fn account_page_overlap_detects_full_last_page_and_partial_scroll() {
        let mk = |seed: u8| -> Vec<u8> {
            (0..200u16)
                .map(|i| ((i as u8).wrapping_mul(seed.wrapping_mul(37).wrapping_add(13))) % 250)
                .collect()
        };
        let c4 = mk(4);
        let c5 = mk(5);
        let c6 = mk(6);
        let c7 = mk(7);
        let c8 = mk(8);
        let c9 = mk(9);
        let mut c9_noisy = c9.clone();
        for px in &mut c9_noisy {
            *px = px.saturating_add(2);
        }
        let c10 = mk(10);
        let c11 = mk(11);

        // 11 accounts: [#7, #8, #9] -> [#10, #11] => overlap 0, first=10
        let prev_2 = vec![c7.clone(), c8.clone(), c9.clone()];
        let (ov11, _) = detect_page_overlap(&prev_2, &[c10.clone(), c11]);
        assert_eq!(ov11, 0);
        assert_eq!(7 + (prev_2.len() - ov11), 10);

        // 10 accounts: [#7, #8, #9] -> [#9, #10] => overlap 1, first=9, target #10 -> idx 1
        let (ov10, diffs10) = detect_page_overlap(&prev_2, &[c9_noisy, c10]);
        assert_eq!(ov10, 1);
        assert_eq!(diffs10.len(), 1);
        assert!(diffs10[0] < PAGE_CHANGE_MIN_DIFF);
        let first10 = 7 + (prev_2.len() - ov10);
        assert_eq!(first10, 9);
        assert_eq!(10 - first10, 1);

        // Partial scroll: [#4, #5, #6] -> [#5, #6, #7] => overlap 2, first=5
        let prev_1 = vec![c4, c5.clone(), c6.clone()];
        let (ov_partial, _) = detect_page_overlap(&prev_1, &[c5, c6, c7]);
        assert_eq!(ov_partial, 2);
        assert_eq!(4 + (prev_1.len() - ov_partial), 5);

        // Empty input stays safe
        assert_eq!(detect_page_overlap(&[], &prev_2).0, 0);
        assert_eq!(detect_page_overlap(&prev_2, &[]).0, 0);
    }

    #[test]
    fn resolve_splitter_index_matches_autoit_bottom_page_rule() {
        // 10 accounts, target #10, 2 splitters at bottom page -> override idx 0 -> 1
        assert_eq!(resolve_splitter_index(10, 2, true, Some(10)), (1, true));
        // 11 accounts, target #10, 2 splitters at bottom page -> keep idx 0
        assert_eq!(resolve_splitter_index(10, 2, true, Some(11)), (0, false));
        // 11 accounts, target #11 -> always idx 1
        assert_eq!(resolve_splitter_index(11, 2, true, Some(11)), (1, false));
        // Not bottom page -> keep idx 0
        assert_eq!(resolve_splitter_index(10, 2, false, Some(10)), (0, false));
        // 3 splitters visible -> keep idx 0
        assert_eq!(resolve_splitter_index(10, 3, true, Some(10)), (0, false));
        // Missing total_accounts -> stay safe and keep idx 0
        assert_eq!(resolve_splitter_index(10, 2, true, None), (0, false));
        // Other 3n+1 last accounts (4, 7, 13, 16)
        assert_eq!(resolve_splitter_index(4, 2, true, Some(4)), (1, true));
        assert_eq!(resolve_splitter_index(7, 2, true, Some(7)), (1, true));
        assert_eq!(resolve_splitter_index(13, 2, true, Some(13)), (1, true));
        assert_eq!(resolve_splitter_index(16, 2, true, Some(16)), (1, true));
    }

    #[test]
    fn disabled_accounts_filter_rotation_but_preserve_registered_max() {
        let mut general = xbemod_common::config::GeneralConfig::default();
        general.switch_accounts = (1..=11).collect();
        general.set_account_enabled(11, false);
        general.set_account_enabled(3, false);
        general.set_account_enabled(3, false); // idempotent

        assert_eq!(general.disabled_accounts, vec![11, 3]);
        assert!(!general.is_account_enabled(11));
        assert!(!general.is_account_enabled(3));
        assert!(general.is_account_enabled(10));
        assert_eq!(general.active_switch_accounts(), vec![1, 2, 4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(general.switch_accounts.iter().copied().max(), Some(11));

        general.set_account_enabled(3, true);
        assert_eq!(general.disabled_accounts, vec![11]);
    }
}
