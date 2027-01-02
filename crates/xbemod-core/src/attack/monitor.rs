//! Shared live battle monitor and EBO (End Battle Options) sensors.
//!
//! Used by both SmartFarm and CSV attacks, as well as the Vision Tester.

use crate::attack::bar::sync_hero_positions;
use crate::attack::deploy::{
    activate_due_hero_abilities, dismiss_battle_card_from_image, is_battle_card_victory_variant,
    take_recent_battle_card_dismissal, DroppedHero,
};
use crate::attack::models::{AttackBar, LootInfo, UnitKind};
use crate::attack::roi::AttackRoiConfig;
use crate::attack::search::{
    end_battle_and_return_home_with_report, read_enemy_loot, read_return_home_loot,
    ReturnHomeReportLoot,
};
use crate::attack::smart_farm::scan_and_deploy_event_grants;
use crate::attack::spells::{has_mid_battle_spell, step_mid_battle_spells, SpellBattleContext};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::pixels::draw_rect;
use crate::screen::{
    capture_screen, classify_problem_kind, detect_screen_in_context, dismiss_screen_step,
    dismiss_screen_step_with_image, wait_main_screen_kind, ProblemKind, ScreenContext, ScreenStep,
};
use anyhow::Result;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, SymbolOcr};

#[derive(Debug, Clone, Default)]
pub struct BattleEboSnapshot {
    pub damage_pct: Option<u8>,
    pub damage_raw: String,
    pub stars: u8,
    pub star_hits: [bool; 3],
    pub storage_hits: [bool; 3],
    pub storage_full: bool,
    pub storage_debug: String,
}

fn isolate_white_digits_pct(img: &Image, min_rgb: u8) -> xbemod_vision::ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = xbemod_vision::ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    for (x, y, p) in img.enumerate_pixels() {
        let min_c = p[0].min(p[1]).min(p[2]);
        if min_c >= min_rgb {
            out.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    out
}

fn read_damage_pct_raw(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_crop: bool,
) -> (Option<u8>, String) {
    let r = roi.damage_pct;
    if r.2 == 0 || r.3 == 0 {
        return (None, String::new());
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x = r.0.clamp(0, (iw - 1).max(0)) as u32;
    let y = r.1.clamp(0, (ih - 1).max(0)) as u32;
    let w = (r.2 as i32).min(iw - x as i32).max(1) as u32;
    let h = (r.3 as i32).min(ih - y as i32).max(1) as u32;
    let raw_sub = image::imageops::crop_imm(img, x, y, w, h).to_image();
    let crop = isolate_white_digits_pct(&raw_sub, 200);
    if save_crop {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = raw_sub.save(dir.join("damage_pct.png"));
        let _ = crop.save(dir.join("damage_pct_iso.png"));
    }
    if !ocr.fonts.contains_key(&roi.damage_pct_font) {
        if save_crop {
            tracing::warn!(
                "damage_pct: font '{}' not populated in assets/ocr_symbols/{}; enable OCR toggle to dump glyphs to Logs/ocr_debug/",
                roi.damage_pct_font,
                roi.damage_pct_font
            );
        }
        return (None, String::new());
    }
    let Ok(res) = ocr.recognize(&crop, &roi.damage_pct_font) else {
        return (None, String::new());
    };
    let raw = res.text.trim().to_string();
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return (None, raw);
    }
    let pct = digits.parse::<u16>().ok().map(|v| v.min(100) as u8);
    (pct, raw)
}

fn read_damage_pct(img: &Image, ocr: &SymbolOcr, roi: &AttackRoiConfig) -> Option<u8> {
    read_damage_pct_raw(img, ocr, roi, false).0
}

fn battle_star_lit(analyzer: &ColorAnalyzer, img: &Image, p: crate::screen::PixelPoint) -> bool {
    if !p.is_calibrated() {
        return false;
    }
    let (w, h) = img.dimensions();
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let px = p.x as i32 + dx;
            let py = p.y as i32 + dy;
            if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                continue;
            }
            let (ux, uy) = (px as u32, py as u32);
            if analyzer.color_at(img, ux, uy, p.color, 45) {
                return true;
            }
            let pix = img.get_pixel(ux, uy);
            if pix[0] >= 205 && pix[1] >= 205 && pix[2] >= 205 {
                return true;
            }
        }
    }
    false
}

