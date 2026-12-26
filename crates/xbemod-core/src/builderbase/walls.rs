//! Dedicated Builder Base Wall Upgrade runner (berjalan sebelum `run_builder_base_upgrade`).
//!
//! Mengadopsi alur 2-pass Main Village `auto_upgrade::walls` dengan penyesuaian BB:
//! - Scroll Builder Menu maksimal `8` halaman.
//! - Template action bar khusus BB (`assets/templates/builderbase/upgrade/walls/*`).
//! - `wall_action_bar_roi` & `wall_okay_roi` (+ `upgrade_wall_okay.png`) sama seperti Main Village.
//! - Konfirmasi menunggu `ScreenStep::UpgradeWindow` (`upgrade_window_bb`), mencari
//!   `upgrade_button_gold/elix.png` di `bb_roi.upgrade_button_search_rect`, lalu tap
//!   safe rect `(m.x - 150, m.y - 25, 95, 50)` agar tidak menyentuh tombol Layout Editor.

use crate::auto_upgrade::actions::close_builder_menu;
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{ResourceType, UpgradeTab};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::auto_upgrade::vision::{read_drawer_resources, scan_wall_rows, WallRow};
use crate::auto_upgrade::walls::{plan_wall_batch, WallBatchPlan, WallCostCache};
use crate::bot::Bot;
use crate::builderbase::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::builderbase::upgrade::{
    load_bb_upgrade_assets, open_bb_builder_menu, read_bb_report_from_image, switch_bb_tab,
};
use crate::helpers::click::{click_away, tap, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_all_in_rect, match_in_rect, rect_bounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{detect_screen, dismiss_screen_step_with_image, ScreenStep};
use anyhow::Result;
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_common::WallConfig;
use xbemod_vision::{ColorAnalyzer, Match, Template};

const MAX_BB_WALL_SCROLLS: usize = 8;
const MAX_BB_WALL_BATCHES_PER_RUN: u32 = 25;
const MAX_BB_WALLS_PER_BATCH: u64 = 25;
const WALL_BTN_MIN_CONF: f32 = 0.80;
const WALL_ADD_10_EXCLUDE_CONF: f32 = 0.78;
const CONFIRM_BTN_MIN_CONF: f32 = 0.78;
/// Di Builder Base, Wall level 1-6 (150k, 240k, dst.) hanya bisa di-upgrade pakai Builder Gold.
/// Builder Elixir baru terbuka mulai Wall level 7 (>= 400_000).
const BB_WALL_MIN_ELIXIR_COST: u32 = 400_000;

struct BbWallAssets {
    up_gold: Option<Template>,
    up_elix: Option<Template>,
    upgrade_more: Option<Template>,
    add_wall_1: Option<Template>,
    add_wall_10: Option<Template>,
    confirm_gold: Option<Template>,
    confirm_elix: Option<Template>,
}

fn load_opt_template(path_str: &str) -> Option<Template> {
    let p = Path::new(path_str);
    if !xbemod_vision::assets::exists(p) {
        return None;
    }
    Template::load(p).ok()
}

fn load_bb_wall_assets() -> BbWallAssets {
    BbWallAssets {
        up_gold: load_opt_template(asset_paths::WALL_UP_GOLD),
        up_elix: load_opt_template(asset_paths::WALL_UP_ELIX),
        upgrade_more: load_opt_template(asset_paths::WALL_UPGRADE_MORE),
        add_wall_1: load_opt_template(asset_paths::WALL_ADD_WALL_1),
        add_wall_10: load_opt_template(asset_paths::WALL_ADD_WALL_10),
        confirm_gold: load_opt_template(asset_paths::UPGRADE_BUTTON_GOLD),
        confirm_elix: load_opt_template(asset_paths::UPGRADE_BUTTON_ELIX),
    }
}

fn pick_bb_add_wall_1_btn(
    screen: &xbemod_vision::Image,
    add_1_tpl: &Template,
    add_10_tpl: Option<&Template>,
    action_bar_roi: (i32, i32, u32, u32),
    min_conf: f32,
    step_idx: u64,
    total_steps: u64,
) -> Option<Match> {
    let bounds = rect_bounds(action_bar_roi);
    let hits_1 = match_all_in_rect(screen, add_1_tpl, bounds, min_conf);
    if hits_1.is_empty() {
        tracing::info!(
            "BB Wall add_wall_1 [{}/{}]: tidak ditemukan di {:?} (min_conf={:.2})",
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

    let mut valid: Vec<Match> = Vec::new();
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
            "BB Wall add_wall_1 [{}/{}]: semua kandidat tersaring +10 {:?}, skip aman",
            step_idx,
            total_steps,
            excluded
        );
        return None;
    }

    // Urutkan bottom-then-rightmost: jika beda baris (> 20px) pilih paling bawah; jika sejajar pilih paling kanan.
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
        "BB Wall add_wall_1 [{}/{}]: valid={:?} excluded_10={:?} -> pilih ({},{},{}x{}) conf={:.2}",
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

fn plan_bb_wall_batch(
    unit_cost: u32,
    gold: u64,
    elixir: u64,
    cfg: &WallConfig,
    allow_gold: bool,
    allow_elix: bool,
    elix_unsupported_costs: &HashSet<u32>,
) -> Option<WallBatchPlan> {
    let elix_ok = allow_elix
        && unit_cost >= BB_WALL_MIN_ELIXIR_COST
        && !elix_unsupported_costs.contains(&unit_cost);
    plan_wall_batch(
        unit_cost,
        gold,
        elixir,
        cfg,
        allow_gold,
        elix_ok,
        MAX_BB_WALLS_PER_BATCH,
    )
}

fn bb_cache_allows_upgrade(
    cache: &WallCostCache,
    gold: u64,
    elixir: u64,
    cfg: &WallConfig,
    allow_gold: bool,
    allow_elix: bool,
) -> bool {
    cache.costs.iter().any(|&c| {
        plan_bb_wall_batch(
            c,
            gold,
            elixir,
            cfg,
            allow_gold,
            allow_elix,
            &cache.elix_unsupported_costs,
        )
        .is_some()
    })
}

/// Restrict BB `up_with_gold` / `up_with_elix` (`10x10`) search to the bottom action button row (`y >= 590`),
/// preventing false matches on upper wall icons (e.g. `(408,536)` vs real Gold button `(315,637)`).
const BB_WALL_UP_BTN_MIN_Y: i32 = 590;

fn bb_wall_up_btn_roi(base: (i32, i32, u32, u32)) -> (i32, i32, u32, u32) {
    let bottom = (base.1 + base.3 as i32).max(690);
    let y0 = base.1.max(BB_WALL_UP_BTN_MIN_Y);
    (base.0, y0, base.2, (bottom - y0).max(1) as u32)
}

fn pick_action_bar_btn(
    screen: &xbemod_vision::Image,
    wall_assets: &BbWallAssets,
    roi: &AutoUpgradeRoiConfig,
    res: ResourceType,
) -> Option<Match> {
    let tpl = match res {
        ResourceType::Elixir => wall_assets.up_elix.as_ref(),
        ResourceType::Gold => wall_assets.up_gold.as_ref(),
        _ => None,
    }?;
    let eff = bb_wall_up_btn_roi(roi.wall_action_bar_roi);
    match_in_rect(screen, tpl, rect_bounds(eff), WALL_BTN_MIN_CONF)
}

fn pick_bb_confirm_btn(
    screen: &xbemod_vision::Image,
    wall_assets: &BbWallAssets,
    bb_roi: &BuilderBaseRoiConfig,
    res: ResourceType,
) -> Option<Match> {
    let tpl = match res {
        ResourceType::Elixir => wall_assets.confirm_elix.as_ref(),
        ResourceType::Gold => wall_assets.confirm_gold.as_ref(),
        _ => None,
    }?;
    match_in_rect(
        screen,
        tpl,
        rect_bounds(bb_roi.upgrade_button_search_rect),
        CONFIRM_BTN_MIN_CONF,
    )
}

async fn wait_bb_upgrade_window(
    bot: &mut Bot,
    timeout: Duration,
) -> Result<(Option<xbemod_vision::Image>, ScreenStep)> {
    let analyzer = ColorAnalyzer::new();
    let deadline = Instant::now() + timeout;
    loop {
        crate::control::check_control_or(&bot.control).await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
        if step == ScreenStep::UpgradeWindow {
            tracing::info!("BB Wall wait_bb_upgrade_window: matched ScreenStep::UpgradeWindow");
            return Ok((Some(screen), step));
        }
        if Instant::now() >= deadline {
            let dbg_dir = xbemod_common::logs_path("builderbase_crops");
            let _ = std::fs::create_dir_all(&dbg_dir);
            let saved = screen.save(dbg_dir.join("bb_wall_wait_timeout.png")).is_ok();
            tracing::warn!(
                "BB Wall wait_bb_upgrade_window: TIMEOUT after {:?} | last_step={:?} | saved_timeout={}",
                timeout,
                step,
                saved
            );
            return Ok((None, step));
        }
        wait_ms(200).await;
    }
}

async fn refresh_bb_drawer_resources(
    bot: &mut Bot,
    roi: &AutoUpgradeRoiConfig,
    gold: &mut u64,
    elixir: &mut u64,
    allow_decrease: bool,
) {
    if let Ok(screen) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
        let ocr = bot.auto_upgrade_ocr.borrow();
        if let Some((g, e, _)) = read_drawer_resources(&screen, &ocr, roi, Some(false)) {
            if allow_decrease {
                tracing::info!(
                    "BB Wall drawer res: BG={} BE={} (prev BG={} BE={})",
                    g, e, *gold, *elixir
                );
                *gold = g;
                *elixir = e;
            } else {
                // Di Pass 2, saldo sudah dihitung eksak via saturating_sub(spent).
                // Jangan biarkan glitch OCR (misal 3.3M terbaca 650k) menurunkan saldo!
                if g >= *gold {
                    *gold = g;
                } else {
                    tracing::info!(
                        "BB Wall drawer res: abaikan drop OCR BG {} -> {} (pakai estimasi eksak)",
                        *gold, g
                    );
                }
                if e >= *elixir {
                    *elixir = e;
                } else {
                    tracing::info!(
                        "BB Wall drawer res: abaikan drop OCR BE {} -> {} (pakai estimasi eksak)",
                        *elixir, e
                    );
                }
            }
        }
    }
}

async fn reset_bb_buildings_scroll_to_top(
    bot: &mut Bot,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
) -> Result<bool> {
    if !switch_bb_tab(bot, assets, roi, UpgradeTab::Laboratory).await? {
        return Ok(false);
    }
    crate::control::sleep_control(Duration::from_millis(300)).await?;
    switch_bb_tab(bot, assets, roi, UpgradeTab::Buildings).await
}

enum BbWallScrollSearch {
    Found(WallRow),
    NotFound { last_page_rows: Vec<WallRow> },
}

async fn find_bb_wall_row_in_scroll(
    bot: &mut Bot,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    target_cost: u32,
) -> Result<BbWallScrollSearch> {
    let mut same_cost = 0u32;
    let mut last_bottom: Option<(ResourceType, u64)> = None;
    let mut last_page_rows: Vec<WallRow> = Vec::new();

    for scroll_idx in 1..=MAX_BB_WALL_SCROLLS {
        crate::control::check_control_or(&bot.control).await?;

        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (rows, bottom_cost) = {
            let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
            scan_wall_rows(&screen, roi, &mut ocr, assets)?
        };

        let wall_costs_this_page: Vec<u32> = rows.iter().map(|w| w.cost).collect();
        if let Some(hit) = rows.iter().find(|r| r.cost == target_cost).cloned() {
            tracing::info!(
                "BB Wall Pass 2 [scroll {}/{}]: target_cost={} KETEMU di y={} | walls_on_page={:?}",
                scroll_idx,
                MAX_BB_WALL_SCROLLS,
                target_cost,
                hit.click_y,
                wall_costs_this_page
            );
            return Ok(BbWallScrollSearch::Found(hit));
        }
        last_page_rows = rows;

        if let Some((res, cost)) = bottom_cost {
            if let Some((last_res, last_c)) = last_bottom {
                if res == last_res && cost == last_c {
                    same_cost += 1;
                    tracing::info!(
                        "BB Wall Pass 2 [scroll {}/{}]: target_cost={} not here | bottom={:?} {} == last | same_cost={}",
                        scroll_idx,
                        MAX_BB_WALL_SCROLLS,
                        target_cost,
                        res,
                        cost,
                        same_cost
                    );
                    if same_cost > 1 {
                        break;
                    }
                } else {
                    same_cost = 0;
                }
            }
            last_bottom = Some((res, cost));
        }

        if scroll_idx < MAX_BB_WALL_SCROLLS {
            let (sx, sy_start, sy_end) = roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(900)).await?;
        }
    }

    Ok(BbWallScrollSearch::NotFound { last_page_rows })
}

