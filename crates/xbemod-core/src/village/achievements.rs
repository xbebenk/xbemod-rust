//! Profile Achievements:
//! - Cek badge merah di ikon Profile pada `MainScreen` (`(96, 46) = #CA1D36 ± 20`).
//! - Jika ada badge: buka modal Profile (`(25, 35, 70, 70)`).
//! - Cek badge merah di atas tab `My Profile` (`(215, 93) = #C50818 ± 20`):
//!   - Jika `false` (mode otomatis): klik tab Social (`(530, 85, 110, 50)`) -> dismiss `SettingsModal` -> selesai.
//!   - Jika `true`: pastikan tab `My Profile` aktif (`(150, 130) = #E7E8E1`, kalau belum klik `(95, 85, 120, 50)`),
//!     scan template `assets/templates/collect/claim_achievement.png` di ROI `(825, 230, 60, 435)`,
//!     urutkan `y` ascending, lalu klik setiap tombol pada rect `(x - 20, y - 10, 130, 30)`.

use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::tap_rect_random;
use crate::helpers::pixels::draw_rect;
use crate::screen::{
    capture_screen, detect_screen, dismiss_screen_step, open_my_profile_tab, open_profile_modal,
    wait_main_screen, ScreenStep,
};
use anyhow::Result;
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

// Badge merah di ikon profile/TH pojok kiri atas MainScreen
const MAIN_PROFILE_BADGE_PX: (u32, u32) = (96, 46);
const MAIN_PROFILE_BADGE_RGB: [u8; 3] = [0xCA, 0x1D, 0x36];

// Badge merah di atas tab My Profile modal Profile
const PROFILE_TAB_BADGE_PX: (u32, u32) = (215, 93);
const PROFILE_TAB_BADGE_RGB: [u8; 3] = [0xC5, 0x08, 0x18];
const BADGE_COLOR_TOL: u8 = 20;

// Indikator tab My Profile aktif (disinkronkan dengan `cfg.profile_tab` di screen.rs)
const PROFILE_TAB_ACTIVE_PX: (u32, u32) = (150, 130);
const PROFILE_TAB_ACTIVE_RGB: [u8; 3] = [0xE7, 0xE8, 0xE1];

// Rect klik tab Social/Friends saat badge merah tidak ada di tab My Profile
const SOCIAL_TAB_CLICK_RECT: (i32, i32, u32, u32) = (530, 85, 110, 50);

// ROI & template untuk deteksi tombol Claim Reward di tab My Profile
const CLAIM_SCAN_RECT: (i32, i32, u32, u32) = (825, 230, 60, 435);
const CLAIM_TEMPLATE_PATH: &str = "assets/templates/collect/claim_achievement.png";
const PROFILE_TAB_READY_DELAY: Duration = Duration::from_secs(2);
const CLAIM_MIN_CONFIDENCE: f32 = 0.80;
const CLAIM_DIAG_MIN_CONFIDENCE: f32 = 0.50;
const CLAIM_CLICK_OFFSET_X: i32 = -20;
const CLAIM_CLICK_OFFSET_Y: i32 = -10;
const CLAIM_CLICK_W: u32 = 142;
const CLAIM_CLICK_H: u32 = 38;
const CLAIM_DEDUPE_MIN_DY: i32 = 18;
const MAX_CLAIMS_PER_RUN: u32 = 20;

#[inline]
fn target_rgba(rgb: [u8; 3]) -> Rgba<u8> {
    Rgba([rgb[0], rgb[1], rgb[2], 255])
}

fn pixel_hex(img: &Image, x: u32, y: u32) -> String {
    if x >= img.width() || y >= img.height() {
        return "OOB".to_string();
    }
    let p = img.get_pixel(x, y);
    format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
}

/// Cek badge merah ikon Profile di `MainScreen`: `(96, 46) = #CA1D36 ± 20`.
pub fn has_profile_badge(img: &Image) -> bool {
    let analyzer = ColorAnalyzer::new();
    let (x, y) = MAIN_PROFILE_BADGE_PX;
    analyzer.color_at(img, x, y, target_rgba(MAIN_PROFILE_BADGE_RGB), BADGE_COLOR_TOL)
}

