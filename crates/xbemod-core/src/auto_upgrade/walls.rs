//! Dedicated Main-Village Wall Upgrade runner (berjalan sebelum `run_auto_upgrade`).
//!
//! Alur:
//! 1. Cek `walls.enabled`, minimal satu dari `use_gold` / `use_elixir`, serta `free_builders > 0`.
//! 2. Pass 1: Buka Builder Menu tab `Buildings`, scroll atas -> bawah (`same_cost > 1`),
//!    catat semua cost `Wall`, urutkan dari paling murah. Jika resource setelah dikurangi
//!    `wall_min_gold` / `wall_min_elixir` tidak cukup untuk Wall termurah -> early exit.
//! 3. Reset posisi scroll ke atas via pindah tab `Laboratory` -> `Buildings`.
//! 4. Pass 2: Cari baris `Wall` dengan cost termurah yang terjangkau, pilih **Elixir dulu baru Gold**,
//!    tap baris Wall untuk memilihnya di map:
//!    - Bila hanya sanggup 1 wall -> tap `up_with_elix` / `up_with_gold` -> konfirmasi `confirm_elix` / `confirm_gold`.
//!    - Bila sanggup > 1 wall -> tap `upgrade_more` (jika ada), tap `add_wall` (`+`) maksimal `count - 1`x,
//!      tap `up_with_elix` / `up_with_gold`, lalu konfirmasi `upgrade_wall_okay` (dan `confirm_*` bila muncul).
//! 5. Ulangi hingga resource menyentuh `wall_min_*` atau tidak ada baris `Wall` lagi.

use crate::auto_upgrade::actions::{
    close_builder_menu, open_main_builder, refresh_village_report, switch_builder_tab,
};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{ResourceType, UpgradeTab};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::auto_upgrade::vision::{read_drawer_resources, scan_wall_rows, WallRow};
use crate::bot::Bot;
use crate::helpers::click::{click_away, tap, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_in_rect, rect_bounds};
use crate::helpers::pixels::grab_screen;
use anyhow::Result;
use std::time::Duration;
use xbemod_common::WallConfig;

const MAX_WALL_BATCHES_PER_RUN: u32 = 25;
const MAX_WALLS_PER_BATCH: u64 = 25;
const WALL_BTN_MIN_CONF: f32 = 0.80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallBatchPlan {
    pub resource: ResourceType,
    pub max_count: u64,
}

/// Hitung resource mana yang dipakai (Elixir dulu, lalu Gold) dan maksimal berapa banyak
/// segmen Wall yang boleh di-upgrade tanpa melewati `min_elixir` / `min_gold`.
pub fn plan_wall_batch(
    unit_cost: u32,
    gold: u64,
    elixir: u64,
    cfg: &WallConfig,
    allow_gold: bool,
    allow_elix: bool,
    max_per_batch: u64,
) -> Option<WallBatchPlan> {
    let cost = unit_cost as u64;
    if cost == 0 || max_per_batch == 0 {
        return None;
    }
    let avail_elix = if allow_elix && cfg.use_elixir {
        elixir.saturating_sub(cfg.min_elixir)
    } else {
        0
    };
    let avail_gold = if allow_gold && cfg.use_gold {
        gold.saturating_sub(cfg.min_gold)
    } else {
        0
    };

    let elix_cnt = avail_elix / cost;
    if elix_cnt > 0 {
        return Some(WallBatchPlan {
            resource: ResourceType::Elixir,
            max_count: elix_cnt.min(max_per_batch),
        });
    }

    let gold_cnt = avail_gold / cost;
    if gold_cnt > 0 {
        return Some(WallBatchPlan {
            resource: ResourceType::Gold,
            max_count: gold_cnt.min(max_per_batch),
        });
    }

    None
}

async fn reset_buildings_scroll_to_top(bot: &mut Bot) -> Result<bool> {
    if !switch_builder_tab(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_assets,
        &*bot.auto_upgrade_ocr.borrow(),
        &bot.auto_upgrade_roi,
        UpgradeTab::Laboratory,
    )
    .await?
    {
        return Ok(false);
    }
    crate::control::sleep_control(Duration::from_millis(300)).await?;
    switch_builder_tab(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_assets,
        &*bot.auto_upgrade_ocr.borrow(),
        &bot.auto_upgrade_roi,
        UpgradeTab::Buildings,
    )
    .await
}

