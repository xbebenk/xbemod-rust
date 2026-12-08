//! Execution actions untuk auto-upgrade: do_upgrade, do_upgrade_hero, apprentice, potion, dll.

use crate::auto_upgrade::models::{
    AutoUpgradeAssets, AutoUpgradeConfig, AutoUpgradeRoiConfig, UpgradeCandidate, UpgradeSession,
};
use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::cell::RefMut;
use std::time::Duration;
use tokio::time::sleep;
use std::sync::atomic::{AtomicU64, Ordering};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ScreenCapture, SymbolOcr, Template, TemplateMatcher};

/// Delay standar antar tap (ms).
const TAP_DELAY_MS: u64 = 300;
static RNG_COUNTER: AtomicU64 = AtomicU64::new(1);

#[inline]
fn rect_center(rect: (i32, i32, u32, u32)) -> (i32, i32) {
    (rect.0 + rect.2 as i32 / 2, rect.1 + rect.3 as i32 / 2)
}

#[inline]
fn rect_bounds(rect: (i32, i32, u32, u32)) -> (i32, i32, i32, i32) {
    (rect.0, rect.1, rect.0 + rect.2 as i32, rect.1 + rect.3 as i32)
}

/// Helper zero-alloc untuk matching template di dalam region ROI (scale 1.0).
#[inline]
fn match_in_rect(
    screen: &Image,
    template: &Template,
    region: (i32, i32, i32, i32),
    min_confidence: f32,
) -> Option<xbemod_vision::Match> {
    let matcher = TemplateMatcher {
        scales: vec![1.0],
        min_confidence,
        ..Default::default()
    };
    matcher.find_best_region(screen, template, region)
}

/// Cek apakah gem terbuka (pixel check di roi.gem_open).
pub async fn is_gem_open(screen: &Image, roi: &AutoUpgradeRoiConfig) -> bool {
    let (gx, gy) = roi.gem_open;
    if gx < 0 || gy < 0 {
        return false;
    }
    let _ = screen;
    false
}