/// Cek badge merah di atas tab `My Profile` pada `SettingsModal`: `(215, 93) = #C50818 ± 20`.
pub fn has_profile_tab_badge(img: &Image) -> bool {
    let analyzer = ColorAnalyzer::new();
    let (x, y) = PROFILE_TAB_BADGE_PX;
    analyzer.color_at(img, x, y, target_rgba(PROFILE_TAB_BADGE_RGB), BADGE_COLOR_TOL)
}

/// Cek apakah tab `My Profile` sedang aktif: `(150, 130) = #E7E8E1 ± tol`.
pub fn is_profile_tab_active(img: &Image, tol: u8) -> bool {
    let analyzer = ColorAnalyzer::new();
    let (x, y) = PROFILE_TAB_ACTIVE_PX;
    analyzer.color_at(img, x, y, target_rgba(PROFILE_TAB_ACTIVE_RGB), tol)
}

/// Hitung rect klik tombol Claim dari koordinat top-left template match `(x, y)`.
#[inline]
pub fn claim_click_rect(match_x: i32, match_y: i32) -> (i32, i32, u32, u32) {
    (
        (match_x + CLAIM_CLICK_OFFSET_X).max(0),
        (match_y + CLAIM_CLICK_OFFSET_Y).max(0),
        CLAIM_CLICK_W,
        CLAIM_CLICK_H,
    )
}

/// Dedupe match yang berdekatan secara vertikal (`|dy| < CLAIM_DEDUPE_MIN_DY`, simpan confidence tertinggi),
/// lalu urutkan berdasarkan koordinat `y` ascending.
fn dedupe_and_sort_matches(raw: Vec<(i32, i32, u32, u32, f32)>) -> Vec<(i32, i32, u32, u32, f32)> {
    let mut by_conf = raw;
    by_conf.sort_by(|a, b| b.4.total_cmp(&a.4));
    let mut kept: Vec<(i32, i32, u32, u32, f32)> = Vec::new();
    for m in by_conf {
        if kept.iter().all(|k| (k.1 - m.1).abs() >= CLAIM_DEDUPE_MIN_DY) {
            kept.push(m);
        }
    }
    kept.sort_by_key(|m| m.1);
    kept
}

/// Scan template `claim_achievement.png` di dalam ROI `(825, 230, 60, 435)`
/// dan kembalikan `(matches, near_misses)` terurut dari atas ke bawah (`y` ascending):
/// - `matches`: `confidence >= CLAIM_MIN_CONFIDENCE` (0.80)
/// - `near_misses`: `CLAIM_DIAG_MIN_CONFIDENCE (0.50) <= confidence < 0.80` (untuk logging & overlay)
pub fn find_claim_achievement_matches_with_diag(
    img: &Image,
    template: &Template,
) -> (Vec<(i32, i32, u32, u32, f32)>, Vec<(i32, i32, u32, u32, f32)>) {
    let (rx, ry, rw, rh) = CLAIM_SCAN_RECT;
    let rx0 = rx.max(0).min(img.width() as i32);
    let ry0 = ry.max(0).min(img.height() as i32);
    let rx1 = (rx + rw as i32).max(0).min(img.width() as i32);
    let ry1 = (ry + rh as i32).max(0).min(img.height() as i32);
    if rx1 <= rx0 || ry1 <= ry0 {
        return (Vec::new(), Vec::new());
    }
    let matcher = TemplateMatcher {
        min_confidence: CLAIM_DIAG_MIN_CONFIDENCE,
        scales: vec![1.0],
        ..Default::default()
    };

    // Pakai `find_all_region` (bukan `find_all`!) karena `find_all` hanya return 1 match terbaik per scale.
    // Region format `find_all_region` adalah (x0, y0, x1, y1), dan koordinat match sudah global.
    let raw = matcher
        .find_all_region(img, template, (rx0, ry0, rx1, ry1))
        .into_iter()
        .map(|m| (m.x, m.y, m.w, m.h, m.confidence))
        .collect();

    let all = dedupe_and_sort_matches(raw);
    let mut matches = Vec::new();
    let mut near_misses = Vec::new();
    for m in all {
        if m.4 >= CLAIM_MIN_CONFIDENCE {
            matches.push(m);
        } else {
            near_misses.push(m);
        }
    }
    (matches, near_misses)
}

