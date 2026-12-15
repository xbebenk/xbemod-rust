//! Builder Base routine: boat switch (Main <-> Builder Base), collect, upgrade, and attack stub.

pub mod attack;
pub mod collect;
pub mod roi;
pub mod upgrade;

use self::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::bot::Bot;
use crate::helpers::click::tap_rect_random;
use crate::helpers::pixels::grab_screen;
use crate::helpers::image_search::Rect;
use crate::screen::{
    check_main_screen, detect_screen, wait_for_main_kind, wait_main_screen_kind, MainKind,
    ScreenStep,
};
use crate::village::view::converge_view;
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use xbemod_vision::{ColorAnalyzer, Image, Match, Template, TemplateMatcher};

const BOAT_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BOAT_ATTEMPTS: usize = 3;

/// Result of inspecting or locating the Boat on the current island.
#[derive(Debug, Clone)]
pub struct BoatDetection {
    pub direction: &'static str,
    pub target: Option<(i32, i32)>,
    pub source: &'static str,
    pub confidence: f32,
    pub search_rect: (i32, i32, i32, i32),
    pub fallback_rect: Rect,
    pub template_path: &'static str,
    pub template_exists: bool,
    pub template_match: Option<Match>,
}

fn rect_is_calibrated(r: Rect) -> bool {
    r.0 > 0 || r.1 > 0 || r.2 > 0 || r.3 > 0
}

fn rect_center(r: Rect) -> (i32, i32) {
    (
        r.0 + (r.2 as i32 / 2),
        r.1 + (r.3 as i32 / 2),
    )
}

/// Detect the Boat on Main Village (`MainKind::Normal` -> `MainKind::Builder`).
pub fn detect_boat_to_builder(
    screen: &Image,
    roi: &BuilderBaseRoiConfig,
    fallback_rect: Rect,
) -> BoatDetection {
    detect_boat_inner(
        "normal->builder",
        screen,
        roi.main_boat_search_rect,
        fallback_rect,
        asset_paths::BOAT_TO_BUILDER,
        roi.boat_min_confidence,
    )
}

/// Detect the Boat on Builder Base (`MainKind::Builder` -> `MainKind::Normal`).
pub fn detect_boat_to_main(
    screen: &Image,
    roi: &BuilderBaseRoiConfig,
    fallback_rect: Rect,
) -> BoatDetection {
    detect_boat_inner(
        "builder->normal",
        screen,
        roi.builder_boat_search_rect,
        fallback_rect,
        asset_paths::BOAT_TO_MAIN,
        roi.boat_min_confidence,
    )
}

fn detect_boat_inner(
    direction: &'static str,
    screen: &Image,
    search_rect: (i32, i32, i32, i32),
    fallback_rect: Rect,
    template_path: &'static str,
    min_confidence: f32,
) -> BoatDetection {
    let path = Path::new(template_path);
    let template_exists = xbemod_vision::assets::exists(path);

    if template_exists {
        if let Ok(tmpl) = Template::load(path) {
            let matcher = TemplateMatcher {
                min_confidence,
                scales: vec![0.95, 1.0, 1.05],
                ..Default::default()
            };
            if let Some(m) = matcher.find_best_region(screen, &tmpl, search_rect) {
                let (cx, cy) = m.center();
                return BoatDetection {
                    direction,
                    target: Some((cx, cy)),
                    source: "template",
                    confidence: m.confidence,
                    search_rect,
                    fallback_rect,
                    template_path,
                    template_exists,
                    template_match: Some(m),
                };
            }
        }
    }

    if rect_is_calibrated(fallback_rect) {
        return BoatDetection {
            direction,
            target: Some(rect_center(fallback_rect)),
            source: "calibrated_rect",
            confidence: 1.0,
            search_rect,
            fallback_rect,
            template_path,
            template_exists,
            template_match: None,
        };
    }

    BoatDetection {
        direction,
        target: None,
        source: "none",
        confidence: 0.0,
        search_rect,
        fallback_rect,
        template_path,
        template_exists,
        template_match: None,
    }
}

async fn tap_boat_detection(bot: &Bot, det: &BoatDetection) -> Result<bool> {
    if let Some(m) = &det.template_match {
        tracing::info!(
            "Boat [{}] ditemukan via template ({}) di ({},{}) conf={:.2}",
            det.direction,
            det.template_path,
            m.x + m.w as i32 / 2,
            m.y + m.h as i32 / 2,
            m.confidence
        );
        tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        return Ok(true);
    }
    if det.target.is_some() && rect_is_calibrated(det.fallback_rect) {
        tracing::info!(
            "Boat [{}] menggunakan fallback rect {:?} -> tap",
            det.direction,
            det.fallback_rect
        );
        tap_rect_random(&*bot.emulator, det.fallback_rect).await?;
        return Ok(true);
    }
    tracing::warn!(
        "Boat [{}] tidak ditemukan: template {} (exists={}) tidak cocok di {:?} dan fallback rect {:?} belum dikalibrasi",
        det.direction,
        det.template_path,
        det.template_exists,
        det.search_rect,
        det.fallback_rect
    );
    Ok(false)
}

