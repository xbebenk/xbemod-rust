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
    close_builder_menu, is_goblin_builder_in_main, is_goblin_builder_in_menu,
    is_second_goblin_hat, open_main_builder, refresh_village_report, switch_builder_tab,
};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{ResourceType, UpgradeTab};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::auto_upgrade::vision::{read_drawer_resources, scan_wall_rows, WallRow};
use crate::bot::Bot;
use crate::helpers::click::{click_away, tap, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_all_in_rect, match_in_rect, rect_bounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{detect_screen, ScreenStep};
use anyhow::Result;
use std::collections::HashSet;
use std::time::Duration;
use xbemod_common::WallConfig;
use xbemod_vision::ColorAnalyzer;

const MAX_WALL_BATCHES_PER_RUN: u32 = 25;
const MAX_WALLS_PER_BATCH: u64 = 25;
const WALL_BTN_MIN_CONF: f32 = 0.80;
const WALL_ADD_10_EXCLUDE_CONF: f32 = 0.78;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallBatchPlan {
    pub resource: ResourceType,
    pub max_count: u64,
}

/// Cache daftar cost Wall terakhir yang ditemukan di Builder Menu (per village per akun).
/// Dipakai untuk skip membuka Builder Menu saat resource masih di bawah harga Wall termurah.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WallCostCache {
    /// Daftar cost unik Wall yang tersedia (ascending). Kosong = tidak ada baris Wall tersisa.
    pub costs: Vec<u32>,
    /// Tier cost yang terbukti menolak Elixir (Gold-only).
    pub elix_unsupported_costs: HashSet<u32>,
}

