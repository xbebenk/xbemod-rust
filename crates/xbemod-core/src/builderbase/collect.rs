//! Builder Base resource collection: Builder Gold, Builder Elixir, Gem Mine, Elixir Cart, Clock Tower.

use crate::bot::Bot;
use crate::builderbase::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::helpers::click::{tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_in_rect, rect_bounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{detect_screen, ScreenStep};
use crate::village::scenery::is_inside_diamond;
use crate::village::scenery::ScanScope;
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, Match, Template, TemplateMatcher};

/// One detected collect target (collector bubble or Elixir Cart).
#[derive(Debug, Clone)]
pub struct BbCollectHit {
    pub label: String,
    pub tap_x: i32,
    pub tap_y: i32,
    pub confidence: f32,
    pub bbox: (i32, i32, u32, u32),
}

/// Summary of scanning/collecting Builder Base resources.
#[derive(Debug, Clone, Default)]
pub struct BbCollectOutcome {
    pub scenery: String,
    pub diamond: Option<(i32, i32, i32, i32)>,
    pub hits: Vec<BbCollectHit>,
    pub missing_templates: Vec<String>,
    pub elixir_cart_collected: bool,
    pub clock_tower_boosted: bool,
}

/// Scan a Builder Base screenshot for `bb_gold`, `bb_elixir`, `bb_gems` inside `diamond`
/// and `elixir_cart` inside `roi.elixir_cart_search_rect`.
pub fn scan_builder_base_collect_targets(
    screen: &Image,
    diamond: Option<(i32, i32, i32, i32)>,
    roi: &BuilderBaseRoiConfig,
) -> (Vec<BbCollectHit>, Vec<String>) {
    let mut hits = Vec::new();
    let mut missing = Vec::new();

    let matcher = TemplateMatcher {
        min_confidence: roi.collect_min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    if let Some(d) = diamond {
        let (left, right, top, bottom) = d;
        let rx0 = left.max(0);
        let ry0 = top.max(0);
        let rx1 = right.min(screen.width() as i32);
        let ry1 = bottom.min(screen.height() as i32);

        if rx1 > rx0 && ry1 > ry0 {
            let diamond_items = [
                ("bb_gold", asset_paths::COLLECT_GOLD),
                ("bb_elixir", asset_paths::COLLECT_ELIXIR),
                ("bb_gems", asset_paths::COLLECT_GEMS),
            ];
            for (label, path_str) in diamond_items {
                let p = Path::new(path_str);
                if !xbemod_vision::assets::exists(p) {
                    missing.push(path_str.to_string());
                    continue;
                }
                let Ok(tmpl) = Template::load(p) else {
                    missing.push(path_str.to_string());
                    continue;
                };
                let best: Option<(i32, i32, Match)> = matcher
                    .find_all_region(screen, &tmpl, (rx0, ry0, rx1, ry1))
                    .into_iter()
                    .filter_map(|m| {
                        let (cx, cy) = m.center();
                        is_inside_diamond(cx, cy, d).then_some((cx, cy, m))
                    })
                    .max_by(|a, b| a.2.confidence.total_cmp(&b.2.confidence));

                if let Some((cx, cy, m)) = best {
                    hits.push(BbCollectHit {
                        label: label.to_string(),
                        tap_x: cx,
                        tap_y: cy,
                        confidence: m.confidence,
                        bbox: (m.x, m.y, m.w, m.h),
                    });
                }
            }
        }
    }

    // Elixir Cart (gentong dekat perahu, bisa berada di tepi luar diamond)
    let cart_path = Path::new(asset_paths::ELIXIR_CART);
    if !xbemod_vision::assets::exists(cart_path) {
        missing.push(asset_paths::ELIXIR_CART.to_string());
    } else if let Ok(tmpl) = Template::load(cart_path) {
        if let Some(m) =
            matcher.find_best_region(screen, &tmpl, rect_bounds(roi.elixir_cart_search_rect))
        {
            let (cx, cy) = m.center();
            hits.push(BbCollectHit {
                label: "elixir_cart".to_string(),
                tap_x: cx,
                tap_y: cy,
                confidence: m.confidence,
                bbox: (m.x, m.y, m.w, m.h),
            });
        }
    }

    (hits, missing)
}

async fn ensure_back_to_main_screen_from_modal(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    for _ in 0..3 {
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::MainScreen {
            return Ok(());
        }
        tap_rect_random(&*bot.emulator, roi.modal_click_away_rect).await?;
        wait_ms(400).await;
    }
    Ok(())
}

async fn handle_elixir_cart_popup(bot: &mut Bot, roi: &BuilderBaseRoiConfig) -> Result<bool> {
    wait_ms(600).await;
    let collect_btn_path = Path::new(asset_paths::ELIXIR_CART_COLLECT);
    let mut collected = false;

    if xbemod_vision::assets::exists(collect_btn_path) {
        if let Ok(tmpl) = Template::load(collect_btn_path) {
            let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(m) = match_in_rect(
                &screen,
                &tmpl,
                rect_bounds(roi.elixir_cart_collect_rect),
                roi.collect_min_confidence,
            ) {
                tracing::info!(
                    "BB collect: tap tombol Collect Elixir Cart di ({},{}) conf={:.2}",
                    m.x + m.w as i32 / 2,
                    m.y + m.h as i32 / 2,
                    m.confidence
                );
                tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
                collected = true;
                wait_ms(450).await;
            } else {
                tracing::debug!(
                    "BB collect: {} tidak ketemu di popup Elixir Cart (mungkin kosong/cooldown)",
                    asset_paths::ELIXIR_CART_COLLECT
                );
            }
        }
    } else {
        tracing::info!(
            "BB collect: template {} belum tersedia, skip tap popup Collect",
            asset_paths::ELIXIR_CART_COLLECT
        );
    }

    ensure_back_to_main_screen_from_modal(bot, roi).await?;
    Ok(collected)
}

async fn try_clock_tower_boost(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
    dry_run: bool,
) -> Result<bool> {
    if !bot.config.scheduler.clock_tower {
        return Ok(false);
    }
    let interval_secs = (bot.config.scheduler.clock_tower_interval_hours as u64).saturating_mul(3600);
    let due = bot
        .last_clock_tower
        .map(|t| t.elapsed() >= Duration::from_secs(interval_secs))
        .unwrap_or(true);
    if !due {
        return Ok(false);
    }

    let ct_path = Path::new(asset_paths::CLOCK_TOWER);
    if !xbemod_vision::assets::exists(ct_path) {
        tracing::debug!(
            "Clock Tower: template {} belum ada (skip)",
            asset_paths::CLOCK_TOWER
        );
        return Ok(false);
    }
    let Ok(ct_tmpl) = Template::load(ct_path) else {
        return Ok(false);
    };

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let Some(ct_hit) = match_in_rect(
        &screen,
        &ct_tmpl,
        rect_bounds(roi.clock_tower_search_rect),
        0.78,
    ) else {
        return Ok(false);
    };
    let (cx, cy) = ct_hit.center();
    tracing::info!(
        "Clock Tower ditemukan di ({},{}) conf={:.2}",
        cx,
        cy,
        ct_hit.confidence
    );
    if dry_run {
        return Ok(false);
    }

    bot.emulator.tap(cx, cy).await?;
    wait_ms(600).await;

    // Step 1: klik tombol "Boost (Free)" di bottom bar Clock Tower
    let free_path = Path::new(asset_paths::CLOCK_TOWER_BOOST_FREE);
    let mut clicked_free = false;
    if xbemod_vision::assets::exists(free_path) {
        if let Ok(free_tmpl) = Template::load(free_path) {
            let bar_screen =
                grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            if let Some(m) = match_in_rect(
                &bar_screen,
                &free_tmpl,
                rect_bounds(roi.clock_tower_free_rect),
                0.78,
            ) {
                tracing::info!(
                    "Clock Tower: tap boost_free di ({},{}) conf={:.2}",
                    m.x + m.w as i32 / 2,
                    m.y + m.h as i32 / 2,
                    m.confidence
                );
                tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
                clicked_free = true;
                wait_ms(600).await;
            } else {
                tracing::info!(
                    "Clock Tower: clock_tower_boost_free.png tidak ketemu di {:?} (mungkin masih cooldown)",
                    roi.clock_tower_free_rect
                );
            }
        }
    } else {
        tracing::warn!(
            "Clock Tower: template {} tidak ditemukan",
            asset_paths::CLOCK_TOWER_BOOST_FREE
        );
    }

    // Step 2: klik tombol konfirmasi "Boost" di popup Clock Tower
    let mut boosted = false;
    if clicked_free {
        let boost_path = Path::new(asset_paths::CLOCK_TOWER_BOOST);
        if xbemod_vision::assets::exists(boost_path) {
            if let Ok(boost_tmpl) = Template::load(boost_path) {
                let modal_screen =
                    grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if let Some(m) = match_in_rect(
                    &modal_screen,
                    &boost_tmpl,
                    rect_bounds(roi.clock_tower_boost_rect),
                    0.78,
                ) {
                    tracing::info!(
                        "Clock Tower: tap konfirmasi boost di ({},{}) conf={:.2}",
                        m.x + m.w as i32 / 2,
                        m.y + m.h as i32 / 2,
                        m.confidence
                    );
                    tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
                    boosted = true;
                    bot.last_clock_tower = Some(std::time::Instant::now());
                    wait_ms(450).await;
                } else {
                    tracing::warn!(
                        "Clock Tower: clock_tower_boost.png tidak ketemu di {:?}",
                        roi.clock_tower_boost_rect
                    );
                }
            }
        } else {
            tracing::warn!(
                "Clock Tower: template {} tidak ditemukan",
                asset_paths::CLOCK_TOWER_BOOST
            );
        }
    }

    ensure_back_to_main_screen_from_modal(bot, roi).await?;
    // Pastikan selection Clock Tower & bottom action bar hilang setelah boost/cancel
    tap_rect_random(&*bot.emulator, roi.modal_click_away_rect).await?;
    wait_ms(300).await;
    Ok(boosted)
}

/// Collect Builder Base Gold, Elixir, Gems, Elixir Cart (gentong dekat perahu), & Clock Tower.
pub async fn collect_builder_base(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
    dry_run: bool,
) -> Result<BbCollectOutcome> {
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let (scenery, diamond) = match bot.village_diamond {
        Some(d) => ("cached".to_string(), Some(d)),
        None => {
            let vs = get_village_size_with_scope(&screen, ScanScope::BuilderBase);
            if let Some(d) = vs.diamond {
                bot.village_diamond = Some(d);
            }
            (vs.scenery, vs.diamond)
        }
    };

    let (hits, missing_templates) = scan_builder_base_collect_targets(&screen, diamond, roi);
    if !missing_templates.is_empty() {
        tracing::info!(
            "BB collect: template belum tersedia (akan di-skip sampai dicrop): {:?}",
            missing_templates
        );
    }

    let mut cart_collected = false;
    if !dry_run {
        for h in &hits {
            crate::control::check_control().await?;
            tracing::info!(
                "BB collect: tap {} di ({},{}) conf={:.2}",
                h.label,
                h.tap_x,
                h.tap_y,
                h.confidence
            );
            bot.emulator.tap(h.tap_x, h.tap_y).await?;
            if h.label == "elixir_cart" {
                cart_collected = handle_elixir_cart_popup(bot, roi).await?;
            } else {
                wait_ms(300).await;
            }
        }
    }

    let clock_tower_boosted = try_clock_tower_boost(bot, roi, dry_run).await?;

    Ok(BbCollectOutcome {
        scenery,
        diamond,
        hits,
        missing_templates,
        elixir_cart_collected: cart_collected,
        clock_tower_boosted,
    })
}