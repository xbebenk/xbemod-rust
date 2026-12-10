//! Village search, enemy/remaining loot OCR, and battle navigation.

use crate::attack::models::{LootInfo, SearchOutcome};
use crate::attack::roi::{AttackRoiConfig, OcrRegion};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::tap_rect_random;
use crate::helpers::pixels::draw_rect;
use crate::screen::{
    capture_screen, detect_main_kind, detect_screen, dismiss_screen_step, wait_for_screen_step,
    MainKind, ScreenStep,
};
use anyhow::{bail, Result};
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_common::SearchFilters;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, SymbolOcr};

fn crop_ocr(img: &Image, r: OcrRegion, invert: bool) -> ImageBuf {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x = r.0.clamp(0, (iw - 1).max(0)) as u32;
    let y = r.1.clamp(0, (ih - 1).max(0)) as u32;
    let w = (r.2 as i32).min(iw - x as i32).max(1) as u32;
    let h = (r.3 as i32).min(ih - y as i32).max(1) as u32;
    let sub = image::imageops::crop_imm(img, x, y, w, h).to_image();
    if !invert {
        return sub;
    }
    let mut out = ImageBuf::new(w, h);
    for (px, py, p) in sub.enumerate_pixels() {
        out.put_pixel(px, py, Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]));
    }
    out
}

