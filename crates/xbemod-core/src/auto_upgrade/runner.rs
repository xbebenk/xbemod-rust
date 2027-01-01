//! Runner utama auto-upgrade: state machine ported from MyBot SearchUpgrade.

use crate::auto_upgrade::actions::{
    check_builder_potion, check_lab_potion, close_builder_menu, do_drawer_upgrade, do_upgrade,
    find_th_in_upgrade_progress, is_least_upgrade_time_over_one_day,
    is_second_goblin_hat, open_main_builder, refresh_village_report, switch_builder_tab,
};
use crate::auto_upgrade::apprentice::{check_builder_apprentice, check_lab_assistant};
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate, UpgradeCategory, UpgradeScore, UpgradeTab,
};
use crate::auto_upgrade::scoring::{
    can_use_builder, check_lab_or_pet_resource, check_ores_for_upgrade,
    check_resource_for_upgrade, score_blacksmith_candidates, score_lab_candidates,
    score_pet_candidates, LOW_COST_MAX_COST,
};
use crate::auto_upgrade::vision::{
    find_upgrade_rows_with_mode, has_active_top_progress_bar, read_drawer_ores, read_drawer_resources,
    scan_drawer_tab_rows_with_anchors, scan_drawer_tab_rows_with_config,
};
use crate::bot::Bot;
use crate::helpers::pixels::grab_screen;

use crate::village::view::converge_view;
use anyhow::Result;
use std::time::Duration;

/// Cek apakah nama kandidat adalah Town Hall.
#[inline]
fn is_town_hall(name: &str) -> bool {
    name.contains("Town")
}

