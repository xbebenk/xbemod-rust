//! Execution actions untuk auto-upgrade: do_upgrade, do_upgrade_hero, apprentice, potion, dll.

use crate::village::report::{run_village_report, VillageConfig, VillageReport};
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, UpgradeCandidate, UpgradeSession,
};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::helpers::click::{click_away, tap, tap_rect_center, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_in_rect, rect_bounds};
use crate::helpers::pixels::{check_pixel, grab_screen};
use crate::screen::{
    detect_screen, dismiss_screen_step, wait_for_screen_step, CoCScreenConfig, ScreenStep,
};
use anyhow::Result;
use image::Rgba;
use std::cell::RefMut;
use std::path::Path;
use std::time::Duration;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ScreenCapture, SymbolOcr};

/// Buka builder menu utama & verifikasi benar-benar terbuka via `screen.rs`.
pub async fn open_main_builder(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    roi: &AutoUpgradeRoiConfig,
    screen_cfg: &CoCScreenConfig,
) -> Result<bool> {
    let analyzer = ColorAnalyzer::new();
    let mut screen = grab_screen(emulator, capture, screenshot_path).await?;
    let step = detect_screen(&analyzer, &screen, screen_cfg);

    if step == ScreenStep::BuilderMenu {
        return Ok(true);
    }

    if step == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step(emulator, ScreenStep::UpgradeWindow, screen_cfg).await?;
        wait_ms(400).await;
        screen = grab_screen(emulator, capture, screenshot_path).await?;
        if detect_screen(&analyzer, &screen, screen_cfg) == ScreenStep::BuilderMenu {
            return Ok(true);
        }
    }

    // 1. Cek tombol builder oranye, lalu tap untuk buka BuilderMenu
    if check_pixel(&screen, roi.builder_btn_pixel, roi.builder_btn_orange, 10) {
        tracing::info!("Opening Builder menu");
        let (bx, by) = roi.builder_btn;
        tap(emulator, bx, by).await?;
    }

    // 2. Tunggu ScreenStep::BuilderMenu terdeteksi
    match wait_for_screen_step(
        emulator,
        capture,
        screenshot_path,
        screen_cfg,
        ScreenStep::BuilderMenu,
        Duration::from_millis(2500),
    )
    .await
    {
        Ok(_) => Ok(true),
        Err(_) => {
            tracing::warn!("open_main_builder: BuilderMenu tidak muncul dalam 2500ms");
            Ok(false)
        }
    }
}

/// Tutup builder menu (dan `UpgradeWindow` jika masih terbuka) via `screen.rs`.
pub async fn close_builder_menu(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    roi: &AutoUpgradeRoiConfig,
    screen_cfg: &CoCScreenConfig,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let mut screen = grab_screen(emulator, capture, screenshot_path).await?;
    let mut step = detect_screen(&analyzer, &screen, screen_cfg);

    if step == ScreenStep::UpgradeWindow {
        if !dismiss_screen_step(emulator, ScreenStep::UpgradeWindow, screen_cfg).await? {
            tap_rect_center(emulator, roi.cancel_btn).await?;
        }
        wait_ms(400).await;
        screen = grab_screen(emulator, capture, screenshot_path).await?;
        step = detect_screen(&analyzer, &screen, screen_cfg);
    }

    if step == ScreenStep::BuilderMenu {
        if !dismiss_screen_step(emulator, ScreenStep::BuilderMenu, screen_cfg).await? {
            tap_rect_center(emulator, roi.cancel_btn).await?;
        }
        wait_ms(500).await;
    } else if step != ScreenStep::MainScreen
        && check_pixel(&screen, roi.builder_close_pixel, roi.builder_close_red, 20)
    {
        tap_rect_center(emulator, roi.cancel_btn).await?;
        wait_ms(500).await;
    }

    Ok(())
}

/// Refresh village report (menggunakan run_village_report existing).
pub async fn refresh_village_report(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &std::path::Path,
    mut ocr: RefMut<'_, SymbolOcr>,
) -> Result<VillageReport> {
    let screen_cfg = crate::screen::CoCScreenConfig::default();
    let res = run_village_report(
        emulator,
        capture,
        screenshot_path,
        &mut *ocr,
        &VillageConfig::default(),
        &screen_cfg,
        None,
        false,
    )
    .await;

    Ok(res?)
}

/// Cek Goblin Builder badge (hijau 0xCBE953).
pub async fn is_goblin_builder(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (gx, gy) = roi.goblin_badge;
    if gx < 0 || gy < 0 {
        return false;
    }
    let analyzer = ColorAnalyzer::new();
    let green = Rgba([
        roi.goblin_green.0,
        roi.goblin_green.1,
        roi.goblin_green.2,
        roi.goblin_green.3,
    ]);
    analyzer.color_at(screen, gx as u32, gy as u32, green, roi.tolerance)
}

/// Cek 2nd Goblin Builder hat (oranye 0xD79146).
pub async fn is_second_goblin_hat(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (hx, hy) = roi.goblin_hat_2nd;
    if hx < 0 || hy < 0 {
        return false;
    }
    let analyzer = ColorAnalyzer::new();
    let orange = Rgba([
        roi.goblin_hat_orange.0,
        roi.goblin_hat_orange.1,
        roi.goblin_hat_orange.2,
        roi.goblin_hat_orange.3,
    ]);
    analyzer.color_at(screen, hx as u32, hy as u32, orange, roi.tolerance)
}

/// Cek apakah Town Hall sedang upgrade (stub: OCR "Town" upgrading).
pub async fn find_th_in_upgrade_progress(
    _screen: &Image,
    _ocr: &mut SymbolOcr,
    _roi: &AutoUpgradeRoiConfig,
    _th_level: u8,
) -> bool {
    false
}

