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
pub mod report;
pub mod size;
pub mod objects;
pub mod obstacles;
pub mod scenery;
pub mod townhall;
pub mod super_troop;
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
            tracing::warn!("collect: template {} tidak ada", path.display());
            continue;
        }
        let tmpl = match Template::load(&path) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("collect: gagal load {}: {}", path.display(), e);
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
                "collect: pilih {} di ({},{}) conf={:.2}",
                name,
                cx,
                cy,
                conf
            );
            targets.push((name.to_string(), cx, cy, conf));
        } else {
            tracing::info!("collect: {} tidak ada match dalam diamond", name);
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
        tracing::info!("collect: tap {} di ({},{}) conf={:.2}", name, x, y, conf);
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
const PAGE_DRAG_DURATION_MS: u32 = 600;
const PAGE_DRAG_SETTLE_MS: u64 = 1500;

const SPLITTER_ROI: (i32, i32, i32, i32) = (860, 420, 910, 690);
const SPLITTER_TEMPLATE_PATH: &str = "assets/templates/switchaccount/splitter.png";
const CLICK_Y_OFFSET: i32 = 30;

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


/// Detect account splitters inside `SPLITTER_ROI` (already sorted by `y` ascending via `find_all_region`).
async fn detect_account_splitters(
    bot: &mut Bot,
    template: &Template,
) -> Result<Vec<xbemod_vision::Match>> {
    let screen = capture_screen(bot).await?;
    Ok(bot
        .template_matcher
        .find_all_region(&screen, template, SPLITTER_ROI))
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
    let page_index = account_page_index(account_number);
    let splitter_index = account_splitter_index(account_number);

    // 6. Detect splitters on page 0 first, then page down if needed.
    let splitters = if page_index == 0 {
        detect_account_splitters(bot, &template).await?
    } else {
        let initial = detect_account_splitters(bot, &template).await?;
        anyhow::ensure!(
            !initial.is_empty(),
            "switch-account: no splitters found on the initial page"
        );

        for page in 0..page_index {
            crate::control::check_control().await?;
            tracing::debug!(
                "switch-account: swiping to next page ({}/{})",
                page + 1,
                page_index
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
        }

        detect_account_splitters(bot, &template).await?
    };

    anyhow::ensure!(
        !splitters.is_empty(),
        "switch-account: no splitters found on target page {}",
        page_index
    );

    tracing::debug!(
        "switch-account: detected {} splitter(s) on page {}: {:?}",
        splitters.len(),
        page_index,
        splitters
            .iter()
            .map(|m| (m.x, m.y, m.confidence))
            .collect::<Vec<_>>()
    );

    // 7. Click the selected account above its splitter.
    let splitter = splitters.get(splitter_index).ok_or_else(|| {
        anyhow!(
            "switch-account: account {} needs splitter index {}, but only {} splitter(s) found on page {}",
            account_number,
            splitter_index,
            splitters.len(),
            page_index
        )
    })?;

    crate::control::check_control().await?;
    let click_x = splitter.x;
    let click_y = splitter.y - CLICK_Y_OFFSET;
    tracing::info!(
        "switch-account: tapping account {} at ({}, {})",
        account_number,
        click_x,
        click_y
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
}