/// Main entry: jalankan auto-upgrade loop.
pub async fn run_auto_upgrade(bot: &mut Bot) -> Result<()> {
    let config = bot.auto_upgrade_config.clone();
    if !config.enabled {
        tracing::info!("Auto-upgrade disabled, skip");
        return Ok(());
    }
    crate::control::check_control_or(&bot.control).await?;

    tracing::info!("=== Auto-Upgrade START ===");
    tracing::info!(
        "Auto-Upgrade config: th={} stay_th={} rush={} heroes=[K:{} Q:{} W:{} C:{}] walls={}(max {}) lab={}(prio {}, any={}) smith={}(prio {}, eq={}, any={}) pets={}(prio {}, asgn={}, any={})",
        config.town_hall_level,
        config.stay_at_th_level,
        config.chk_rush_th,
        config.heroes.king,
        config.heroes.queen,
        config.heroes.warden,
        config.heroes.champion,
        config.walls.enabled,
        config.walls.max_level,
        config.lab.enabled,
        config.lab.priority.len(),
        config.lab.upgrade_any,
        config.blacksmith.enabled,
        config.blacksmith.priority.len(),
        config.blacksmith.prioritize_equipped,
        config.blacksmith.upgrade_any,
        config.pet_house.enabled,
        config.pet_house.priority.len(),
        config.pet_house.prioritize_assigned,
        config.pet_house.upgrade_any,
    );
    if config.hero_priority
        && !config.heroes.king
        && !config.heroes.queen
        && !config.heroes.warden
        && !config.heroes.champion
    {
        tracing::info!("All hero toggles (K/Q/W/C) disabled; heroes will be skipped during scan");
    }

    // Reset session
    {
        let mut session = bot.auto_upgrade_session.borrow_mut();
        session.gear_up_done = false;
        session.found_new_upgrade = false;
    }

    // 1. Goblin Builder & Goblin Lab check (main screen)
    let (goblin_builder_main, goblin_lab_main) = {
        let screen = bot.capture.capture(None).await?;
        let gb = crate::auto_upgrade::actions::is_goblin_builder_in_main(
            &screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        );
        let gl = crate::auto_upgrade::actions::is_goblin_lab_in_main(
            &screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        );
        if let Some(c) = gb {
            tracing::info!("Goblin Builder detected on MainScreen (conf={:.2})", c);
        }
        if let Some(c) = gl {
            tracing::info!("Goblin Lab detected on MainScreen (conf={:.2})", c);
        }
        (gb.is_some(), gl.is_some())
    };

    // 2. Refresh village report
    let report = refresh_village_report(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        bot.auto_upgrade_ocr.borrow_mut(),
        &bot.screen_cfg,
    )
    .await?;
    bot.record_village_report(report.clone());
    let (mut gold, mut elixir, mut dark) = (report.gold, report.elixir, report.dark);
    let (mut free_builders, _total_builders) = (report.free_builders, report.total_builders);
    if goblin_builder_main && free_builders <= 1 {
        tracing::info!(
            "Goblin Builder active on MainScreen with free_builders={} -> treating effective free_builders=0",
            free_builders
        );
        free_builders = 0;
    }
    let has_dark_hint = Some(report.dark > 0 || config.town_hall_level >= 7);
    tracing::info!(
        "Village report: G{} E{} D{} builders {}/{}",
        gold,
        elixir,
        dark,
        free_builders,
        _total_builders
    );

    let want_lab = (config.lab.enabled || config.use_lab_potion) && (config.town_hall_level == 0 || config.town_hall_level >= 3);
    let want_blacksmith =
        config.blacksmith.enabled && (config.town_hall_level == 0 || config.town_hall_level >= 8);
    let want_pets =
        config.pet_house.enabled && (config.town_hall_level == 0 || config.town_hall_level >= 14);

    // 3. Open builder menu
    if !open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?
    {
        tracing::warn!("Failed to open builder menu, aborting auto-upgrade");
        return Ok(());
    }

    // 4. Wall Reserve Check
    let mut low_cost_mode = false;
    let mut skip_1st = false;
    if config.use_wall_reserve_builder && free_builders == 1 && config.upgrade_wall_save_builder {
        let screen = bot.capture.capture(None).await?;
        let over_one_day = is_least_upgrade_time_over_one_day(
            &screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        )
        .await;
        if over_one_day {
            low_cost_mode = true;
            skip_1st = true;
            tracing::info!("Low cost mode activated (wall reserve)");
        }
    }

    // 5. Check builder apprentice
    check_builder_apprentice(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_assets,
        &bot.auto_upgrade_roi,
        &config,
    )
    .await?;

    // Pastikan BuilderMenu tetap terbuka setelah check_builder_apprentice (click_away bisa menutup menu)
    if !open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?
    {
        tracing::warn!("BuilderMenu closed after check_builder_apprentice and failed to reopen, aborting");
        return Ok(());
    }

    // 6. Goblin Builder check in BuilderMenu when free == 1
    if free_builders == 1 {
        let screen = bot.capture.capture(None).await?;
        if let Some(conf) = crate::auto_upgrade::actions::is_goblin_builder_in_menu(
            &screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        ) {
            tracing::info!(
                "Goblin Builder detected in BuilderMenu (conf={:.2}) with free_builders=1 -> treating effective free_builders=0",
                conf
            );
            free_builders = 0;
        } else if is_second_goblin_hat(&screen, &bot.auto_upgrade_roi).await {
            tracing::info!("2nd Goblin Builder hat detected with free_builders=1 -> treating effective free_builders=0");
            free_builders = 0;
        }
    }

    // 7. Check builder potion if free == 0 (sekalian intip Research Potion bila aktif), lalu refresh report hanya jika potion aktif
    let mut lab_potion_seen: Option<bool> = None;
    if free_builders == 0 {
        let (potion_used, seen_lab_potion) = check_builder_potion(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            &config,
            &bot.screen_cfg,
        )
        .await?;
        lab_potion_seen = seen_lab_potion;
        if potion_used {
            close_builder_menu(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.auto_upgrade_roi,
                &bot.screen_cfg,
            )
            .await?;
            crate::control::sleep_control(Duration::from_millis(400)).await?;
            let refreshed = refresh_village_report(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                bot.auto_upgrade_ocr.borrow_mut(),
                &bot.screen_cfg,
            )
            .await?;
            bot.record_village_report(refreshed.clone());
            gold = refreshed.gold;
            elixir = refreshed.elixir;
            dark = refreshed.dark;
            free_builders = if goblin_builder_main && refreshed.free_builders <= 1 {
                0
            } else {
                refreshed.free_builders
            };
            tracing::info!(
                "Post-potion village report: G{} E{} D{} builders {}/{}",
                gold,
                elixir,
                dark,
                free_builders,
                refreshed.total_builders
            );
        }
    }

    // 8. Tab 1: Buildings & Heroes (hanya jika builder bebas mencukupi)
    if can_use_builder(free_builders as i32, &config) {
        if open_main_builder(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await?
            && switch_builder_tab(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.auto_upgrade_assets,
                &*bot.auto_upgrade_ocr.borrow(),
                &bot.auto_upgrade_roi,
                UpgradeTab::Buildings,
            )
            .await?
        {
            // 9. Check TH in upgrade progress
            {
                let screen = bot.capture.capture(None).await?;
                let th_upgrading = find_th_in_upgrade_progress(
                    &screen,
                    &mut *bot.auto_upgrade_ocr.borrow_mut(),
                    &bot.auto_upgrade_roi,
                    config.town_hall_level,
                )
                .await;
                if th_upgrading && config.town_hall_level < 12 {
                    low_cost_mode = false;
                    skip_1st = false;
                    tracing::info!("TH upgrading, reset low_cost_mode");
                }
            }

            // 10. Scroll Loop (1..=15)
            let mut same_cost = 0u32;
            let mut last_bottom: Option<(ResourceType, u64)> = None;

            'scroll: for scroll_idx in 1..=15 {
                crate::control::check_control_or(&bot.control).await?;

                tracing::info!("--- [Buildings] Scroll iteration {}/15 ---", scroll_idx);

                if scroll_idx == 1 && skip_1st {
                    tracing::info!("Skip 1st scroll (drag up)");
                    let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
                    let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 500).await;
                    crate::control::sleep_control(Duration::from_millis(1000)).await?;
                }

                let (candidates, bottom_cost) = find_upgrade_rows_with_mode(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &mut *bot.auto_upgrade_ocr.borrow_mut(),
                    &mut *bot.auto_upgrade_session.borrow_mut(),
                    &config,
                    gold,
                    elixir,
                    dark,
                    low_cost_mode,
                )
                .await?;

                if let Some((res, cost)) = bottom_cost {
                    if let Some((last_res, last_c)) = last_bottom {
                        if res == last_res && cost == last_c {
                            same_cost += 1;
                            tracing::info!("SameCost detected: {} (count={})", cost, same_cost);
                            if same_cost > 1 {
                                tracing::info!("SameCost > 1, exit scroll loop");
                                break;
                            }
                        } else {
                            same_cost = 0;
                        }
                    }
                    last_bottom = Some((res, cost));
                }

                tracing::info!("Kandidat valid [Buildings]: {}", candidates.len());

                for candidate in candidates {
                    crate::control::check_control_or(&bot.control).await?;

                    if candidate.name == "Wall" {
                        tracing::debug!("Skipping Wall in regular auto_upgrade (handled by run_wall_upgrade)");
                        continue;
                    }

                    if is_town_hall(&candidate.name)
                        && bot.auto_upgrade_session.borrow().found_new_upgrade
                    {
                        tracing::info!("Skip TownHall (found_new_upgrade=true)");
                        continue;
                    }

                    if low_cost_mode && candidate.cost > LOW_COST_MAX_COST {
                        tracing::info!(
                            "Skip {} (cost {} > 500k, low_cost_mode)",
                            candidate.name,
                            candidate.cost
                        );
                        continue;
                    }

                    if config.chk_rush_th && candidate.category == UpgradeCategory::Essential {
                        tracing::info!("Skip Essential (chk_rush_th)");
                        continue;
                    }

                    // Precheck resource realtime dari HUD kiri sebelum klik kandidat
                    refresh_drawer_resources_inplace(
                        bot,
                        has_dark_hint,
                        &mut gold,
                        &mut elixir,
                        &mut dark,
                    )
                    .await;

                    if !check_resource_for_upgrade(&candidate, gold, elixir, dark, &config) {
                        tracing::info!(
                            "Insufficient resources for {} (cost={}, G={} E={} D={})",
                            candidate.name,
                            candidate.cost,
                            gold,
                            elixir,
                            dark
                        );
                        continue;
                    }

                    tracing::info!(
                        "UPGRADE [Buildings]: {} (cost={}, score={:?}, cat={:?})",
                        candidate.name,
                        candidate.cost,
                        candidate.score,
                        candidate.category
                    );

                    let success = do_upgrade(
                        &*bot.emulator,
                        &mut *bot.capture,
                        &bot.screenshot_path,
                        &candidate,
                        &bot.auto_upgrade_assets,
                        &bot.auto_upgrade_roi,
                        &config,
                        bot.auto_upgrade_session.borrow_mut(),
                    )
                    .await?;

                    if success {
                        if !config.test_mode {
                            let cost_txt = format!(
                                "{} {:?}",
                                crate::notify::format_number(candidate.cost as u64),
                                candidate.resource
                            );
                            bot.notifier.notify_upgrade_started(
                                &format!("{:?}", candidate.category),
                                &candidate.name,
                                &cost_txt,
                            );
                            bot.record_upgrade_spent(candidate.resource, candidate.cost as u64);
                        }
                        apply_upgrade_cost(
                            candidate.resource,
                            candidate.cost,
                            &mut gold,
                            &mut elixir,
                            &mut dark,
                            &mut free_builders,
                        );
                        tracing::info!(
                            "Estimated remaining resources: G{} E{} D{}, free_builders={}",
                            gold,
                            elixir,
                            dark,
                            free_builders
                        );

                        if !can_use_builder(free_builders as i32, &config) {
                            tracing::info!("No builders left after upgrade, stopping [Buildings]");
                            break 'scroll;
                        }

                        crate::control::sleep_control(Duration::from_millis(500)).await?;
                        if !open_main_builder(
                            &*bot.emulator,
                            &mut *bot.capture,
                            &bot.screenshot_path,
                            &bot.auto_upgrade_roi,
                            &bot.screen_cfg,
                        )
                        .await?
                        {
                            tracing::warn!("Failed to reopen builder menu after upgrade, breaking");
                            break 'scroll;
                        }
                        same_cost = 0;
                        last_bottom = None;
                        continue 'scroll;
                    }

                    if config.test_mode {
                        tracing::info!(
                            "[TEST MODE] [Buildings] candidate selection done, stopping before upgrade."
                        );
                        break 'scroll;
                    }
                }

                if scroll_idx < 15 {
                    let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
                    let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
                    crate::control::sleep_control(Duration::from_millis(1000)).await?;
                }
            }
        }
    } else {
        tracing::info!(
            "Skip Tab [Buildings]: free_builders={} insufficient under reserve rule",
            free_builders
        );
    }

    // 10B. Tab 2: Laboratory (Army Upgrades)
    if want_lab {
        crate::control::check_control_or(&bot.control).await?;
        run_drawer_single_tab(
            bot,
            UpgradeTab::Laboratory,
            &config,
            has_dark_hint,
            lab_potion_seen,
            goblin_lab_main,
            &mut gold,
            &mut elixir,
            &mut dark,
        )
        .await?;
    }

    // 10C. Tab 3: Blacksmith (Hero Equipment)
    if want_blacksmith {
        crate::control::check_control_or(&bot.control).await?;
        run_drawer_blacksmith_tab(bot, &config).await?;
    }

    // 10D. Tab 4: Pet House (Hero Pets)
    if want_pets {
        crate::control::check_control_or(&bot.control).await?;
        run_drawer_single_tab(
            bot,
            UpgradeTab::PetHouse,
            &config,
            has_dark_hint,
            None,
            false,
            &mut gold,
            &mut elixir,
            &mut dark,
        )
        .await?;
    }

    // 11. Close & cleanup
    close_builder_menu(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?;

    // Final village report (beri jeda singkat setelah close_builder_menu agar HUD settle)
    crate::control::sleep_control(Duration::from_millis(300)).await?;
    let final_report = refresh_village_report(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        bot.auto_upgrade_ocr.borrow_mut(),
        &bot.screen_cfg,
    )
    .await?;
    bot.record_village_report(final_report);

    // Zoom out kembali ke posisi normal
    crate::control::check_control_or(&bot.control).await?;
    let res = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
    tracing::info!(
        "Post-upgrade converge_view: success={} zoom={:.3} reason={}",
        res.success,
        res.zoom,
        res.reason
    );

    tracing::info!("=== Auto-Upgrade COMPLETE ===");
    Ok(())
}