fn detect_battle_stars(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> u8 {
    let mut stars = 0u8;
    for (idx, &p) in roi.battle_stars.iter().enumerate() {
        if battle_star_lit(analyzer, img, p) {
            stars = (idx + 1) as u8;
        }
    }
    stars
}

fn reconcile_battle_outcome(
    last_stars: &mut u8,
    last_pct: Option<u8>,
    rh: Option<&ReturnHomeReportLoot>,
    screen_won: Option<bool>,
) -> Option<bool> {
    if let Some(rh_stars) = rh.and_then(|r| r.stars) {
        *last_stars = (*last_stars).max(rh_stars);
    }
    if last_pct == Some(100) {
        *last_stars = 3;
    } else if last_pct.is_some_and(|p| p >= 50) {
        *last_stars = (*last_stars).max(1);
    }

    let rh_won = rh.and_then(|r| {
        if r.bonus.ok || r.stars.unwrap_or(0) >= 1 {
            Some(true)
        } else {
            r.won
        }
    });

    let final_won = if *last_stars >= 1 {
        Some(true)
    } else {
        rh_won.or(screen_won).or(Some(false))
    };

    if final_won == Some(true) && *last_stars == 0 {
        *last_stars = 1;
    }
    final_won
}

fn own_has_dark_storage(analyzer: &ColorAnalyzer, img: &Image) -> bool {
    crate::village::report::VillageConfig::default()
        .has_dark
        .map(|p| p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 25))
        .unwrap_or(true)
}

fn own_storage_is_full_with_dark(
    analyzer: &ColorAnalyzer,
    img: &Image,
    roi: &AttackRoiConfig,
    known_has_dark: Option<bool>,
) -> (bool, bool) {
    let has_dark = known_has_dark.unwrap_or_else(|| own_has_dark_storage(analyzer, img));
    let mut calibrated = 0usize;
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        if idx == 2 && !has_dark {
            continue;
        }
        if !p.is_calibrated() {
            continue;
        }
        calibrated += 1;
        if !analyzer.color_at(img, p.x, p.y, p.color, 20) {
            return (false, has_dark);
        }
    }
    (calibrated > 0, has_dark)
}

fn own_storage_is_full(analyzer: &ColorAnalyzer, img: &Image, roi: &AttackRoiConfig) -> bool {
    own_storage_is_full_with_dark(analyzer, img, roi, None).0
}

fn format_own_storage_debug(
    analyzer: &ColorAnalyzer,
    img: &Image,
    roi: &AttackRoiConfig,
    has_dark: bool,
    cached_has_dark: Option<bool>,
) -> String {
    let labels = ["G", "E", "D"];
    let mut parts = Vec::with_capacity(3);
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        let hit = p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 20);
        let hex = analyzer
            .pixel_color(img, p.x, p.y)
            .map(|c| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "OOB".to_string());
        parts.push(format!("{}{}={}", labels[idx], if hit { "+" } else { "" }, hex));
    }
    let src = if cached_has_dark.is_some() { "main" } else { "battle" };
    format!("{} has_dark={}({})", parts.join(" "), has_dark, src)
}

