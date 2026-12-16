//! Profile Achievements:
//! - Cek cepat badge merah di `profile_btn` pada `MainScreen` (skip langsung jika tidak ada).
//! - Jika ada badge: buka Profile modal, bersihkan badge friend request (jika ada) cukup dengan melihat tab-nya,
//!   lalu cek tab `My Profile` (CoC auto-scroll ke achievement siap klaim) dan klik tombol hijau `Claim Reward`.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::pixels::draw_rect;
use crate::screen::{
    capture_screen, detect_screen, dismiss_screen_step, open_my_profile_tab, open_profile_modal,
    wait_main_screen, ScreenStep,
};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image};

const CLAIM_SCAN_X0: i32 = 720;
const CLAIM_SCAN_X1: i32 = 950;
const CLAIM_SCAN_Y0: i32 = 140;
const CLAIM_SCAN_Y1: i32 = 665;
const MIN_BTN_WIDTH: i32 = 80;
const MIN_BTN_HEIGHT: i32 = 18;
const MAX_FALLBACK_SCROLLS: usize = 5;
const MAX_CLAIMS_PER_RUN: u32 = 20;

// Badge merah di ikon profile/TH pojok kiri atas MainScreen
const MAIN_BADGE_X0: u32 = 42;
const MAIN_BADGE_X1: u32 = 76;
const MAIN_BADGE_Y0: u32 = 8;
const MAIN_BADGE_Y1: u32 = 46;

// Badge merah di atas tab modal Profile (My Profile: 95..230, tab lain termasuk Friends: 230..810)
const TAB_BADGE_Y0: u32 = 58;
const TAB_BADGE_Y1: u32 = 100;
const PROFILE_TAB_MAX_X: u32 = 230;
const OTHER_TABS_MAX_X: u32 = 810;

#[inline]
fn is_coc_claim_green(r: u8, g: u8, b: u8) -> bool {
    g >= 145 && g.saturating_sub(r) >= 30 && g.saturating_sub(b) >= 45
}

#[inline]
fn is_coc_red_badge(r: u8, g: u8, b: u8) -> bool {
    r >= 180 && g <= 75 && b <= 85 && r.saturating_sub(g) >= 110
}

fn find_red_badge_cluster_x(img: &Image, x0: u32, x1: u32, y0: u32, y1: u32, min_pts: usize) -> Option<u32> {
    let (w, h) = img.dimensions();
    let x0 = x0.min(w.saturating_sub(1));
    let x1 = x1.min(w.saturating_sub(1));
    let y0 = y0.min(h.saturating_sub(1));
    let y1 = y1.min(h.saturating_sub(1));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let mut sum_x = 0u64;
    let mut cnt = 0usize;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let p = img.get_pixel(x, y);
            if is_coc_red_badge(p[0], p[1], p[2]) {
                sum_x += x as u64;
                cnt += 1;
            }
            x += 2;
        }
        y += 2;
    }
    (cnt >= min_pts).then(|| (sum_x / cnt as u64) as u32)
}

/// Cek apakah ikon Profile di pojok kiri atas `MainScreen` memiliki badge notifikasi merah.
pub fn has_profile_badge(img: &Image) -> bool {
    find_red_badge_cluster_x(img, MAIN_BADGE_X0, MAIN_BADGE_X1, MAIN_BADGE_Y0, MAIN_BADGE_Y1, 4).is_some()
}

/// Deteksi badge merah pada bar tab modal Profile:
/// mengembalikan `(profile_tab_badge, other_tab_badge_x)`.
pub fn find_modal_tab_badges(img: &Image) -> (bool, Option<u32>) {
    let profile_badge =
        find_red_badge_cluster_x(img, 95, PROFILE_TAB_MAX_X, TAB_BADGE_Y0, TAB_BADGE_Y1, 4).is_some();
    let other_badge_x = find_red_badge_cluster_x(
        img,
        PROFILE_TAB_MAX_X + 1,
        OTHER_TABS_MAX_X,
        TAB_BADGE_Y0,
        TAB_BADGE_Y1,
        4,
    );
    (profile_badge, other_badge_x)
}