#[inline]
fn apply_upgrade_cost(
    resource: ResourceType,
    cost: u32,
    gold: &mut u64,
    elixir: &mut u64,
    dark: &mut u64,
    free_builders: &mut u32,
) {
    let c = cost as u64;
    match resource {
        ResourceType::Gold => *gold = gold.saturating_sub(c),
        ResourceType::Elixir => *elixir = elixir.saturating_sub(c),
        ResourceType::DarkElixir => *dark = dark.saturating_sub(c),
        _ => {}
    }
    *free_builders = free_builders.saturating_sub(1);
}

async fn refresh_drawer_resources_inplace(
    bot: &mut Bot,
    has_dark_hint: Option<bool>,
    gold: &mut u64,
    elixir: &mut u64,
    dark: &mut u64,
) {
    let Ok(screen) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await else {
        return;
    };
    let ocr = bot.auto_upgrade_ocr.borrow();
    if let Some((fg, fe, fd)) =
        read_drawer_resources(&screen, &ocr, &bot.auto_upgrade_roi, has_dark_hint)
    {
        *gold = fg;
        *elixir = fe;
        *dark = fd;
    }
}

fn score_single_tab_candidates(
    tab: UpgradeTab,
    candidates: &mut [UpgradeCandidate],
    config: &AutoUpgradeConfig,
) {
    match tab {
        UpgradeTab::Laboratory => score_lab_candidates(candidates, &config.lab),
        UpgradeTab::PetHouse => score_pet_candidates(candidates, &config.pet_house),
        _ => {}
    }
}