/// Scan template `claim_achievement.png` di dalam ROI `(825, 230, 60, 435)`
/// dan kembalikan daftar `(x, y, w, h, confidence)` terurut dari atas ke bawah (`y` ascending).
pub fn find_claim_achievement_matches(
    img: &Image,
    template: &Template,
) -> Vec<(i32, i32, u32, u32, f32)> {
    find_claim_achievement_matches_with_diag(img, template).0
}

fn load_claim_template() -> Option<Template> {
    let path = Path::new(CLAIM_TEMPLATE_PATH);
    if !xbemod_vision::assets::exists(path) {
        tracing::warn!("Achievements: template {} tidak ditemukan", CLAIM_TEMPLATE_PATH);
        return None;
    }
    match Template::load(path) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!("Achievements: gagal load {}: {}", CLAIM_TEMPLATE_PATH, e);
            None
        }
    }
}

fn row_content_changed(a: &Image, b: &Image, by: i32, bh: u32) -> bool {
    if a.dimensions() != b.dimensions() {
        return true;
    }
    let (w, h) = a.dimensions();
    let x0 = 160u32.min(w.saturating_sub(1));
    let x1 = 700u32.min(w.saturating_sub(1));
    let y0 = (by - 10).max(0) as u32;
    let y1 = (by + bh as i32 + 10).min(h as i32 - 1).max(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let mut total = 0u32;
    let mut changed = 0u32;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            total += 1;
            let pa = a.get_pixel(x, y);
            let pb = b.get_pixel(x, y);
            if pa[0].abs_diff(pb[0]) > 14 || pa[1].abs_diff(pb[1]) > 14 || pa[2].abs_diff(pb[2]) > 14 {
                changed += 1;
            }
            x += 12;
        }
        y += 6;
    }
    total > 0 && changed * 100 >= total * 5
}

fn save_achievements_overlay(
    img: &Image,
    tab_badge: bool,
    tab_active: bool,
    matches: &[(i32, i32, u32, u32, f32)],
    near_misses: &[(i32, i32, u32, u32, f32)],
) -> bool {
    let dir = xbemod_common::logs_path("village_crops");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ov = img.clone();

    let (bx, by) = PROFILE_TAB_BADGE_PX;
    draw_rect(
        &mut ov,
        bx as i32 - 8,
        by as i32 - 8,
        16,
        16,
        if tab_badge {
            (0, 255, 0, 255)
        } else {
            (255, 200, 0, 255)
        },
        2,
    );

    let (ax, ay) = PROFILE_TAB_ACTIVE_PX;
    draw_rect(
        &mut ov,
        ax as i32 - 8,
        ay as i32 - 8,
        16,
        16,
        if tab_active {
            (0, 255, 0, 255)
        } else {
            (255, 140, 0, 255)
        },
        2,
    );

    let (rx, ry, rw, rh) = CLAIM_SCAN_RECT;
    draw_rect(&mut ov, rx, ry, rw, rh, (0, 220, 255, 255), 2);

    for &(mx, my, mw, mh, _conf) in near_misses {
        // Kotak oranye: kandidat di bawah threshold confidence
        draw_rect(&mut ov, mx, my, mw, mh, (255, 140, 0, 255), 2);
    }

    for &(mx, my, mw, mh, _conf) in matches {
        // Kotak kuning: template match
        draw_rect(&mut ov, mx, my, mw, mh, (255, 230, 0, 255), 2);
        // Kotak hijau: rect klik (x-20, y-10, 142, 38)
        let (cx, cy, cw, ch) = claim_click_rect(mx, my);
        draw_rect(&mut ov, cx, cy, cw, ch, (0, 255, 0, 255), 3);
    }

    ov.save(dir.join("achievements_overlay.png")).is_ok()
}

