//! Runner utama auto-upgrade: state machine ported from MyBot SearchUpgrade.

use crate::auto_upgrade::actions::{
    check_builder_potion, close_builder_menu, do_upgrade,
    find_th_in_upgrade_progress, is_goblin_builder,
    is_least_upgrade_time_over_one_day, is_second_goblin_hat, open_main_builder,
    refresh_village_report,
};
use crate::auto_upgrade::apprentice::check_builder_apprentice;
use crate::auto_upgrade::models::{ResourceType, UpgradeCategory};
use crate::auto_upgrade::scoring::{can_use_builder, check_resource_for_upgrade};
use crate::auto_upgrade::vision::find_upgrade_rows;
use crate::bot::Bot;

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
        "Auto-Upgrade config: th={} stay_th={} rush={} heroes=[K:{} Q:{} W:{} C:{}] walls={}(max {}) lab={}(prio {}) pets={}",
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
        config.pet_house.enabled,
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
    tracing::info!(
        "Village report: G{} E{} D{} builders {}/{}",
        gold,
        elixir,
        dark,
        free_builders,
        _total_builders
    );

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

    // 8. Verify can_use_builder (smart_min_* dicek per kandidat di scoring agar bypass TH/Hero/Barracks/Lab tetap jalan)
    if !can_use_builder(free_builders as i32, &config) {
        tracing::warn!("Builder tidak cukup, abort");
        close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await?;
        return Ok(());
    }

    if !open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?
    {
        tracing::warn!("Gagal memastikan builder menu terbuka sebelum scan upgrade, abort");
        return Ok(());
    }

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

        tracing::info!("--- Scroll iteration {}/15 ---", scroll_idx);

        // Skip 1st scroll up
        if scroll_idx == 1 && skip_1st {
            tracing::info!("Skip 1st scroll (drag up)");
            let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(500)).await?;
        }

        // Find upgrade rows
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

        // SameCost detection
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

        tracing::info!("Kandidat valid: {}", candidates.len());

        // Iterate candidates
        for candidate in candidates {
            crate::control::check_control_or(&bot.control).await?;

            // Skip TownHall if found_new_upgrade
            if is_town_hall(&candidate.name) && bot.auto_upgrade_session.borrow().found_new_upgrade
            {
                tracing::info!("Skip TownHall (found_new_upgrade=true)");
                continue;
            }

            // Skip high cost if low_cost_mode
            if low_cost_mode && candidate.cost > 500_000 {
                tracing::info!(
                    "Skip {} (cost {} > 500k, low_cost_mode)",
                    candidate.name,
                    candidate.cost
                );
                continue;
            }

            // Skip Essential if chk_rush_th
            if config.chk_rush_th && candidate.category == UpgradeCategory::Essential {
                tracing::info!("Skip Essential (chk_rush_th)");
                continue;
            }

            // Check resource
            if !check_resource_for_upgrade(&candidate, gold, elixir, dark, &config) {
                tracing::info!("Resource tidak cukup untuk {}", candidate.name);
                continue;
            }

            tracing::info!(
                "UPGRADE: {} (cost={}, score={:?}, cat={:?})",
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
                    tracing::info!("Builder habis setelah upgrade, berhenti");
                    break 'scroll;
                }

                // Masih ada builder tersisa: buka ulang menu builder & scan dari atas lagi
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
                tracing::info!("[TEST MODE] Pilih kandidat selesai, berhenti sebelum upgrade.");
                break 'scroll;
            }
        }

        // Drag builder list up if needed (scroll down for next iteration)
        if scroll_idx < 15 {
            let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(800)).await?;
        }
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

    crate::control::check_control_or(&bot.control).await?;

    // Lab & Pet House hooks (sesuai toggle di UpgradeConfig)
    if config.lab.enabled {
        crate::village::upgrade_lab(bot).await?;
    }
    if config.pet_house.enabled {
        crate::village::upgrade_pet_house(bot).await?;
    }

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