fn fmt_ore_short(oc: &crate::auto_upgrade::models::OreCost) -> String {
    let mut parts = Vec::new();
    if oc.shiny > 0 { parts.push(format!("S:{}", oc.shiny)); }
    if oc.glowy > 0 { parts.push(format!("G:{}", oc.glowy)); }
    if oc.starry > 0 { parts.push(format!("St:{}", oc.starry)); }
    if parts.is_empty() { "0".to_string() } else { parts.join("/") }
}

pub(crate) fn summarize_single_tab_rows(
    rows: &[UpgradeCandidate],
    elixir: u64,
    dark: u64,
    config: &AutoUpgradeConfig,
) -> String {
    if rows.is_empty() {
        return "-".to_string();
    }
    rows.iter()
        .map(|c| {
            let status = match c.score {
                UpgradeScore::Disabled => "skip:disabled".to_string(),
                UpgradeScore::Value(s) => {
                    if c.cost == 0 {
                        "skip:cost=0".to_string()
                    } else if !check_lab_or_pet_resource(c, elixir, dark, config) {
                        "skip:res kurang".to_string()
                    } else {
                        format!("ok:score={}", s)
                    }
                }
            };
            format!("{}({:?}, {:?}={}, {})", c.name, c.section, c.resource, c.cost, status)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn summarize_blacksmith_rows(
    rows: &[UpgradeCandidate],
    ores: &crate::auto_upgrade::models::OreBalance,
    cfg: &xbemod_common::BlacksmithConfig,
) -> String {
    if rows.is_empty() {
        return "-".to_string();
    }
    rows.iter()
        .map(|c| {
            let ore_str = c.ore_cost.as_ref().map(fmt_ore_short).unwrap_or_else(|| "none".to_string());
            let status = match c.score {
                UpgradeScore::Disabled => "skip:disabled".to_string(),
                UpgradeScore::Value(s) => match c.ore_cost.as_ref() {
                    None => "skip:no-ore".to_string(),
                    Some(oc) if oc.is_zero() => "skip:max/0".to_string(),
                    Some(oc) if !check_ores_for_upgrade(oc, ores, cfg) => {
                        let mut lack = Vec::new();
                        if oc.shiny > 0 {
                            let need = oc.shiny.saturating_add(cfg.min_shiny_ore);
                            if ores.shiny < need { lack.push(format!("S:{}<{}", ores.shiny, need)); }
                        }
                        if oc.glowy > 0 {
                            let need = oc.glowy.saturating_add(cfg.min_glowy_ore);
                            if ores.glowy < need { lack.push(format!("G:{}<{}", ores.glowy, need)); }
                        }
                        if oc.starry > 0 {
                            let need = oc.starry.saturating_add(cfg.min_starry_ore);
                            if ores.starry < need { lack.push(format!("St:{}<{}", ores.starry, need)); }
                        }
                        if lack.is_empty() {
                            "skip:ore kurang".to_string()
                        } else {
                            format!("skip:ore({})", lack.join(","))
                        }
                    }
                    Some(_) => format!("ok:score={}", s),
                },
            };
            format!("{}({:?}, {}, {})", c.name, c.section, ore_str, status)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn tab_scroll_signature(
    rows: &[UpgradeCandidate],
    anchors: &[i32],
) -> Option<(String, String, usize, i32)> {
    if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
        return Some((first.name.clone(), last.name.clone(), rows.len(), last.cost as i32));
    }
    if let (Some(&first_y), Some(&last_y)) = (anchors.first(), anchors.last()) {
        return Some((
            "__EMPTY_CARDS__".to_string(),
            format!("n={}", anchors.len()),
            first_y as usize,
            last_y,
        ));
    }
    None
}

/// Reset scroll posisi tab drawer ke paling atas.
/// Untuk Lab / Blacksmith / PetHouse, cukup pindah sebentar ke tab Buildings lalu balik lagi
/// karena CoC otomatis mereset posisi scroll tab saat berpindah menu (lebih cepat & akurat dari swipe up).
async fn scroll_drawer_to_top(bot: &mut Bot, tab: UpgradeTab, scrolls_down: usize) -> Result<()> {
    if scrolls_down == 0 {
        return Ok(());
    }
    if tab != UpgradeTab::Buildings {
        let to_buildings = switch_builder_tab(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &*bot.auto_upgrade_ocr.borrow(),
            &bot.auto_upgrade_roi,
            UpgradeTab::Buildings,
        )
        .await?;
        if to_buildings {
            crate::control::sleep_control(Duration::from_millis(150)).await?;
            let back_to_tab = switch_builder_tab(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.auto_upgrade_assets,
                &*bot.auto_upgrade_ocr.borrow(),
                &bot.auto_upgrade_roi,
                tab,
            )
            .await?;
            if back_to_tab {
                tracing::debug!("[{:?}] Resetting scroll to top via Buildings -> {:?}", tab, tab);
                return Ok(());
            }
        }
        tracing::debug!("[{:?}] Tab-switch reset failed, falling back to swipe up", tab);
    }
    let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
    for _ in 0..(scrolls_down + 1) {
        crate::control::check_control_or(&bot.control).await?;
        let _ = bot.emulator.swipe(sx, sy_end, sx, sy_start, 250).await;
        crate::control::sleep_control(Duration::from_millis(200)).await?;
    }
    crate::control::sleep_control(Duration::from_millis(800)).await?;
    Ok(())
}

/// Jalankan Tab Laboratory atau Tab Pet House secara terpadu dengan Anti-Goblin guard & precheck per item.
async fn run_drawer_single_tab(
    bot: &mut Bot,
    tab: UpgradeTab,
    config: &AutoUpgradeConfig,
    has_dark_hint: Option<bool>,
    lab_potion_seen: Option<bool>,
    goblin_lab_main: bool,
    gold: &mut u64,
    elixir: &mut u64,
    dark: &mut u64,
) -> Result<()> {
    if !open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?
    {
        return Ok(());
    }
    if !switch_builder_tab(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_assets,
        &*bot.auto_upgrade_ocr.borrow(),
        &bot.auto_upgrade_roi,
        tab,
    )
    .await?
    {
        return Ok(());
    }

    // Anti-Goblin guard: jika baris teratas ada progress bar hijau atau template goblin_builder di Lab
    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let goblin_lab_hit = if tab == UpgradeTab::Laboratory {
            let menu_hit = crate::auto_upgrade::actions::is_goblin_lab_in_menu(
                &screen,
                &bot.auto_upgrade_assets,
                &bot.auto_upgrade_roi,
            );
            if goblin_lab_main || menu_hit.is_some() {
                tracing::info!(
                    "[Laboratory] Goblin Builder detected (main={}, menu={:?}) -> skip lab upgrade",
                    goblin_lab_main,
                    menu_hit
                );
                true
            } else {
                false
            }
        } else {
            false
        };
        if goblin_lab_hit || has_active_top_progress_bar(&screen, &bot.auto_upgrade_roi) {
            if tab == UpgradeTab::Laboratory {
                let _ = check_lab_assistant(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    config,
                )
                .await?;
                let _ = check_lab_potion(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    config,
                    &bot.screen_cfg,
                    lab_potion_seen,
                )
                .await?;
            }
            tracing::info!(
                "[{:?}] Active progress bar detected on top row (anti-Goblin guard), skip",
                tab
            );
            return Ok(());
        }
    }

    if tab == UpgradeTab::Laboratory && !config.lab.enabled {
        tracing::info!("[Laboratory] Skipping upgrade scan: lab.enabled=false (checking Lab Potion only)");
        return Ok(());
    }

    match tab {
        UpgradeTab::Laboratory => tracing::info!(
            "[Laboratory] Rencana upgrade: priority={:?}, upgrade_any={}, saldo=(E={}, D={})",
            config.lab.priority,
            config.lab.upgrade_any,
            *elixir,
            *dark
        ),
        UpgradeTab::PetHouse => tracing::info!(
            "[PetHouse] Rencana upgrade: priority={:?}, prioritize_assigned={}, upgrade_any={}, saldo=(E={}, D={})",
            config.pet_house.priority,
            config.pet_house.prioritize_assigned,
            config.pet_house.upgrade_any,
            *elixir,
            *dark
        ),
        _ => {}
    }

    let mut best_overall: Option<(UpgradeCandidate, usize)> = None;
    let mut last_sig: Option<(String, String, usize, i32)> = None;
    let mut same_sig = 0u32;
    let mut current_scroll = 0usize;

    for scroll_idx in 0..8 {
        crate::control::check_control_or(&bot.control).await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        {
            let ocr = bot.auto_upgrade_ocr.borrow();
            if let Some((fg, fe, fd)) =
                read_drawer_resources(&screen, &ocr, &bot.auto_upgrade_roi, has_dark_hint)
            {
                *gold = fg;
                *elixir = fe;
                *dark = fd;
            }
        }

        let (mut rows, anchors) = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            scan_drawer_tab_rows_with_anchors(
                &screen,
                tab,
                &bot.auto_upgrade_assets,
                &bot.auto_upgrade_roi,
                &ocr,
                Some(config),
            )
        };
        if anchors.is_empty() {
            tracing::info!("[{:?}] Scroll #{}: no cards on screen (empty list), stopping scan", tab, scroll_idx);
            break;
        }
        let sig = tab_scroll_signature(&rows, &anchors);
        if let (Some(s), Some(prev)) = (&sig, &last_sig) {
            if s == prev {
                same_sig += 1;
                if same_sig >= 2 {
                    tracing::info!("[{:?}] Scroll #{}: reached end of list, stopping scan", tab, scroll_idx);
                    break;
                }
            } else {
                same_sig = 0;
            }
        }
        last_sig = sig;

        score_single_tab_candidates(tab, &mut rows, config);
        let summary = summarize_single_tab_rows(&rows, *elixir, *dark, config);
        tracing::info!("[{:?}] Scroll #{}: read {} card(s) -> [{}]", tab, scroll_idx, rows.len(), summary);

        rows.retain(|c| c.score != UpgradeScore::Disabled);
        rows.retain(|c| check_lab_or_pet_resource(c, *elixir, *dark, config));
        rows.sort_by(|a, b| b.score.cmp(&a.score));

        if let Some(top) = rows.into_iter().next() {
            let is_better = best_overall
                .as_ref()
                .map_or(true, |(cur, _)| top.score > cur.score);
            if is_better {
                tracing::info!(
                    "[{:?}] Best candidate found: '{}' at ({}, {}) [scroll={}, {:?}, {:?}={}, {:?}]",
                    tab,
                    top.name,
                    top.click_x,
                    top.click_y,
                    scroll_idx,
                    top.section,
                    top.resource,
                    top.cost,
                    top.score
                );
                best_overall = Some((top.clone(), scroll_idx));
            }
            // Early stop jika prioritas #1 (score 10_000) langsung ketemu di layar
            if top.score == UpgradeScore::Value(10_000) {
                tracing::info!(
                    "[{:?}] Priority target '{}' found at ({}, {}) [scroll={}] -> attempting upgrade",
                    tab,
                    top.name,
                    top.click_x,
                    top.click_y,
                    scroll_idx
                );
                break;
            }
        }

        if scroll_idx < 7 {
            let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 500).await;
            current_scroll = scroll_idx + 1;
            crate::control::sleep_control(Duration::from_millis(1000)).await?;
        }
    }

    let Some((chosen, target_scroll)) = best_overall else {
        tracing::info!("[{:?}] No matching / affordable upgrade candidate", tab);
        return Ok(());
    };

    // Jika kandidat terbaik ada di posisi scroll sebelumnya, reset ke atas via Buildings -> tab & cari ulang
    let target = if target_scroll != current_scroll {
        tracing::info!(
            "[{:?}] Best candidate '{}' is at scroll={} (current scroll={}), resetting to top via Buildings -> {:?}",
            tab,
            chosen.name,
            target_scroll,
            current_scroll,
            tab
        );
        scroll_drawer_to_top(bot, tab, current_scroll).await?;
        let mut refound: Option<UpgradeCandidate> = None;
        for s_idx in 0..=target_scroll.saturating_add(1) {
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let rows = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                scan_drawer_tab_rows_with_config(
                    &screen,
                    tab,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &ocr,
                    Some(config),
                )
            };
            if let Some(m) = rows.into_iter().find(|r| r.name.eq_ignore_ascii_case(&chosen.name)) {
                tracing::info!(
                    "[{:?}] Attempt to upgrade '{}': found at ({}, {}) [scroll={}]",
                    tab,
                    m.name,
                    m.click_x,
                    m.click_y,
                    s_idx
                );
                refound = Some(m);
                break;
            }
            if s_idx <= target_scroll {
                let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
                let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 500).await;
                crate::control::sleep_control(Duration::from_millis(1000)).await?;
            }
        }
        match refound {
            Some(c) => c,
            None => {
                tracing::warn!("[{:?}] Candidate '{}' not found again after scrolling", tab, chosen.name);
                return Ok(());
            }
        }
    } else {
        tracing::info!(
            "[{:?}] Attempt to upgrade '{}': found at ({}, {}) [scroll={}]",
            tab,
            chosen.name,
            chosen.click_x,
            chosen.click_y,
            target_scroll
        );
        chosen
    };

    // Precheck akhir realtime sebelum tap
    refresh_drawer_resources_inplace(bot, has_dark_hint, gold, elixir, dark).await;
    if !check_lab_or_pet_resource(&target, *elixir, *dark, config) {
        tracing::info!(
            "[{:?}] Precheck aborted '{}': resources changed (cost={}, E={}, D={})",
            tab,
            target.name,
            target.cost,
            *elixir,
            *dark
        );
        return Ok(());
    }

    tracing::info!(
        "UPGRADE [{:?}]: {} (cost={}, res={:?}, section={:?})",
        tab,
        target.name,
        target.cost,
        target.resource,
        target.section
    );
    let ok = do_drawer_upgrade(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &target,
        &bot.auto_upgrade_assets,
        &bot.auto_upgrade_roi,
        config,
        &bot.screen_cfg,
    )
    .await?;
    if ok {
        if !config.test_mode {
            let cost_txt = format!(
                "{} {:?}",
                crate::notify::format_number(target.cost as u64),
                target.resource
            );
            bot.notifier.notify_upgrade_started(
                &format!("{:?}", target.category),
                &target.name,
                &cost_txt,
            );
            bot.record_upgrade_spent(target.resource, target.cost as u64);
        }
        let mut dummy_builders = 0u32;
        apply_upgrade_cost(target.resource, target.cost, gold, elixir, dark, &mut dummy_builders);
    }
    Ok(())
}

