//! Village management: collect, upgrade, CC, obstacles, shield.

use self::scenery::is_inside_diamond;
use self::size::get_village_size;
use crate::bot::Bot;
use crate::screen::{detect_main_kind, detect_screen, MainKind, ScreenStep};
use anyhow::{anyhow, Result};
use image::Rgba;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};
pub mod report;
pub mod size;
pub mod objects;
pub mod scenery;
pub mod view;

/// Zoom out the village view using a minitouch pinch-in script.
///
/// Generates a script file, pushes it to the device, and runs minitouch with
/// `-i -f`. Coordinates are scaled to the minitouch device resolution
/// (typically 760x1080 on MuMu).
pub async fn zoomout(bot: &mut Bot) -> Result<()> {
    // Device resolution for minitouch (MuMu Xiaomi Input: 760x1080).
    let (mw, mh) = (760u32, 1080u32);
    let sx = mw as f32 / 1080.0;
    let sy = mh as f32 / 720.0;
    let p = |x: i32, y: i32| -> (i32, i32) {
        (
            ((x as f32 * sx) as i32).clamp(0, mw as i32 - 1),
            ((y as f32 * sy) as i32).clamp(0, mh as i32 - 1),
        )
    };

    let (x1, y1) = p(516, 460);
    let (x2, y2) = p(206, 460);
    let (mx1, my1) = p(486, 460);
    let (mx2, my2) = p(226, 460);
    let (mx1b, my1b) = p(456, 460);
    let (mx2b, my2b) = p(266, 460);
    let (mx1c, my1c) = p(426, 460);
    let (mx2c, my2c) = p(296, 460);
    let (mx1d, my1d) = p(396, 460);
    let (mx2d, my2d) = p(326, 460);
    let (mx1e, my1e) = p(366, 460);
    let (mx2e, my2e) = p(326, 460);

    let script = format!(
        "r\nd 1 {} {} 200\nd 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nw 200\n\
         m 1 {} {} 200\nm 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nw 200\n\
         m 1 {} {} 200\nm 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nu 1\nu 0\nc",
        x1, y1, x2, y2,
        mx1, my1, mx2, my2,
        mx1b, my1b, mx2b, my2b,
        mx1c, my1c, mx2c, my2c,
        mx1d, my1d, mx2d, my2d,
        mx1e, my1e, mx2e, my2e,
    );

    // Write script to local temp file.
    let local_script = std::env::temp_dir().join("ZoomOut.minitouch");
    std::fs::write(&local_script, &script)?;
    tracing::info!("zoomout: script ({}) written to {}", script.lines().count(), local_script.display());
    tracing::debug!("zoomout script:\n{}", script);

    // Push minitouch binary (once) and run the script.
    xbemod_emulator::push_binary(&bot.adb_path, &bot.serial, &bot.minitouch_path).await?;
    xbemod_emulator::run_script(&bot.adb_path, &bot.serial, &local_script, "ZoomOut.minitouch").await?;

    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    Ok(())
}