async fn current_main_kind(bot: &mut Bot, timeout: Duration) -> Result<MainKind> {
    let analyzer = ColorAnalyzer::new();
    let img = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if let Some(kind) = check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        return Ok(kind);
    }
    Ok(wait_main_screen_kind(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        timeout,
    )
    .await?)
}

async fn switch_island_via_boat(
    bot: &mut Bot,
    roi: &BuilderBaseRoiConfig,
    origin_kind: MainKind,
    target_kind: MainKind,
    timeout: Duration,
) -> Result<bool> {
    let cur = current_main_kind(bot, timeout).await?;
    if cur == target_kind {
        return Ok(true);
    }
    if cur != origin_kind {
        tracing::warn!(
            "switch_island_via_boat: diharapkan {:?}, terbaca {:?}; batal switch",
            origin_kind,
            cur
        );
        return Ok(false);
    }

    if bot.needs_converge {
        let _ = converge_view(bot, 4, 30, 0.9, 1.2, false).await?;
        bot.needs_converge = false;
    }

    for attempt in 1..=MAX_BOAT_ATTEMPTS {
        crate::control::check_control().await?;
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let det = match target_kind {
            MainKind::Builder => {
                detect_boat_to_builder(&screen, roi, bot.screen_cfg.main_boat_to_builder)
            }
            MainKind::Normal => {
                detect_boat_to_main(&screen, roi, bot.screen_cfg.builder_boat_to_main)
            }
            MainKind::Unknown => return Ok(false),
        };

        if !tap_boat_detection(bot, &det).await? {
            return Ok(false);
        }

        let outcome = wait_for_main_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            target_kind,
            BOAT_WAIT_TIMEOUT,
        )
        .await?;

        if outcome.matched_image.is_some() {
            tracing::info!(
                "Berhasil pindah ke {:?} (attempt {}/{})",
                target_kind,
                attempt,
                MAX_BOAT_ATTEMPTS
            );
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }

        if outcome.last_kind == origin_kind {
            tracing::warn!(
                "Boat timeout {}s (attempt {}/{}), masih di {:?} -> coba tap ulang perahu",
                BOAT_WAIT_TIMEOUT.as_secs(),
                attempt,
                MAX_BOAT_ATTEMPTS,
                origin_kind
            );
            continue;
        }

        // Masih transisi / loading / popup -> tunggu sebentar via wait_main_screen_kind
        tracing::info!(
            "Boat timeout {}s dengan step={:?}, tunggu layar stabil...",
            BOAT_WAIT_TIMEOUT.as_secs(),
            outcome.last_step
        );
        let settled = wait_main_screen_kind(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(15),
        )
        .await?;

        if settled == target_kind {
            tracing::info!("Berhasil pindah ke {:?} setelah layar stabil", target_kind);
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }

        if settled == origin_kind {
            tracing::warn!(
                "Setelah layar stabil masih di {:?} (attempt {}/{}) -> retry tap perahu",
                origin_kind,
                attempt,
                MAX_BOAT_ATTEMPTS
            );
            continue;
        }
    }

    tracing::warn!(
        "Gagal pindah ke {:?} setelah {} percobaan boat",
        target_kind,
        MAX_BOAT_ATTEMPTS
    );
    Ok(false)
}

/// Switch from Main Village (`MainKind::Normal`) to Builder Base (`MainKind::Builder`).
pub async fn switch_to_builder_base(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = BuilderBaseRoiConfig::default();
    switch_island_via_boat(bot, &roi, MainKind::Normal, MainKind::Builder, timeout).await
}

/// Switch from Builder Base (`MainKind::Builder`) back to Main Village (`MainKind::Normal`).
pub async fn switch_to_main_village(bot: &mut Bot, timeout: Duration) -> Result<bool> {
    let roi = BuilderBaseRoiConfig::default();
    switch_island_via_boat(bot, &roi, MainKind::Builder, MainKind::Normal, timeout).await
}

/// Check whether `builderbase_routine` should run in this cycle.
/// - Multi-account (`switch_accounts.len() > 1`): once per account visit per cycle.
/// - Single-account: respects `config.village.builder_base_interval_secs`.
pub fn should_run_builderbase(bot: &Bot) -> bool {
    if !bot.config.village.builder_base_enabled {
        return false;
    }
    if bot.switch_accounts.len() > 1 {
        return true;
    }
    let interval = Duration::from_secs(bot.config.village.builder_base_interval_secs);
    bot.last_builder_base
        .map(|t| t.elapsed() >= interval)
        .unwrap_or(true)
}