/// Jalankan Tab Blacksmith (`Hero Equipment`) dengan precheck Ore realtime & opsi cadangan Ore.
async fn run_drawer_blacksmith_tab(bot: &mut Bot, config: &AutoUpgradeConfig) -> Result<()> {
    const MAX_EQUIPMENT_UPGRADES_PER_RUN: usize = 2;
    let mut prev_pick: Option<(usize, UpgradeScore)> = None;

    for run_idx in 0..MAX_EQUIPMENT_UPGRADES_PER_RUN {
        crate::control::check_control_or(&bot.control).await?;

        if !open_main_builder(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await?
        {
            return Ok(());
        }
        if !switch_builder_tab(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &*bot.auto_upgrade_ocr.borrow(),
            &bot.auto_upgrade_roi,
            UpgradeTab::Blacksmith,
        )
        .await?
        {
            return Ok(());
        }

        let mut best_overall: Option<(UpgradeCandidate, usize)> = None;
        let mut last_sig: Option<(String, String, usize, i32)> = None;
        let mut same_sig = 0u32;
        let mut current_scroll = 0usize;

        // Pada attempt ke-2+: cek cepat layar yang sedang terbuka (tanpa reset/scroll ulang)
        // bila masih ada kandidat dengan skor >= pilihan sebelumnya.
        if let Some((prev_scroll, prev_score)) = prev_pick {
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(ores) = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                read_drawer_ores(&screen, &ocr, &bot.auto_upgrade_roi)
            } {
                tracing::info!(
                    "[Blacksmith] Quick check current screen (run {}/{}, scroll={}) | ore_balance=(S:{}, G:{}, St:{})",
                    run_idx + 1,
                    MAX_EQUIPMENT_UPGRADES_PER_RUN,
                    prev_scroll,
                    ores.shiny,
                    ores.glowy,
                    ores.starry
                );
                let mut rows = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    scan_drawer_tab_rows_with_config(
                        &screen,
                        UpgradeTab::Blacksmith,
                        &bot.auto_upgrade_assets,
                        &bot.auto_upgrade_roi,
                        &ocr,
                        Some(config),
                    )
                };
                score_blacksmith_candidates(&mut rows, &config.blacksmith);
                let summary = summarize_blacksmith_rows(&rows, &ores, &config.blacksmith);
                tracing::info!("[Blacksmith] Current screen: {} card(s) -> [{}]", rows.len(), summary);
                rows.retain(|c| c.score != UpgradeScore::Disabled);
                rows.retain(|c| {
                    c.ore_cost
                        .as_ref()
                        .map(|oc| check_ores_for_upgrade(oc, &ores, &config.blacksmith))
                        .unwrap_or(false)
                });
                rows.sort_by(|a, b| b.score.cmp(&a.score));
                if let Some(top) = rows.into_iter().next() {
                    if top.score >= prev_score {
                        tracing::info!(
                            "[Blacksmith] Candidate '{}' still available on this screen ({}, {}) [score={:?}] -> upgrading directly",
                            top.name,
                            top.click_x,
                            top.click_y,
                            top.score
                        );
                        best_overall = Some((top, prev_scroll));
                        current_scroll = prev_scroll;
                    }
                }
            }
            if best_overall.is_none() && prev_scroll > 0 {
                tracing::info!("[Blacksmith] Previous candidate no longer has enough Ore on this screen, resetting to top via Buildings -> Blacksmith");
                scroll_drawer_to_top(bot, UpgradeTab::Blacksmith, prev_scroll).await?;
            }
        }

        if best_overall.is_none() {
        for scroll_idx in 0..8 {
            crate::control::check_control_or(&bot.control).await?;
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let Some(ores) = ({
                let ocr = bot.auto_upgrade_ocr.borrow();
                read_drawer_ores(&screen, &ocr, &bot.auto_upgrade_roi)
            }) else {
                tracing::warn!("[Blacksmith] Failed to read left Ore HUD, skipping");
                return Ok(());
            };

            if scroll_idx == 0 {
                tracing::info!(
                    "[Blacksmith] Rencana upgrade (run {}/{}): priority={:?}, prioritize_equipped={}, upgrade_any={}, cadangan_ore=(S:{}, G:{}, St:{}), saldo_ore=(S:{}, G:{}, St:{})",
                    run_idx + 1,
                    MAX_EQUIPMENT_UPGRADES_PER_RUN,
                    config.blacksmith.priority,
                    config.blacksmith.prioritize_equipped,
                    config.blacksmith.upgrade_any,
                    config.blacksmith.min_shiny_ore,
                    config.blacksmith.min_glowy_ore,
                    config.blacksmith.min_starry_ore,
                    ores.shiny,
                    ores.glowy,
                    ores.starry
                );
                if ores.shiny <= config.blacksmith.min_shiny_ore
                    && ores.glowy <= config.blacksmith.min_glowy_ore
                    && ores.starry <= config.blacksmith.min_starry_ore
                {
                    tracing::info!(
                        "[Blacksmith] Ore balance at/below reserve (S:{}/{} G:{}/{} St:{}/{}) -> skipping card scan",
                        ores.shiny,
                        config.blacksmith.min_shiny_ore,
                        ores.glowy,
                        config.blacksmith.min_glowy_ore,
                        ores.starry,
                        config.blacksmith.min_starry_ore
                    );
                    return Ok(());
                }
            }

            let (mut rows, anchors) = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                scan_drawer_tab_rows_with_anchors(
                    &screen,
                    UpgradeTab::Blacksmith,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &ocr,
                    Some(config),
                )
            };
            if anchors.is_empty() {
                tracing::info!("[Blacksmith] Scroll #{}: no cards on screen (empty list), stopping scan", scroll_idx);
                break;
            }
            let sig = tab_scroll_signature(&rows, &anchors);
            if let (Some(s), Some(prev)) = (&sig, &last_sig) {
                if s == prev {
                    same_sig += 1;
                    if same_sig >= 2 {
                        tracing::info!("[Blacksmith] Scroll #{}: reached end of list, stopping scan", scroll_idx);
                        break;
                    }
                } else {
                    same_sig = 0;
                }
            }
            last_sig = sig;

            score_blacksmith_candidates(&mut rows, &config.blacksmith);
            let summary = summarize_blacksmith_rows(&rows, &ores, &config.blacksmith);
            tracing::info!("[Blacksmith] Scroll #{}: read {} card(s) -> [{}]", scroll_idx, rows.len(), summary);

            rows.retain(|c| c.score != UpgradeScore::Disabled);
            rows.retain(|c| {
                c.ore_cost
                    .as_ref()
                    .map(|oc| check_ores_for_upgrade(oc, &ores, &config.blacksmith))
                    .unwrap_or(false)
            });
            rows.sort_by(|a, b| b.score.cmp(&a.score));

            if let Some(top) = rows.into_iter().next() {
                let is_better = best_overall
                    .as_ref()
                    .map_or(true, |(cur, _)| top.score > cur.score);
                if is_better {
                    let ore_str = top.ore_cost.as_ref().map(fmt_ore_short).unwrap_or_else(|| "none".to_string());
                    tracing::info!(
                        "[Blacksmith] Best candidate found: '{}' at ({}, {}) [scroll={}, {:?}, {}, {:?}]",
                        top.name,
                        top.click_x,
                        top.click_y,
                        scroll_idx,
                        top.section,
                        ore_str,
                        top.score
                    );
                    best_overall = Some((top.clone(), scroll_idx));
                }
                if top.score == UpgradeScore::Value(10_000) {
                    tracing::info!(
                        "[Blacksmith] Priority target '{}' found at ({}, {}) [scroll={}] -> attempting upgrade",
                        top.name,
                        top.click_x,
                        top.click_y,
                        scroll_idx
                    );
                    break;
                }
            }

            if scroll_idx < 7 {
                let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
                let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 500).await;
                current_scroll = scroll_idx + 1;
                crate::control::sleep_control(Duration::from_millis(1000)).await?;
            }
        }
        }

        let Some((chosen, target_scroll)) = best_overall else {
            tracing::info!("[Blacksmith] Run {}/{}: no equipment matches priority & Ore reserve", run_idx + 1, MAX_EQUIPMENT_UPGRADES_PER_RUN);
            return Ok(());
        };

        let target = if target_scroll != current_scroll {
            tracing::info!(
                "[Blacksmith] Best candidate '{}' is at scroll={} (current scroll={}), resetting to top via Buildings -> Blacksmith",
                chosen.name,
                target_scroll,
                current_scroll
            );
            scroll_drawer_to_top(bot, UpgradeTab::Blacksmith, current_scroll).await?;
            let mut refound: Option<UpgradeCandidate> = None;
            for s_idx in 0..=target_scroll.saturating_add(1) {
                let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                let rows = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    scan_drawer_tab_rows_with_config(
                        &screen,
                        UpgradeTab::Blacksmith,
                        &bot.auto_upgrade_assets,
                        &bot.auto_upgrade_roi,
                        &ocr,
                        Some(config),
                    )
                };
                if let Some(m) = rows.into_iter().find(|r| r.name.eq_ignore_ascii_case(&chosen.name)) {
                    tracing::info!(
                        "[Blacksmith] Attempt to upgrade '{}': found at ({}, {}) [scroll={}]",
                        m.name,
                        m.click_x,
                        m.click_y,
                        s_idx
                    );
                    refound = Some(m);
                    break;
                }
                if s_idx <= target_scroll {
                    let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
                    let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 500).await;
                    crate::control::sleep_control(Duration::from_millis(1000)).await?;
                }
            }
            match refound {
                Some(c) => c,
                None => {
                    tracing::warn!("[Blacksmith] Candidate '{}' not found again after scrolling", chosen.name);
                    return Ok(());
                }
            }
        } else {
            tracing::info!(
                "[Blacksmith] Attempt to upgrade '{}': found at ({}, {}) [scroll={}]",
                chosen.name,
                chosen.click_x,
                chosen.click_y,
                target_scroll
            );
            chosen
        };

        // Precheck Ore realtime tepat sebelum klik
        let fresh_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let Some(fresh_ores) = ({
            let ocr = bot.auto_upgrade_ocr.borrow();
            read_drawer_ores(&fresh_screen, &ocr, &bot.auto_upgrade_roi)
        }) else {
            return Ok(());
        };
        let still_ok = target
            .ore_cost
            .as_ref()
            .map(|oc| check_ores_for_upgrade(oc, &fresh_ores, &config.blacksmith))
            .unwrap_or(false);
        if !still_ok {
            tracing::info!(
                "[Blacksmith] Precheck aborted '{}': insufficient Ore above reserve",
                target.name
            );
            return Ok(());
        }

        tracing::info!(
            "UPGRADE [Blacksmith]: {} (ore={:?}, bal={:?}, section={:?})",
            target.name,
            target.ore_cost,
            fresh_ores,
            target.section
        );
        let ok = do_drawer_upgrade(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &target,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            config,
            &bot.screen_cfg,
        )
        .await?;
        if !ok || config.test_mode {
            break;
        }
        let cost_txt = match &target.ore_cost {
            Some(o) => format!("{:?}", o),
            None => format!("{:?}", target.resource),
        };
        bot.notifier.notify_upgrade_started(
            &format!("{:?}", target.category),
            &target.name,
            &cost_txt,
        );
        bot.record_upgrade_spent(target.resource, 0);
        prev_pick = Some((target_scroll, target.score));
        crate::control::sleep_control(Duration::from_millis(450)).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_anchors_produce_no_scroll_signature() {
        assert_eq!(tab_scroll_signature(&[], &[]), None);
    }

    #[test]
    fn empty_rows_with_anchors_still_produce_signature() {
        let sig1 = tab_scroll_signature(&[], &[120, 200]);
        let sig2 = tab_scroll_signature(&[], &[120, 200]);
        assert!(sig1.is_some());
        assert_eq!(sig1, sig2);
    }
}