/// Deteksi semua tombol hijau `Claim Reward` di area kanan list `My Profile`.
/// Mengembalikan `(x, y, w, h)` terurut dari atas ke bawah.
pub fn find_green_claim_buttons(img: &Image) -> Vec<(i32, i32, u32, u32)> {
    let (w, h) = img.dimensions();
    let x0 = CLAIM_SCAN_X0.max(0).min(w as i32 - 1);
    let x1 = CLAIM_SCAN_X1.max(0).min(w as i32 - 1);
    let y0 = CLAIM_SCAN_Y0.max(0).min(h as i32 - 1);
    let y1 = CLAIM_SCAN_Y1.max(0).min(h as i32 - 1);
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }

    let mut active_rows: Vec<(i32, i32, i32)> = Vec::new();
    let mut y = y0;
    while y <= y1 {
        let mut run_min_x = i32::MAX;
        let mut run_max_x = i32::MIN;
        let mut count = 0i32;
        let mut x = x0;
        while x <= x1 {
            let p = img.get_pixel(x as u32, y as u32);
            if is_coc_claim_green(p[0], p[1], p[2]) {
                run_min_x = run_min_x.min(x);
                run_max_x = run_max_x.max(x);
                count += 1;
            }
            x += 2;
        }
        if count >= 30 && (run_max_x - run_min_x) >= MIN_BTN_WIDTH {
            active_rows.push((y, run_min_x, run_max_x));
        }
        y += 2;
    }

    let mut boxes: Vec<(i32, i32, u32, u32)> = Vec::new();
    let mut cur: Option<(i32, i32, i32, i32)> = None;
    for (ry, rmin_x, rmax_x) in active_rows {
        match cur {
            Some((cmin_x, cmin_y, cmax_x, cmax_y)) if ry - cmax_y <= 6 => {
                cur = Some((cmin_x.min(rmin_x), cmin_y, cmax_x.max(rmax_x), ry));
            }
            Some((cmin_x, cmin_y, cmax_x, cmax_y)) => {
                let bw = cmax_x - cmin_x + 1;
                let bh = cmax_y - cmin_y + 1;
                if bw >= MIN_BTN_WIDTH && bh >= MIN_BTN_HEIGHT {
                    boxes.push((cmin_x, cmin_y, bw as u32, bh as u32));
                }
                cur = Some((rmin_x, ry, rmax_x, ry));
            }
            None => {
                cur = Some((rmin_x, ry, rmax_x, ry));
            }
        }
    }
    if let Some((cmin_x, cmin_y, cmax_x, cmax_y)) = cur {
        let bw = cmax_x - cmin_x + 1;
        let bh = cmax_y - cmin_y + 1;
        if bw >= MIN_BTN_WIDTH && bh >= MIN_BTN_HEIGHT {
            boxes.push((cmin_x, cmin_y, bw as u32, bh as u32));
        }
    }

    boxes
}

/// Cek apakah konten modal bergerak setelah swipe scroll (untuk fallback scroll manual).
pub fn modal_content_moved(before: &Image, after: &Image) -> bool {
    if before.dimensions() != after.dimensions() {
        return true;
    }
    let (w, h) = before.dimensions();
    let x0 = 140u32.min(w.saturating_sub(1));
    let x1 = 900u32.min(w.saturating_sub(1));
    let y0 = 200u32.min(h.saturating_sub(1));
    let y1 = 630u32.min(h.saturating_sub(1));

    let mut total = 0u32;
    let mut changed = 0u32;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            total += 1;
            let a = before.get_pixel(x, y);
            let b = after.get_pixel(x, y);
            if a[0].abs_diff(b[0]) > 14 || a[1].abs_diff(b[1]) > 14 || a[2].abs_diff(b[2]) > 14 {
                changed += 1;
            }
            x += 16;
        }
        y += 16;
    }
    total > 0 && changed * 100 >= total * 3
}

fn save_achievements_debug(img: &Image, buttons: &[(i32, i32, u32, u32)]) {
    let dir = Path::new("Logs").join("village_crops");
    let _ = std::fs::create_dir_all(&dir);
    let mut ov = img.clone();
    draw_rect(
        &mut ov,
        CLAIM_SCAN_X0,
        CLAIM_SCAN_Y0,
        (CLAIM_SCAN_X1 - CLAIM_SCAN_X0) as u32,
        (CLAIM_SCAN_Y1 - CLAIM_SCAN_Y0) as u32,
        (0, 220, 255, 255),
        2,
    );
    for &(bx, by, bw, bh) in buttons {
        draw_rect(&mut ov, bx, by, bw, bh, (0, 255, 0, 255), 3);
    }
    let _ = ov.save(dir.join("achievements_overlay.png"));
}