/// Inspect battle EBO sensors (damage %, stars, own storage full) for Vision Tester.
pub fn inspect_battle_ebo(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> BattleEboSnapshot {
    let analyzer = ColorAnalyzer::new();
    let (damage_pct, damage_raw) = read_damage_pct_raw(img, ocr, roi, save_debug);

    let mut star_hits = [false; 3];
    let mut stars = 0u8;
    for (idx, &p) in roi.battle_stars.iter().enumerate() {
        if battle_star_lit(&analyzer, img, p) {
            star_hits[idx] = true;
            stars = (idx + 1) as u8;
        }
    }

    let has_dark = own_has_dark_storage(&analyzer, img);
    let labels = ["G", "E", "D"];
    let mut storage_hits = [false; 3];
    let mut debug_parts = Vec::new();
    for (idx, p) in roi.own_storage_full.iter().enumerate() {
        let hit = p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, 20);
        storage_hits[idx] = hit;
        let hex = analyzer
            .pixel_color(img, p.x, p.y)
            .map(|c| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "OOB".to_string());
        debug_parts.push(format!("{}{}={}", labels[idx], if hit { "+" } else { "" }, hex));
    }
    let storage_full = own_storage_is_full(&analyzer, img, roi);
    let storage_debug = format!("{} has_dark={}", debug_parts.join(" "), has_dark);

    if save_debug {
        let mut ov = img.clone();
        let r = roi.damage_pct;
        if r.2 > 0 && r.3 > 0 {
            draw_rect(&mut ov, r.0, r.1, r.2, r.3, (0, 255, 255, 255), 2);
        }
        for (idx, p) in roi.battle_stars.iter().enumerate() {
            if p.is_calibrated() {
                let c = if star_hits[idx] { (0, 255, 0, 255) } else { (255, 60, 60, 255) };
                draw_rect(&mut ov, p.x as i32 - 3, p.y as i32 - 3, 7, 7, c, 2);
            }
        }
        for (idx, p) in roi.own_storage_full.iter().enumerate() {
            if p.is_calibrated() {
                let c = if storage_hits[idx] { (0, 255, 0, 255) } else { (255, 165, 0, 255) };
                draw_rect(&mut ov, p.x as i32 - 3, p.y as i32 - 3, 7, 7, c, 2);
            }
        }
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ov.save(dir.join("ebo_overlay.png"));
    }

    BattleEboSnapshot {
        damage_pct,
        damage_raw,
        stars,
        star_hits,
        storage_hits,
        storage_full,
        storage_debug,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BattleMonitorOutcome {
    pub remaining_loot: LootInfo,
    pub gain_loot: LootInfo,
    pub bonus_loot: LootInfo,
    pub stars: u8,
    pub destruction_pct: Option<u8>,
    pub won: Option<bool>,
    pub end_reason: String,
}

fn problem_requires_reconnect_wait(kind: ProblemKind) -> bool {
    matches!(
        kind,
        ProblemKind::ConnectionLost
            | ProblemKind::AnotherDevice
            | ProblemKind::AnyoneThere
            | ProblemKind::OutOfSync
    )
}

/// Shared battle monitoring loop (default without SmartFarm spells, e.g. for CSV).
pub(crate) async fn monitor_battle_until_end(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    dropped_hero_taps: &[(String, i32, i32)],
    started: Instant,
) -> Result<BattleMonitorOutcome> {
    let heroes: Vec<DroppedHero> = dropped_hero_taps
        .iter()
        .map(|(name, x, y)| DroppedHero {
            name: name.clone(),
            tap_x: *x,
            tap_y: *y,
            dropped_at: started,
            activated: false,
        })
        .collect();
    monitor_battle_with_spells(bot, bar, target_loot, heroes, started, started, None).await
}

/// Shared battle monitoring loop with optional SmartFarm mid-battle spell deployment.
pub(crate) async fn monitor_battle_with_spells(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
    mut dropped_heroes: Vec<DroppedHero>,
    started: Instant,
    deploy_started: Instant,
    mut spell_ctx: Option<SpellBattleContext>,
) -> Result<BattleMonitorOutcome> {
    let analyzer = ColorAnalyzer::new();
    let max_battle = Duration::from_secs(bot.attack_roi.max_battle_secs);
    let mut ebo = bot.config.attack.end_battle.clone();
    if ebo.stop_when_storage_full
        && crate::clan_games::is_cg_runtime_active(bot)
        && bot.cg_active_mv_challenge
    {
        ebo.stop_when_storage_full = false;
        tracing::info!(
            "Battle EBO: Clan Games MV challenge active -> ignoring stop_when_storage_full"
        );
    }
    let stall_initial_secs = match (ebo.stop_on_no_loot_change, ebo.stop_on_pct_no_change) {
        (true, true) => Some(ebo.no_loot_change_secs.max(3).max(ebo.pct_no_change_secs.max(3))),
        (true, false) => Some(ebo.no_loot_change_secs.max(3)),
        (false, true) => Some(ebo.pct_no_change_secs.max(3)),
        (false, false) => None,
    };
    let extend_deadline = |cur: Option<Instant>, now: Instant, wait_secs: u64| -> Instant {
        let cand = now + Duration::from_secs(wait_secs.max(3));
        cur.map_or(cand, |d| d.max(cand))
    };
    let mut last_loot: Option<(u64, u64, u64)> = None;
    let mut last_loot_change = Instant::now();
    let mut zero_loot_ticks: u8 = 0;
    let mut last_pct: Option<u8> = None;
    let mut exit_deadline: Option<Instant> =
        stall_initial_secs.map(|s| Instant::now() + Duration::from_secs(s));
    let mut last_stars: u8 = 0;
    let mut speedup_tapped = false;
    let won: Option<bool>;
    let end_reason: String;
    let mut final_loot = *target_loot;
    let mut gain_loot = LootInfo::default();
    let mut bonus_loot = LootInfo::default();
    let mut event_rescan_at: Option<Instant> =
        take_recent_battle_card_dismissal(Duration::from_secs(45))
            .map(|ts| ts + Duration::from_millis(7500));
    if event_rescan_at.is_some() {
        tracing::info!(
            "Battle monitor: BattleCardChoice closed during deploy, scheduling event troop scan in 7.5s..."
        );
    }
    let mut hero_sync_at: Option<Instant> =
        event_rescan_at.map(|_| Instant::now() + Duration::from_millis(1200));

    loop {
        check_control().await?;
        let elapsed = started.elapsed();

        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen_in_context(&analyzer, &img, &bot.screen_cfg, ScreenContext::Attack);

        match step {
            ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose => {
                tracing::info!("Battle finished ({:?} detected)", step);
                let is_victory_screen = step == ScreenStep::ReturnHome;
                let any_rh_roi = bot.attack_roi.gain_gold.2 > 0
                    || bot.attack_roi.gain_elixir.2 > 0
                    || bot.attack_roi.win_bonus_gold.2 > 0
                    || bot.attack_roi.win_bonus_elixir.2 > 0;
                let mut rh_opt: Option<ReturnHomeReportLoot> = None;
                if any_rh_roi || is_victory_screen {
                    tracing::info!("ReturnHome detected ({:?}), waiting 6s to read loot...", step);
                    sleep_control(Duration::from_secs(6)).await?;
                    let settled = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await.unwrap_or(img);
                    let dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    let rh = read_return_home_loot(&settled, &ocr, &bot.attack_roi, is_victory_screen, dbg);
                    tracing::info!(
                        "ReturnHome OCR: gain={}/{}/{} bonus={}/{}/{} stars={:?} won={:?}",
                        rh.gain.gold, rh.gain.elixir, rh.gain.dark,
                        rh.bonus.gold, rh.bonus.elixir, rh.bonus.dark,
                        rh.stars, rh.won
                    );
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    rh_opt = Some(rh);
                    drop(ocr);
                    bot.save_pending_attack_screenshot(&settled);
                } else {
                    bot.save_pending_attack_screenshot(&img);
                }
                won = reconcile_battle_outcome(&mut last_stars, last_pct, rh_opt.as_ref(), Some(is_victory_screen));
                end_reason = if won == Some(true) { "Victory".to_string() } else { "Defeat".to_string() };
                dismiss_screen_step(&*bot.emulator, step, &bot.screen_cfg).await?;
                break;
            }
            ScreenStep::MainScreen => {
                tracing::info!("Returned to MainScreen");
                won = if last_stars >= 1 || last_pct.is_some_and(|p| p >= 50) {
                    reconcile_battle_outcome(&mut last_stars, last_pct, None, Some(true))
                } else {
                    None
                };
                end_reason = "MainScreen".to_string();
                break;
            }
            ScreenStep::BattleCardChoice => {
                let is_victory_card =
                    is_battle_card_victory_variant(&analyzer, &img, &bot.screen_cfg);
                if dismiss_battle_card_from_image(bot, &img).await? {
                    let _ = take_recent_battle_card_dismissal(Duration::from_secs(45));
                    if is_victory_card {
                        event_rescan_at = None;
                        tracing::info!(
                            "Battle monitor: BattleCardChoice (victory) done, waiting for battle end..."
                        );
                    } else {
                        event_rescan_at = Some(Instant::now() + Duration::from_millis(7500));
                        hero_sync_at = Some(Instant::now() + Duration::from_millis(1200));
                        tracing::info!(
                            "Battle monitor: BattleCardChoice closed, scheduling event troop scan in 7.5s (non-blocking)..."
                        );
                    }
                    let now = Instant::now();
                    last_loot_change = now;
                    if let Some(s) = stall_initial_secs {
                        exit_deadline = Some(extend_deadline(exit_deadline, now, s));
                    }
                    continue;
                }
            }
            ScreenStep::AttackPage => {
                if let Some(due_sync) = hero_sync_at {
                    let any_hero_due = dropped_heroes.iter().any(|h| {
                        let d = Duration::from_secs(
                            bot.config.attack.hero_delays.delay_for(&h.name, bot.config.attack.hero_ability_delay_secs),
                        );
                        !h.activated && h.dropped_at.elapsed() >= d
                    });
                    if Instant::now() >= due_sync || any_hero_due {
                        hero_sync_at = None;
                        sync_hero_positions(&img, bar, &bot.attack_roi, &bot.attack_assets);
                        for dh in dropped_heroes.iter_mut() {
                            if let Some(slot) = bar
                                .slots
                                .iter()
                                .find(|s| s.kind == UnitKind::Hero && s.name.eq_ignore_ascii_case(&dh.name))
                            {
                                dh.tap_x = slot.tap_x;
                                dh.tap_y = slot.tap_y;
                            }
                        }
                    }
                }
                activate_due_hero_abilities(bot, &mut dropped_heroes, "Battle").await;
                crate::helpers::pixels::maybe_tap_battle_speedup(
                    &*bot.emulator,
                    &img,
                    deploy_started.elapsed(),
                    &mut speedup_tapped,
                    "MV",
                )
                .await;

                if let Some(due) = event_rescan_at {
                    if Instant::now() >= due {
                        event_rescan_at = None;
                        tracing::info!("Battle monitor: 7.5s elapsed, rescanning attack bar for event grant...");
                        let deployed_evt = scan_and_deploy_event_grants(
                            bot,
                            bar,
                            &img,
                            spell_ctx.as_ref(),
                            &mut dropped_heroes,
                        )
                        .await?;
                        if deployed_evt > 0 {
                            tracing::info!(
                                "Battle monitor: {} unit event bonus ter-deploy, reset timer EBO.",
                                deployed_evt
                            );
                            let now = Instant::now();
                            last_loot_change = now;
                            if let Some(s) = stall_initial_secs {
                                exit_deadline = Some(extend_deadline(exit_deadline, now, s));
                            }
                        }
                    }
                }

                let (rem_units, cur_loot, cur_pct) = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
            crate::attack::bar::refresh_remaining_bar_with_troop_rescan(&img, bar, &ocr, &bot.attack_roi, true);
                    let loot_now = read_enemy_loot(&img, &ocr, &bot.attack_roi, false);
                    let pct_now = read_damage_pct(&img, &ocr, &bot.attack_roi);
                    (bar.total_remaining(), loot_now, pct_now)
                };
                let stars = detect_battle_stars(&analyzer, &img, &bot.attack_roi);
                last_stars = last_stars.max(stars);
                let cur_tuple = (cur_loot.gold, cur_loot.elixir, cur_loot.dark);

                if cur_tuple == (0, 0, 0) {
                    zero_loot_ticks = zero_loot_ticks.saturating_add(1);
                } else {
                    zero_loot_ticks = 0;
                }
                if cur_loot.ok || zero_loot_ticks >= 2 || cur_pct == Some(100) {
                    final_loot = cur_loot;
                }

                let mut loot_changed = false;
                match last_loot {
                    Some(prev) if prev == cur_tuple => {}
                    Some(_) => {
                        last_loot = Some(cur_tuple);
                        last_loot_change = Instant::now();
                        loot_changed = true;
                    }
                    None => {
                        last_loot = Some(cur_tuple);
                        last_loot_change = Instant::now();
                    }
                }

                let mut pct_changed = false;
                if let Some(p) = cur_pct {
                    match last_pct {
                        Some(prev) if prev == p => {}
                        Some(_) => {
                            last_pct = Some(p);
                            pct_changed = true;
                        }
                        None => {
                            last_pct = Some(p);
                        }
                    }
                }

                let now = Instant::now();
                if ebo.stop_on_no_loot_change && loot_changed {
                    exit_deadline = Some(extend_deadline(exit_deadline, now, ebo.no_loot_change_secs));
                }
                if ebo.stop_on_pct_no_change && pct_changed {
                    exit_deadline = Some(extend_deadline(exit_deadline, now, ebo.pct_no_change_secs));
                }

                let exit_str = match exit_deadline {
                    Some(deadline) => format!(
                        "Exit in {}s",
                        deadline.saturating_duration_since(now).as_secs()
                    ),
                    None => format!(
                        "Exit in {}s",
                        max_battle.as_secs().saturating_sub(elapsed.as_secs())
                    ),
                };
                let (storage_full_now, used_has_dark) = if ebo.stop_when_storage_full {
                    own_storage_is_full_with_dark(
                        &analyzer,
                        &img,
                        &bot.attack_roi,
                        bot.has_dark_storage,
                    )
                } else {
                    (false, false)
                };
                let pct_str = cur_pct
                    .map(|p| format!("{}%", p))
                    .unwrap_or_else(|| "-".to_string());
                let full_str = if ebo.stop_when_storage_full {
                    format!(" [FULL={}]", storage_full_now)
                } else {
                    String::new()
                };
                tracing::info!(
                    "EBO ({}): [G] {} [E] {} [DE] {} [%] {} [★] {} (unit={}){}",
                    exit_str,
                    cur_loot.gold,
                    cur_loot.elixir,
                    cur_loot.dark,
                    pct_str,
                    stars,
                    rem_units,
                    full_str
                );
                if loot_changed || pct_changed {
                    let what = match (loot_changed, pct_changed) {
                        (true, true) => "Loot & Damage%",
                        (true, false) => "Loot",
                        (false, true) => "Damage%",
                        _ => "",
                    };
                    tracing::info!("{} change detected, waiting...", what);
                }

                if ebo.stop_when_loot_zero && zero_loot_ticks >= 2 {
                    tracing::info!("Battle EBO: remaining enemy loot 0/0/0 -> End Battle");
                    end_reason = "Loot0".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                    break;
                }
                if ebo.stop_on_one_star && stars >= 1 {
                    tracing::info!("Battle EBO: 1 Star reached -> End Battle");
                    end_reason = "1Star".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), Some(true));
                    break;
                }
                if ebo.stop_on_two_stars && stars >= 2 {
                    tracing::info!("Battle EBO: 2 Stars reached -> End Battle");
                    end_reason = "2Stars".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), Some(true));
                    break;
                }
                if let Some(p) = cur_pct {
                    if ebo.stop_on_pct_above && p >= ebo.pct_above_min {
                        tracing::info!(
                            "Battle EBO: destruction {}% >= {}% -> End Battle",
                            p,
                            ebo.pct_above_min
                        );
                        end_reason = format!("Pct>={}", p);
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                        gain_loot = rh.gain;
                        bonus_loot = rh.bonus;
                        won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                        break;
                    }

                }
                if storage_full_now {
                    let dbg = format_own_storage_debug(
                        &analyzer,
                        &img,
                        &bot.attack_roi,
                        used_has_dark,
                        bot.has_dark_storage,
                    );
                    tracing::info!("Battle EBO: storage full -> End Battle ({})", dbg);
                    end_reason = "Full".to_string();
                    let rh = end_battle_and_return_home_with_report(bot).await?;
                    gain_loot = rh.gain;
                    bonus_loot = rh.bonus;
                    won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                    break;
                }
                if let Some(ref mut sctx) = spell_ctx {
                    let _ = step_mid_battle_spells(
                        bot,
                        bar,
                        &img,
                        sctx,
                        deploy_started.elapsed(),
                        last_stars,
                        cur_pct,
                        last_loot_change.elapsed(),
                    )
                    .await;
                }

                if let Some(deadline) = exit_deadline {
                    if event_rescan_at.is_none() && now >= deadline {
                        end_reason = match (ebo.stop_on_no_loot_change, ebo.stop_on_pct_no_change) {
                            (true, true) => {
                                tracing::info!(
                                    "Battle EBO: no loot/destruction {}% change (left {}/{}/{}) -> End Battle",
                                    pct_str,
                                    cur_loot.gold,
                                    cur_loot.elixir,
                                    cur_loot.dark
                                );
                                format!(
                                    "NoChg{}s",
                                    ebo.no_loot_change_secs.max(ebo.pct_no_change_secs)
                                )
                            }
                            (true, false) => {
                                tracing::info!(
                                    "Battle EBO: loot unchanged for {}s (left {}/{}/{}) -> End Battle",
                                    ebo.no_loot_change_secs,
                                    cur_loot.gold,
                                    cur_loot.elixir,
                                    cur_loot.dark
                                );
                                format!("NoChg{}s", ebo.no_loot_change_secs)
                            }
                            (false, true) => {
                                tracing::info!(
                                    "Battle EBO: destruction {}% unchanged for {}s -> End Battle",
                                    pct_str,
                                    ebo.pct_no_change_secs
                                );
                                format!("PctStall{}s", ebo.pct_no_change_secs)
                            }
                            (false, false) => unreachable!(),
                        };
                        let rh = end_battle_and_return_home_with_report(bot).await?;
                        gain_loot = rh.gain;
                        bonus_loot = rh.bonus;
                        won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
                        break;
                    }
                }
            }
            ScreenStep::Problem => {
                let cls = classify_problem_kind(&img, &bot.screen_cfg);
                tracing::warn!(
                    "Battle monitor: Problem popup ({:?}, tmpl={:?}, conf={:.2})",
                    cls.kind,
                    cls.matched_template,
                    cls.confidence
                );
                let acted = dismiss_screen_step_with_image(
                    &*bot.emulator,
                    ScreenStep::Problem,
                    Some(&img),
                    &bot.screen_cfg,
                )
                .await?;
                if acted && problem_requires_reconnect_wait(cls.kind) {
                    won = if last_stars >= 1 || last_pct.is_some_and(|p| p >= 50) {
                        reconcile_battle_outcome(&mut last_stars, last_pct, None, Some(true))
                    } else {
                        None
                    };
                    end_reason = "Problem".to_string();
                    tracing::warn!(
                        "Battle monitor: waiting for MainScreen after {:?} reconnect...",
                        cls.kind
                    );
                    let _ = wait_main_screen_kind(
                        &*bot.emulator,
                        &mut *bot.capture,
                        &bot.screenshot_path,
                        &bot.screen_cfg,
                        Duration::from_secs(120),
                    )
                    .await?;
                    break;
                }
                continue;
            }
            other => {
                tracing::debug!("Battle monitor: screen={:?}", other);
            }
        }

        if elapsed >= max_battle {
            tracing::warn!("Battle timeout {}s; returning to village", max_battle.as_secs());
            end_reason = "Timeout".to_string();
            let rh = end_battle_and_return_home_with_report(bot).await?;
            gain_loot = rh.gain;
            bonus_loot = rh.bonus;
            won = reconcile_battle_outcome(&mut last_stars, last_pct, Some(&rh), None);
            break;
        }

        let loop_sleep = if spell_ctx.is_some() && has_mid_battle_spell(bar) {
            Duration::from_millis(1000)
        } else {
            Duration::from_secs(2)
        };
        sleep_control(loop_sleep).await?;
    }

    if last_stars == 3 || last_pct == Some(100) {
        final_loot = LootInfo { gold: 0, elixir: 0, dark: 0, ok: true };
    }

    Ok(BattleMonitorOutcome {
        remaining_loot: final_loot,
        gain_loot,
        bonus_loot,
        stars: last_stars,
        destruction_pct: last_pct,
        won,
        end_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_outcome_overrides_stale_zero_stars_when_rh_or_pct_wins() {
        let rh_win = ReturnHomeReportLoot {
            gain: LootInfo { gold: 1_962_000, elixir: 1_713_000, dark: 20_339, ok: true },
            bonus: LootInfo { gold: 300_000, elixir: 300_000, dark: 0, ok: true },
            won: Some(true),
            stars: Some(2),
        };
        let mut stars = 0u8;
        let won = reconcile_battle_outcome(&mut stars, Some(75), Some(&rh_win), None);
        assert_eq!(won, Some(true));
        assert_eq!(stars, 2);

        // Even if ReturnHome wasn't read, 68% destruction is at least 1 star & WIN
        let mut stars_pct = 0u8;
        let won_pct = reconcile_battle_outcome(&mut stars_pct, Some(68), None, None);
        assert_eq!(won_pct, Some(true));
        assert_eq!(stars_pct, 1);

        // 100% destruction is always 3 stars & WIN
        let mut stars_100 = 1u8;
        let won_100 = reconcile_battle_outcome(&mut stars_100, Some(100), None, None);
        assert_eq!(won_100, Some(true));
        assert_eq!(stars_100, 3);
    }

    #[test]
    fn problem_requires_reconnect_wait_matches_reload_kinds() {
        assert!(problem_requires_reconnect_wait(ProblemKind::ConnectionLost));
        assert!(problem_requires_reconnect_wait(ProblemKind::AnotherDevice));
        assert!(problem_requires_reconnect_wait(ProblemKind::AnyoneThere));
        assert!(problem_requires_reconnect_wait(ProblemKind::OutOfSync));
        assert!(!problem_requires_reconnect_wait(ProblemKind::RateReview));
        assert!(!problem_requires_reconnect_wait(ProblemKind::Dismissible));
        assert!(!problem_requires_reconnect_wait(ProblemKind::Unknown));
    }
}