fn format_matches(matches: &[(i32, i32, u32, u32, f32)]) -> String {
    if matches.is_empty() {
        return "none".to_string();
    }
    matches
        .iter()
        .map(|&(mx, my, _mw, _mh, conf)| {
            let (cx, cy, cw, ch) = claim_click_rect(mx, my);
            format!(
                "({},{}) {:.2}->rect({},{},{},{})",
                mx, my, conf, cx, cy, cw, ch
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_near_misses(near_misses: &[(i32, i32, u32, u32, f32)]) -> String {
    if near_misses.is_empty() {
        return "none".to_string();
    }
    near_misses
        .iter()
        .map(|&(mx, my, _mw, _mh, conf)| format!("({},{}) {:.2}", mx, my, conf))
        .collect::<Vec<_>>()
        .join(", ")
}

async fn close_profile_modal(bot: &mut Bot, analyzer: &ColorAnalyzer) -> Result<()> {
    let mut closed = false;
    for attempt in 0..3 {
        check_control().await?;
        let close_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        match detect_screen(analyzer, &close_img, &bot.screen_cfg) {
            ScreenStep::MainScreen => {
                closed = true;
                break;
            }
            ScreenStep::SettingsModal => {
                dismiss_screen_step(&*bot.emulator, ScreenStep::SettingsModal, &bot.screen_cfg).await?;
                sleep_control(Duration::from_millis(450)).await?;
            }
            other => {
                tracing::debug!(
                    "Achievements: menunggu modal tertutup (attempt {}/3, screen={:?})",
                    attempt + 1,
                    other
                );
                sleep_control(Duration::from_millis(450)).await?;
            }
        }
    }
    if !closed {
        wait_main_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(6),
        )
        .await?;
    }
    Ok(())
}

async fn claim_template_matches(
    bot: &mut Bot,
    template: &Template,
    dbg: bool,
) -> Result<u32> {
    let mut claimed = 0u32;
    let mut prev_tap: Option<(Image, i32, u32)> = None;
    let mut stuck_streak: u8 = 0;

    for _ in 0..MAX_CLAIMS_PER_RUN {
        check_control().await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (matches, near_misses) = find_claim_achievement_matches_with_diag(&img, template);
        if !near_misses.is_empty() {
            tracing::info!(
                "Achievements: {} kandidat di bawah confidence {:.2}: [{}]",
                near_misses.len(),
                CLAIM_MIN_CONFIDENCE,
                format_near_misses(&near_misses)
            );
        }
        if dbg {
            let tab_badge = has_profile_tab_badge(&img);
            let tab_active = is_profile_tab_active(&img, bot.screen_cfg.tolerance);
            save_achievements_overlay(&img, tab_badge, tab_active, &matches, &near_misses);
        }
        let Some(&(mx, my, _mw, mh, conf)) = matches.first() else {
            break;
        };
        if let Some((ref prev_img, ly, lh)) = prev_tap {
            if (ly - my).abs() <= 12 && !row_content_changed(prev_img, &img, ly, lh) {
                stuck_streak += 1;
                if stuck_streak >= 2 {
                    tracing::warn!(
                        "Achievements: tombol Claim di y={} masih muncul setelah {}x klik, berhenti agar tidak spam",
                        my,
                        stuck_streak
                    );
                    break;
                }
            } else {
                stuck_streak = 0;
            }
        }
        let rect = claim_click_rect(mx, my);
        prev_tap = Some((img, my, mh));
        claimed += 1;
        tracing::info!(
            "Achievements: klaim reward #{} match=({},{}) conf={:.2} klik rect {:?}",
            claimed,
            mx,
            my,
            conf,
            rect
        );
        tap_rect_random(&*bot.emulator, rect).await?;
        sleep_control(Duration::from_millis(650)).await?;
    }

    Ok(claimed)
}

async fn run_achievements_impl(bot: &mut Bot, only_if_badge: bool) -> Result<u32> {
    check_control().await?;
    let analyzer = ColorAnalyzer::new();
    let img0 = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step0 = detect_screen(&analyzer, &img0, &bot.screen_cfg);
    if !matches!(
        step0,
        ScreenStep::MainScreen | ScreenStep::SettingsModal | ScreenStep::SupercellIdDrawer
    ) {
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
        if cur_step == ScreenStep::MainScreen {
            if !has_profile_badge(&cur) {
                tracing::debug!("Achievements: tidak ada badge merah di ikon profile MainScreen (skip)");
                return Ok(0);
            }
            tracing::info!("Achievements: badge merah terdeteksi di ikon profile, membuka modal...");
        } else {
            tracing::info!(
                "Achievements: modal/drawer sedang terbuka ({:?}), memeriksa tab profile...",
                cur_step
            );
        }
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
    let profile_badge = has_profile_tab_badge(&modal_img);

    if only_if_badge && !profile_badge {
        tracing::info!(
            "Achievements: badge di atas tab My Profile tidak ada -> klik tab Social {:?} lalu tutup modal",
            SOCIAL_TAB_CLICK_RECT
        );
        tap_rect_random(&*bot.emulator, SOCIAL_TAB_CLICK_RECT).await?;
        sleep_control(Duration::from_millis(550)).await?;
        close_profile_modal(bot, &analyzer).await?;
        return Ok(0);
    }

    // Pastikan tab My Profile aktif (cek pixel (150, 130) = #E7E8E1; jika false klik rect (95, 85, 120, 50)).
    open_my_profile_tab(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(6),
    )
    .await?;
    tracing::debug!(
        "Achievements: menunggu {}s animasi/loading tab My Profile...",
        PROFILE_TAB_READY_DELAY.as_secs()
    );
    sleep_control(PROFILE_TAB_READY_DELAY).await?;

    let dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let claimed = match load_claim_template() {
        Some(template) => claim_template_matches(bot, &template, dbg).await?,
        None => 0,
    };

    close_profile_modal(bot, &analyzer).await?;
    tracing::info!("Achievements: selesai, {} reward diklaim", claimed);
    Ok(claimed)
}

/// Jalankan cek Achievements otomatis: hanya membuka modal Profile jika badge merah terdeteksi di `MainScreen`.
pub async fn check_achievements_if_badge(bot: &mut Bot) -> Result<u32> {
    run_achievements_impl(bot, true).await
}

/// Buka modal Profile -> `My Profile` dan klaim semua achievement yang terdeteksi template (tombol manual GUI).
pub async fn claim_achievements(bot: &mut Bot) -> Result<u32> {
    run_achievements_impl(bot, false).await
}

/// Dry-run Achievements (berhenti tepat setelah membuka tab `My Profile`):
/// - Buka modal Profile -> buka tab `My Profile` (cek pixel `(150, 130) = #E7E8E1`).
/// - Scan template `assets/templates/collect/claim_achievement.png` di ROI `(825, 230, 60, 435)`, urut `y` ascending.
/// - Simpan overlay `Logs/village_crops/achievements_overlay.png`.
/// - Tanpa klik Claim, tanpa klik Social, tanpa tutup modal.
pub async fn claim_achievements_dry_run(bot: &mut Bot) -> Result<String> {
    check_control().await?;
    let analyzer = ColorAnalyzer::new();
    let img0 = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step0 = detect_screen(&analyzer, &img0, &bot.screen_cfg);

    let main_info = if step0 == ScreenStep::MainScreen {
        let (bx, by) = MAIN_PROFILE_BADGE_PX;
        let badge = has_profile_badge(&img0);
        let act_hex = pixel_hex(&img0, bx, by);
        Some(format!("main_badge={} ({},{} act={})", badge, bx, by, act_hex))
    } else if matches!(step0, ScreenStep::SettingsModal | ScreenStep::SupercellIdDrawer) {
        None
    } else {
        return Ok(format!(
            "achievements (dry-run): screen={:?} (mulai dari MainScreen atau modal Profile)",
            step0
        ));
    };

    open_profile_modal(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(8),
    )
    .await?;
    sleep_control(Duration::from_millis(450)).await?;

    open_my_profile_tab(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(6),
    )
    .await?;
    tracing::debug!(
        "Achievements (dry-run): menunggu {}s animasi/loading tab My Profile...",
        PROFILE_TAB_READY_DELAY.as_secs()
    );
    sleep_control(PROFILE_TAB_READY_DELAY).await?;

    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (px, py) = PROFILE_TAB_BADGE_PX;
    let tab_badge = has_profile_tab_badge(&img);
    let tab_badge_hex = pixel_hex(&img, px, py);

    let (ax, ay) = PROFILE_TAB_ACTIVE_PX;
    let tab_active = is_profile_tab_active(&img, bot.screen_cfg.tolerance);
    let tab_active_hex = pixel_hex(&img, ax, ay);

    let (tpl_txt, matches, near_misses) = match load_claim_template() {
        Some(template) => {
            let (m, nm) = find_claim_achievement_matches_with_diag(&img, &template);
            if !nm.is_empty() {
                tracing::info!(
                    "Achievements (dry-run): {} kandidat di bawah confidence {:.2}: [{}]",
                    nm.len(),
                    CLAIM_MIN_CONFIDENCE,
                    format_near_misses(&nm)
                );
            }
            ("ok", m, nm)
        }
        None => ("missing", Vec::new(), Vec::new()),
    };

    let saved = save_achievements_overlay(&img, tab_badge, tab_active, &matches, &near_misses);
    let main_prefix = main_info.map(|s| format!("{}, ", s)).unwrap_or_default();
    let ov_txt = if saved {
        " | saved Logs/village_crops/achievements_overlay.png"
    } else {
        ""
    };

    Ok(format!(
        "achievements (dry-run, stopped at My Profile): {}tab_badge={} ({},{} act={}), tab_active={} ({},{} act={}), tpl={}, min_conf={:.2}, matches={} [{}], near_miss={} [{}]{}",
        main_prefix,
        tab_badge,
        px,
        py,
        tab_badge_hex,
        tab_active,
        ax,
        ay,
        tab_active_hex,
        tpl_txt,
        CLAIM_MIN_CONFIDENCE,
        matches.len(),
        format_matches(&matches),
        near_misses.len(),
        format_near_misses(&near_misses),
        ov_txt
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_vision::ImageBuf;

    #[test]
    fn profile_and_tab_badge_and_active_checks() {
        let mut main_img = ImageBuf::from_pixel(1080, 760, Rgba([20, 30, 25, 255]));
        assert!(!has_profile_badge(&main_img));
        main_img.put_pixel(96, 46, Rgba([0xCA - 25, 0x1D, 0x36, 255]));
        assert!(!has_profile_badge(&main_img));
        main_img.put_pixel(96, 46, Rgba([0xCA, 0x1D, 0x36, 255]));
        assert!(has_profile_badge(&main_img));

        let mut modal_img = ImageBuf::from_pixel(1080, 760, Rgba([120, 113, 101, 255]));
        assert!(!has_profile_tab_badge(&modal_img));
        modal_img.put_pixel(215, 93, Rgba([0xC5, 0x08, 0x18, 255]));
        assert!(has_profile_tab_badge(&modal_img));

        assert!(!is_profile_tab_active(&modal_img, 20));
        modal_img.put_pixel(150, 130, Rgba([0xE7, 0xE8, 0xE1, 255]));
        assert!(is_profile_tab_active(&modal_img, 20));
    }

    #[test]
    fn claim_click_rect_applies_offsets() {
        assert_eq!(claim_click_rect(840, 300), (820, 290, 142, 38));
        assert_eq!(claim_click_rect(10, 5), (0, 0, 142, 38));
    }

    #[test]
    fn dedupe_and_sort_matches_keeps_best_per_row_sorted_by_y() {
        let raw = vec![
            (840, 500, 30, 20, 0.85),
            (842, 312, 30, 20, 0.82),
            (840, 310, 30, 20, 0.94),
            (839, 410, 30, 20, 0.91),
        ];
        let out = dedupe_and_sort_matches(raw);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].1, 310);
        assert!((out[0].4 - 0.94).abs() < 1e-6);
        assert_eq!(out[1].1, 410);
        assert_eq!(out[2].1, 500);
    }

    #[test]
    fn row_content_changed_detects_shift_in_row_text_area() {
        let a = ImageBuf::from_pixel(1080, 760, Rgba([52, 48, 46, 255]));
        let mut b = a.clone();
        assert!(!row_content_changed(&a, &b, 435, 20));

        for y in 430..460 {
            for x in 200..450 {
                b.put_pixel(x, y, Rgba([220, 220, 220, 255]));
            }
        }
        assert!(row_content_changed(&a, &b, 435, 20));
    }
}