async fn claim_visible_green_buttons(bot: &mut Bot, claimed: &mut u32, dbg: bool) -> Result<Image> {
    let mut last_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    for _ in 0..10 {
        check_control().await?;
        let buttons = find_green_claim_buttons(&last_img);
        if dbg && !buttons.is_empty() {
            save_achievements_debug(&last_img, &buttons);
        }
        if let Some(&(bx, by, bw, bh)) = buttons.first() {
            let cx = bx + (bw as i32) / 2;
            let cy = by + (bh as i32) / 2;
            *claimed += 1;
            tracing::info!("Achievements: klaim reward #{} di ({}, {})", *claimed, cx, cy);
            bot.emulator.tap(cx, cy).await?;
            sleep_control(Duration::from_millis(650)).await?;
            if *claimed >= MAX_CLAIMS_PER_RUN {
                break;
            }
            last_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        } else {
            break;
        }
    }
    Ok(last_img)
}

async fn run_achievements_impl(bot: &mut Bot, only_if_badge: bool) -> Result<u32> {
    check_control().await?;
    let analyzer = ColorAnalyzer::new();
    let img0 = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step0 = detect_screen(&analyzer, &img0, &bot.screen_cfg);
    if !matches!(step0, ScreenStep::MainScreen | ScreenStep::SettingsModal | ScreenStep::SupercellIdDrawer) {
        wait_main_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(15),
        )
        .await?;
    }

    if only_if_badge {
        let cur = if step0 == ScreenStep::MainScreen {
            img0
        } else {
            capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?
        };
        let cur_step = detect_screen(&analyzer, &cur, &bot.screen_cfg);
        if cur_step == ScreenStep::MainScreen && !has_profile_badge(&cur) {
            tracing::debug!("Achievements: tidak ada badge merah di ikon profile MainScreen (skip)");
            return Ok(0);
        }
        tracing::info!("Achievements: badge notifikasi terdeteksi di ikon profile, membuka modal...");
    }

    open_profile_modal(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(8),
    )
    .await?;
    sleep_control(Duration::from_millis(450)).await?;

    let modal_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (mut has_profile_tab_badge, mut other_tab_badge_x) = find_modal_tab_badges(&modal_img);

    // Jika ada badge merah di tab selain My Profile (misal tab Friends untuk friend request),
    // buka tab itu sebentar agar status unseen badge-nya hilang tanpa perlu accept/reject.
    if let Some(bx) = other_tab_badge_x {
        let tap_x = (bx as i32 - 25).clamp(245, 785);
        tracing::info!("Achievements: badge di tab non-profile (x={}), lihat tab di ({}, 85) untuk bersihkan notif", bx, tap_x);
        bot.emulator.tap(tap_x, 85).await?;
        sleep_control(Duration::from_millis(550)).await?;
        let after_other = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (pb, ob) = find_modal_tab_badges(&after_other);
        has_profile_tab_badge = has_profile_tab_badge || pb;
        other_tab_badge_x = ob;
    }

    let mut claimed = 0u32;
    let dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);

    let should_scan_profile = !only_if_badge || has_profile_tab_badge || other_tab_badge_x.is_none();
    if should_scan_profile {
        open_my_profile_tab(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(6),
        )
        .await?;
        sleep_control(Duration::from_millis(450)).await?;

        // CoC otomatis auto-scroll ke achievement yang siap klaim saat membuka tab My Profile.
        let mut before_scroll = claim_visible_green_buttons(bot, &mut claimed, dbg).await?;

        // Fallback scroll hanya jika mode manual ATAU tab My Profile punya badge namun tombol belum terlihat.
        if claimed == 0 && (!only_if_badge || has_profile_tab_badge) {
            for scroll_idx in 1..=MAX_FALLBACK_SCROLLS {
                check_control().await?;
                tracing::debug!("Achievements: fallback scroll ({}/{})", scroll_idx, MAX_FALLBACK_SCROLLS);
                bot.emulator.swipe(540, 560, 540, 220, 450).await?;
                sleep_control(Duration::from_millis(650)).await?;
                let after = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if !modal_content_moved(&before_scroll, &after) {
                    break;
                }
                before_scroll = claim_visible_green_buttons(bot, &mut claimed, dbg).await?;
                if claimed > 0 {
                    break;
                }
            }
        } else if dbg {
            save_achievements_debug(&before_scroll, &find_green_claim_buttons(&before_scroll));
        }
    } else {
        tracing::info!("Achievements: badge hanya dari tab Friends/Social (sudah dilihat), tidak ada achievement");
    }

    // Tutup modal Profile kembali ke MainScreen.
    let close_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if detect_screen(&analyzer, &close_img, &bot.screen_cfg) == ScreenStep::SettingsModal {
        dismiss_screen_step(&*bot.emulator, ScreenStep::SettingsModal, &bot.screen_cfg).await?;
        sleep_control(Duration::from_millis(450)).await?;
    }

    if claimed > 0 {
        tracing::info!("Achievements: selesai, {} reward diklaim", claimed);
    } else {
        tracing::info!("Achievements: selesai, 0 reward diklaim");
    }
    Ok(claimed)
}