/// Jalankan fase khusus Upgrade Wall di Builder Base lewat Builder Menu.
/// Mengembalikan jumlah segmen Wall yang berhasil di-upgrade.
pub async fn run_bb_wall_upgrade(
    bot: &mut Bot,
    bb_roi: &BuilderBaseRoiConfig,
    dry_run: bool,
) -> Result<u64> {
    let v = &bot.config.village;
    let wall_cfg = WallConfig {
        enabled: v.wallbb_enabled,
        max_level: 10,
        use_gold: v.wallbb_use_gold,
        use_elixir: v.wallbb_use_elixir,
        min_gold: v.wallbb_min_gold,
        min_elixir: v.wallbb_min_elixir,
    };
    if !wall_cfg.enabled {
        return Ok(0);
    }
    if !wall_cfg.use_gold && !wall_cfg.use_elixir {
        tracing::info!("BB Wall Upgrade: skip (Use Gold & Use Elixir sama-sama OFF)");
        return Ok(0);
    }
    crate::control::check_control_or(&bot.control).await?;

    let wall_assets = load_bb_wall_assets();
    let has_gold_tpls = wall_assets.up_gold.is_some() && wall_assets.confirm_gold.is_some();
    let has_elix_tpls = wall_assets.up_elix.is_some() && wall_assets.confirm_elix.is_some();
    let allow_gold = wall_cfg.use_gold && has_gold_tpls;
    let allow_elix = wall_cfg.use_elixir && has_elix_tpls;

    if !allow_gold && !allow_elix {
        tracing::warn!(
            "BB Wall Upgrade: template walls/*.png belum lengkap (gold_ready={}, elix_ready={}), skip",
            has_gold_tpls,
            has_elix_tpls
        );
        return Ok(0);
    }

    let is_test = dry_run || bot.auto_upgrade_config.test_mode;
    let assets = load_bb_upgrade_assets();
    let roi = bb_roi.as_auto_upgrade_roi(&bot.auto_upgrade_roi);

    let initial_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_bb_report_from_image(&initial_screen, &ocr, bb_roi, &bot.screen_cfg)
    };
    if report.ok && report.free_builders == 0 {
        tracing::info!(
            "BB Wall Upgrade: skip (MasterBuilders={}/{})",
            report.free_builders,
            report.total_builders
        );
        return Ok(0);
    }

    let (mut gold, mut elixir) = (report.gold, report.elixir);
    if report.ok {
        let gold_ok = allow_gold && wall_cfg.use_gold && gold >= wall_cfg.min_gold;
        let elix_ok = allow_elix && wall_cfg.use_elixir && elixir >= wall_cfg.min_elixir;
        if !gold_ok && !elix_ok {
            let mut reasons: Vec<String> = Vec::new();
            if !allow_gold || !wall_cfg.use_gold {
                reasons.push("gold disabled".to_string());
            } else if gold < wall_cfg.min_gold {
                reasons.push(format!("builder gold {} < minG {}", gold, wall_cfg.min_gold));
            }
            if !allow_elix || !wall_cfg.use_elixir {
                reasons.push("elixir disabled".to_string());
            } else if elixir < wall_cfg.min_elixir {
                reasons.push(format!("builder elixir {} < minE {}", elixir, wall_cfg.min_elixir));
            }
            tracing::info!(
                "BB Wall Upgrade skipped: {} (BG={} minG={} useG={} allowG={} | BE={} minE={} useE={} allowE={})",
                reasons.join(", "),
                gold,
                wall_cfg.min_gold,
                wall_cfg.use_gold,
                allow_gold,
                elixir,
                wall_cfg.min_elixir,
                wall_cfg.use_elixir,
                allow_elix
            );
            return Ok(0);
        }
        if let Some(cache) = bot.bb_wall_cache.as_ref() {
            if !bb_cache_allows_upgrade(cache, gold, elixir, &wall_cfg, allow_gold, allow_elix) {
                tracing::info!(
                    "BB Wall Upgrade skip (cached): resource belum cukup / tidak ada Wall (cached_costs={:?}, BG={} minG={}, BE={} minE={}, minElixCost={})",
                    cache.costs,
                    gold,
                    wall_cfg.min_gold,
                    elixir,
                    wall_cfg.min_elixir,
                    BB_WALL_MIN_ELIXIR_COST
                );
                return Ok(0);
            }
        }
    }

    tracing::info!(
        "=== BB Wall Upgrade START (BG={} BE={} | minG={} minE={} | useG={} useE={} | builders={}/{}) ===",
        gold,
        elixir,
        wall_cfg.min_gold,
        wall_cfg.min_elixir,
        wall_cfg.use_gold,
        wall_cfg.use_elixir,
        report.free_builders,
        report.total_builders
    );

    if !open_bb_builder_menu(bot, bb_roi).await?
        || !switch_bb_tab(bot, &assets, &roi, UpgradeTab::Buildings).await?
    {
        tracing::warn!("BB Wall Upgrade: gagal membuka Builder Menu tab Buildings");
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(0);
    }

    refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, true).await;

    // Pass 1: Scroll max 8 halaman untuk mengumpulkan semua variasi cost Wall BB
    let mut discovered_costs: Vec<u32> = Vec::new();
    let mut last_page_costs: Vec<u32> = Vec::new();
    let mut same_cost = 0u32;
    let mut last_bottom: Option<(ResourceType, u64)> = None;

    for scroll_idx in 1..=MAX_BB_WALL_SCROLLS {
        crate::control::check_control_or(&bot.control).await?;

        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let (walls_on_page, bottom_cost) = {
            let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
            scan_wall_rows(&screen, &roi, &mut ocr, &assets)?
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
                        "BB Wall Pass 1 [scroll {}/{}]: walls_on_page={:?} | bottom={:?} {} == last | same_cost={}",
                        scroll_idx,
                        MAX_BB_WALL_SCROLLS,
                        wall_costs_this_page,
                        res,
                        cost,
                        same_cost
                    );
                    if same_cost > 1 {
                        tracing::info!(
                            "BB Wall Pass 1: SameCost > 1 di scroll {}, selesai scan",
                            scroll_idx
                        );
                        break;
                    }
                } else {
                    tracing::info!(
                        "BB Wall Pass 1 [scroll {}/{}]: walls_on_page={:?} | bottom={:?} {} != last ({:?} {}) | reset",
                        scroll_idx,
                        MAX_BB_WALL_SCROLLS,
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
                    "BB Wall Pass 1 [scroll {}/{}]: walls_on_page={:?} | initial bottom={:?} {}",
                    scroll_idx,
                    MAX_BB_WALL_SCROLLS,
                    wall_costs_this_page,
                    res,
                    cost
                );
            }
            last_bottom = Some((res, cost));
        } else {
            tracing::info!(
                "BB Wall Pass 1 [scroll {}/{}]: walls_on_page={:?} | bottom_cost=NONE",
                scroll_idx,
                MAX_BB_WALL_SCROLLS,
                wall_costs_this_page
            );
        }

        if scroll_idx < MAX_BB_WALL_SCROLLS {
            let (sx, sy_start, sy_end) = roi.list_swipe;
            let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 1000).await;
            crate::control::sleep_control(Duration::from_millis(900)).await?;
        }
    }

    if discovered_costs.is_empty() {
        tracing::info!("BB Wall Upgrade: tidak ada baris Wall di Builder Menu");
        bot.bb_wall_cache = Some(WallCostCache::default());
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(0);
    }

    discovered_costs.sort_unstable();
    discovered_costs.dedup();
    let mut elix_unsupported_costs: HashSet<u32> = bot
        .bb_wall_cache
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
    bot.bb_wall_cache = Some(cache_snapshot.clone());
    tracing::info!(
        "BB Wall Pass 1: variasi cost Wall = {:?} (BG={}, BE={})",
        discovered_costs,
        gold,
        elixir
    );

    if !bb_cache_allows_upgrade(
        &cache_snapshot,
        gold,
        elixir,
        &wall_cfg,
        allow_gold,
        allow_elix,
    ) {
        tracing::info!(
            "BB Wall Upgrade early exit: resource tidak cukup untuk tier Wall manapun (costs={:?}, BG={} minG={}, BE={} minE={}, minElixCost={})",
            discovered_costs,
            gold,
            wall_cfg.min_gold,
            elixir,
            wall_cfg.min_elixir,
            BB_WALL_MIN_ELIXIR_COST
        );
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(0);
    }

    let all_on_last_page = !discovered_costs.is_empty()
        && discovered_costs.iter().all(|c| last_page_costs.contains(c));
    if all_on_last_page {
        tracing::info!(
            "BB Wall Pass 1: semua kandidat Wall {:?} sudah ada di halaman terakhir {:?} -> skip reset Lab->Buildings",
            discovered_costs,
            last_page_costs
        );
    } else if !reset_bb_buildings_scroll_to_top(bot, &assets, &roi).await? {
        tracing::warn!("BB Wall Upgrade: gagal reset scroll via Lab -> Buildings");
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &roi,
            &bot.screen_cfg,
        )
        .await;
        return Ok(0);
    }
    refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, false).await;

    // Pass 2: Loop upgrade mulai dari cost Wall termurah hingga menyentuh batas min.
    // Wall < BB_WALL_MIN_ELIXIR_COST (400k) otomatis dilewati Elixir via `plan_bb_wall_batch`.
    let mut total_upgraded: u64 = 0;
    let mut cost_idx = 0usize;
    let mut menu_open = true;
    let mut pending_row: Option<(u32, WallRow)> = None;

    for _batch in 0..MAX_BB_WALL_BATCHES_PER_RUN {
        crate::control::check_control_or(&bot.control).await?;

        while cost_idx < discovered_costs.len() {
            let c = discovered_costs[cost_idx];
            if plan_bb_wall_batch(
                c,
                gold,
                elixir,
                &wall_cfg,
                allow_gold,
                allow_elix,
                &elix_unsupported_costs,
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
        let Some(plan) = plan_bb_wall_batch(
            target_cost,
            gold,
            elixir,
            &wall_cfg,
            allow_gold,
            allow_elix,
            &elix_unsupported_costs,
        ) else {
            break;
        };

        let row = if let Some((_, pr)) = pending_row.take().filter(|(pc, _)| *pc == target_cost) {
            tracing::info!(
                "BB Wall Pass 2: langsung tap target_cost={} dari halaman terakhir (y={}) tanpa scroll ulang",
                target_cost,
                pr.click_y
            );
            pr
        } else {
            match find_bb_wall_row_in_scroll(bot, &assets, &roi, target_cost).await? {
                BbWallScrollSearch::Found(r) => r,
                BbWallScrollSearch::NotFound { last_page_rows } => {
                    tracing::info!(
                        "BB Wall Pass 2: baris Wall cost={} tidak ditemukan lagi, lanjut tier berikutnya",
                        target_cost
                    );
                    if let Some(ref mut c) = bot.bb_wall_cache {
                        c.costs.retain(|&x| x != target_cost);
                    }
                    cost_idx += 1;
                    refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, false).await;
                    while cost_idx < discovered_costs.len() {
                        let c = discovered_costs[cost_idx];
                        if plan_bb_wall_batch(
                            c,
                            gold,
                            elixir,
                            &wall_cfg,
                            allow_gold,
                            allow_elix,
                            &elix_unsupported_costs,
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
                                "BB Wall Pass 2: tier berikutnya cost={} sudah terlihat di halaman terakhir (y={}) -> skip reset tab Lab->Buildings",
                                next_cost,
                                next_row.click_y
                            );
                            pending_row = Some((next_cost, next_row));
                        } else {
                            let _ = reset_bb_buildings_scroll_to_top(bot, &assets, &roi).await?;
                            refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, false).await;
                        }
                    }
                    continue;
                }
            }
        };

        tracing::info!(
            "BB Wall Pass 2 plan: target_cost={} res={:?} desired_count={} (BG={} BE={})",
            target_cost,
            plan.resource,
            plan.max_count,
            gold,
            elixir
        );

        // Tap baris Wall -> Builder Menu menutup dan Wall BB terpilih di map
        tap(&*bot.emulator, row.click_x, row.click_y).await?;
        menu_open = false;
        wait_ms(950).await;

        let map_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut chosen_res = plan.resource;
        let mut desired_count = plan.max_count;

        if pick_action_bar_btn(&map_screen, &wall_assets, &roi, chosen_res).is_none() {
            if chosen_res == ResourceType::Elixir {
                elix_unsupported_costs.insert(target_cost);
                if let Some(ref mut c) = bot.bb_wall_cache {
                    c.elix_unsupported_costs.insert(target_cost);
                }
                tracing::info!(
                    "BB Wall cost={}: tombol Elixir tidak tersedia (kemungkinan low-level Wall Gold-only); tandai skip Elixir",
                    target_cost
                );
                // Fallback ke Gold bila Gold diizinkan & cukup
                if allow_gold {
                    if let Some(gold_plan) = plan_wall_batch(
                        target_cost,
                        gold,
                        0,
                        &wall_cfg,
                        true,
                        false,
                        MAX_BB_WALLS_PER_BATCH,
                    ) {
                        if pick_action_bar_btn(&map_screen, &wall_assets, &roi, ResourceType::Gold)
                            .is_some()
                        {
                            tracing::info!(
                                "BB Wall cost={}: fallback ke Gold (count={})",
                                target_cost,
                                gold_plan.max_count
                            );
                            chosen_res = ResourceType::Gold;
                            desired_count = gold_plan.max_count;
                        }
                    }
                }
            }
        }

        if pick_action_bar_btn(&map_screen, &wall_assets, &roi, chosen_res).is_none() {
            tracing::warn!(
                "BB Wall Upgrade: tombol {:?} tidak ditemukan untuk cost={} di {:?}, early exit",
                chosen_res,
                target_cost,
                roi.wall_action_bar_roi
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
            if let Some(more_tpl) = &wall_assets.upgrade_more {
                if let Some(m) = match_in_rect(
                    &map_screen,
                    more_tpl,
                    rect_bounds(roi.wall_action_bar_roi),
                    WALL_BTN_MIN_CONF,
                ) {
                    tracing::info!(
                        "BB Wall upgrade_more ditemukan di ({},{},{}x{}) conf={:.2}; target={}x",
                        m.x, m.y, m.w, m.h, m.confidence, desired_count
                    );
                    tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
                    wait_ms(450).await;
                    used_upgrade_more = true;

                    if let Some(add_tpl) = &wall_assets.add_wall_1 {
                        let total_steps = desired_count.saturating_sub(1);
                        for step_idx in 1..desired_count {
                            crate::control::check_control_or(&bot.control).await?;
                            let add_screen = grab_screen(
                                &*bot.emulator,
                                &mut *bot.capture,
                                &bot.screenshot_path,
                            )
                            .await?;
                            if let Some(am) = pick_bb_add_wall_1_btn(
                                &add_screen,
                                add_tpl,
                                wall_assets.add_wall_10.as_ref(),
                                roi.wall_action_bar_roi,
                                WALL_BTN_MIN_CONF,
                                step_idx,
                                total_steps,
                            ) {
                                tap_rect_random(&*bot.emulator, (am.x, am.y, am.w, am.h)).await?;
                                actual_count += 1;
                                wait_ms(280).await;
                            } else {
                                tracing::info!(
                                    "BB Wall add_wall berhenti di langkah {} (actual_count={})",
                                    step_idx,
                                    actual_count
                                );
                                break;
                            }
                        }
                    }
                } else {
                    tracing::info!(
                        "BB Wall upgrade_more tidak ditemukan di {:?} (lanjut single wall)",
                        roi.wall_action_bar_roi
                    );
                }
            }
        }

        // Klik up_with_elix / up_with_gold di action bar bawah BB
        let pre_up_screen =
            grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let up_roi = bb_wall_up_btn_roi(roi.wall_action_bar_roi);
        let Some(up_btn) = pick_action_bar_btn(&pre_up_screen, &wall_assets, &roi, chosen_res)
        else {
            tracing::warn!(
                "BB Wall Upgrade: tombol {:?} hilang sebelum klik upgrade (roi={:?})",
                chosen_res,
                up_roi
            );
            let analyzer = ColorAnalyzer::new();
            let cur_step = detect_screen(&analyzer, &pre_up_screen, &bot.screen_cfg);
            if cur_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if cur_step != ScreenStep::MainScreen {
                let _ = click_away(&*bot.emulator).await;
            }
            break;
        };
        {
            let dbg_dir = xbemod_common::logs_path("builderbase_crops");
            let _ = std::fs::create_dir_all(&dbg_dir);
            let mut ov = pre_up_screen.clone();
            crate::helpers::pixels::draw_rect(&mut ov, up_roi.0, up_roi.1, up_roi.2, up_roi.3, (0, 220, 255, 255), 2);
            crate::helpers::pixels::draw_rect(&mut ov, up_btn.x, up_btn.y, up_btn.w, up_btn.h, (0, 255, 90, 255), 2);
            let _ = ov.save(dbg_dir.join("bb_wall_action_bar_overlay.png"));
        }
        tracing::info!(
            "BB Wall tap {:?} action button at ({},{},{}x{}) conf={:.2} roi={:?} (actual_count={} target_cost={})",
            chosen_res,
            up_btn.x,
            up_btn.y,
            up_btn.w,
            up_btn.h,
            up_btn.confidence,
            up_roi,
            actual_count,
            target_cost
        );
        tap_rect_random(&*bot.emulator, (up_btn.x, up_btn.y, up_btn.w, up_btn.h)).await?;
        wait_ms(550).await;

        let mut okay_clicked = false;

        // Dialog multi-wall OK (opsional, reuse upgrade_wall_okay.png dari Main Village)
        if used_upgrade_more {
            let post_up_screen =
                grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(ok_tpl) = &bot.auto_upgrade_assets.wall_okay {
                if let Some(om) = match_in_rect(
                    &post_up_screen,
                    ok_tpl,
                    rect_bounds(roi.wall_okay_roi),
                    WALL_BTN_MIN_CONF,
                ) {
                    tracing::info!(
                        "BB Wall OK dialog ditemukan di ({},{},{}x{}) conf={:.2}",
                        om.x, om.y, om.w, om.h, om.confidence
                    );
                    if is_test {
                        tracing::info!(
                            "[BB TEST MODE] Wall OK dialog cocok untuk {}x Wall (cost={}, {:?}), skip klik",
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
                } else {
                    tracing::info!(
                        "BB Wall OK dialog tidak ditemukan di {:?}",
                        roi.wall_okay_roi
                    );
                }
            } else {
                tracing::warn!("BB Wall OK dialog template (wall_okay) belum ter-load");
            }
        }

        if okay_clicked {
            // Multi-wall: tidak membuka UpgradeWindow kedua; setelah OK langsung kembali ke BuilderMenu / MainScreen.
            let analyzer = ColorAnalyzer::new();
            let post_ok = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let post_step = detect_screen(&analyzer, &post_ok, &bot.screen_cfg);
            if post_step == ScreenStep::BuilderMenu {
                menu_open = true;
            } else if post_step == ScreenStep::MainScreen {
                menu_open = false;
            } else {
                tracing::warn!(
                    "BB Wall Upgrade: setelah klik OK dialog layar menjadi {:?} (bukan BuilderMenu/MainScreen), batal & tutup popup",
                    post_step
                );
                let _ = click_away(&*bot.emulator).await;
                wait_ms(400).await;
                break;
            }
        } else {
            // Single-wall: tunggu UpgradeWindow (upgrade_window_bb), lalu klik tombol konfirmasi resource.
            let (wait_img, wait_last_step) =
                wait_bb_upgrade_window(bot, Duration::from_millis(1800)).await?;
            if let Some(confirm_screen) = wait_img {
                let matched_btn = pick_bb_confirm_btn(&confirm_screen, &wall_assets, bb_roi, chosen_res);
                let click_rect = matched_btn
                    .as_ref()
                    .map(|m| (m.x.saturating_sub(150), m.y.saturating_sub(25), 95, 50));

                {
                    let dbg_dir = xbemod_common::logs_path("builderbase_crops");
                    let _ = std::fs::create_dir_all(&dbg_dir);
                    let mut ov = confirm_screen.clone();
                    let sr = bb_roi.upgrade_button_search_rect;
                    crate::helpers::pixels::draw_rect(&mut ov, sr.0, sr.1, sr.2, sr.3, (0, 220, 255, 255), 2);
                    if let Some(ref m) = matched_btn {
                        crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 255, 90, 255), 2);
                    }
                    if let Some(cr) = click_rect {
                        crate::helpers::pixels::draw_rect(&mut ov, cr.0, cr.1, cr.2, cr.3, (255, 200, 0, 255), 2);
                    }
                    let _ = ov.save(dbg_dir.join("bb_wall_confirm_overlay.png"));
                }

                if let (Some(cm), Some(cr)) = (matched_btn, click_rect) {
                    if is_test {
                        tracing::info!(
                            "[BB TEST MODE] Wall confirm UpgradeWindow cocok untuk {}x Wall (cost={}, {:?}, btn=({},{}) conf={:.2} rect={:?}), dismiss",
                            actual_count,
                            target_cost,
                            chosen_res,
                            cm.x,
                            cm.y,
                            cm.confidence,
                            cr
                        );
                        let _ = dismiss_screen_step_with_image(
                            &*bot.emulator,
                            ScreenStep::UpgradeWindow,
                            Some(&confirm_screen),
                            &bot.screen_cfg,
                        )
                        .await;
                        wait_ms(400).await;
                        let analyzer = ColorAnalyzer::new();
                        if let Ok(s_after) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                            menu_open = detect_screen(&analyzer, &s_after, &bot.screen_cfg) == ScreenStep::BuilderMenu;
                        }
                        break;
                    }
                    tracing::info!(
                        "BB Wall confirm button ditemukan di ({},{},{}x{}) conf={:.2} -> tap safe rect {:?}",
                        cm.x,
                        cm.y,
                        cm.w,
                        cm.h,
                        cm.confidence,
                        cr
                    );
                    tap_rect_random(&*bot.emulator, cr).await?;
                    wait_ms(550).await;
                    let analyzer = ColorAnalyzer::new();
                    if let Ok(s_after) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                        menu_open = detect_screen(&analyzer, &s_after, &bot.screen_cfg) == ScreenStep::BuilderMenu;
                    }
                } else {
                    tracing::warn!(
                        "BB Wall Upgrade: UpgradeWindow terbuka tapi upgrade_button {:?} tidak ditemukan di {:?}, dismiss",
                        chosen_res,
                        bb_roi.upgrade_button_search_rect
                    );
                    let _ = dismiss_screen_step_with_image(
                        &*bot.emulator,
                        ScreenStep::UpgradeWindow,
                        Some(&confirm_screen),
                        &bot.screen_cfg,
                    )
                    .await;
                    wait_ms(400).await;
                    let analyzer = ColorAnalyzer::new();
                    if let Ok(s_after) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                        menu_open = detect_screen(&analyzer, &s_after, &bot.screen_cfg) == ScreenStep::BuilderMenu;
                    }
                    break;
                }
            } else {
                tracing::warn!(
                    "BB Wall Upgrade: UpgradeWindow tidak muncul untuk {:?} (last_step={:?}), batal",
                    chosen_res,
                    wait_last_step
                );
                if wait_last_step == ScreenStep::BuilderMenu {
                    menu_open = true;
                } else if wait_last_step != ScreenStep::MainScreen {
                    let _ = click_away(&*bot.emulator).await;
                }
                break;
            }
        }



        let spent = actual_count.saturating_mul(target_cost as u64);
        match chosen_res {
            ResourceType::Elixir => elixir = elixir.saturating_sub(spent),
            ResourceType::Gold => gold = gold.saturating_sub(spent),
            _ => {}
        }
        total_upgraded += actual_count;
        bot.record_upgrade_spent(chosen_res, spent);

        let cost_txt = format!("{} {:?}", crate::notify::format_number(spent), chosen_res);
        bot.notifier
            .notify_upgrade_started("BB Wall", &format!("{}x BB Wall", actual_count), &cost_txt);
        tracing::info!(
            "UPGRADE [BB Wall]: {}x Wall (unit_cost={}, total={}, sisa estimasi BG={} BE={})",
            actual_count,
            target_cost,
            cost_txt,
            gold,
            elixir
        );

        wait_ms(400).await;

        let still_affordable = discovered_costs[cost_idx..].iter().any(|&c| {
            plan_bb_wall_batch(
                c,
                gold,
                elixir,
                &wall_cfg,
                allow_gold,
                allow_elix,
                &elix_unsupported_costs,
            )
            .is_some()
        });
        if !still_affordable {
            break;
        }

        let was_menu_open = menu_open;
        if !menu_open {
            if !open_bb_builder_menu(bot, bb_roi).await? {
                tracing::warn!("BB Wall Upgrade: gagal buka ulang Builder Menu untuk batch berikutnya");
                break;
            }
            menu_open = true;
        }
        refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, false).await;
        if was_menu_open {
            if let Some(next_cost) = discovered_costs[cost_idx..].iter().copied().find(|&c| {
                plan_bb_wall_batch(
                    c,
                    gold,
                    elixir,
                    &wall_cfg,
                    allow_gold,
                    allow_elix,
                    &elix_unsupported_costs,
                )
                .is_some()
            }) {
                if let Ok(cur_screen) =
                    grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await
                {
                    let rows = {
                        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
                        scan_wall_rows(&cur_screen, &roi, &mut ocr, &assets)
                            .map(|(r, _)| r)
                            .unwrap_or_default()
                    };
                    if let Some(hit) = rows.into_iter().find(|r| r.cost == next_cost) {
                        tracing::info!(
                            "BB Wall Pass 2: target_cost={} masih terlihat di layar saat ini (y={}) -> skip reset tab Lab->Buildings",
                            next_cost,
                            hit.click_y
                        );
                        pending_row = Some((next_cost, hit));
                        continue;
                    }
                }
            }
        }
        if !reset_bb_buildings_scroll_to_top(bot, &assets, &roi).await? {
            tracing::warn!("BB Wall Upgrade: gagal reset scroll Builder Menu untuk batch berikutnya");
            break;
        }
        refresh_bb_drawer_resources(bot, &roi, &mut gold, &mut elixir, false).await;
    }

    if menu_open {
        let _ = close_builder_menu(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &roi,
            &bot.screen_cfg,
        )
        .await;
    }
    if total_upgraded > 0 {
        wait_ms(1000).await;
    }

    tracing::info!("=== BB Wall Upgrade DONE (total_upgraded={}) ===", total_upgraded);
    Ok(total_upgraded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_wall_skips_elixir_below_400k_and_uses_gold_or_next_tier() {
        let cfg = WallConfig {
            enabled: true,
            max_level: 10,
            use_gold: true,
            use_elixir: true,
            min_gold: 200_000,
            min_elixir: 500_000,
        };
        let unsupported: HashSet<u32> = HashSet::new();

        // Low-tier 150k & 240k with BG=69k, BE=2.9M -> tidak boleh pilih Elixir!
        assert!(plan_bb_wall_batch(150_000, 69_000, 2_900_000, &cfg, true, true, &unsupported).is_none());
        assert!(plan_bb_wall_batch(240_000, 69_000, 2_900_000, &cfg, true, true, &unsupported).is_none());

        // Tier 400k dengan BE=2.9M -> langsung pakai Elixir (2.9M - 500k = 2.4M -> 6x)
        let p400 = plan_bb_wall_batch(400_000, 69_000, 2_900_000, &cfg, true, true, &unsupported)
            .expect("400k wall should use elixir");
        assert_eq!(p400.resource, ResourceType::Elixir);
        assert_eq!(p400.max_count, 6);

        // Low-tier 150k bila Gold cukup (500k - 200k = 300k -> 2x) -> tetap pakai Gold
        let p150 = plan_bb_wall_batch(150_000, 500_000, 3_300_000, &cfg, true, true, &unsupported)
            .expect("150k wall should use gold");
        assert_eq!(p150.resource, ResourceType::Gold);
        assert_eq!(p150.max_count, 2);

        // Jika tier >= 400k masuk elix_unsupported_costs -> fallback ke Gold bila cukup
        let mut custom_unsupported = HashSet::new();
        custom_unsupported.insert(600_000);
        let p600 = plan_bb_wall_batch(600_000, 900_000, 3_300_000, &cfg, true, true, &custom_unsupported)
            .expect("fallback to gold");
        assert_eq!(p600.resource, ResourceType::Gold);
        assert_eq!(p600.max_count, 1);
    }

    #[test]
    fn bb_cache_allows_upgrade_skips_when_resources_below_cached_tiers() {
        let cfg = WallConfig {
            enabled: true,
            max_level: 10,
            use_gold: true,
            use_elixir: true,
            min_gold: 50_000,
            min_elixir: 50_000,
        };
        let empty = WallCostCache::default();
        assert!(!bb_cache_allows_upgrade(&empty, 5_000_000, 5_000_000, &cfg, true, true));

        let cache = WallCostCache {
            costs: vec![150_000, 240_000, 400_000],
            elix_unsupported_costs: HashSet::new(),
        };
        // BG=69k (< 50k+150k), BE=115k (< 50k+400k) -> skip!
        assert!(!bb_cache_allows_upgrade(&cache, 69_213, 115_729, &cfg, true, true));
        // BE=460k (>= 50k+400k) -> allow!
        assert!(bb_cache_allows_upgrade(&cache, 69_213, 460_000, &cfg, true, true));

        // Jika hanya ada low-tier < 400k, BE berlimpah tetap skip bila BG kurang!
        let low_only = WallCostCache {
            costs: vec![150_000, 240_000],
            elix_unsupported_costs: HashSet::new(),
        };
        assert!(!bb_cache_allows_upgrade(&low_only, 69_213, 2_900_000, &cfg, true, true));
        assert!(bb_cache_allows_upgrade(&low_only, 210_000, 2_900_000, &cfg, true, true));
    }

    #[test]
    fn bb_add_wall_1_excludes_plus10_regardless_of_row_or_column() {
        use xbemod_vision::ImageBuf;

        let mut screen = ImageBuf::from_pixel(520, 220, image::Rgba([30, 35, 45, 255]));
        let mut tpl_1_img = ImageBuf::new(24, 12);
        let mut tpl_10_img = ImageBuf::new(30, 12);
        for y in 0..12u32 {
            for x in 0..24u32 {
                let px = image::Rgba([((x * 11 + y * 7) % 256) as u8, 220, 70, 255]);
                tpl_1_img.put_pixel(x, y, px);
                // Put +1 pattern on bottom-left (275, 160) AND upper-right (383, 60, simulating +1 prefix inside +10)
                screen.put_pixel(275 + x, 160 + y, px);
                screen.put_pixel(383 + x, 60 + y, px);
            }
            for x in 0..30u32 {
                let px10 = if x < 24 {
                    *tpl_1_img.get_pixel(x, y)
                } else {
                    image::Rgba([255, ((x * 17 + y) % 256) as u8, 40, 255])
                };
                tpl_10_img.put_pixel(x, y, px10);
                // Put full +10 pattern at (383, 60)
                screen.put_pixel(383 + x, 60 + y, px10);
            }
        }
        let tpl_1 = Template::from_image(tpl_1_img).with_scales(vec![1.0]);
        let tpl_10 = Template::from_image(tpl_10_img).with_scales(vec![1.0]);
        let picked = pick_bb_add_wall_1_btn(
            &screen,
            &tpl_1,
            Some(&tpl_10),
            (100, 20, 380, 180),
            0.80,
            1,
            5,
        )
        .expect("should pick +1 and exclude +10");
        assert_eq!((picked.x, picked.y), (275, 160));
    }
}