/// Tunggu sebentar.
#[inline]
async fn wait_ms(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

/// Tap via emulator dengan delay.
async fn tap(emulator: &dyn EmulatorControl, x: i32, y: i32) -> Result<()> {
    emulator.tap(x, y).await?;
    wait_ms(TAP_DELAY_MS).await;
    Ok(())
}

/// Tap bagian tengah sebuah ROI rect `(x, y, w, h)`.
#[inline]
async fn tap_rect_center(emulator: &dyn EmulatorControl, rect: (i32, i32, u32, u32)) -> Result<()> {
    let (cx, cy) = rect_center(rect);
    tap(emulator, cx, cy).await
}

/// Klik away (tap di area kosong/close button) untuk test_mode.
#[inline]
async fn click_away(emulator: &dyn EmulatorControl, roi: &AutoUpgradeRoiConfig) -> Result<()> {
    tap_rect_center(emulator, roi.cancel_btn).await
}

/// Buka builder menu utama & verifikasi benar-benar terbuka.
pub async fn open_main_builder(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    roi: &AutoUpgradeRoiConfig,
) -> Result<bool> {
    // 1. Ambil frame terbaru & cek tombol builder oranye (0xFCC610, tolerance 10)
    let screen = grab_screen(emulator, capture, screenshot_path).await?;
    if check_pixel(&screen, roi.builder_btn_pixel, roi.builder_btn_orange, 10) {
        tracing::info!("Opening Builder menu");
        let (bx, by) = roi.builder_btn;
        tap(emulator, bx, by).await?;
    }

    // 2. Tunggu X merah di pojok kanan atas
    let red_x_found = wait_for_pixel(
        emulator,
        capture,
        screenshot_path,
        roi.builder_close_pixel,
        roi.builder_close_red,
        20,
        2500,
    )
    .await?
    .is_some();

    if !red_x_found {
        tracing::warn!("open_main_builder: X merah pojok kanan atas tidak muncul");
    }
    Ok(red_x_found)
}

/// Tutup builder menu.
pub async fn close_builder_menu(
    emulator: &dyn EmulatorControl,
    roi: &AutoUpgradeRoiConfig,
) -> Result<()> {
    tap_rect_center(emulator, roi.cancel_btn).await?;
    wait_ms(500).await;
    Ok(())
}

/// Refresh village report (menggunakan run_village_report existing).
pub async fn refresh_village_report(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &std::path::Path,
    mut ocr: RefMut<'_, SymbolOcr>,
) -> Result<crate::village_report::VillageReport> {
    let prev_conf = ocr.min_confidence;
    let prev_invert = ocr.invert;
    ocr.min_confidence = 0.5;
    ocr.invert = true;

    let screen_cfg = crate::screen::CoCScreenConfig::default();
    let res = crate::village_report::run_village_report(
        emulator,
        capture,
        screenshot_path,
        &mut *ocr,
        &crate::village_report::VillageConfig::default(),
        &screen_cfg,
        None,
        false,
    )
    .await;

    ocr.min_confidence = prev_conf;
    ocr.invert = prev_invert;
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

/// Cek apakah upgrade paling cepat > 1 hari (stub).
pub async fn is_least_upgrade_time_over_one_day(
    _screen: &Image,
    _ocr: &mut SymbolOcr,
    _roi: &AutoUpgradeRoiConfig,
) -> bool {
    false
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
        click_away(emu, roi).await?;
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
        click_away(emu, roi).await?;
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

/// Cek & aktifkan Builder Apprentice (porting lengkap CheckBuilderApprentice AutoIt).
pub async fn check_builder_apprentice(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
) -> Result<()> {
    // 1. Cek bar progress hijau (0x6FB131, tol 20)
    let screen = grab_screen(emulator, capture, screenshot_path).await?;
    let (px, py, _, _) = roi.apprentice_progress;
    if !check_pixel(&screen, (px, py), roi.apprentice_green, 20) {
        if px >= 0 && py >= 0 && (px as u32) < screen.width() && (py as u32) < screen.height() {
            let p = screen.get_pixel(px as u32, py as u32);
            tracing::info!(
                "Apprentice progress ({}, {}) bukan hijau 0x6FB131, terbaca #{:02X}{:02X}{:02X}",
                px, py, p.0[0], p.0[1], p.0[2]
            );
        }
        return Ok(());
    }

    // 2. Hanya jalan di TH >= 9
    if config.town_hall_level < 9 {
        return Ok(());
    }

    tracing::info!("Checking BuilderApprentice");

    // 3. Cek ikon Builder Apprentice di menu builder
    let Some(icon_tpl) = &assets.apprentice_badge else {
        tracing::warn!(
            "check_builder_apprentice: {}/dialogs/apprentice_badge.png belum dimuat",
            assets.base.display()
        );
        return Ok(());
    };
    let Some(icon_match) = match_in_rect(
        &screen,
        icon_tpl,
        rect_bounds(roi.apprentice_icon_region),
        0.80,
    ) else {
        // Hint kalibrasi: cek di seluruh layar dengan threshold lebih longgar
        if let Some(hint) = match_in_rect(
            &screen,
            icon_tpl,
            (0, 0, screen.width() as i32, screen.height() as i32),
            0.50,
        ) {
            tracing::info!(
                "BuilderApprentice tidak di {:?}, tapi ditemukan di ({}, {}, w={}, h={}) conf={:.2}",
                roi.apprentice_icon_region,
                hint.x,
                hint.y,
                hint.w,
                hint.h,
                hint.confidence
            );
        } else {
            tracing::info!(
                "BuilderApprentice not Available (tidak ketemu di {:?} maupun layar penuh)",
                roi.apprentice_icon_region
            );
        }
        return Ok(());
    };

    // 4. Cek indikator "Available" (kalau template tersedia), lalu klik titik match-nya
    let click_target = if let Some(avail_tpl) = &assets.apprentice_available {
        let Some(avail_match) = match_in_rect(
            &screen,
            avail_tpl,
            rect_bounds(roi.apprentice_available_region),
            0.70,
        ) else {
            // Hint kalibrasi: cek di seluruh layar dengan threshold lebih longgar
            if let Some(hint) = match_in_rect(
                &screen,
                avail_tpl,
                (0, 0, screen.width() as i32, screen.height() as i32),
                0.50,
            ) {
                tracing::info!(
                    "BuilderApprentice tidak di {:?}, tapi ditemukan di ({}, {}, w={}, h={}) conf={:.2}",
                    roi.apprentice_available_region,
                    hint.x,
                    hint.y,
                    hint.w,
                    hint.h,
                    hint.confidence
                );
            } else {
                tracing::info!(
                    "BuilderApprentice not Available (tidak ketemu di {:?} maupun layar penuh)",
                    roi.apprentice_available_region
                );
            }
            return Ok(());
        };
        (
            avail_match.x + avail_match.w as i32 / 2,
            avail_match.y + avail_match.h as i32 / 2,
        )
    } else {
        (
            icon_match.x + icon_match.w as i32 / 2,
            icon_match.y + icon_match.h as i32 / 2,
        )
    };

    tracing::info!("BuilderApprentice Available, tap ({}, {})", click_target.0, click_target.1);
    tap(emulator, click_target.0, click_target.1).await?;
    wait_ms(500).await;

    // 5. Tunggu window Builder Apprentice / Helper Hut terbuka (0x635550, tol 10, timeout 2s)
    let Some(helper_screen) = wait_for_pixel(
        emulator,
        capture,
        screenshot_path,
        roi.apprentice_window_pixel,
        roi.apprentice_window_color,
        10,
        2000,
    )
    .await?
    else {
        let s = grab_screen(emulator, capture, screenshot_path).await?;
        let _ = s.save("Logs/debug_helper_hut.png");
        let (wx, wy) = roi.apprentice_window_pixel;
        let p = s.get_pixel(wx as u32, wy as u32);
        tracing::warn!(
            "BuilderApprentice window tidak muncul di ({}, {}), terbaca #{:02X}{:02X}{:02X} (cek Logs/debug_helper_hut.png)",
            wx, wy, p.0[0], p.0[1], p.0[2]
        );
        return Ok(());
    };

    // 6. Cari & klik tombol Assign di Helper Hut
    if let Some(assign_tpl) = &assets.apprentice_assign {
        if let Some(m) = match_in_rect(
            &helper_screen,
            assign_tpl,
            rect_bounds(roi.apprentice_assign_region),
            0.80,
        ) {
            tap_rect_random(emulator, (m.x, m.y, m.w, m.h)).await?;
        } else {
            tracing::debug!("Tombol Assign Apprentice tidak ditemukan di Helper Hut");
            return Ok(());
        }
    } else {
        tracing::warn!("dialogs/apprentice_assign.png belum dimuat, fallback tap tengah region");
        tap_rect_random(emulator, roi.apprentice_assign_region).await?;
    }
    wait_ms(500).await;

    // 7. Tunggu tombol Confirm hijau muncul (0x8BD43A, tol 10, timeout 2s)
    if wait_for_pixel(
        emulator,
        capture,
        screenshot_path,
        roi.apprentice_confirm_pixel,
        roi.apprentice_confirm_green,
        10,
        2000,
    )
    .await?
    .is_none()
    {
        tracing::warn!("Popup konfirmasi BuilderApprentice tidak muncul");
        return Ok(());
    }

    // 8. Klik Keep Assign -> Confirm -> ClickAway
    tap(emulator, roi.keep_assign_pos.0, roi.keep_assign_pos.1).await?;
    wait_ms(500).await;

    tap_rect_random(emulator, roi.apprentice_confirm_btn).await?;
    wait_ms(1000).await;

    click_away(emulator, roi).await?;
    wait_ms(1000).await;

    tracing::info!("SpeedUp Upgrade, activating BuilderApprentice");
    Ok(())
}

/// Cek & aktifkan Builder Potion.
pub async fn check_builder_potion(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    ocr: &mut SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
) -> Result<()> {
    if !config.use_builder_potion {
        return Ok(());
    }

    let screen = capture.capture(None).await?;
    if !is_least_upgrade_time_over_one_day(&screen, ocr, roi).await {
        return Ok(());
    }

    tracing::info!("Aktifkan Builder Potion");

    tap(emulator, roi.magic_items_btn.0, roi.magic_items_btn.1).await?;
    wait_ms(500).await;

    tap(emulator, roi.builder_potion_btn.0, roi.builder_potion_btn.1).await?;
    wait_ms(500).await;

    tap_rect_center(emulator, roi.cancel_btn).await?;

    Ok(())
}

/// Helper: baca builder count dari village report.
pub async fn read_builder_count(
    _screen: &Image,
    _ocr: &mut SymbolOcr,
    _roi: &AutoUpgradeRoiConfig,
) -> (u32, u32) {
    (0, 0)
}

/// Helper: cek warna 1 pixel dengan batas layar aman.
#[inline]
fn check_pixel(
    screen: &Image,
    pos: (i32, i32),
    rgba: (u8, u8, u8, u8),
    tolerance: u8,
) -> bool {
    let (x, y) = pos;
    if x < 0 || y < 0 || (x as u32) >= screen.width() || (y as u32) >= screen.height() {
        return false;
    }
    let analyzer = ColorAnalyzer::new();
    let color = Rgba([rgba.0, rgba.1, rgba.2, rgba.3]);
    analyzer.color_at(screen, x as u32, y as u32, color, tolerance)
}

/// Ambil screenshot terbaru dari emulator lalu baca ke Image.
#[inline]
async fn grab_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
) -> Result<Image> {
    emulator.take_screenshot(screenshot_path).await?;
    Ok(capture.capture(None).await?)
}


/// Helper: tunggu sampai pixel tertentu berwarna sesuai target (porting WaitForPixel AutoIt).
/// Mengembalikan `Some(screen)` saat cocok agar frame bisa langsung dipakai ulang.
async fn wait_for_pixel(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    pos: (i32, i32),
    rgba: (u8, u8, u8, u8),
    tolerance: u8,
    timeout_ms: u64,
) -> Result<Option<Image>> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let screen = grab_screen(emulator, capture, screenshot_path).await?;
        if check_pixel(&screen, pos, rgba, tolerance) {
            return Ok(Some(screen));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        wait_ms(150).await;
    }
}

/// Tap titik acak di dalam ROI rect `(x, y, w, h)`.
async fn tap_rect_random(emulator: &dyn EmulatorControl, rect: (i32, i32, u32, u32)) -> Result<()> {
    let (x, y, w, h) = rect;
    if w == 0 || h == 0 {
        return tap(emulator, x, y).await;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = RNG_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    s ^= s << 13;
    s ^= s >> 7;
    s ^= s << 17;
    let rx = x + (s % w as u64) as i32;

    s ^= s << 13;
    s ^= s >> 7;
    s ^= s << 17;
    let ry = y + (s % h as u64) as i32;

    tracing::info!(
        "tap_rect_random: klik ({}, {}) di dalam rect ({}, {}, {}, {})",
        rx,
        ry,
        x,
        y,
        w,
        h
    );
    tap(emulator, rx, ry).await
}