/// Jalankan cek Achievements otomatis: hanya membuka modal Profile jika badge merah terdeteksi di `MainScreen`.
pub async fn check_achievements_if_badge(bot: &mut Bot) -> Result<u32> {
    run_achievements_impl(bot, true).await
}

/// Buka modal Profile -> `My Profile` dan klaim semua achievement yang tersedia (tombol manual GUI).
pub async fn claim_achievements(bot: &mut Bot) -> Result<u32> {
    run_achievements_impl(bot, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    #[test]
    fn profile_and_modal_red_badge_detection() {
        let mut main_img = ImageBuf::from_pixel(1080, 760, Rgba([20, 30, 25, 255]));
        assert!(!has_profile_badge(&main_img));

        for y in 16..28 {
            for x in 54..66 {
                main_img.put_pixel(x, y, Rgba([225, 28, 45, 255]));
            }
        }
        assert!(has_profile_badge(&main_img));

        let mut modal_img = ImageBuf::from_pixel(1080, 760, Rgba([120, 113, 101, 255]));
        assert_eq!(find_modal_tab_badges(&modal_img), (false, None));

        // Badge di tab Friends/Social sekitar x=495
        for y in 68..80 {
            for x in 488..502 {
                modal_img.put_pixel(x, y, Rgba([215, 25, 50, 255]));
            }
        }
        let (pb, ob) = find_modal_tab_badges(&modal_img);
        assert!(!pb);
        assert!(ob.is_some_and(|x| (488..=502).contains(&x)));
    }

    #[test]
    fn find_green_claim_buttons_detects_claim_button_and_ignores_noise() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([52, 48, 46, 255]));

        for y in 200..224 {
            for x in 780..804 {
                img.put_pixel(x, y, Rgba([90, 200, 60, 255]));
            }
        }

        for y in 435..479 {
            for x in 770..920 {
                let c = if y < 445 {
                    Rgba([0xBF, 0xEA, 0x8E, 255])
                } else {
                    Rgba([0x8B, 0xD4, 0x3A, 255])
                };
                img.put_pixel(x, y, c);
            }
        }

        let hits = find_green_claim_buttons(&img);
        assert_eq!(hits.len(), 1);
        let (bx, by, bw, bh) = hits[0];
        assert!(bx >= 770 && bx <= 772);
        assert!(by >= 435 && by <= 437);
        assert!(bw >= 145 && bh >= 40);
    }

    #[test]
    fn modal_content_moved_detects_scroll_end() {
        let a = ImageBuf::from_pixel(1080, 760, Rgba([52, 48, 46, 255]));
        let mut b = a.clone();
        assert!(!modal_content_moved(&a, &b));

        for y in 260..460 {
            for x in 200..700 {
                b.put_pixel(x, y, Rgba([120, 110, 100, 255]));
            }
        }
        assert!(modal_content_moved(&a, &b));
    }
}