async fn refresh_drawer_gold_elix(
    bot: &mut Bot,
    has_dark_hint: Option<bool>,
    gold: &mut u64,
    elixir: &mut u64,
) {
    if let Ok(screen) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
        let ocr = bot.auto_upgrade_ocr.borrow();
        if let Some((g, e, _)) =
            read_drawer_resources(&screen, &ocr, &bot.auto_upgrade_roi, has_dark_hint)
        {
            *gold = g;
            *elixir = e;
        }
    }
}

async fn find_wall_row_in_buildings_scroll(
    bot: &mut Bot,
    target_cost: u32,
) -> Result<Option<WallRow>> {
    let mut same_cost = 0u32;
    let mut last_bottom: Option<(ResourceType, u64)> = None;

    for scroll_idx in 1..=15 {
        crate::control::check_control_or(&bot.control).await?;

        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (rows, bottom_cost) = {
            let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
            scan_wall_rows(
                &screen,
                &bot.auto_upgrade_roi,
                &mut ocr,
                &bot.auto_upgrade_assets,
            )?
        };

        let wall_costs_this_page: Vec<u32> = rows.iter().map(|w| w.cost).collect();
        if let Some(hit) = rows.into_iter().find(|r| r.cost == target_cost) {
            tracing::info!(
                "Wall Pass 2 [scroll {}/15]: target_cost={} KETEMU di y={} | walls_on_page={:?}",
                scroll_idx,
                target_cost,
                hit.click_y,
                wall_costs_this_page
            );
            return Ok(Some(hit));
        }

        if let Some((res, cost)) = bottom_cost {
            if let Some((last_res, last_c)) = last_bottom {
                if res == last_res && cost == last_c {
                    same_cost += 1;
                    tracing::info!(
                        "Wall Pass 2 [scroll {}/15]: target_cost={} not here | bottom={:?} {} == last | same_cost={}",
                        scroll_idx,
                        target_cost,
                        res,
                        cost,
                        same_cost
                    );
                    if same_cost > 1 {
                        tracing::info!("Wall Pass 2: SameCost > 1 di scroll {}, target_cost={} tidak ada lagi", scroll_idx, target_cost);
                        break;
                    }
                } else {
                    tracing::info!(
                        "Wall Pass 2 [scroll {}/15]: target_cost={} not here | bottom={:?} {} != last ({:?} {}) | same_cost reset to 0",
                        scroll_idx,
                        target_cost,
                        res,
                        cost,
                        last_res,
                        last_c
                    );
                    same_cost = 0;
                }
            } else {
                tracing::info!(
                    "Wall Pass 2 [scroll {}/15]: target_cost={} not here | initial bottom={:?} {}",
                    scroll_idx,
                    target_cost,
                    res,
                    cost
                );
            }
            last_bottom = Some((res, cost));
        }

        if scroll_idx < 15 {
            let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(1000)).await?;
        }
    }

    Ok(None)
}

fn pick_action_bar_btn(
    screen: &xbemod_vision::Image,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    res: ResourceType,
) -> Option<xbemod_vision::Match> {
    let tpl = match res {
        ResourceType::Elixir => assets.wall_up_elix.as_ref(),
        ResourceType::Gold => assets.wall_up_gold.as_ref(),
        _ => None,
    }?;
    match_in_rect(screen, tpl, rect_bounds(roi.wall_action_bar_roi), WALL_BTN_MIN_CONF)
}

fn pick_confirm_btn(
    screen: &xbemod_vision::Image,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    res: ResourceType,
) -> Option<xbemod_vision::Match> {
    let tpl = match res {
        ResourceType::Elixir => assets.wall_confirm_elix.as_ref(),
        ResourceType::Gold => assets.wall_confirm_gold.as_ref(),
        _ => None,
    }?;
    match_in_rect(screen, tpl, rect_bounds(roi.wall_confirm_roi), WALL_BTN_MIN_CONF)
}

