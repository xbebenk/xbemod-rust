//! Execution actions untuk auto-upgrade: do_upgrade, do_upgrade_hero, apprentice, potion, dll.

use crate::village::report::{run_village_report, VillageConfig, VillageReport};
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, UpgradeCandidate, UpgradeSession, UpgradeTab,
};
use crate::auto_upgrade::vision::detect_active_drawer_tab;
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
    use std::time::Instant;

    let fmt_bm_pixels = |img: &Image| -> String {
        let mut parts = Vec::new();
        for (idx, p) in screen_cfg.builder_menu.iter().enumerate() {
            if p.x < img.width() && p.y < img.height() {
                let a = img.get_pixel(p.x, p.y).0;
                let e = p.color.0;
                let md = (a[0] as i32 - e[0] as i32)
                    .abs()
                    .max((a[1] as i32 - e[1] as i32).abs())
                    .max((a[2] as i32 - e[2] as i32).abs());
                let st = if md <= screen_cfg.tolerance as i32 { "OK" } else { "MISS" };
                parts.push(format!(
                    "p{}({},{})=#{:02X}{:02X}{:02X}(diff={} {})",
                    idx + 1, p.x, p.y, a[0], a[1], a[2], md, st
                ));
            } else {
                parts.push(format!("p{}({},{})=OOB", idx + 1, p.x, p.y));
            }
        }
        format!("tol={} [{}]", screen_cfg.tolerance, parts.join(" | "))
    };

    let analyzer = ColorAnalyzer::new();

    // Step 1 & 2: Pastikan sudah BuilderMenu ATAU tunggu sampai MainScreen terlihat.
    let wait_main_start = Instant::now();
    let wait_main_timeout = Duration::from_millis(4000);
    let main_screen_img = loop {
        let screen = grab_screen(emulator, capture, screenshot_path).await?;
        let step = detect_screen(&analyzer, &screen, screen_cfg);

        if crate::screen::is_builder_menu(&analyzer, &screen, screen_cfg) {
            if step != ScreenStep::BuilderMenu {
                tracing::warn!(
                    "open_main_builder: is_builder_menu=true but detect_screen={:?} (shadowed)",
                    step
                );
            }
            return Ok(true);
        }

        if crate::screen::is_main_screen(&analyzer, &screen, screen_cfg) {
            break screen;
        }

        if step == ScreenStep::UpgradeWindow {
            let _ = crate::screen::dismiss_screen_step_with_image(
                emulator,
                ScreenStep::UpgradeWindow,
                Some(&screen),
                screen_cfg,
            )
            .await?;
            wait_ms(400).await;
            continue;
        }

        if wait_main_start.elapsed() >= wait_main_timeout {
            let (bx, by) = (roi.builder_btn_pixel.0.max(0) as u32, roi.builder_btn_pixel.1.max(0) as u32);
            let btn_hex = if bx < screen.width() && by < screen.height() {
                let p = screen.get_pixel(bx, by).0;
                format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
            } else {
                "OOB".to_string()
            };
            tracing::warn!(
                "open_main_builder: MainScreen not visible within {}ms (aborting blind click) | step={:?} is_rh_bb={} btn({},{})={} | {}",
                wait_main_timeout.as_millis(),
                step,
                crate::screen::is_return_home_bb(&analyzer, &screen, screen_cfg),
                bx,
                by,
                btn_hex,
                fmt_bm_pixels(&screen)
            );
            return Ok(false);
        }

        wait_ms(300).await;
    };

    // Step 3: MainScreen terkonfirmasi -> cek pixel tombol Builder (permisif) & tap random di rectangle.
    let orange_ok = check_pixel(&main_screen_img, roi.builder_btn_pixel, roi.builder_btn_orange, 35);
    if !orange_ok {
        let (bx, by) = (roi.builder_btn_pixel.0.max(0) as u32, roi.builder_btn_pixel.1.max(0) as u32);
        let px = main_screen_img.get_pixel(bx, by).0;
        tracing::info!(
            "Opening Builder menu (MainScreen OK; pixel {:?}=#{:02X}{:02X}{:02X}, tap random rect {:?})",
            roi.builder_btn_pixel, px[0], px[1], px[2], roi.builder_btn_rect
        );
    } else {
        tracing::info!("Opening Builder menu (tap random rect {:?})", roi.builder_btn_rect);
    }
    tap_rect_random(emulator, roi.builder_btn_rect).await?;

    // Step 4: Verifikasi BuilderMenu terbuka (poll 250ms, maks 2500ms).
    let poll_start = Instant::now();
    let poll_timeout = Duration::from_millis(2500);
    let last_img = loop {
        wait_ms(250).await;
        let fresh = grab_screen(emulator, capture, screenshot_path).await?;
        let step = detect_screen(&analyzer, &fresh, screen_cfg);
        if crate::screen::is_builder_menu(&analyzer, &fresh, screen_cfg) {
            if step != ScreenStep::BuilderMenu {
                tracing::warn!(
                    "open_main_builder: is_builder_menu=true in {}ms but detect_screen={:?} (shadowed)",
                    poll_start.elapsed().as_millis(),
                    step
                );
            }
            return Ok(true);
        }
        if poll_start.elapsed() >= poll_timeout {
            break fresh;
        }
    };

    let fail_step = detect_screen(&analyzer, &last_img, screen_cfg);
    tracing::warn!(
        "open_main_builder: BuilderMenu did not appear within 2500ms | step={:?} is_main={} is_rh_bb={} | {}",
        fail_step,
        crate::screen::is_main_screen(&analyzer, &last_img, screen_cfg),
        crate::screen::is_return_home_bb(&analyzer, &last_img, screen_cfg),
        fmt_bm_pixels(&last_img)
    );
    Ok(false)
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
        wait_ms(800).await;
    } else if step != ScreenStep::MainScreen
        && check_pixel(&screen, roi.builder_close_pixel, roi.builder_close_red, 20)
    {
        tap_rect_center(emulator, roi.cancel_btn).await?;
        wait_ms(800).await;
    }

    Ok(())
}