fn parse_digits(s: &str) -> u64 {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

fn read_loot_field(
    ocr: &SymbolOcr,
    img: &Image,
    region: OcrRegion,
    font: &str,
    invert: bool,
    label: &str,
    debug_name: Option<&str>,
) -> u64 {
    let cropped = crop_ocr(img, region, invert);
    if let Some(fname) = debug_name {
        let dir = Path::new("Logs").join("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = cropped.save(dir.join(fname));
        let stem = Path::new(fname)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(label);
        let _ = xbemod_vision::ocr::extract_glyph_crops(
            &cropped,
            &dir.join("glyphs"),
            stem,
            230,
        );
    }
    let active_font = if ocr.fonts.contains_key(font) {
        font
    } else {
        tracing::warn!("loot_ocr: font '{}' belum ada, fallback ke 'coc-ms'", font);
        "coc-ms"
    };
    match ocr.recognize(&cropped, active_font) {
        Ok(res) => {
            let val = parse_digits(&res.text);
            tracing::debug!(
                "loot_ocr[{}] region={:?} raw={:?} -> {} (conf={:.2})",
                label,
                region,
                res.text,
                val,
                res.confidence
            );
            val
        }
        Err(e) => {
            tracing::warn!("loot_ocr[{}] error: {}", label, e);
            0
        }
    }
}

fn save_loot_overlay(img: &Image, roi: &AttackRoiConfig, filename: &str, is_battle: bool) {
    let dir = Path::new("Logs").join("attack_crops");
    let _ = std::fs::create_dir_all(&dir);
    let mut ov = img.clone();
    let (g, e, d) = if is_battle {
        (roi.battle_gold, roi.battle_elixir, roi.battle_dark)
    } else {
        (roi.enemy_gold, roi.enemy_elixir, roi.enemy_dark)
    };
    draw_rect(&mut ov, g.0, g.1, g.2, g.3, (255, 215, 0, 255), 2);
    draw_rect(&mut ov, e.0, e.1, e.2, e.3, (255, 80, 220, 255), 2);
    draw_rect(&mut ov, d.0, d.1, d.2, d.3, (160, 80, 255, 255), 2);
    let _ = ov.save(dir.join(filename));
}

/// Read enemy loot (Gold, Elixir, Dark Elixir) during scouting on `AttackPage`.
pub fn read_enemy_loot(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> LootInfo {
    let analyzer = ColorAnalyzer::new();
    let has_dark = if roi.enemy_has_dark.is_calibrated() {
        analyzer.color_at(
            img,
            roi.enemy_has_dark.x,
            roi.enemy_has_dark.y,
            roi.enemy_has_dark.color,
            25,
        )
    } else {
        true
    };

    if save_debug {
        save_loot_overlay(img, roi, "enemy_loot_overlay.png", false);
    }

    let gold = read_loot_field(
        ocr,
        img,
        roi.enemy_gold,
        &roi.loot_font,
        roi.loot_invert,
        "enemy_gold",
        save_debug.then_some("enemy_gold.png"),
    );
    let elixir = read_loot_field(
        ocr,
        img,
        roi.enemy_elixir,
        &roi.loot_font,
        roi.loot_invert,
        "enemy_elixir",
        save_debug.then_some("enemy_elixir.png"),
    );
    let dark = if has_dark {
        read_loot_field(
            ocr,
            img,
            roi.enemy_dark,
            &roi.loot_font,
            roi.loot_invert,
            "enemy_dark",
            save_debug.then_some("enemy_dark.png"),
        )
    } else {
        0
    };

    LootInfo {
        gold,
        elixir,
        dark,
        ok: gold > 0 || elixir > 0,
    }
}

/// Read remaining Gold, Elixir, Dark Elixir while an attack is running.
pub fn read_battle_loot(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> LootInfo {
    let analyzer = ColorAnalyzer::new();
    let has_dark = if roi.battle_has_dark.is_calibrated() {
        analyzer.color_at(
            img,
            roi.battle_has_dark.x,
            roi.battle_has_dark.y,
            roi.battle_has_dark.color,
            25,
        )
    } else {
        true
    };

    if save_debug {
        save_loot_overlay(img, roi, "battle_loot_overlay.png", true);
    }

    let gold = read_loot_field(
        ocr,
        img,
        roi.battle_gold,
        &roi.loot_font,
        roi.loot_invert,
        "battle_gold",
        save_debug.then_some("battle_gold.png"),
    );
    let elixir = read_loot_field(
        ocr,
        img,
        roi.battle_elixir,
        &roi.loot_font,
        roi.loot_invert,
        "battle_elixir",
        save_debug.then_some("battle_elixir.png"),
    );
    let dark = if has_dark {
        read_loot_field(
            ocr,
            img,
            roi.battle_dark,
            &roi.loot_font,
            roi.loot_invert,
            "battle_dark",
            save_debug.then_some("battle_dark.png"),
        )
    } else {
        0
    };

    LootInfo {
        gold,
        elixir,
        dark,
        ok: gold > 0 || elixir > 0 || dark > 0,
    }
}

/// Evaluate whether `loot` satisfies `SearchFilters`.
pub fn matches_search_filters(loot: &LootInfo, filters: &SearchFilters) -> bool {
    if !loot.ok {
        return false;
    }
    loot.gold >= filters.min_gold
        && loot.elixir >= filters.min_elixir
        && loot.dark >= filters.min_dark_elixir
}

/// Navigate from `MainScreen` (Normal village) through Multiplayer -> ArmyOverview -> `AttackPage`.
pub async fn enter_search(bot: &mut Bot) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step = detect_screen(&analyzer, &img, &bot.screen_cfg);
    if step == ScreenStep::AttackPage {
        return Ok(());
    }
    if step != ScreenStep::MainScreen {
        bail!("enter_search: expected MainScreen, got {:?}", step);
    }
    if detect_main_kind(&analyzer, &img, &bot.screen_cfg) != MainKind::Normal {
        bail!("enter_search: currently not on Normal home village");
    }

    // 1. MainScreen -> tap Attack button -> wait MultiplayerWindow
    tracing::info!("Search: membuka MultiplayerWindow...");
    tap_rect_random(&*bot.emulator, bot.attack_roi.main_attack_btn).await?;
    wait_for_screen_step(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        ScreenStep::MultiplayerWindow,
        Duration::from_secs(8),
    )
    .await?;

    // 2. MultiplayerWindow -> tap Find a Match
    tracing::info!("Search: tap Find a Match...");
    tap_rect_random(&*bot.emulator, bot.attack_roi.multiplayer_find_match_btn).await?;
    sleep_control(Duration::from_millis(800)).await?;

    // 3. Handle ArmyOverviewWindow / ConfirmAttackWindow (Break Shield) / direct AttackPage
    let timeout = Duration::from_secs(bot.attack_roi.attack_page_timeout_secs);
    let mut deadline = tokio::time::Instant::now() + timeout;
    let mut clicked_overview = false;
    let mut clicked_confirm = false;

    loop {
        deadline += check_control().await?;
        let frame = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let cur = detect_screen(&analyzer, &frame, &bot.screen_cfg);

        match cur {
            ScreenStep::AttackPage => {
                sleep_control(Duration::from_millis(bot.attack_roi.post_cloud_settle_ms)).await?;
                return Ok(());
            }
            ScreenStep::ArmyOverviewWindow => {
                if !clicked_overview {
                    tracing::info!("Search: ArmyOverviewWindow terdeteksi, tap Attack!");
                    tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                    clicked_overview = true;
                    sleep_control(Duration::from_millis(600)).await?;
                    continue;
                }
            }
            ScreenStep::StartAttackWindow => {
                tracing::info!("Search: StartAttackWindow terdeteksi, tap confirm!");
                tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                sleep_control(Duration::from_millis(600)).await?;
                continue;
            }
            ScreenStep::ConfirmAttackWindow => {
                if !clicked_confirm {
                    tracing::info!("Search: ConfirmAttackWindow (Break Shield?) terdeteksi, tap OK");
                    tap_rect_random(&*bot.emulator, bot.attack_roi.confirm_attack_ok_btn).await?;
                    clicked_confirm = true;
                    sleep_control(Duration::from_millis(600)).await?;
                    continue;
                }
            }
            ScreenStep::MultiplayerWindow => {
                // Jika ArmyOverviewWindow belum terkalibrasi, pixel MultiplayerWindow tidak lagi aktif;
                // jika masih di MultiplayerWindow setelah tap Find Match, coba tap ulang sekali.
                tracing::debug!("Search: masih di MultiplayerWindow, menunggu transisi...");
            }
            ScreenStep::Unknown => {
                // Ketika ArmyOverviewWindow belum dikalibrasi di screen.rs, ia terdeteksi Unknown:
                // setelah Find a Match ditap, kirim tap ke army_overview_attack_btn sekali jika belum.
                if !clicked_overview && !bot.screen_cfg.army_overview_window[0].is_calibrated() {
                    tracing::debug!(
                        "Search: layar Unknown (ArmyOverview belum dikalibrasi?), tap army_overview_attack_btn placeholder"
                    );
                    tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                    clicked_overview = true;
                    sleep_control(Duration::from_millis(800)).await?;
                    continue;
                }
            }
            other => {
                tracing::debug!("Search: menunggu AttackPage (current={:?})", other);
            }
        }

        if tokio::time::Instant::now() >= deadline {
            bail!(
                "enter_search: timeout {}s menunggu AttackPage",
                timeout.as_secs()
            );
        }
        deadline += sleep_control(Duration::from_millis(500)).await?;
    }
}

/// Tap Next on `AttackPage` and wait until the next opponent village loads.
pub async fn click_next_base(bot: &mut Bot) -> Result<()> {
    tracing::info!("Search: tap Next button {:?}", bot.attack_roi.next_btn);
    tap_rect_random(&*bot.emulator, bot.attack_roi.next_btn).await?;
    sleep_control(Duration::from_millis(1200)).await?;

    let timeout = Duration::from_secs(bot.attack_roi.attack_page_timeout_secs);
    wait_for_screen_step(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        ScreenStep::AttackPage,
        timeout,
    )
    .await?;
    sleep_control(Duration::from_millis(bot.attack_roi.post_cloud_settle_ms)).await?;
    Ok(())
}

/// Leave `AttackPage` (End Battle / Surrender if needed) and return safely to `MainScreen`.
pub async fn end_battle_and_return_home(bot: &mut Bot) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let timeout = Duration::from_secs(30);
    let mut deadline = tokio::time::Instant::now() + timeout;
    let mut tapped_end = false;

    loop {
        deadline += check_control().await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen(&analyzer, &img, &bot.screen_cfg);

        match step {
            ScreenStep::MainScreen => return Ok(()),
            ScreenStep::ReturnHome => {
                dismiss_screen_step(&*bot.emulator, ScreenStep::ReturnHome, &bot.screen_cfg).await?;
                sleep_control(Duration::from_millis(1000)).await?;
            }
            ScreenStep::AttackPage => {
                if !tapped_end {
                    tracing::info!("Attack: tap End Battle");
                    dismiss_screen_step(&*bot.emulator, ScreenStep::AttackPage, &bot.screen_cfg)
                        .await?;
                    tapped_end = true;
                    sleep_control(Duration::from_millis(700)).await?;
                    // Jika muncul popup konfirmasi Surrender, tap surrender_ok_btn.
                    let after =
                        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
                            .await?;
                    let next_step = detect_screen(&analyzer, &after, &bot.screen_cfg);
                    if next_step != ScreenStep::ReturnHome && next_step != ScreenStep::MainScreen {
                        tracing::info!("Attack: tap confirm Surrender OK");
                        tap_rect_random(&*bot.emulator, bot.attack_roi.surrender_ok_btn).await?;
                    }
                }
            }
            other => {
                dismiss_screen_step(&*bot.emulator, other, &bot.screen_cfg).await?;
            }
        }

        if tokio::time::Instant::now() >= deadline {
            bail!("end_battle_and_return_home: timeout menunggu kembali ke MainScreen");
        }
        deadline += sleep_control(Duration::from_millis(600)).await?;
    }
}

/// Run the scouting loop: OCR enemy loot -> compare filters -> Next until match or cap.
pub async fn run_village_search(bot: &mut Bot) -> Result<SearchOutcome> {
    if !bot.config.search.enabled {
        return Ok(SearchOutcome::AbortedDisabled);
    }

    enter_search(bot).await?;

    let max_searches = if bot.config.search.next_button_search {
        bot.attack_roi.max_searches.max(1)
    } else {
        1
    };

    let save_debug = bot.config.advanced.debug_images;
    let mut last_loot = LootInfo::default();

    for attempt in 1..=max_searches {
        check_control().await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let loot = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            read_enemy_loot(&img, &ocr, &bot.attack_roi, save_debug)
        };
        last_loot = loot;

        tracing::info!(
            "Search #{}/{}: [G] {} [E] {} [D] {} (min: {}/{}/{})",
            attempt,
            max_searches,
            loot.gold,
            loot.elixir,
            loot.dark,
            bot.config.search.filters.min_gold,
            bot.config.search.filters.min_elixir,
            bot.config.search.filters.min_dark_elixir
        );

        if matches_search_filters(&loot, &bot.config.search.filters) {
            tracing::info!("Search: target ditemukan pada pencarian #{}!", attempt);
            return Ok(SearchOutcome::Found {
                searches: attempt,
                loot,
            });
        }

        if attempt < max_searches {
            click_next_base(bot).await?;
        }
    }

    tracing::warn!(
        "Search: mencapai batas {} pencarian tanpa target cocok; kembali ke desa",
        max_searches
    );
    end_battle_and_return_home(bot).await?;
    Ok(SearchOutcome::AbortedMaxSearches {
        searches: max_searches,
        last_loot,
    })
}