/// Jalankan fase khusus Upgrade Wall lewat Builder Menu (Main Village).
/// Mengembalikan `Ok(true)` bila minimal 1 segmen Wall berhasil di-upgrade.
pub async fn run_wall_upgrade(bot: &mut Bot) -> Result<bool> {
    let cfg = bot.auto_upgrade_config.clone();
    let wall_cfg = &cfg.walls;
    if !wall_cfg.enabled {
        return Ok(false);
    }
    if !wall_cfg.use_gold && !wall_cfg.use_elixir {
        tracing::info!("Wall Upgrade: skip (Use Gold & Use Elixir sama-sama OFF)");
        return Ok(false);
    }
    crate::control::check_control_or(&bot.control).await?;

    let has_gold_tpls = bot.auto_upgrade_assets.wall_up_gold.is_some()
        && bot.auto_upgrade_assets.wall_confirm_gold.is_some();
    let has_elix_tpls = bot.auto_upgrade_assets.wall_up_elix.is_some()
        && bot.auto_upgrade_assets.wall_confirm_elix.is_some();
    let allow_gold = wall_cfg.use_gold && has_gold_tpls;
    let allow_elix = wall_cfg.use_elixir && has_elix_tpls;

    if !allow_gold && !allow_elix {
        tracing::warn!(
            "Wall Upgrade: template walls/*.png belum lengkap (gold_ready={}, elix_ready={}), skip",
            has_gold_tpls,
            has_elix_tpls
        );
        return Ok(false);
    }

    let report = refresh_village_report(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        bot.auto_upgrade_ocr.borrow_mut(),
        &bot.screen_cfg,
    )
    .await?;
    bot.record_village_report(report.clone());
    if !report.ok || report.free_builders == 0 {
        tracing::info!(
            "Wall Upgrade: skip (builders={}/{}, report_ok={})",
            report.free_builders,
            report.total_builders,
            report.ok
        );
        return Ok(false);
    }

    let (mut gold, mut elixir) = (report.gold, report.elixir);
    let has_dark_hint = Some(report.dark > 0 || cfg.town_hall_level >= 7);

    tracing::info!(
        "=== Wall Upgrade START (G={} E={} | minG={} minE={} | useG={} useE={} | builders={}) ===",
        gold,
        elixir,
        wall_cfg.min_gold,
        wall_cfg.min_elixir,
        wall_cfg.use_gold,
        wall_cfg.use_elixir,
        report.free_builders
    );

    if !open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await?
        || !switch_builder_tab(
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
        tracing::warn!("Wall Upgrade: gagal membuka Builder Menu tab Buildings");
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(false);
    }

    refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;

    // Pass 1: Scroll dari atas ke bawah untuk mencatat semua cost Wall
    let mut discovered_costs: Vec<u32> = Vec::new();
    let mut same_cost = 0u32;
    let mut last_bottom: Option<(ResourceType, u64)> = None;

    for scroll_idx in 1..=15 {
        crate::control::check_control_or(&bot.control).await?;

        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (walls_on_page, bottom_cost) = {
            let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
            scan_wall_rows(
                &screen,
                &bot.auto_upgrade_roi,
                &mut ocr,
                &bot.auto_upgrade_assets,
            )?
        };
        let wall_costs_this_page: Vec<u32> = walls_on_page.iter().map(|w| w.cost).collect();
        for w in walls_on_page {
            discovered_costs.push(w.cost);
        }

        if let Some((res, cost)) = bottom_cost {
            if let Some((last_res, last_c)) = last_bottom {
                if res == last_res && cost == last_c {
                    same_cost += 1;
                    tracing::info!(
                        "Wall Pass 1 [scroll {}/15]: walls_on_page={:?} | bottom={:?} {} == last bottom | same_cost={}",
                        scroll_idx,
                        wall_costs_this_page,
                        res,
                        cost,
                        same_cost
                    );
                    if same_cost > 1 {
                        tracing::info!("Wall Pass 1: SameCost > 1 di scroll {}, selesai scan", scroll_idx);
                        break;
                    }
                } else {
                    tracing::info!(
                        "Wall Pass 1 [scroll {}/15]: walls_on_page={:?} | bottom={:?} {} != last ({:?} {}) | same_cost reset to 0",
                        scroll_idx,
                        wall_costs_this_page,
                        res,
                        cost,
                        last_res,
                        last_c
                    );
                    same_cost = 0;
                }
            } else {
                tracing::info!(
                    "Wall Pass 1 [scroll {}/15]: walls_on_page={:?} | initial bottom={:?} {}",
                    scroll_idx,
                    wall_costs_this_page,
                    res,
                    cost
                );
            }
            last_bottom = Some((res, cost));
        } else {
            tracing::info!(
                "Wall Pass 1 [scroll {}/15]: walls_on_page={:?} | bottom_cost=NONE",
                scroll_idx,
                wall_costs_this_page
            );
        }

        if scroll_idx < 15 {
            let (sx, sy_start, sy_end) = bot.auto_upgrade_roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(1000)).await?;
        }
    }

    if discovered_costs.is_empty() {
        tracing::info!("Wall Upgrade: tidak ada baris Wall di Builder Menu");
        close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await?;
        return Ok(false);
    }

    discovered_costs.sort_unstable();
    discovered_costs.dedup();
    tracing::info!(
        "Wall Pass 1: ditemukan variasi cost Wall = {:?} (G={}, E={})",
        discovered_costs,
        gold,
        elixir
    );

    // Early exit jika resource bahkan tidak cukup untuk Wall termurah
    if plan_wall_batch(
        discovered_costs[0],
        gold,
        elixir,
        wall_cfg,
        allow_gold,
        allow_elix,
        MAX_WALLS_PER_BATCH,
    )
    .is_none()
    {
        tracing::info!(
            "Wall Upgrade early exit: resource tidak cukup untuk Wall termurah (cost={}, G={} minG={}, E={} minE={})",
            discovered_costs[0],
            gold,
            wall_cfg.min_gold,
            elixir,
            wall_cfg.min_elixir
        );
        close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await?;
        return Ok(false);
    }

    // Reset daftar ke paling atas via pindah tab Lab -> Buildings
    if !reset_buildings_scroll_to_top(bot).await? {
        tracing::warn!("Wall Upgrade: gagal reset scroll via Lab -> Buildings");
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(false);
    }
    refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;

    // Pass 2: Loop upgrade mulai dari cost Wall termurah hingga resource mencapai batas min
    let mut total_upgraded: u64 = 0;
    let mut cost_idx = 0usize;
    let mut menu_open = true;

    for _batch in 0..MAX_WALL_BATCHES_PER_RUN {
        crate::control::check_control_or(&bot.control).await?;

        while cost_idx < discovered_costs.len()
            && plan_wall_batch(
                discovered_costs[cost_idx],
                gold,
                elixir,
                wall_cfg,
                allow_gold,
                allow_elix,
                MAX_WALLS_PER_BATCH,
            )
            .is_none()
        {
            cost_idx += 1;
        }
        if cost_idx >= discovered_costs.len() {
            break;
        }

        let target_cost = discovered_costs[cost_idx];
        let Some(plan) = plan_wall_batch(
            target_cost,
            gold,
            elixir,
            wall_cfg,
            allow_gold,
            allow_elix,
            MAX_WALLS_PER_BATCH,
        ) else {
            break;
        };

        let Some(row) = find_wall_row_in_buildings_scroll(bot, target_cost).await? else {
            tracing::info!(
                "Wall Pass 2: baris Wall cost={} tidak ditemukan lagi, lanjut tier berikutnya",
                target_cost
            );
            cost_idx += 1;
            if cost_idx < discovered_costs.len() {
                let _ = reset_buildings_scroll_to_top(bot).await?;
                refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;
            }
            continue;
        };

        // Klik baris Wall -> Builder Menu menutup dan Wall tersorot di map
        tap(&*bot.emulator, row.click_x, row.click_y).await?;
        menu_open = false;
        wait_ms(950).await;

        let map_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut chosen_res = plan.resource;
        let mut desired_count = plan.max_count;

        if pick_action_bar_btn(
            &map_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            chosen_res,
        )
        .is_none()
        {
            // Fallback ke Gold bila Wall level awal belum menerima Elixir
            if chosen_res == ResourceType::Elixir && allow_gold {
                if let Some(gold_plan) = plan_wall_batch(
                    target_cost,
                    gold,
                    0,
                    wall_cfg,
                    true,
                    false,
                    MAX_WALLS_PER_BATCH,
                ) {
                    if pick_action_bar_btn(
                        &map_screen,
                        &bot.auto_upgrade_assets,
                        &bot.auto_upgrade_roi,
                        ResourceType::Gold,
                    )
                    .is_some()
                    {
                        chosen_res = ResourceType::Gold;
                        desired_count = gold_plan.max_count;
                    }
                }
            }
        }

        if pick_action_bar_btn(
            &map_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            chosen_res,
        )
        .is_none()
        {
            tracing::warn!(
                "Wall Upgrade: tombol {:?} tidak ditemukan di wall_action_bar_roi {:?}",
                chosen_res,
                bot.auto_upgrade_roi.wall_action_bar_roi
            );
            let _ = click_away(&*bot.emulator).await;
            break;
        }

        let mut actual_count: u64 = 1;
        let mut used_upgrade_more = false;
        if desired_count > 1 {
            if let Some(more_tpl) = &bot.auto_upgrade_assets.wall_upgrade_more {
                if let Some(m) = match_in_rect(
                    &map_screen,
                    more_tpl,
                    rect_bounds(bot.auto_upgrade_roi.wall_action_bar_roi),
                    WALL_BTN_MIN_CONF,
                ) {
                    tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
                    wait_ms(450).await;
                    used_upgrade_more = true;

                    if let Some(add_tpl) = &bot.auto_upgrade_assets.wall_add_wall {
                        for _ in 1..desired_count {
                            crate::control::check_control_or(&bot.control).await?;
                            let add_screen = grab_screen(
                                &*bot.emulator,
                                &mut *bot.capture,
                                &bot.screenshot_path,
                            )
                            .await?;
                            if let Some(am) = match_in_rect(
                                &add_screen,
                                add_tpl,
                                rect_bounds(bot.auto_upgrade_roi.wall_action_bar_roi),
                                WALL_BTN_MIN_CONF,
                            ) {
                                tap_rect_random(&*bot.emulator, (am.x, am.y, am.w, am.h)).await?;
                                actual_count += 1;
                                wait_ms(280).await;
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Klik tombol up_with_elix / up_with_gold di bar bawah map
        let pre_up_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let Some(up_btn) = pick_action_bar_btn(
            &pre_up_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            chosen_res,
        ) else {
            tracing::warn!("Wall Upgrade: tombol {:?} hilang sebelum klik upgrade", chosen_res);
            let _ = click_away(&*bot.emulator).await;
            break;
        };
        tap_rect_random(&*bot.emulator, (up_btn.x, up_btn.y, up_btn.w, up_btn.h)).await?;
        wait_ms(550).await;

        let mut confirm_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut okay_clicked = false;
        let mut confirmed = false;

        if used_upgrade_more {
            if let Some(ok_tpl) = &bot.auto_upgrade_assets.wall_okay {
                if let Some(om) = match_in_rect(
                    &confirm_screen,
                    ok_tpl,
                    rect_bounds(bot.auto_upgrade_roi.wall_okay_roi),
                    WALL_BTN_MIN_CONF,
                ) {
                    if cfg.test_mode {
                        tracing::info!(
                            "[TEST MODE] Wall OK dialog cocok untuk {}x Wall (cost={}, {:?}), skip klik",
                            actual_count,
                            target_cost,
                            chosen_res
                        );
                        let _ = click_away(&*bot.emulator).await;
                        break;
                    }
                    tap_rect_random(&*bot.emulator, (om.x, om.y, om.w, om.h)).await?;
                    wait_ms(550).await;
                    okay_clicked = true;
                    confirm_screen =
                        grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                }
            }
        }

        if let Some(cm) = pick_confirm_btn(
            &confirm_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            chosen_res,
        ) {
            if cfg.test_mode {
                tracing::info!(
                    "[TEST MODE] Wall confirm dialog cocok untuk {}x Wall (cost={}, {:?}), skip klik",
                    actual_count,
                    target_cost,
                    chosen_res
                );
                let _ = click_away(&*bot.emulator).await;
                break;
            }
            tap_rect_random(&*bot.emulator, (cm.x, cm.y, cm.w, cm.h)).await?;
            wait_ms(500).await;
            confirmed = true;
        } else if okay_clicked {
            confirmed = true;
        }

        if !confirmed {
            tracing::warn!(
                "Wall Upgrade: popup konfirmasi (okay/confirm {:?}) tidak ditemukan, batal",
                chosen_res
            );
            let _ = click_away(&*bot.emulator).await;
            break;
        }

        let spent = actual_count.saturating_mul(target_cost as u64);
        match chosen_res {
            ResourceType::Elixir => elixir = elixir.saturating_sub(spent),
            ResourceType::Gold => gold = gold.saturating_sub(spent),
            _ => {}
        }
        total_upgraded += actual_count;
        bot.record_upgrade_spent(chosen_res, spent);

        let cost_txt = format!(
            "{} {:?}",
            crate::notify::format_number(spent),
            chosen_res
        );
        bot.notifier
            .notify_upgrade_started("Wall", &format!("{}x Wall", actual_count), &cost_txt);
        tracing::info!(
            "UPGRADE [Wall]: {}x Wall (unit_cost={}, total={}, sisa estimasi G={} E={})",
            actual_count,
            target_cost,
            cost_txt,
            gold,
            elixir
        );

        let _ = click_away(&*bot.emulator).await;
        wait_ms(300).await;

        // Cek apakah masih cukup untuk lanjut batch berikutnya
        let still_affordable = discovered_costs[cost_idx..].iter().any(|&c| {
            plan_wall_batch(
                c,
                gold,
                elixir,
                wall_cfg,
                allow_gold,
                allow_elix,
                MAX_WALLS_PER_BATCH,
            )
            .is_some()
        });
        if !still_affordable {
            break;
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
            tracing::warn!("Wall Upgrade: gagal buka ulang Builder Menu untuk batch berikutnya");
            break;
        }
        menu_open = true;
        if !reset_buildings_scroll_to_top(bot).await? {
            tracing::warn!("Wall Upgrade: gagal reset scroll Builder Menu untuk batch berikutnya");
            break;
        }
        refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;
    }

    if menu_open {
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_roi,
            &bot.screen_cfg,
        )
        .await;
    }
    if total_upgraded > 0 {
        // Beri jeda animasi UI/HUD settle sebelum read_village_report() berikutnya
        wait_ms(1000).await;
    }

    tracing::info!("=== Wall Upgrade DONE (total_upgraded={}) ===", total_upgraded);
    Ok(total_upgraded > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_wall_batch_prefers_elixir_first_and_respects_min_reserves() {
        let cfg = WallConfig {
            enabled: true,
            max_level: 17,
            use_gold: true,
            use_elixir: true,
            min_gold: 10_000_000,
            min_elixir: 2_000_000,
        };

        // Elixir: 8M - 2M = 6M -> 3 walls @ 2M; Gold: 16M - 10M = 6M -> 3 walls
        let p = plan_wall_batch(2_000_000, 16_000_000, 8_000_000, &cfg, true, true, 25)
            .expect("should pick elixir first");
        assert_eq!(p.resource, ResourceType::Elixir);
        assert_eq!(p.max_count, 3);

        // When elixir drops below min_elixir + cost, falls back to gold
        let p2 = plan_wall_batch(2_000_000, 16_000_000, 3_500_000, &cfg, true, true, 25)
            .expect("should fall back to gold");
        assert_eq!(p2.resource, ResourceType::Gold);
        assert_eq!(p2.max_count, 3);

        // When gold <= min_gold + cost and elixir <= min_elixir + cost -> early exit (None)
        assert!(plan_wall_batch(2_000_000, 11_999_999, 3_999_999, &cfg, true, true, 25).is_none());
    }

    #[test]
    fn plan_wall_batch_respects_individual_resource_toggles() {
        let gold_only = WallConfig {
            enabled: true,
            max_level: 17,
            use_gold: true,
            use_elixir: false,
            min_gold: 0,
            min_elixir: 0,
        };
        let p = plan_wall_batch(1_000_000, 2_500_000, 10_000_000, &gold_only, true, true, 25)
            .expect("gold only");
        assert_eq!(p.resource, ResourceType::Gold);
        assert_eq!(p.max_count, 2);

        let none_enabled = WallConfig {
            enabled: true,
            max_level: 17,
            use_gold: false,
            use_elixir: false,
            min_gold: 0,
            min_elixir: 0,
        };
        assert!(
            plan_wall_batch(1_000_000, 10_000_000, 10_000_000, &none_enabled, true, true, 25)
                .is_none()
        );
    }
}