/// Minimal Builder Base routine:
/// 1) Switch to Builder Base via Boat (responsive wait + retry)
/// 2) Converge BB camera (`BL`/`BH`), Collect (Gold/Elixir/Gems/Elixir Cart/Clock Tower), Upgrade (Master Builder + Star Lab), Attack (stub)
/// 3) Always return to Main Village via Boat before exiting.
pub async fn run_builderbase_routine(bot: &mut Bot) -> Result<()> {
    if !should_run_builderbase(bot) {
        return Ok(());
    }

    let roi = BuilderBaseRoiConfig::default();
    tracing::info!("=== Builder Base Routine START ===");
    bot.set_telemetry_step("Builder Base: switching via boat");

    let entered = switch_to_builder_base(bot, Duration::from_secs(30)).await?;
    if !entered {
        tracing::warn!("Builder Base: gagal pindah ke Builder Base, skip routine");
        return Ok(());
    }

    // Jalankan isi routine BB dan pastikan tetap berusaha pulang ke Main Village walau error.
    let inner_res: Result<()> = async {
        bot.set_telemetry_step("Builder Base: converging camera");
        let conv = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
        if !conv.scenery.is_empty() {
            if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&conv.scenery)
                .map(crate::village::scenery::resolve_ref_1080)
            {
                bot.village_diamond = Some(diamond);
            }
        }
        bot.needs_converge = false;

        if bot.config.village.builder_base_collect {
            bot.set_telemetry_step("Builder Base: collecting");
            let c_res = collect::collect_builder_base(bot, &roi, false).await?;
            tracing::info!(
                "BB Collect selesai: hits={} cart={} clock_tower={}",
                c_res.hits.len(),
                c_res.elixir_cart_collected,
                c_res.clock_tower_boosted
            );
        }

        if bot.config.village.builder_base_upgrade {
            bot.set_telemetry_step("Builder Base: upgrading");
            let u_res = upgrade::run_builder_base_upgrade(bot, &roi, false).await?;
            tracing::info!(
                "BB Upgrade selesai: buildings_upgraded={} lab_upgraded={}",
                u_res.buildings_upgraded,
                u_res.lab_upgraded
            );
        }

        if bot.config.village.builder_base_attack {
            bot.set_telemetry_step("Builder Base: attack (stub)");
            let _ = attack::run_builder_base_attack_stub(bot).await?;
        }

        Ok(())
    }
    .await;

    // Selalu pulang ke Main Village
    let analyzer = ColorAnalyzer::new();
    let need_return = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
        .await
        .map(|img| {
            detect_screen(&analyzer, &img, &bot.screen_cfg) != ScreenStep::MainScreen
                || check_main_screen(&analyzer, &img, &bot.screen_cfg) != Some(MainKind::Normal)
        })
        .unwrap_or(true);

    if need_return {
        bot.set_telemetry_step("Builder Base: returning to Main Village");
        let returned = switch_to_main_village(bot, Duration::from_secs(30)).await?;
        if !returned {
            tracing::warn!("Builder Base: gagal pulang via boat, coba recover_main_screen");
            let _ = wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(30),
            )
            .await;
        }
    }

    bot.needs_converge = true;
    bot.village_diamond = None;
    bot.last_builder_base = Some(Instant::now());
    tracing::info!("=== Builder Base Routine END ===");

    inner_res
}

#[cfg(test)]
mod tests {
    use super::upgrade::classify_bb_drawer_header;
    use super::*;
    use crate::auto_upgrade::models::UpgradeTab;

    #[test]
    fn classify_bb_headers() {
        assert_eq!(
            classify_bb_drawer_header("Master Builder"),
            Some(UpgradeTab::Buildings)
        );
        assert_eq!(
            classify_bb_drawer_header("Suggested Upgrades"),
            Some(UpgradeTab::Buildings)
        );
        assert_eq!(
            classify_bb_drawer_header("Star Laboratory"),
            Some(UpgradeTab::Laboratory)
        );
        assert_eq!(
            classify_bb_drawer_header("Research"),
            Some(UpgradeTab::Laboratory)
        );
        assert_eq!(classify_bb_drawer_header("Random Text"), None);
    }

    #[test]
    fn boat_detection_falls_back_to_calibrated_rect() {
        let roi = BuilderBaseRoiConfig::default();
        let img = Image::new(1080, 760);
        let uncal = detect_boat_to_builder(&img, &roi, (0, 0, 0, 0));
        assert!(uncal.target.is_none());

        let cal = detect_boat_to_builder(&img, &roi, (180, 560, 40, 40));
        assert_eq!(cal.target, Some((200, 580)));
        assert_eq!(cal.source, "calibrated_rect");
    }
}