pub fn main_cache_allows_upgrade(
    cache: &WallCostCache,
    gold: u64,
    elixir: u64,
    cfg: &WallConfig,
    allow_gold: bool,
    allow_elix: bool,
) -> bool {
    cache.costs.iter().any(|&c| {
        let elix_ok = allow_elix && !cache.elix_unsupported_costs.contains(&c);
        plan_wall_batch(c, gold, elixir, cfg, allow_gold, elix_ok, MAX_WALLS_PER_BATCH).is_some()
    })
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

enum WallScrollSearch {
    Found(WallRow),
    NotFound { last_page_rows: Vec<WallRow> },
}

async fn find_wall_row_in_buildings_scroll(
    bot: &mut Bot,
    target_cost: u32,
) -> Result<WallScrollSearch> {
    let mut same_cost = 0u32;
    let mut last_bottom: Option<(ResourceType, u64)> = None;
    let mut last_page_rows: Vec<WallRow> = Vec::new();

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
        if let Some(hit) = rows.iter().find(|r| r.cost == target_cost).cloned() {
            tracing::info!(
                "Wall Pass 2 [scroll {}/15]: target_cost={} FOUND at y={} | walls_on_page={:?}",
                scroll_idx,
                target_cost,
                hit.click_y,
                wall_costs_this_page
            );
            return Ok(WallScrollSearch::Found(hit));
        }
        last_page_rows = rows;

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
                        tracing::info!("Wall Pass 2: SameCost > 1 at scroll {}, target_cost={} no longer present", scroll_idx, target_cost);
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

    Ok(WallScrollSearch::NotFound { last_page_rows })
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

/// Cari semua tombol `add_wall` (`+`) di `wall_action_bar_roi` lalu pilih kandidat paling kanan.
/// Di CoC (Main & BB), bila `+10` dan `+1` sama-sama muncul, `+10` selalu di kiri dan `+1` di kanan.
pub fn pick_add_wall_1_btn(
    screen: &xbemod_vision::Image,
    add_1_tpl: &xbemod_vision::Template,
    add_10_tpl: Option<&xbemod_vision::Template>,
    action_bar_roi: (i32, i32, u32, u32),
    min_conf: f32,
    tag: &str,
    step_idx: u64,
    total_steps: u64,
) -> Option<xbemod_vision::Match> {
    let bounds = rect_bounds(action_bar_roi);
    let hits_1 = match_all_in_rect(screen, add_1_tpl, bounds, min_conf);
    if hits_1.is_empty() {
        tracing::info!(
            "{} add_wall_1 [{}/{}]: not found in {:?} (min_conf={:.2})",
            tag,
            step_idx,
            total_steps,
            action_bar_roi,
            min_conf
        );
        return None;
    }

    let hits_10 = add_10_tpl
        .map(|t10| match_all_in_rect(screen, t10, bounds, WALL_ADD_10_EXCLUDE_CONF))
        .unwrap_or_default();

    let mut valid: Vec<xbemod_vision::Match> = Vec::new();
    let mut excluded: Vec<String> = Vec::new();
    for m in hits_1 {
        let m_cx = m.x as i32 + m.w as i32 / 2;
        let m_cy = m.y as i32 + m.h as i32 / 2;
        let near_10 = hits_10.iter().find(|m10| {
            let cx10 = m10.x as i32 + m10.w as i32 / 2;
            let cy10 = m10.y as i32 + m10.h as i32 / 2;
            (m_cy - cy10).abs() <= 14 && (m_cx - cx10).abs() <= 24
        });
        if let Some(m10) = near_10 {
            excluded.push(format!(
                "({},{})@{:.2}~+10({},{})@{:.2}",
                m.x, m.y, m.confidence, m10.x, m10.y, m10.confidence
            ));
        } else {
            valid.push(m);
        }
    }

    if valid.is_empty() {
        tracing::info!(
            "{} add_wall_1 [{}/{}]: all candidates filtered by +10 {:?}, safe skip",
            tag,
            step_idx,
            total_steps,
            excluded
        );
        return None;
    }

    valid.sort_by(|a, b| {
        if (a.y as i32 - b.y as i32).abs() > 20 {
            a.y.cmp(&b.y)
        } else {
            a.x.cmp(&b.x)
        }
        .then_with(|| a.confidence.total_cmp(&b.confidence))
    });
    let valid_dbg: Vec<String> = valid
        .iter()
        .map(|m| format!("({},{},{}x{})@{:.2}", m.x, m.y, m.w, m.h, m.confidence))
        .collect();
    let chosen = valid.pop()?;
    tracing::info!(
        "{} add_wall_1 [{}/{}]: valid={:?} excluded_10={:?} -> pilih ({},{},{}x{}) conf={:.2}",
        tag,
        step_idx,
        total_steps,
        valid_dbg,
        excluded,
        chosen.x,
        chosen.y,
        chosen.w,
        chosen.h,
        chosen.confidence
    );
    Some(chosen)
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
            "Wall Upgrade: walls/*.png templates incomplete (gold_ready={}, elix_ready={}), skipping",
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
    if report.free_builders <= 1 {
        let main_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(conf) = is_goblin_builder_in_main(
            &main_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        ) {
            tracing::info!(
                "Wall Upgrade: skip (Goblin Builder active on MainScreen conf={:.2} with free_builders={})",
                conf,
                report.free_builders
            );
            return Ok(false);
        }
    }

    let (mut gold, mut elixir) = (report.gold, report.elixir);
    let has_dark_hint = Some(report.dark > 0 || cfg.town_hall_level >= 7);

    if let Some(cache) = bot.main_wall_cache.as_ref() {
        if !main_cache_allows_upgrade(cache, gold, elixir, wall_cfg, allow_gold, allow_elix) {
            tracing::info!(
                "Wall Upgrade skip (cached): insufficient resources / no Wall (cached_costs={:?}, G={} minG={}, E={} minE={})",
                cache.costs,
                gold,
                wall_cfg.min_gold,
                elixir,
                wall_cfg.min_elixir
            );
            return Ok(false);
        }
    }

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
        tracing::warn!("Wall Upgrade: failed to open Builder Menu Buildings tab");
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

    if report.free_builders <= 1 {
        let menu_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let menu_hit = is_goblin_builder_in_menu(
            &menu_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
        );
        let hat_hit = menu_hit.is_none()
            && is_second_goblin_hat(&menu_screen, &bot.auto_upgrade_roi).await;
        if menu_hit.is_some() || hat_hit {
            tracing::info!(
                "Wall Upgrade: skip (Goblin Builder detected in BuilderMenu menu={:?} hat={} with free_builders={})",
                menu_hit,
                hat_hit,
                report.free_builders
            );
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
    }

    refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;

    // Pass 1: Scroll dari atas ke bawah untuk mencatat semua cost Wall
    let mut discovered_costs: Vec<u32> = Vec::new();
    let mut last_page_costs: Vec<u32> = Vec::new();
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
        last_page_costs = wall_costs_this_page.clone();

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
                        tracing::info!("Wall Pass 1: SameCost > 1 at scroll {}, scan finished", scroll_idx);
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
        tracing::info!("Wall Upgrade: no Wall row in Builder Menu");
        bot.main_wall_cache = Some(WallCostCache::default());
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
    let mut elix_unsupported_costs: HashSet<u32> = bot
        .main_wall_cache
        .as_ref()
        .map(|c| {
            c.elix_unsupported_costs
                .iter()
                .copied()
                .filter(|cost| discovered_costs.contains(cost))
                .collect()
        })
        .unwrap_or_default();
    let cache_snapshot = WallCostCache {
        costs: discovered_costs.clone(),
        elix_unsupported_costs: elix_unsupported_costs.clone(),
    };
    bot.main_wall_cache = Some(cache_snapshot.clone());
    tracing::info!(
        "Wall Pass 1: found Wall cost tiers = {:?} (G={}, E={})",
        discovered_costs,
        gold,
        elixir
    );

    // Early exit jika resource belum cukup untuk tier Wall manapun
    if !main_cache_allows_upgrade(
        &cache_snapshot,
        gold,
        elixir,
        wall_cfg,
        allow_gold,
        allow_elix,
    ) {
        tracing::info!(
            "Wall Upgrade early exit: insufficient resources for any Wall tier (costs={:?}, G={} minG={}, E={} minE={})",
            discovered_costs,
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

    // Jika seluruh variasi cost Wall sudah terlihat di halaman terakhir Pass 1,
    // lewati reset scroll Lab -> Buildings agar Pass 2 langsung lanjut di layar ini.
    let all_on_last_page = !discovered_costs.is_empty()
        && discovered_costs.iter().all(|c| last_page_costs.contains(c));
    if all_on_last_page {
        tracing::info!(
            "Wall Pass 1: all Wall candidates {:?} already on last page {:?} -> skipping Lab->Buildings reset",
            discovered_costs,
            last_page_costs
        );
    } else if !reset_buildings_scroll_to_top(bot).await? {
        tracing::warn!("Wall Upgrade: failed to reset scroll via Lab -> Buildings");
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
    let mut pending_row: Option<(u32, WallRow)> = None;

    for _batch in 0..MAX_WALL_BATCHES_PER_RUN {
        crate::control::check_control_or(&bot.control).await?;

        while cost_idx < discovered_costs.len() {
            let c = discovered_costs[cost_idx];
            let elix_ok = allow_elix && !elix_unsupported_costs.contains(&c);
            if plan_wall_batch(
                c,
                gold,
                elixir,
                wall_cfg,
                allow_gold,
                elix_ok,
                MAX_WALLS_PER_BATCH,
            )
            .is_some()
            {
                break;
            }
            cost_idx += 1;
        }
        if cost_idx >= discovered_costs.len() {
            break;
        }

        let target_cost = discovered_costs[cost_idx];
        let elix_ok = allow_elix && !elix_unsupported_costs.contains(&target_cost);
        let Some(plan) = plan_wall_batch(
            target_cost,
            gold,
            elixir,
            wall_cfg,
            allow_gold,
            elix_ok,
            MAX_WALLS_PER_BATCH,
        ) else {
            break;
        };

        let row = if let Some((_, pr)) = pending_row.take().filter(|(pc, _)| *pc == target_cost) {
            tracing::info!(
                "Wall Pass 2: tapping target_cost={} directly from last page (y={}) without re-scrolling",
                target_cost,
                pr.click_y
            );
            pr
        } else {
            match find_wall_row_in_buildings_scroll(bot, target_cost).await? {
                WallScrollSearch::Found(r) => r,
                WallScrollSearch::NotFound { last_page_rows } => {
                    tracing::info!(
                        "Wall Pass 2: Wall row cost={} no longer found, moving to next tier",
                        target_cost
                    );
                    if let Some(ref mut c) = bot.main_wall_cache {
                        c.costs.retain(|&x| x != target_cost);
                    }
                    cost_idx += 1;
                    refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;
                    while cost_idx < discovered_costs.len() {
                        let c = discovered_costs[cost_idx];
                        let e_ok = allow_elix && !elix_unsupported_costs.contains(&c);
                        if plan_wall_batch(
                            c,
                            gold,
                            elixir,
                            wall_cfg,
                            allow_gold,
                            e_ok,
                            MAX_WALLS_PER_BATCH,
                        )
                        .is_some()
                        {
                            break;
                        }
                        cost_idx += 1;
                    }
                    if cost_idx < discovered_costs.len() {
                        let next_cost = discovered_costs[cost_idx];
                        if let Some(next_row) =
                            last_page_rows.into_iter().find(|r| r.cost == next_cost)
                        {
                            tracing::info!(
                                "Wall Pass 2: next tier cost={} already visible on last page (y={}) -> skipping Lab->Buildings reset",
                                next_cost,
                                next_row.click_y
                            );
                            pending_row = Some((next_cost, next_row));
                        } else {
                            let _ = reset_buildings_scroll_to_top(bot).await?;
                            refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;
                        }
                    }
                    continue;
                }
            }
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
            if chosen_res == ResourceType::Elixir {
                elix_unsupported_costs.insert(target_cost);
                if let Some(ref mut c) = bot.main_wall_cache {
                    c.elix_unsupported_costs.insert(target_cost);
                }
                if allow_gold {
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
                "Wall Upgrade: button {:?} not found in wall_action_bar_roi {:?}",
                chosen_res,
                bot.auto_upgrade_roi.wall_action_bar_roi
            );
            let analyzer = ColorAnalyzer::new();
            let cur_step = detect_screen(&analyzer, &map_screen, &bot.screen_cfg);
            if cur_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if cur_step != ScreenStep::MainScreen {
                let _ = click_away(&*bot.emulator).await;
            }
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

                    if let Some(add_tpl) = &bot.auto_upgrade_assets.wall_add_wall_1 {
                        let total_steps = desired_count.saturating_sub(1);
                        for step_idx in 1..desired_count {
                            crate::control::check_control_or(&bot.control).await?;
                            let add_screen = grab_screen(
                                &*bot.emulator,
                                &mut *bot.capture,
                                &bot.screenshot_path,
                            )
                            .await?;
                            if let Some(am) = pick_add_wall_1_btn(
                                &add_screen,
                                add_tpl,
                                bot.auto_upgrade_assets.wall_add_wall_10.as_ref(),
                                bot.auto_upgrade_roi.wall_action_bar_roi,
                                WALL_BTN_MIN_CONF,
                                "Wall",
                                step_idx,
                                total_steps,
                            ) {
                                tap_rect_random(&*bot.emulator, (am.x, am.y, am.w, am.h)).await?;
                                actual_count += 1;
                                wait_ms(280).await;
                            } else {
                                tracing::info!(
                                    "Wall add_wall stopped at step {} (actual_count={})",
                                    step_idx,
                                    actual_count
                                );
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
            tracing::warn!("Wall Upgrade: button {:?} disappeared before clicking upgrade", chosen_res);
            let analyzer = ColorAnalyzer::new();
            let cur_step = detect_screen(&analyzer, &pre_up_screen, &bot.screen_cfg);
            if cur_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if cur_step != ScreenStep::MainScreen {
                let _ = click_away(&*bot.emulator).await;
            }
            break;
        };
        tap_rect_random(&*bot.emulator, (up_btn.x, up_btn.y, up_btn.w, up_btn.h)).await?;
        wait_ms(550).await;

        let mut confirm_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut okay_clicked = false;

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
                            "[TEST MODE] Wall OK dialog matched for {}x Wall (cost={}, {:?}), skipping click",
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

        if okay_clicked {
            // Multi-wall: tidak membuka UpgradeWindow kedua; setelah OK langsung kembali ke BuilderMenu / MainScreen.
            let analyzer = ColorAnalyzer::new();
            let post_step = detect_screen(&analyzer, &confirm_screen, &bot.screen_cfg);
            if post_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if post_step == ScreenStep::MainScreen {
                menu_open = false;
            } else {
                tracing::warn!(
                    "Wall Upgrade: screen became {:?} after clicking OK dialog (not BuilderMenu/MainScreen), aborting & closing popup",
                    post_step
                );
                let _ = click_away(&*bot.emulator).await;
                wait_ms(400).await;
                break;
            }
        } else if let Some(cm) = pick_confirm_btn(
            &confirm_screen,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            chosen_res,
        ) {
            if cfg.test_mode {
                tracing::info!(
                    "[TEST MODE] Wall confirm dialog matched for {}x Wall (cost={}, {:?}), skipping click",
                    actual_count,
                    target_cost,
                    chosen_res
                );
                let _ = click_away(&*bot.emulator).await;
                break;
            }
            tap_rect_random(&*bot.emulator, (cm.x, cm.y, cm.w, cm.h)).await?;
            wait_ms(500).await;
            let analyzer = ColorAnalyzer::new();
            if let Ok(s_after) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                menu_open = detect_screen(&analyzer, &s_after, &bot.screen_cfg) == ScreenStep::BuilderMenu;
            }
        } else {
            tracing::warn!(
                "Wall Upgrade: confirm popup (okay/confirm {:?}) not found, aborting",
                chosen_res
            );
            let analyzer = ColorAnalyzer::new();
            let cur_step = detect_screen(&analyzer, &confirm_screen, &bot.screen_cfg);
            if cur_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if cur_step != ScreenStep::MainScreen {
                let _ = click_away(&*bot.emulator).await;
            }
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
            "UPGRADE [Wall]: {}x Wall (unit_cost={}, total={}, est. left G={} E={})",
            actual_count,
            target_cost,
            cost_txt,
            gold,
            elixir
        );

        wait_ms(300).await;

        // Cek apakah masih cukup untuk lanjut batch berikutnya
        let still_affordable = discovered_costs[cost_idx..].iter().any(|&c| {
            let e_ok = allow_elix && !elix_unsupported_costs.contains(&c);
            plan_wall_batch(
                c,
                gold,
                elixir,
                wall_cfg,
                allow_gold,
                e_ok,
                MAX_WALLS_PER_BATCH,
            )
            .is_some()
        });
        if !still_affordable {
            break;
        }

        let was_menu_open = menu_open;
        if !menu_open {
            if !open_main_builder(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.auto_upgrade_roi,
                &bot.screen_cfg,
            )
            .await?
            {
                tracing::warn!("Wall Upgrade: failed to reopen Builder Menu for next batch");
                break;
            }
            menu_open = true;
        }
        refresh_drawer_gold_elix(bot, has_dark_hint, &mut gold, &mut elixir).await;
        if was_menu_open {
            if let Some(next_cost) = discovered_costs[cost_idx..].iter().copied().find(|&c| {
                let e_ok = allow_elix && !elix_unsupported_costs.contains(&c);
                plan_wall_batch(
                    c,
                    gold,
                    elixir,
                    wall_cfg,
                    allow_gold,
                    e_ok,
                    MAX_WALLS_PER_BATCH,
                )
                .is_some()
            }) {
                if let Ok(cur_screen) =
                    grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await
                {
                    let rows = {
                        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
                        scan_wall_rows(
                            &cur_screen,
                            &bot.auto_upgrade_roi,
                            &mut ocr,
                            &bot.auto_upgrade_assets,
                        )
                        .map(|(r, _)| r)
                        .unwrap_or_default()
                    };
                    if let Some(hit) = rows.into_iter().find(|r| r.cost == next_cost) {
                        tracing::info!(
                            "Wall Pass 2: target_cost={} still visible on current screen (y={}) -> skipping Lab->Buildings reset",
                            next_cost,
                            hit.click_y
                        );
                        pending_row = Some((next_cost, hit));
                        continue;
                    }
                }
            }
        }
        if !reset_buildings_scroll_to_top(bot).await? {
            tracing::warn!("Wall Upgrade: failed to reset Builder Menu scroll for next batch");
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

    #[test]
    fn pick_add_wall_1_excludes_plus10_even_with_higher_conf() {
        use xbemod_vision::{ImageBuf, Template};

        let mut screen = ImageBuf::from_pixel(520, 200, image::Rgba([30, 35, 45, 255]));
        let mut tpl_1_img = ImageBuf::new(24, 12);
        let mut tpl_10_img = ImageBuf::new(30, 12);
        for y in 0..12u32 {
            for x in 0..24u32 {
                let r = ((x * 19 + y * 7) % 256) as u8;
                let g = ((y * 23 + x * 5) % 256) as u8;
                let b = (((x + y) * 13) % 256) as u8;
                let px = image::Rgba([r, g, b, 255]);
                tpl_1_img.put_pixel(x, y, px);
                // Tombol +10 di kanan/atas (360, 40): prefix 24px identik 100%
                screen.put_pixel(360 + x, 40 + y, px);
                // Tombol +1 di (260, 140): sedikit berbeda 1px agar conf < +10 jika tidak di-exclude
                let px_1 = if x == 0 && y == 0 {
                    image::Rgba([255 - r, g, b, 255])
                } else {
                    px
                };
                screen.put_pixel(260 + x, 140 + y, px_1);
            }
            for x in 0..30u32 {
                let px10 = if x < 24 {
                    *tpl_1_img.get_pixel(x, y)
                } else {
                    image::Rgba([250, ((x * 17 + y) % 256) as u8, 45, 255])
                };
                tpl_10_img.put_pixel(x, y, px10);
                screen.put_pixel(360 + x, 40 + y, px10);
            }
        }
        let tpl_1 = Template::from_image(tpl_1_img).with_scales(vec![1.0]);
        let tpl_10 = Template::from_image(tpl_10_img).with_scales(vec![1.0]);
        let picked = pick_add_wall_1_btn(
            &screen,
            &tpl_1,
            Some(&tpl_10),
            (100, 20, 360, 160),
            0.80,
            "Test",
            1,
            3,
        )
        .expect("should pick +1 and exclude +10");
        assert_eq!((picked.x, picked.y), (260, 140));
    }

    #[test]
    fn main_cache_allows_upgrade_skips_when_resources_below_cached_min() {
        let cfg = WallConfig {
            enabled: true,
            max_level: 17,
            use_gold: true,
            use_elixir: true,
            min_gold: 100_000,
            min_elixir: 100_000,
        };
        let empty = WallCostCache::default();
        assert!(!main_cache_allows_upgrade(&empty, 10_000_000, 10_000_000, &cfg, true, true));

        let mut unsupported = HashSet::new();
        unsupported.insert(50_000);
        let cache = WallCostCache {
            costs: vec![50_000, 1_000_000],
            elix_unsupported_costs: unsupported,
        };
        // Gold 120k (< 100k + 50k), Elixir 500k (blocked on 50k and < 100k + 1M) -> skip!
        assert!(!main_cache_allows_upgrade(&cache, 120_000, 500_000, &cfg, true, true));
        // Elixir reaches 1.1M -> allow!
        assert!(main_cache_allows_upgrade(&cache, 120_000, 1_100_000, &cfg, true, true));
        // Gold reaches 150k -> allow 50k Gold-only tier!
        assert!(main_cache_allows_upgrade(&cache, 150_000, 120_000, &cfg, true, true));
    }
}