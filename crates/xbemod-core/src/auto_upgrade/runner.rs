//! Runner utama auto-upgrade: state machine ported from MyBot SearchUpgrade.

use crate::auto_upgrade::actions::{
    check_builder_potion, close_builder_menu, do_drawer_upgrade, do_upgrade,
    find_th_in_upgrade_progress, is_goblin_builder, is_least_upgrade_time_over_one_day,
    is_second_goblin_hat, open_main_builder, refresh_village_report, switch_builder_tab,
};
use crate::auto_upgrade::apprentice::check_builder_apprentice;
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate, UpgradeCategory, UpgradeScore, UpgradeTab,
};
use crate::auto_upgrade::scoring::{
    can_use_builder, check_lab_or_pet_resource, check_ores_for_upgrade,
    check_resource_for_upgrade, score_blacksmith_candidates, score_lab_candidates,
    score_pet_candidates,
};
use crate::auto_upgrade::vision::{
    find_upgrade_rows, has_active_top_progress_bar, read_drawer_ores, read_drawer_resources,
    scan_drawer_tab_rows,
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
        tracing::info!("Semua toggle hero (K/Q/W/C) nonaktif; hero akan di-skip saat scan");
    }

    // Reset session
    {
        let mut session = bot.auto_upgrade_session.borrow_mut();
        session.gear_up_done = false;
        session.found_new_upgrade = false;
    }

    // 1. Goblin Builder check (main screen)
    {
        let screen = bot.capture.capture(None).await?;
        if is_goblin_builder(&screen, &bot.auto_upgrade_roi).await {
            tracing::info!("Goblin Builder badge terdeteksi, handle apprentice");
            if open_main_builder(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.auto_upgrade_roi,
                &bot.screen_cfg,
            )
            .await?
            {
                check_builder_apprentice(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &config,
                )
                .await?;
                close_builder_menu(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.auto_upgrade_roi,
                    &bot.screen_cfg,
                )
                .await?;
            }
            tracing::info!("=== Auto-Upgrade DONE (goblin) ===");
            return Ok(());
        }
    }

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
    let has_dark_hint = Some(report.dark > 0 || config.town_hall_level >= 7);
    tracing::info!(
        "Village report: G{} E{} D{} builders {}/{}",
        gold,
        elixir,
        dark,
        free_builders,
        _total_builders
    );

    let want_lab = config.lab.enabled && (config.town_hall_level == 0 || config.town_hall_level >= 3);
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
        tracing::warn!("Gagal membuka builder menu, abort auto-upgrade");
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
        tracing::warn!("BuilderMenu tertutup setelah check_builder_apprentice dan gagal dibuka ulang, abort");
        return Ok(());
    }

    // 6. 2nd Goblin hat check when free == 1
    if free_builders == 1 {
        let screen = bot.capture.capture(None).await?;
        if is_second_goblin_hat(&screen, &bot.auto_upgrade_roi).await {
            tracing::info!("2nd Goblin Builder hat terdeteksi");
        }
    }

    // 7. Check builder potion if free == 0, lalu refresh report hanya jika potion aktif
    if free_builders == 0 {
        let potion_used = check_builder_potion(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            &config,
            &bot.screen_cfg,
        )
        .await?;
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
            free_builders = refreshed.free_builders;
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

                let (candidates, bottom_cost) = find_upgrade_rows(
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

                    if is_town_hall(&candidate.name)
                        && bot.auto_upgrade_session.borrow().found_new_upgrade
                    {
                        tracing::info!("Skip TownHall (found_new_upgrade=true)");
                        continue;
                    }

                    if low_cost_mode && candidate.cost > 500_000 {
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
                            "Resource tidak cukup untuk {} (cost={}, G={} E={} D={})",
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
                        apply_upgrade_cost(
                            candidate.resource,
                            candidate.cost,
                            &mut gold,
                            &mut elixir,
                            &mut dark,
                            &mut free_builders,
                        );
                        tracing::info!(
                            "Sisa resource estimasi: G{} E{} D{}, free_builders={}",
                            gold,
                            elixir,
                            dark,
                            free_builders
                        );

                        if !can_use_builder(free_builders as i32, &config) {
                            tracing::info!("Builder habis setelah upgrade, berhenti [Buildings]");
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
                            tracing::warn!("Gagal buka ulang builder menu setelah upgrade, break");
                            break 'scroll;
                        }
                        same_cost = 0;
                        last_bottom = None;
                        continue 'scroll;
                    }

                    if config.test_mode {
                        tracing::info!(
                            "[TEST MODE] Pilih kandidat [Buildings] selesai, berhenti sebelum upgrade."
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
            "Skip Tab [Buildings]: free_builders={} tidak cukup dengan aturan reserve",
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

fn tab_scroll_signature(rows: &[UpgradeCandidate]) -> Option<(String, String, u32)> {
    let first = rows.first()?;
    let last = rows.last()?;
    Some((first.name.clone(), last.name.clone(), last.cost))
}

async fn scroll_drawer_to_top(bot: &Bot, scrolls_down: usize) -> Result<()> {
    if scrolls_down == 0 {
        return Ok(());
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

    // Anti-Goblin guard: jika baris teratas ada progress bar hijau, slot normal sedang aktif
    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if has_active_top_progress_bar(&screen, &bot.auto_upgrade_roi) {
            tracing::info!(
                "[{:?}] Progress bar aktif terdeteksi di baris atas (anti-Goblin guard), skip",
                tab
            );
            return Ok(());
        }
    }

    let mut best_overall: Option<(UpgradeCandidate, usize)> = None;
    let mut last_sig: Option<(String, String, u32)> = None;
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

        let mut rows = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            scan_drawer_tab_rows(
                &screen,
                tab,
                &bot.auto_upgrade_assets,
                &bot.auto_upgrade_roi,
                &ocr,
            )
        };
        let sig = tab_scroll_signature(&rows);
        if let (Some(s), Some(prev)) = (&sig, &last_sig) {
            if s == prev {
                same_sig += 1;
                if same_sig >= 2 {
                    break;
                }
            } else {
                same_sig = 0;
            }
        }
        last_sig = sig;

        score_single_tab_candidates(tab, &mut rows, config);
        rows.retain(|c| c.score != UpgradeScore::Disabled);
        rows.retain(|c| check_lab_or_pet_resource(c, *elixir, *dark, config));
        rows.sort_by(|a, b| b.score.cmp(&a.score));

        if let Some(top) = rows.into_iter().next() {
            let is_better = best_overall
                .as_ref()
                .map_or(true, |(cur, _)| top.score > cur.score);
            if is_better {
                best_overall = Some((top.clone(), scroll_idx));
            }
            // Early stop jika prioritas #1 (score 10_000) langsung ketemu di layar
            if top.score == UpgradeScore::Value(10_000) {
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
        tracing::info!("[{:?}] Tidak ada kandidat upgrade yang cocok / resource cukup", tab);
        return Ok(());
    };

    // Jika kandidat terbaik ada di posisi scroll sebelumnya, gulir ulang dari atas & cari lagi
    let target = if target_scroll != current_scroll {
        scroll_drawer_to_top(bot, current_scroll).await?;
        let mut refound: Option<UpgradeCandidate> = None;
        for s_idx in 0..=target_scroll.saturating_add(1) {
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let rows = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                scan_drawer_tab_rows(
                    &screen,
                    tab,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &ocr,
                )
            };
            if let Some(m) = rows.into_iter().find(|r| r.name.eq_ignore_ascii_case(&chosen.name)) {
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
                tracing::warn!("[{:?}] Kandidat '{}' tidak ditemukan ulang setelah scroll", tab, chosen.name);
                return Ok(());
            }
        }
    } else {
        chosen
    };

    // Precheck akhir realtime sebelum tap
    refresh_drawer_resources_inplace(bot, has_dark_hint, gold, elixir, dark).await;
    if !check_lab_or_pet_resource(&target, *elixir, *dark, config) {
        tracing::info!(
            "[{:?}] Precheck batal '{}': resource berubah (cost={}, E={}, D={})",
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
        let mut dummy_builders = 0u32;
        apply_upgrade_cost(target.resource, target.cost, gold, elixir, dark, &mut dummy_builders);
    }
    Ok(())
}

/// Jalankan Tab Blacksmith (`Hero Equipment`) dengan precheck Ore realtime & opsi cadangan Ore.
async fn run_drawer_blacksmith_tab(bot: &mut Bot, config: &AutoUpgradeConfig) -> Result<()> {
    const MAX_EQUIPMENT_UPGRADES_PER_RUN: usize = 5;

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
        let mut last_sig: Option<(String, String, u32)> = None;
        let mut same_sig = 0u32;
        let mut current_scroll = 0usize;

        for scroll_idx in 0..8 {
            crate::control::check_control_or(&bot.control).await?;
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let Some(ores) = ({
                let ocr = bot.auto_upgrade_ocr.borrow();
                read_drawer_ores(&screen, &ocr, &bot.auto_upgrade_roi)
            }) else {
                tracing::warn!("[Blacksmith] Gagal membaca HUD Ore di kiri layar, skip");
                return Ok(());
            };

            let mut rows = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                scan_drawer_tab_rows(
                    &screen,
                    UpgradeTab::Blacksmith,
                    &bot.auto_upgrade_assets,
                    &bot.auto_upgrade_roi,
                    &ocr,
                )
            };
            let sig = tab_scroll_signature(&rows);
            if let (Some(s), Some(prev)) = (&sig, &last_sig) {
                if s == prev {
                    same_sig += 1;
                    if same_sig >= 2 {
                        break;
                    }
                } else {
                    same_sig = 0;
                }
            }
            last_sig = sig;

            score_blacksmith_candidates(&mut rows, &config.blacksmith);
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
                    best_overall = Some((top.clone(), scroll_idx));
                }
                if top.score == UpgradeScore::Value(10_000) {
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
            if run_idx == 0 {
                tracing::info!("[Blacksmith] Tidak ada equipment yang memenuhi prioritas & batas simpan Ore");
            }
            return Ok(());
        };

        let target = if target_scroll != current_scroll {
            scroll_drawer_to_top(bot, current_scroll).await?;
            let mut refound: Option<UpgradeCandidate> = None;
            for s_idx in 0..=target_scroll.saturating_add(1) {
                let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                let rows = {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    scan_drawer_tab_rows(
                        &screen,
                        UpgradeTab::Blacksmith,
                        &bot.auto_upgrade_assets,
                        &bot.auto_upgrade_roi,
                        &ocr,
                    )
                };
                if let Some(m) = rows.into_iter().find(|r| r.name.eq_ignore_ascii_case(&chosen.name)) {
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
                None => return Ok(()),
            }
        } else {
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
                "[Blacksmith] Precheck batal '{}': Ore tidak cukup terhadap batas simpan",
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
        crate::control::sleep_control(Duration::from_millis(450)).await?;
    }
    Ok(())
}