/// Cek apakah upgrade paling cepat > 1 hari dengan mencari template huruf `'d'`
/// di area waktu baris upgrade paling atas (`roi.least_upgrade_time`).
pub async fn is_least_upgrade_time_over_one_day(
    screen: &Image,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> bool {
    let Some(d_tpl) = &assets.least_time_d else {
        tracing::warn!("is_least_upgrade_time_over_one_day: template menu/least_time_d.png belum dimuat");
        return false;
    };

    let matched = match_in_rect(screen, d_tpl, rect_bounds(roi.least_upgrade_time), 0.85);
    if let Some(m) = &matched {
        tracing::debug!(
            "Least upgrade time > 1 hari ('d' ditemukan di ({}, {}) {}x{})",
            m.x,
            m.y,
            m.w,
            m.h
        );
    }
    matched.is_some()
}

/// Do Gear Up (klik gear badge region, set session.gear_up_done=true).
pub async fn do_gear_up(emulator: &dyn EmulatorControl, roi: &AutoUpgradeRoiConfig) -> Result<()> {
    let (gx, gy, gw, gh) = roi.gear_badge;
    let target_y = if gy >= 0 && gh > 0 {
        gy + gh as i32 / 2
    } else {
        150
    };
    tap(emulator, gx + gw as i32 / 2, target_y).await?;
    wait_ms(1000).await;
    Ok(())
}

/// Tap tombol Upgrade di dalam popup: pakai template jika ada (klik acak di area match),
/// atau fallback klik acak di dalam `roi.upgrade_btn`.
async fn tap_upgrade_button(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Result<()> {
    if let Some(upgrade_btn) = &assets.upgrade_button {
        let screen = grab_screen(emu, capture, screenshot_path).await?;
        if let Some(m) = match_in_rect(&screen, upgrade_btn, rect_bounds(roi.upgrade_btn), 0.80) {
            return tap_rect_random(emu, (m.x, m.y, m.w, m.h)).await;
        }
    }
    tap_rect_random(emu, roi.upgrade_btn).await
}


/// Upgrade biasa (porting DoUpgrade AutoIt).
pub async fn do_upgrade(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    candidate: &UpgradeCandidate,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
    mut session: RefMut<'_, UpgradeSession>,
) -> Result<bool> {
    // 1. Klik baris kandidat di menu builder, lalu tunggu kamera geser & popup upgrade terbuka
    tap(emu, candidate.click_x, candidate.click_y).await?;
    wait_ms(1000).await;

    // 2. Test mode: tidak klik tombol upgrade, langsung click away & return false (seperti AutoIt)
    if config.test_mode {
        tracing::info!(
            "[TEST MODE] Popup upgrade terbuka untuk {} di ({}, {}), cancel/click away",
            candidate.name,
            candidate.click_x,
            candidate.click_y
        );
        click_away(emu, roi.cancel_btn).await?;
        return Ok(false);
    }

    // 3. Klik tombol Upgrade di dalam popup (acak di dalam roi.upgrade_btn)
    tap_upgrade_button(emu, capture, screenshot_path, assets, roi).await?;
    wait_ms(500).await;

    // 4. Jika Town Hall, cek dialog peringatan "Before you upgrade"
    if candidate.name.contains("Town") {
        wait_ms(500).await;
        if let Some(th_warn) = &assets.th_warning {
            let screen = grab_screen(emu, capture, screenshot_path).await?;
            if match_in_rect(&screen, th_warn, rect_bounds(roi.th_warning), 0.85).is_some() {
                tracing::info!("TH warning dialog terdeteksi, klik confirm");
                tap_rect_random(emu, roi.confirm_btn).await?;
                wait_ms(700).await;
            }
        }
    }

    // 5. Cek apakah Gem window terbuka (kalau resource ternyata kurang / salah hitung)
    let screen = grab_screen(emu, capture, screenshot_path).await?;
    if is_gem_open(&screen, roi).await {
        tracing::warn!("Gem window terbuka, batal upgrade");
        click_away(emu, roi.cancel_btn).await?;
        return Ok(false);
    }

    tracing::info!(
        "Launched upgrade of {} (cost={}) successfully!",
        candidate.name,
        candidate.cost
    );
    session.found_new_upgrade = true;
    Ok(true)
}

/// Cek & aktifkan Builder Potion.
pub async fn check_builder_potion(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
) -> Result<bool> {
    if !config.use_builder_potion {
        return Ok(false);
    }

    let screen = grab_screen(emulator, capture, screenshot_path).await?;
    if !is_least_upgrade_time_over_one_day(&screen, assets, roi).await {
        tracing::info!("Skip Builder Potion: least upgrade time <= 1 hari");
        return Ok(false);
    }

    tracing::info!("Aktifkan Builder Potion");

    tap(emulator, roi.magic_items_btn.0, roi.magic_items_btn.1).await?;
    wait_ms(500).await;

    tap(emulator, roi.builder_potion_btn.0, roi.builder_potion_btn.1).await?;
    wait_ms(500).await;

    tap_rect_center(emulator, roi.cancel_btn).await?;
    wait_ms(500).await;

    Ok(true)
}

/// Cek apakah jendela Gem terbuka melalui satu pixel ROI auto-upgrade.
pub async fn is_gem_open(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (gx, gy) = roi.gem_open;
    if gx < 0 || gy < 0 {
        return false;
    }
    check_pixel(screen, (gx, gy), (255, 255, 255, 255), 10)
}

/// Helper: baca builder count dari village report.
pub async fn read_builder_count(
    _screen: &Image,
    _ocr: &mut SymbolOcr,
    _roi: &AutoUpgradeRoiConfig,
) -> (u32, u32) {
    (0, 0)
}