/// Refresh village report (menggunakan run_village_report existing).
pub async fn refresh_village_report(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &std::path::Path,
    mut ocr: RefMut<'_, SymbolOcr>,
    screen_cfg: &CoCScreenConfig,
) -> Result<VillageReport> {
    let res = run_village_report(
        emulator,
        capture,
        screenshot_path,
        &mut *ocr,
        &VillageConfig::default(),
        screen_cfg,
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

/// Cocokkan semua template `menu/goblin_builder*.png` di dalam `roi` (`(x, y, w, h)`).
pub fn match_goblin_templates_in_roi(
    screen: &Image,
    templates: &[xbemod_vision::Template],
    roi: (i32, i32, u32, u32),
) -> Option<f32> {
    if templates.is_empty() || roi.2 == 0 || roi.3 == 0 {
        return None;
    }
    let bounds = (
        roi.0.max(0),
        roi.1.max(0),
        (roi.0 + roi.2 as i32).min(screen.width() as i32),
        (roi.1 + roi.3 as i32).min(screen.height() as i32),
    );
    if bounds.2 <= bounds.0 || bounds.3 <= bounds.1 {
        return None;
    }
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.85,
        ..Default::default()
    };
    let mut best: Option<f32> = None;
    for tpl in templates {
        if let Some(m) = matcher.find_best_region(screen, tpl, bounds) {
            if best.map_or(true, |b| m.confidence > b) {
                best = Some(m.confidence);
            }
        }
    }
    best
}

/// Cek Goblin Builder pada MainScreen (template `goblin_builder*.png`, fallback 1-pixel bila kosong).
pub fn is_goblin_builder_in_main(
    screen: &Image,
    assets: &crate::auto_upgrade::assets::AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Option<f32> {
    if !assets.goblin_builders.is_empty() {
        return match_goblin_templates_in_roi(screen, &assets.goblin_builders, roi.goblin_builder_main_roi);
    }
    let (gx, gy) = roi.goblin_badge;
    if gx < 0 || gy < 0 {
        return None;
    }
    let analyzer = ColorAnalyzer::new();
    let green = Rgba([
        roi.goblin_green.0,
        roi.goblin_green.1,
        roi.goblin_green.2,
        roi.goblin_green.3,
    ]);
    if analyzer.color_at(screen, gx as u32, gy as u32, green, roi.tolerance) {
        Some(1.0)
    } else {
        None
    }
}

/// Cek Goblin Builder pada BuilderMenu.
pub fn is_goblin_builder_in_menu(
    screen: &Image,
    assets: &crate::auto_upgrade::assets::AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Option<f32> {
    match_goblin_templates_in_roi(screen, &assets.goblin_builders, roi.goblin_builder_menu_roi)
}

/// Cek Goblin Researcher (Lab) pada MainScreen.
pub fn is_goblin_lab_in_main(
    screen: &Image,
    assets: &crate::auto_upgrade::assets::AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Option<f32> {
    match_goblin_templates_in_roi(screen, &assets.goblin_builders, roi.goblin_lab_main_roi)
}

/// Cek Goblin Researcher (Lab) pada BuilderMenu.
pub fn is_goblin_lab_in_menu(
    screen: &Image,
    assets: &crate::auto_upgrade::assets::AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Option<f32> {
    match_goblin_templates_in_roi(screen, &assets.goblin_builders, roi.goblin_lab_menu_roi)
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
        tracing::warn!("is_least_upgrade_time_over_one_day: template menu/least_time_d.png not loaded");
        return false;
    };

    let matched = match_in_rect(screen, d_tpl, rect_bounds(roi.least_upgrade_time), 0.85);
    if let Some(m) = &matched {
        tracing::debug!(
            "Least upgrade time > 1 day ('d' found at ({}, {}) {}x{})",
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

/// Tap tombol Upgrade di dalam popup: wajib cocokkan `menu/upgrade_button.png`
/// di `roi.upgrade_btn` (atau bar aksi bawah bila posisi bergeser karena jumlah tombol).
/// Jika template tersedia tapi tidak ditemukan (misal popup Merge/Info/Max), return `Ok(false)`.
async fn tap_upgrade_button(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Result<bool> {
    if let Some(upgrade_btn) = &assets.upgrade_button {
        let screen = grab_screen(emu, capture, screenshot_path).await?;
        if let Some(m) = match_in_rect(&screen, upgrade_btn, rect_bounds(roi.upgrade_btn), 0.80) {
            tap_rect_random(emu, (m.x, m.y, m.w, m.h)).await?;
            return Ok(true);
        }
        let bar_region = (150, 350, 780, 370);
        if let Some(m) = match_in_rect(&screen, upgrade_btn, rect_bounds(bar_region), 0.82) {
            tracing::info!(
                "upgrade_button found at ({}, {}, w={}, h={}) outside roi.upgrade_btn {:?}",
                m.x,
                m.y,
                m.w,
                m.h,
                roi.upgrade_btn
            );
            tap_rect_random(emu, (m.x, m.y, m.w, m.h)).await?;
            return Ok(true);
        }
        tracing::warn!(
            "menu/upgrade_button.png not found in {:?} or bottom bar; aborting blind click",
            roi.upgrade_btn
        );
        return Ok(false);
    }

    tracing::warn!("menu/upgrade_button.png not loaded, falling back to roi.upgrade_btn tap");
    tap_rect_random(emu, roi.upgrade_btn).await?;
    Ok(true)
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
            "[TEST MODE] Upgrade popup opened for {} at ({}, {}), cancel/click away",
            candidate.name,
            candidate.click_x,
            candidate.click_y
        );
        click_away(emu).await?;
        return Ok(false);
    }

    // 3. Klik tombol Upgrade di dalam popup (verified via template)
    if !tap_upgrade_button(emu, capture, screenshot_path, assets, roi).await? {
        click_away(emu).await?;
        return Ok(false);
    }
    wait_ms(500).await;

    // 4. Jika Town Hall, cek dialog peringatan "Before you upgrade"
    if candidate.name.contains("Town") {
        wait_ms(500).await;
        if let Some(th_warn) = &assets.th_warning {
            let screen = grab_screen(emu, capture, screenshot_path).await?;
            if match_in_rect(&screen, th_warn, rect_bounds(roi.th_warning), 0.85).is_some() {
                tracing::info!("TH warning dialog detected, clicking confirm");
                tap_rect_random(emu, roi.confirm_btn).await?;
                wait_ms(700).await;
            }
        }
    }

    // 5. Cek apakah Gem window terbuka (kalau resource ternyata kurang / salah hitung)
    let screen = grab_screen(emu, capture, screenshot_path).await?;
    if is_gem_open(&screen, roi).await {
        tracing::warn!("Gem window opened, aborting upgrade");
        click_away(emu).await?;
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

/// Tutup detail modal / MagicItemWindow dengan aman tanpa klik buta ke area village.
async fn close_magic_items_cleanly(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &CoCScreenConfig,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    for _ in 0..3 {
        let s = grab_screen(emulator, capture, screenshot_path).await?;
        let step = detect_screen(&analyzer, &s, screen_cfg);
        match step {
            ScreenStep::MainScreen | ScreenStep::BuilderMenu => return Ok(()),
            ScreenStep::MagicItemWindow => {
                let _ = dismiss_screen_step(emulator, ScreenStep::MagicItemWindow, screen_cfg).await?;
                wait_ms(450).await;
            }
            _ => {
                // Detail window Sell/Use menutupi X MagicItemWindow: click away di strip atas luar modal
                tap_rect_random(emulator, (300, 20, 400, 60)).await?;
                wait_ms(450).await;
            }
        }
    }
    Ok(())
}

async fn open_magic_items_from_menu(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen: &Image,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    screen_cfg: &CoCScreenConfig,
    label: &str,
) -> Result<bool> {
    let Some(magic_btn_tpl) = &assets.magic_items else {
        tracing::warn!("{}: template menu/magic_items_btn.png not loaded", label);
        return Ok(false);
    };
    let Some(magic_btn_match) = match_in_rect(
        screen,
        magic_btn_tpl,
        rect_bounds(roi.magic_items_btn_region),
        0.80,
    ) else {
        if let Some(hint) = match_in_rect(
            screen,
            magic_btn_tpl,
            (0, 0, screen.width() as i32, screen.height() as i32),
            0.60,
        ) {
            tracing::info!(
                "Skip {}: magic_items_btn not in {:?}, found at ({}, {}, w={}, h={}) conf={:.2}",
                label,
                roi.magic_items_btn_region,
                hint.x,
                hint.y,
                hint.w,
                hint.h,
                hint.confidence
            );
        } else {
            tracing::info!(
                "Skip {}: magic_items_btn.png not found in {:?}",
                label,
                roi.magic_items_btn_region
            );
        }
        return Ok(false);
    };

    tracing::info!(
        "{}: Magic Items button found at ({}, {}) conf={:.2}, opening Magic Items window",
        label,
        magic_btn_match.x,
        magic_btn_match.y,
        magic_btn_match.confidence
    );
    tap_rect_random(
        emulator,
        (magic_btn_match.x, magic_btn_match.y, magic_btn_match.w, magic_btn_match.h),
    )
    .await?;

    if wait_for_screen_step(
        emulator,
        capture,
        screenshot_path,
        screen_cfg,
        ScreenStep::MagicItemWindow,
        Duration::from_millis(2500),
    )
    .await
    .is_err()
    {
        tracing::warn!("{}: MagicItemWindow did not appear within 2500ms", label);
        return Ok(false);
    }
    wait_ms(300).await;
    Ok(true)
}

async fn activate_potion_in_open_magic_window(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    magic_screen: &Image,
    potion_tpl: &xbemod_vision::Template,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
    screen_cfg: &CoCScreenConfig,
    label: &str,
    tpl_name: &str,
) -> Result<bool> {
    let Some(potion_match) = match_in_rect(
        magic_screen,
        potion_tpl,
        rect_bounds(roi.magic_items_potion_region),
        0.80,
    ) else {
        if let Some(hint) = match_in_rect(
            magic_screen,
            potion_tpl,
            rect_bounds(roi.magic_items_potion_region),
            0.50,
        ) {
            tracing::info!(
                "Skip {}: {} near-miss at ({}, {}, w={}, h={}) conf={:.3} (ROI={:?})",
                label,
                tpl_name,
                hint.x,
                hint.y,
                hint.w,
                hint.h,
                hint.confidence,
                roi.magic_items_potion_region
            );
        } else {
            tracing::info!(
                "Skip {}: {} not found in {:?} (best < 0.50)",
                label,
                tpl_name,
                roi.magic_items_potion_region
            );
        }
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    };

    tracing::info!(
        "{} found at ({}, {}) conf={:.3}, opening Sell/Use detail",
        label,
        potion_match.x,
        potion_match.y,
        potion_match.confidence
    );
    tap_rect_random(
        emulator,
        (potion_match.x, potion_match.y, potion_match.w, potion_match.h),
    )
    .await?;
    wait_ms(600).await;

    let Some(use_tpl) = &assets.magic_items_use else {
        tracing::warn!("{}: template dialogs/magic_items_use.png not loaded", label);
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    };

    let detail_screen = grab_screen(emulator, capture, screenshot_path).await?;
    let Some(use_match) = match_in_rect(
        &detail_screen,
        use_tpl,
        rect_bounds(roi.magic_items_use_region),
        0.80,
    ) else {
        tracing::info!(
            "Skip {}: Use button not found in {:?} (out of stock / boost already active)",
            label,
            roi.magic_items_use_region
        );
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    };

    tracing::info!(
        "Activating {} (clicking Use button at ({}, {}) conf={:.2})",
        label,
        use_match.x,
        use_match.y,
        use_match.confidence
    );
    tap_rect_random(
        emulator,
        (use_match.x, use_match.y, use_match.w, use_match.h),
    )
    .await?;
    wait_ms(700).await;

    let Some(confirm_tpl) = &assets.magic_items_use_confirm else {
        tracing::warn!(
            "{}: template dialogs/magic_items_use_confirm.png not loaded",
            label
        );
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    };

    let confirm_bounds = rect_bounds(roi.magic_items_use_confirm_region);
    let mut confirmed = false;
    let mut last_confirm_screen: Option<Image> = None;
    for attempt in 0..3 {
        let confirm_screen = grab_screen(emulator, capture, screenshot_path).await?;
        if let Some(confirm_match) =
            match_in_rect(&confirm_screen, confirm_tpl, confirm_bounds, 0.80)
        {
            if config.test_mode {
                tracing::info!(
                    "{} (DRY-RUN): confirm button found at ({}, {}) conf={:.2} (attempt {}/3) — stopping before confirm click",
                    label,
                    confirm_match.x,
                    confirm_match.y,
                    confirm_match.confidence,
                    attempt + 1
                );
                close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
                return Ok(false);
            }
            tracing::info!(
                "Confirming {} usage at ({}, {}) conf={:.2} (attempt {}/3)",
                label,
                confirm_match.x,
                confirm_match.y,
                confirm_match.confidence,
                attempt + 1
            );
            tap_rect_random(
                emulator,
                (
                    confirm_match.x,
                    confirm_match.y,
                    confirm_match.w,
                    confirm_match.h,
                ),
            )
            .await?;
            wait_ms(700).await;
            confirmed = true;
            break;
        }
        last_confirm_screen = Some(confirm_screen);
        if attempt < 2 {
            wait_ms(400).await;
        }
    }

    if !confirmed {
        if let Some(ref s) = last_confirm_screen {
            let analyzer = ColorAnalyzer::new();
            let step = detect_screen(&analyzer, s, screen_cfg);
            if matches!(step, ScreenStep::MainScreen | ScreenStep::BuilderMenu) {
                tracing::info!(
                    "{}: screen already returned to {:?} without confirm dialog",
                    label,
                    step
                );
                return Ok(true);
            }
            if let Some(hint) = match_in_rect(
                s,
                confirm_tpl,
                (0, 0, s.width() as i32, s.height() as i32),
                0.60,
            ) {
                tracing::warn!(
                    "{}: confirm not in {:?}, hint at ({}, {}, w={}, h={}) conf={:.2}",
                    label,
                    roi.magic_items_use_confirm_region,
                    hint.x,
                    hint.y,
                    hint.w,
                    hint.h,
                    hint.confidence
                );
            } else {
                tracing::warn!(
                    "{}: magic_items_use_confirm.png not found in {:?} (screen={:?})",
                    label,
                    roi.magic_items_use_confirm_region,
                    step
                );
            }
        }
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    }

    close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
    Ok(true)
}

/// Cek & aktifkan Builder Potion secara aman.
/// Mengembalikan `(builder_potion_used, lab_potion_seen)` di mana `lab_potion_seen`
/// terisi `Some(true/false)` hanya bila `config.use_lab_potion` aktif dan `MagicItemWindow` terbuka.
pub async fn check_builder_potion(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
    screen_cfg: &CoCScreenConfig,
) -> Result<(bool, Option<bool>)> {
    if !config.use_builder_potion {
        return Ok((false, None));
    }

    let screen = grab_screen(emulator, capture, screenshot_path).await?;
    if !is_least_upgrade_time_over_one_day(&screen, assets, roi).await {
        tracing::info!("Skip Builder Potion: least upgrade time <= 1 day");
        return Ok((false, None));
    }

    if !open_magic_items_from_menu(
        emulator,
        capture,
        screenshot_path,
        &screen,
        assets,
        roi,
        screen_cfg,
        "Builder Potion",
    )
    .await?
    {
        return Ok((false, None));
    }

    let magic_screen = grab_screen(emulator, capture, screenshot_path).await?;

    // Peek Research Potion while MagicItemWindow is already open so Lab tab can skip reopening when missing.
    let lab_potion_seen = if config.use_lab_potion {
        if let Some(lab_tpl) = &assets.research_potion {
            if let Some(m) = match_in_rect(
                &magic_screen,
                lab_tpl,
                rect_bounds(roi.magic_items_potion_region),
                0.80,
            ) {
                tracing::info!(
                    "Peek Lab Potion: FOUND pos=({}, {}) conf={:.3} (ROI={:?})",
                    m.x,
                    m.y,
                    m.confidence,
                    roi.magic_items_potion_region
                );
                Some(true)
            } else if let Some(hint) = match_in_rect(
                &magic_screen,
                lab_tpl,
                rect_bounds(roi.magic_items_potion_region),
                0.50,
            ) {
                tracing::info!(
                    "Peek Lab Potion: NOT FOUND (near-miss pos=({}, {}) conf={:.3} ROI={:?})",
                    hint.x,
                    hint.y,
                    hint.confidence,
                    roi.magic_items_potion_region
                );
                Some(false)
            } else {
                tracing::info!(
                    "Peek Lab Potion: NOT FOUND in {:?} (best < 0.50)",
                    roi.magic_items_potion_region
                );
                Some(false)
            }
        } else {
            tracing::warn!("Peek Lab Potion: template dialogs/research_potion_img.png not loaded");
            None
        }
    } else {
        None
    };

    let Some(potion_tpl) = &assets.builder_potion else {
        tracing::warn!("Builder Potion: template dialogs/builder_potion_img.png not loaded");
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok((false, lab_potion_seen));
    };

    let used = activate_potion_in_open_magic_window(
        emulator,
        capture,
        screenshot_path,
        &magic_screen,
        potion_tpl,
        assets,
        roi,
        config,
        screen_cfg,
        "Builder Potion",
        "dialogs/builder_potion_img.png",
    )
    .await?;
    Ok((used, lab_potion_seen))
}

/// Cek & aktifkan Research (Lab) Potion saat upgrade aktif di Laboratory > 1 hari.
/// Bila `lab_potion_seen == Some(false)` (hasil intip saat `check_builder_potion`), langsung skip tanpa membuka `MagicItemWindow`.
/// ROI `(600, 280, 50, 90)` on Laboratory tab where `research_potion_used.png` appears while boost is active.
pub const RESEARCH_POTION_USED_ROI: (i32, i32, u32, u32) = (600, 280, 50, 90);
pub const RESEARCH_POTION_USED_MIN_CONF: f32 = 0.85;

/// Scan `dialogs/research_potion_used.png` inside `RESEARCH_POTION_USED_ROI`.
/// Returns `(is_active, Option<(x, y, w, h, conf)>)` using `min_confidence = 0.0` for transparent logging.
pub fn probe_research_potion_used(
    screen: &Image,
    assets: &AutoUpgradeAssets,
) -> (bool, Option<(i32, i32, u32, u32, f32)>) {
    let Some(tpl) = &assets.research_potion_used else {
        return (false, None);
    };
    let best = xbemod_vision::TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    }
    .find_best_region(screen, tpl, rect_bounds(RESEARCH_POTION_USED_ROI));
    match best {
        Some(m) => (
            m.confidence >= RESEARCH_POTION_USED_MIN_CONF,
            Some((m.x, m.y, m.w, m.h, m.confidence)),
        ),
        None => (false, None),
    }
}

pub async fn check_lab_potion(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
    screen_cfg: &CoCScreenConfig,
    lab_potion_seen: Option<bool>,
) -> Result<bool> {
    if !config.use_lab_potion {
        return Ok(false);
    }
    if lab_potion_seen == Some(false) {
        tracing::info!("Skip Lab Potion: research_potion_img.png missing while peeking MagicItemWindow");
        return Ok(false);
    }

    let screen = grab_screen(emulator, capture, screenshot_path).await?;
    let (used_active, used_hit) = probe_research_potion_used(&screen, assets);
    if used_active {
        let (ux, uy, _, _, uconf) = used_hit.unwrap();
        tracing::info!(
            "Skip Lab Potion: research_potion_used already active at ({},{}) conf={:.3} (ROI={:?})",
            ux, uy, uconf, RESEARCH_POTION_USED_ROI
        );
        return Ok(false);
    }
    if !is_least_upgrade_time_over_one_day(&screen, assets, roi).await {
        tracing::info!("Skip Lab Potion: least upgrade time <= 1 day");
        return Ok(false);
    }

    if !open_magic_items_from_menu(
        emulator,
        capture,
        screenshot_path,
        &screen,
        assets,
        roi,
        screen_cfg,
        "Lab Potion",
    )
    .await?
    {
        return Ok(false);
    }

    let Some(potion_tpl) = &assets.research_potion else {
        tracing::warn!("Lab Potion: template dialogs/research_potion_img.png not loaded");
        close_magic_items_cleanly(emulator, capture, screenshot_path, screen_cfg).await?;
        return Ok(false);
    };

    let magic_screen = grab_screen(emulator, capture, screenshot_path).await?;
    let activated = activate_potion_in_open_magic_window(
        emulator,
        capture,
        screenshot_path,
        &magic_screen,
        potion_tpl,
        assets,
        roi,
        config,
        screen_cfg,
        "Lab Potion",
        "dialogs/research_potion_img.png",
    )
    .await?;

    if activated && !config.test_mode {
        if let Ok(after) = grab_screen(emulator, capture, screenshot_path).await {
            let (verified, vhit) = probe_research_potion_used(&after, assets);
            tracing::info!(
                "Lab Potion verify (research_potion_used in {:?}): active={} hit={:?}",
                RESEARCH_POTION_USED_ROI,
                verified,
                vhit.map(|(x, y, _, _, c)| format!("({},{})@{:.3}", x, y, c))
            );
        }
    }

    Ok(activated)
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

/// Pindah tab di dalam Builder Menu (`Buildings`, `Laboratory`, `Blacksmith`, `PetHouse`)
/// dengan verifikasi header template (`menu/tab_*.png`), fallback OCR & kecerahan tab bawah.
pub async fn switch_builder_tab(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    assets: &AutoUpgradeAssets,
    _ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
    target: UpgradeTab,
) -> Result<bool> {
    let screen = grab_screen(emu, capture, screenshot_path).await?;
    if detect_active_drawer_tab(&screen, Some(assets), None, roi) == Some(target) {
        return Ok(true);
    }

    let tab_rect = match target {
        UpgradeTab::Buildings => roi.tab_buildings,
        UpgradeTab::Laboratory => roi.tab_lab,
        UpgradeTab::Blacksmith => roi.tab_blacksmith,
        UpgradeTab::PetHouse => roi.tab_pet_house,
    };

    let mut last_detected = None;
    for attempt in 1..=2 {
        tracing::info!("Switch BuilderMenu tab -> {:?} (attempt {}/2) tap random rect {:?}", target, attempt, tab_rect);
        tap_rect_random(emu, tab_rect).await?;
        wait_ms(500).await;
        let fresh = grab_screen(emu, capture, screenshot_path).await?;
        let detected = detect_active_drawer_tab(&fresh, Some(assets), None, roi);
        if detected == Some(target) {
            return Ok(true);
        }
        last_detected = detected;
    }

    tracing::info!(
        "Tab {:?} inactive after tapping rect {:?} (detected={:?}); tab may not have opened or header template did not match in {:?}",
        target,
        tab_rect,
        last_detected,
        roi.drawer_header_title
    );
    Ok(false)
}

/// Cari tombol hijau `Confirm` di popup Blacksmith (`ScreenStep::UpgradeWindow`)
/// pada area kanan bawah `(500, 585, 535, 95)` dan tap di bagian tengahnya.
fn find_blacksmith_confirm_rect(screen: &Image) -> Option<(i32, i32, u32, u32)> {
    let (rx, ry, rw, rh) = (500i32, 585i32, 535i32, 95i32);
    let x0 = rx.max(0);
    let y0 = ry.max(0);
    let x1 = (rx + rw).min(screen.width() as i32);
    let y1 = (ry + rh).min(screen.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let mut min_x = x1;
    let mut max_x = x0;
    let mut min_y = y1;
    let mut max_y = y0;
    let mut green_cnt = 0u32;

    for y in y0..y1 {
        for x in x0..x1 {
            let p = screen.get_pixel(x as u32, y as u32);
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            if g >= 160 && g > r + 15 && g > b + 55 {
                green_cnt += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }

    if green_cnt < 1200 {
        return None;
    }
    let bw = (max_x - min_x + 1) as u32;
    let bh = (max_y - min_y + 1) as u32;
    if bw < 100 || bh < 35 {
        return None;
    }
    // Perkecil 20% margin tepi supaya klik selalu tepat di dalam tombol hijau Confirm
    let pad_x = (bw / 5) as i32;
    let pad_y = (bh / 5) as i32;
    Some((
        min_x + pad_x,
        min_y + pad_y,
        bw.saturating_sub((pad_x * 2) as u32).max(20),
        bh.saturating_sub((pad_y * 2) as u32).max(16),
    ))
}

async fn tap_blacksmith_confirm_button(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    screen_cfg: &CoCScreenConfig,
) -> Result<bool> {
    if wait_for_screen_step(
        emu,
        capture,
        screenshot_path,
        screen_cfg,
        ScreenStep::UpgradeWindow,
        Duration::from_millis(1800),
    )
    .await
    .is_err()
    {
        tracing::warn!("Blacksmith popup (UpgradeWindow) did not appear after card click");
        return Ok(false);
    }

    let screen = grab_screen(emu, capture, screenshot_path).await?;
    let Some(rect) = find_blacksmith_confirm_rect(&screen) else {
        tracing::warn!("Green Blacksmith Confirm button not found (likely max / insufficient ore)");
        return Ok(false);
    };

    tracing::info!("Blacksmith Confirm button detected at {:?}, tapping", rect);
    tap_rect_random(emu, rect).await?;
    Ok(true)
}

/// Eksekusi klik baris & tombol Upgrade/Confirm untuk kartu di tab Lab / Blacksmith / Pet House.
pub async fn do_drawer_upgrade(
    emu: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    candidate: &UpgradeCandidate,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    config: &AutoUpgradeConfig,
    screen_cfg: &CoCScreenConfig,
) -> Result<bool> {
    tap(emu, candidate.click_x, candidate.click_y).await?;
    wait_ms(950).await;

    let is_blacksmith = candidate.ore_cost.is_some();

    if config.test_mode {
        tracing::info!(
            "[TEST MODE] Drawer popup opened for '{}' at ({}, {}), cancel/dismiss",
            candidate.name,
            candidate.click_x,
            candidate.click_y
        );
        let screen = grab_screen(emu, capture, screenshot_path).await?;
        let analyzer = ColorAnalyzer::new();
        if detect_screen(&analyzer, &screen, screen_cfg) == ScreenStep::UpgradeWindow {
            let _ = dismiss_screen_step(emu, ScreenStep::UpgradeWindow, screen_cfg).await?;
        } else {
            click_away(emu).await?;
        }
        wait_ms(400).await;
        return Ok(false);
    }

    let clicked = if is_blacksmith {
        tap_blacksmith_confirm_button(emu, capture, screenshot_path, screen_cfg).await?
    } else {
        tap_upgrade_button(emu, capture, screenshot_path, assets, roi).await?
    };

    if !clicked {
        let screen = grab_screen(emu, capture, screenshot_path).await?;
        let analyzer = ColorAnalyzer::new();
        if detect_screen(&analyzer, &screen, screen_cfg) == ScreenStep::UpgradeWindow {
            let _ = dismiss_screen_step(emu, ScreenStep::UpgradeWindow, screen_cfg).await?;
        } else {
            click_away(emu).await?;
        }
        wait_ms(400).await;
        return Ok(false);
    }
    wait_ms(550).await;

    let screen = grab_screen(emu, capture, screenshot_path).await?;
    if is_gem_open(&screen, roi).await {
        tracing::warn!("Gem window opened during drawer upgrade '{}', aborting", candidate.name);
        click_away(emu).await?;
        wait_ms(400).await;
        return Ok(false);
    }

    if is_blacksmith {
        // Blacksmith memutar animasi upgrade ~5 detik di atas overlay dimmed;
        // tunggu animasi selesai lalu tap area aman modal_click_away_rect untuk menutup overlay.
        tracing::info!(
            "[Blacksmith] Waiting for '{}' upgrade animation (5s) then clicking away {:?}",
            candidate.name,
            roi.modal_click_away_rect
        );
        wait_ms(4500).await;
        tap_rect_random(emu, roi.modal_click_away_rect).await?;
        wait_ms(500).await;
    }

    // Jika popup detail masih terbuka, tutup rapi
    let fresh_after = grab_screen(emu, capture, screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, &fresh_after, screen_cfg) == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step(emu, ScreenStep::UpgradeWindow, screen_cfg).await?;
        wait_ms(350).await;
    }

    tracing::info!(
        "Drawer upgrade '{}' succeeded (cost={}, ore={:?})",
        candidate.name,
        candidate.cost,
        candidate.ore_cost
    );
    Ok(true)
}