/// Collect resources from the village.
///
/// Determine the village diamond via `get_village_size`, then for each resource
/// type (gold/elixir/dark) find all template matches, keep only those inside the
/// diamond, and tap the highest-confidence one (one per type, no double click).
pub async fn collect_resources(bot: &mut Bot) -> Result<()> {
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
                    tracing::warn!("collect: diamond tidak diketahui, batalkan collect");
                    return Ok(());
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
        tracing::warn!("collect: batas diamond tidak valid {:?}", diamond);
        return Ok(());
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
        if !path.exists() {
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

    for (name, x, y, conf) in &targets {
        tracing::info!("collect: tap {} di ({},{}) conf={:.2}", name, x, y, conf);
        bot.emulator.tap(*x, *y).await?;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    tracing::info!("collect: selesai, {} target diklik", targets.len());
    Ok(())
}

/// Upgrade buildings following the priority list.
pub async fn upgrade_buildings(bot: &mut Bot) -> Result<()> {
    let _screen = bot.capture.capture(None).await?;
    let config = bot.config.upgrade.priority.clone();
    for building_name in &config {
        tracing::debug!("Checking for building: {}", building_name);
    }
    Ok(())
}

/// Upgrade heroes.
pub async fn upgrade_heroes(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for hero upgrade");
    Ok(())
}

/// Upgrade walls.
pub async fn upgrade_walls(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for wall upgrade");
    Ok(())
}

/// Upgrade laboratory.
pub async fn upgrade_lab(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for lab upgrade");
    Ok(())
}

/// Upgrade pet house.
pub async fn upgrade_pet_house(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for pet house upgrade");
    Ok(())
}

/// Request clan castle troops.
pub async fn request_cc(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Requesting clan castle troops");
    Ok(())
}

/// Donate troops to clan castle.
pub async fn donate_cc(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Donating to clan castle");
    Ok(())
}

/// Manage obstacles (remove trees/rocks).
pub async fn clear_obstacles(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Clearing obstacles");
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
const WAIT_PIXEL_INTERVAL: Duration = Duration::from_millis(150);
const POST_SWITCH_WAIT: Duration = Duration::from_secs(10);

const PIXEL_SETTINGS_OPEN: (u32, u32) = (975, 118);
const COLOR_SETTINGS_OPEN: [u8; 3] = [0xDE, 0x21, 0x25];
const PIXEL_SETTINGS_TAB: (u32, u32) = (875, 85);
const COLOR_SETTINGS_TAB: [u8; 3] = [0xE7, 0xE8, 0xE1];
const PIXEL_SWITCH_ACCOUNT: (u32, u32) = (725, 178);
const COLOR_SWITCH_ACCOUNT: [u8; 3] = [0x32, 0x8C, 0xFF];
const PIXEL_ACCOUNT_LIST_READY: (u32, u32) = (687, 304);
const COLOR_ACCOUNT_LIST_READY: [u8; 3] = [0xFF, 0xFF, 0xFF];

// TODO: pastikan koordinat pixel #F2F2F2 ini sesuai di resolusi 1080x760.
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

/// Wait until the pixel at `(x, y)` matches `rgb`, re-capturing before every check.
async fn wait_pixel(bot: &mut Bot, x: u32, y: u32, rgb: [u8; 3]) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let target = target_rgba(rgb);
    let tolerance = bot.screen_cfg.tolerance;
    let start = Instant::now();

    loop {
        let screen = capture_screen(bot).await?;
        if analyzer.color_at(&screen, x, y, target, tolerance) {
            return Ok(());
        }

        if start.elapsed() >= WAIT_PIXEL_TIMEOUT {
            return Err(anyhow!(
                "switch-account: timed out after {} ms waiting for pixel ({}, {}) to be #{:02X}{:02X}{:02X}",
                WAIT_PIXEL_TIMEOUT.as_millis(),
                x,
                y,
                rgb[0],
                rgb[1],
                rgb[2]
            ));
        }

        tokio::time::sleep(WAIT_PIXEL_INTERVAL).await;
    }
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

        bot.emulator
            .swipe(
                LIST_SWIPE_X,
                TOP_DRAG_START_Y,
                LIST_SWIPE_X,
                TOP_DRAG_END_Y,
                TOP_DRAG_DURATION_MS,
            )
            .await?;
        tokio::time::sleep(Duration::from_millis(500)).await;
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

    // 1. Only continue on the normal village main screen.
    let analyzer = ColorAnalyzer::new();
    let screen = capture_screen(bot).await?;
    let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
    anyhow::ensure!(
        step == ScreenStep::MainScreen,
        "switch-account: expected MainScreen, got {:?}",
        step
    );
    let kind = detect_main_kind(&analyzer, &screen, &bot.screen_cfg);
    anyhow::ensure!(
        kind == MainKind::Normal,
        "switch-account: expected Normal main screen, got {:?}",
        kind
    );

    // 2. Open the profile/settings page.
    bot.emulator.tap(50, 50).await?;
    wait_pixel(
        bot,
        PIXEL_SETTINGS_OPEN.0,
        PIXEL_SETTINGS_OPEN.1,
        COLOR_SETTINGS_OPEN,
    )
    .await?;

    // 3. Make sure the Settings tab is active.
    let tolerance = bot.screen_cfg.tolerance;
    if !pixel_is(
        bot,
        PIXEL_SETTINGS_TAB.0,
        PIXEL_SETTINGS_TAB.1,
        COLOR_SETTINGS_TAB,
        tolerance,
    )
    .await?
    {
        bot.emulator
            .tap(PIXEL_SETTINGS_TAB.0 as i32, PIXEL_SETTINGS_TAB.1 as i32)
            .await?;
    }

    // 4. Open the Switch Account list.
    wait_pixel(
        bot,
        PIXEL_SWITCH_ACCOUNT.0,
        PIXEL_SWITCH_ACCOUNT.1,
        COLOR_SWITCH_ACCOUNT,
    )
    .await?;
    bot.emulator
        .tap(PIXEL_SWITCH_ACCOUNT.0 as i32, PIXEL_SWITCH_ACCOUNT.1 as i32)
        .await?;
    wait_pixel(
        bot,
        PIXEL_ACCOUNT_LIST_READY.0,
        PIXEL_ACCOUNT_LIST_READY.1,
        COLOR_ACCOUNT_LIST_READY,
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;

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
            tokio::time::sleep(Duration::from_millis(PAGE_DRAG_SETTLE_MS)).await;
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
    tokio::time::sleep(POST_SWITCH_WAIT).await;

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
