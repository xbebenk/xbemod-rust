//! Builder Base 2.0 routine: boat switch (Main <-> Builder Base), collect, upgrade, and 2-star attack.

pub mod attack;
pub mod collect;
pub mod obstacles;
pub mod roi;
pub mod upgrade;
pub mod walls;

use self::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::bot::Bot;
use crate::helpers::click::{random_center_drag, tap_rect_random};
use crate::helpers::image_search::{rect_bounds, rect_center, Rect, RectBounds};
use crate::helpers::pixels::grab_screen;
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
/// Batas kanan aman untuk tap boat di Builder Base (di kanan x=820 tertutup HUD resource bar).
const BB_BOAT_SAFE_MAX_X: i32 = 820;

#[inline]
fn is_safe_boat_target(target_kind: MainKind, cx: i32, _cy: i32) -> bool {
    if target_kind == MainKind::Normal {
        cx < BB_BOAT_SAFE_MAX_X
    } else {
        true
    }
}

#[inline]
fn is_boat_detection_clickable(det: &BoatDetection, target_kind: MainKind) -> bool {
    if let Some((cx, cy)) = det.target {
        is_safe_boat_target(target_kind, cx, cy)
    } else {
        false
    }
}

#[inline]
fn clamped_boat_tap_rect(rect: Rect, target_kind: MainKind) -> Rect {
    if target_kind != MainKind::Normal {
        return rect;
    }
    let (x, y, w, h) = rect;
    let safe_x = x.min(BB_BOAT_SAFE_MAX_X - 1);
    let safe_w = (BB_BOAT_SAFE_MAX_X - safe_x).max(1).min(w.max(1) as i32) as u32;
    (safe_x, y, safe_w, h)
}

/// Result of inspecting or locating the Boat on the current island.
#[derive(Debug, Clone)]
pub struct BoatDetection {
    pub direction: &'static str,
    pub target: Option<(i32, i32)>,
    pub source: &'static str,
    pub confidence: f32,
    pub search_rect: RectBounds,
    pub fallback_rect: Rect,
    pub template_path: String,
    pub template_paths: Vec<String>,
    pub template_exists: bool,
    pub template_match: Option<Match>,
}

fn rect_is_calibrated(r: Rect) -> bool {
    r.0 > 0 || r.1 > 0 || r.2 > 0 || r.3 > 0
}

/// Returns `true` when `file_name` matches `<prefix>*.png` (case-insensitive).
pub fn is_boat_template_filename(file_name: &str, prefix: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let lower_prefix = prefix.to_ascii_lowercase();
    lower.starts_with(&lower_prefix) && lower.ends_with(".png")
}

/// Auto-load all `<prefix>*.png` boat templates inside `assets/templates/builderbase/`, sorted & deduped.
pub fn list_boat_templates(prefix: &str) -> Vec<String> {
    let Ok(paths) = xbemod_vision::assets::list_files(asset_paths::DIR) else {
        return Vec::new();
    };
    let mut names: Vec<String> = paths
        .into_iter()
        .filter_map(|p| {
            let fname = p.file_name()?.to_str()?;
            if is_boat_template_filename(fname, prefix) {
                Some(fname.to_string())
            } else {
                None
            }
        })
        .collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .map(|fname| format!("{}/{}", asset_paths::DIR, fname))
        .collect()
}

fn short_template_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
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
        asset_paths::BOAT_TO_BUILDER_PREFIX,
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
        asset_paths::BOAT_TO_MAIN_PREFIX,
        roi.boat_min_confidence,
    )
}

fn detect_boat_inner(
    direction: &'static str,
    screen: &Image,
    search_rect: Rect,
    fallback_rect: Rect,
    template_prefix: &str,
    min_confidence: f32,
) -> BoatDetection {
    let bounds = rect_bounds(search_rect);
    let template_paths = list_boat_templates(template_prefix);
    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    let mut best_match: Option<(String, Match)> = None;
    let mut hits_summary: Vec<String> = Vec::new();
    let mut load_failed: usize = 0;

    for tmpl_path in &template_paths {
        let path = Path::new(tmpl_path);
        match Template::load(path) {
            Ok(tmpl) => {
                if let Some(m) = matcher.find_best_region(screen, &tmpl, bounds) {
                    hits_summary.push(format!(
                        "{}={:.3}",
                        short_template_name(tmpl_path),
                        m.confidence
                    ));
                    if best_match
                        .as_ref()
                        .map_or(true, |(_, bm)| m.confidence > bm.confidence)
                    {
                        best_match = Some((tmpl_path.clone(), m));
                    }
                }
            }
            Err(_) => {
                load_failed += 1;
            }
        }
    }

    let template_exists = !template_paths.is_empty();
    let default_path = template_paths
        .first()
        .cloned()
        .unwrap_or_else(|| format!("{}/{}*.png", asset_paths::DIR, template_prefix));

    if let Some((matched_path, m)) = best_match {
        let (cx, cy) = m.center();
        tracing::info!(
            "Boat [{}] template HIT scanned={} load_err={} hits=[{}] best={} xy=({},{}) center=({},{}) conf={:.3} scale={:.2} roi={:?}",
            direction,
            template_paths.len(),
            load_failed,
            hits_summary.join(", "),
            short_template_name(&matched_path),
            m.x,
            m.y,
            cx,
            cy,
            m.confidence,
            m.scale,
            bounds
        );
        return BoatDetection {
            direction,
            target: Some((cx, cy)),
            source: "template",
            confidence: m.confidence,
            search_rect: bounds,
            fallback_rect,
            template_path: matched_path,
            template_paths,
            template_exists,
            template_match: Some(m),
        };
    }

    tracing::info!(
        "Boat [{}] template MISS scanned={} load_err={} roi={:?} min_conf={:.2} (no blind fallback)",
        direction,
        template_paths.len(),
        load_failed,
        bounds,
        min_confidence
    );

    BoatDetection {
        direction,
        target: None,
        source: "none",
        confidence: 0.0,
        search_rect: bounds,
        fallback_rect,
        template_path: default_path,
        template_paths,
        template_exists,
        template_match: None,
    }
}

async fn tap_boat_detection(
    bot: &Bot,
    det: &BoatDetection,
    target_kind: MainKind,
) -> Result<bool> {
    if let Some(m) = &det.template_match {
        let (cx, cy) = m.center();
        if !is_safe_boat_target(target_kind, cx, cy) {
            tracing::warn!(
                "Boat [{}] at ({},{}) inside resource bar zone (x >= {}) -> rejecting tap",
                det.direction,
                cx,
                cy,
                BB_BOAT_SAFE_MAX_X
            );
            return Ok(false);
        }
        let tap_rect = clamped_boat_tap_rect((m.x, m.y, m.w, m.h), target_kind);
        tracing::info!(
            "Boat [{}] found via template ({}) at ({},{}) conf={:.2} -> tapping {:?}",
            det.direction,
            det.template_path,
            cx,
            cy,
            m.confidence,
            tap_rect
        );
        tap_rect_random(&*bot.emulator, tap_rect).await?;
        return Ok(true);
    }
    tracing::warn!(
        "Boat [{}] not found: template {} (exists={}) did not match in {:?} -> skipping blind fallback tap",
        det.direction,
        det.template_path,
        det.template_exists,
        det.search_rect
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
            "switch_island_via_boat: expected {:?}, read {:?}; aborting switch",
            origin_kind,
            cur
        );
        return Ok(false);
    }

    for attempt in 1..=MAX_BOAT_ATTEMPTS {
        crate::control::check_control().await?;
        let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut det = match target_kind {
            MainKind::Builder => {
                detect_boat_to_builder(&screen, roi, bot.screen_cfg.main_boat_to_builder)
            }
            MainKind::Normal => {
                detect_boat_to_main(&screen, roi, bot.screen_cfg.builder_boat_to_main)
            }
            MainKind::Unknown => return Ok(false),
        };

        // Jika perahu belum ketemu ATAU posisinya masih ketutup HUD bar kanan-atas (x >= 820),
        // geser kamera dulu ke atas (swipe ke bawah-kiri) lalu scan ulang; bila perlu baru converge_view.
        if !is_boat_detection_clickable(&det, target_kind) {
            if target_kind == MainKind::Normal {
                tracing::info!(
                    "Boat [BB->Normal] not safe to click yet (target={:?}, need x < {}) -> swiping camera bottom-left",
                    det.target,
                    BB_BOAT_SAFE_MAX_X
                );
                random_center_drag(&*bot.emulator, -110, 140, screen.width(), screen.height()).await;
                crate::control::sleep_control(Duration::from_millis(450)).await?;
                screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                det = detect_boat_to_main(&screen, roi, bot.screen_cfg.builder_boat_to_main);
            }

            if !is_boat_detection_clickable(&det, target_kind) {
                tracing::info!(
                    "Boat [{:?}->{:?}] still not ready (target={:?}) -> converging camera{}",
                    origin_kind,
                    target_kind,
                    det.target,
                    if target_kind == MainKind::Normal { " & swipe bottom-left" } else { "" }
                );
                let _ = converge_view(bot, 6, 30, 0.9, 1.2, false).await?;
                bot.needs_converge = false;
                if target_kind == MainKind::Normal {
                    random_center_drag(&*bot.emulator, -110, 140, screen.width(), screen.height()).await;
                    crate::control::sleep_control(Duration::from_millis(450)).await?;
                }
                screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                det = match target_kind {
                    MainKind::Builder => {
                        detect_boat_to_builder(&screen, roi, bot.screen_cfg.main_boat_to_builder)
                    }
                    MainKind::Normal => {
                        detect_boat_to_main(&screen, roi, bot.screen_cfg.builder_boat_to_main)
                    }
                    MainKind::Unknown => return Ok(false),
                };
            }
        }

        if !tap_boat_detection(bot, &det, target_kind).await? {
            if target_kind == MainKind::Normal && attempt < MAX_BOAT_ATTEMPTS {
                tracing::warn!(
                    "Boat [BB->Normal] still not in safe position (attempt {}/{}) -> continuing to next attempt",
                    attempt,
                    MAX_BOAT_ATTEMPTS
                );
                continue;
            }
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
                "Successfully switched to {:?} (attempt {}/{})",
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
                "Boat timeout {}s (attempt {}/{}), still on {:?} -> retrying boat tap",
                BOAT_WAIT_TIMEOUT.as_secs(),
                attempt,
                MAX_BOAT_ATTEMPTS,
                origin_kind
            );
            continue;
        }

        // Masih transisi / loading / popup -> tunggu sebentar via wait_main_screen_kind
        tracing::info!(
            "Boat timeout {}s on step={:?}, waiting for screen to settle...",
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
            tracing::info!("Successfully switched to {:?} after screen settled", target_kind);
            bot.needs_converge = true;
            bot.village_diamond = None;
            return Ok(true);
        }

        if settled == origin_kind {
            tracing::warn!(
                "Still on {:?} after screen settled (attempt {}/{}) -> retrying boat tap",
                origin_kind,
                attempt,
                MAX_BOAT_ATTEMPTS
            );
            continue;
        }
    }

    tracing::warn!(
        "Failed to switch to {:?} after {} boat attempts",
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

pub const BB_TUNNEL_MIN_CONF: f32 = 0.80;

/// Detect BB cave/tunnel button (`tunnel_to_higher*.png` or `tunnel_to_lower*.png`) in its calibrated ROI.
/// Returns `Some((center_x, center_y, confidence, template_name))` on match.
pub fn detect_bb_tunnel(
    screen: &Image,
    target_stage: &str,
    min_confidence: f32,
) -> Option<(i32, i32, f32, String)> {
    let (prefix, search_rect) = match target_stage {
        "BH" => (asset_paths::TUNNEL_TO_HIGHER_PREFIX, asset_paths::TUNNEL_TO_HIGHER_RECT),
        "BL" => (asset_paths::TUNNEL_TO_LOWER_PREFIX, asset_paths::TUNNEL_TO_LOWER_RECT),
        _ => return None,
    };
    let bounds = rect_bounds(search_rect);
    let template_paths = list_boat_templates(prefix);
    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![0.95, 1.0, 1.05],
        ..Default::default()
    };

    let mut best: Option<(String, Match)> = None;
    let mut hits_summary: Vec<String> = Vec::new();
    let mut load_failed = 0usize;

    for tmpl_path in &template_paths {
        match Template::load(Path::new(tmpl_path)) {
            Ok(tmpl) => {
                if let Some(m) = matcher.find_best_region(screen, &tmpl, bounds) {
                    hits_summary.push(format!("{}={:.3}", short_template_name(tmpl_path), m.confidence));
                    if best.as_ref().map_or(true, |(_, bm)| m.confidence > bm.confidence) {
                        best = Some((tmpl_path.clone(), m));
                    }
                }
            }
            Err(_) => {
                load_failed += 1;
            }
        }
    }

    if let Some((matched_path, m)) = best {
        let (cx, cy) = m.center();
        let name = short_template_name(&matched_path).to_string();
        tracing::info!(
            "BB Tunnel [->{}] HIT scanned={} load_err={} hits=[{}] best={} xy=({},{}) center=({},{}) conf={:.3} roi={:?}",
            target_stage,
            template_paths.len(),
            load_failed,
            hits_summary.join(", "),
            name,
            m.x,
            m.y,
            cx,
            cy,
            m.confidence,
            search_rect
        );
        Some((cx, cy, m.confidence, name))
    } else {
        tracing::warn!(
            "BB Tunnel [->{}] MISS scanned={} load_err={} roi={:?} min_conf={:.2}",
            target_stage,
            template_paths.len(),
            load_failed,
            search_rect,
            min_confidence
        );
        None
    }
}

/// Switch Builder Base stage between Lower (`"BL"`) and Higher (`"BH"`) via the cave tunnel.
pub async fn switch_bb_stage(bot: &mut Bot, target_stage: &str, timeout: Duration) -> Result<bool> {
    if target_stage != "BL" && target_stage != "BH" {
        return Ok(false);
    }

    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let cur = crate::village::size::get_village_size(&screen);
    if cur.scenery == target_stage {
        return Ok(true);
    }

    let mut hit = detect_bb_tunnel(&screen, target_stage, BB_TUNNEL_MIN_CONF);
    if hit.is_none() {
        tracing::info!(
            "BB Tunnel [->{}] not found on current frame (stage={}) -> converging camera & rescanning",
            target_stage, cur.scenery
        );
        let _ = crate::village::view::converge_view_keep_stage(bot, 6, 25, 0.9, 1.2, false).await?;
        screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let re_cur = crate::village::size::get_village_size(&screen);
        if re_cur.scenery == target_stage {
            return Ok(true);
        }
        hit = detect_bb_tunnel(&screen, target_stage, BB_TUNNEL_MIN_CONF);
    }

    let Some((cx, cy, conf, tmpl_name)) = hit else {
        tracing::warn!("BB Tunnel [->{}] aborted: tunnel template not detected", target_stage);
        return Ok(false);
    };

    tracing::info!(
        "BB Tunnel [->{}] tapping {} at ({},{}) conf={:.3}",
        target_stage, tmpl_name, cx, cy, conf
    );
    bot.emulator.tap(cx, cy).await?;
    crate::control::sleep_control(Duration::from_secs(3)).await?;

    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        crate::control::check_control().await?;
        let frame = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let vs = crate::village::size::get_village_size(&frame);
        if vs.scenery == target_stage {
            tracing::info!("BB Tunnel: switched to stage '{}' -> converging camera", target_stage);
            let _ = crate::village::view::converge_view_keep_stage(bot, 6, 25, 0.9, 1.2, false).await?;
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            tracing::warn!(
                "BB Tunnel [->{}] timeout waiting for stage '{}' (last scenery='{}')",
                target_stage, target_stage, vs.scenery
            );
            return Ok(false);
        }
        crate::control::sleep_control(Duration::from_millis(450)).await?;
    }
}

/// Check whether `builderbase_routine` should run in this cycle.
/// - Multi-account (`switch_accounts.len() > 1`): once per account visit per cycle.
/// - Single-account: respects `config.village.builder_base_interval_secs`.
pub fn has_any_builderbase_task(
    v: &xbemod_common::config::VillageTasksConfig,
    s: &xbemod_common::config::SchedulerConfig,
) -> bool {
    let routine_active = v.builder_base_enabled && (v.builder_base_collect || s.clock_tower || v.bb_clear_obstacles || v.bb_clear_obstacles_stone);
    let attack_active = v.builder_base_attack;
    let upgrade_active =
        v.builder_base_upgrade && (v.bb_buildings.enabled || v.bb_lab.enabled || v.wallbb_enabled);
    routine_active || attack_active || upgrade_active
}

pub fn should_run_builderbase(bot: &Bot) -> bool {
    if !has_any_builderbase_task(&bot.config.village, &bot.config.scheduler) {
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
/// 2) Converge BB camera (`BL`/`BH`), Collect (Gold/Elixir/Gems/Elixir Cart/Clock Tower), Upgrade (Master Builder + Star Lab), Attack (2-star + surrender)
/// 3) Always return to Main Village via Boat before exiting.
pub async fn run_builderbase_routine(bot: &mut Bot) -> Result<()> {
    if !should_run_builderbase(bot) {
        return Ok(());
    }

    let roi = BuilderBaseRoiConfig::default();
    tracing::info!("=== Builder Base Routine START ===");
    bot.set_telemetry_step(xbemod_common::tr("step.bb_switch"));

    let entered = switch_to_builder_base(bot, Duration::from_secs(30)).await?;
    if !entered {
        tracing::warn!("Builder Base: failed to switch to Builder Base, skipping routine");
        return Ok(());
    }

    // Jalankan isi routine BB dan pastikan tetap berusaha pulang ke Main Village walau error.
    let inner_res: Result<()> = async {
        bot.set_telemetry_step(xbemod_common::tr("step.bb_converge"));
        let conv = converge_view(bot, 6, 25, 0.9, 1.2, false).await?;
        if !conv.scenery.is_empty() {
            if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&conv.scenery)
                .map(crate::village::scenery::resolve_ref_1080)
            {
                bot.village_diamond = Some(diamond);
            }
        }
        bot.needs_converge = false;

        if bot.config.village.builder_base_enabled {
            if bot.config.village.builder_base_collect {
                bot.set_telemetry_step(xbemod_common::tr("step.bb_collect"));
                let c_res = collect::collect_builder_base(bot, &roi, false).await?;
                tracing::info!(
                    "BB Collect done: hits={} cart={} clock_tower={}",
                    c_res.hits.len(),
                    c_res.elixir_cart_collected,
                    c_res.clock_tower_boosted
                );
            } else if bot.config.scheduler.clock_tower {
                bot.set_telemetry_step(xbemod_common::tr("step.bb_collect"));
                let boosted = collect::try_clock_tower_boost(bot, &roi, false).await?;
                tracing::info!("BB Clock Tower only done: boosted={}", boosted);
            }

            if bot.config.village.bb_clear_obstacles || bot.config.village.bb_clear_obstacles_stone {
                bot.set_telemetry_step(xbemod_common::tr("step.bb_obstacles"));
                match obstacles::clear_bb_obstacles(bot).await {
                    Ok(removed) => {
                        if removed > 0 {
                            tracing::info!("BB Obstacles done: removed={}", removed);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("BB Obstacles error (continuing routine): {}", e);
                    }
                }
            }
        }

        if bot.config.village.builder_base_upgrade {
            if bot.config.village.wallbb_enabled {
                bot.set_telemetry_step(xbemod_common::tr("step.bb_walls"));
                let w_cnt = walls::run_bb_wall_upgrade(bot, &roi, false).await?;
                if w_cnt > 0 {
                    tracing::info!("BB Wall Upgrade done: total_upgraded={}", w_cnt);
                }
            }

            if bot.config.village.bb_buildings.enabled || bot.config.village.bb_lab.enabled {
                bot.set_telemetry_step(xbemod_common::tr("step.bb_upgrade"));
                let u_res = upgrade::run_builder_base_upgrade(bot, &roi, false).await?;
                tracing::info!(
                    "BB Upgrade done: buildings_upgraded={} lab_upgraded={}",
                    u_res.buildings_upgraded,
                    u_res.lab_upgraded
                );
            }
        }

        if bot.config.village.builder_base_attack {
            let cg_bb = crate::clan_games::check_clan_games_for_bb(bot).await?;
            if cg_bb == crate::clan_games::CgBbCheckOutcome::SkipNoBbChallenge {
                bot.cg_active_bb_challenge = false;
                tracing::info!(
                    "BB Attack skipped: Clan Games active, no matching BB challenge / cooldown / running MV challenge"
                );
            } else {
                bot.cg_active_bb_challenge =
                    cg_bb == crate::clan_games::CgBbCheckOutcome::ProceedWithBbChallenge;
                if bot.cg_active_bb_challenge {
                    tracing::info!("BB Attack: priority on Clan Games challenge");
                }
                bot.set_telemetry_step(xbemod_common::tr("step.bb_attack"));
                let loop_res = attack::run_builder_base_attack_loop(bot, &roi).await;
                bot.cg_active_bb_challenge = false;
                let results = loop_res?;
                let total_runs = results.iter().filter(|r| r.executed).count();
                let total_stars: u32 = results.iter().map(|r| r.stars as u32).sum();
                tracing::info!(
                    "BB Attack done: {} battle(s) run, total {} stars",
                    total_runs,
                    total_stars
                );
            }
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
        bot.set_telemetry_step(xbemod_common::tr("step.bb_return"));
        let returned = switch_to_main_village(bot, Duration::from_secs(30)).await?;
        if !returned {
            tracing::warn!("Builder Base: failed to return via boat, trying recover_main_screen");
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
    bot.force_zoomout_on_converge = true;
    bot.village_diamond = None;
    bot.last_builder_base = Some(Instant::now());
    tracing::info!("=== Builder Base Routine END ===");

    if let Err(ref e) = inner_res {
        if !crate::control::is_stopped_error(e) {
            let recovered_normal = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
                .await
                .map(|img| {
                    detect_screen(&analyzer, &img, &bot.screen_cfg) == ScreenStep::MainScreen
                        && check_main_screen(&analyzer, &img, &bot.screen_cfg)
                            == Some(MainKind::Normal)
                })
                .unwrap_or(false);
            if recovered_normal {
                tracing::warn!(
                    "Builder Base routine errored ({:#}), but screen recovered to MainScreen(Normal); continuing normal loop.",
                    e
                );
                return Ok(());
            }
        }
    }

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
    fn boat_detection_never_falls_back_to_calibrated_rect() {
        let roi = BuilderBaseRoiConfig::default();
        let img = Image::new(1080, 760);
        let uncal = detect_boat_to_builder(&img, &roi, (0, 0, 0, 0));
        assert!(uncal.target.is_none());
        assert_eq!(uncal.source, "none");

        let cal = detect_boat_to_builder(&img, &roi, (180, 560, 40, 40));
        assert!(cal.target.is_none());
        assert_eq!(cal.source, "none");
    }

    #[test]
    fn bb_boat_safe_click_rejects_resource_bar_and_clamps_rect() {
        assert!(!is_safe_boat_target(MainKind::Normal, 855, 10));
        assert!(!is_safe_boat_target(MainKind::Normal, 820, 80));
        assert!(is_safe_boat_target(MainKind::Normal, 819, 80));
        assert!(is_safe_boat_target(MainKind::Builder, 855, 10));

        assert_eq!(
            clamped_boat_tap_rect((795, 70, 50, 50), MainKind::Normal),
            (795, 70, 25, 50)
        );
        assert_eq!(
            clamped_boat_tap_rect((720, 70, 50, 50), MainKind::Normal),
            (720, 70, 50, 50)
        );
    }

    #[test]
    fn boat_template_filename_matches_prefix_wildcard() {
        assert!(is_boat_template_filename("boat_to_builder.png", "boat_to_builder"));
        assert!(is_boat_template_filename("boat_to_builder_1.png", "boat_to_builder"));
        assert!(is_boat_template_filename("boat_to_builder_winter.PNG", "boat_to_builder"));
        assert!(!is_boat_template_filename("boat_to_main.png", "boat_to_builder"));
        assert!(!is_boat_template_filename("boat_to_builder.txt", "boat_to_builder"));
        assert!(is_boat_template_filename("boat_to_main_2.png", "boat_to_main"));
        assert!(is_boat_template_filename("BOAT_TO_MAIN_event.PNG", "boat_to_main"));
    }

    #[test]
    fn bb_trigger_requires_any_active_section() {
        let mut v = xbemod_common::config::VillageTasksConfig::default();
        let mut s = xbemod_common::config::SchedulerConfig::default();
        s.clock_tower = true;

        // Default: Routine/Attack/Upgrade off -> disabled even if sub-toggles (collect/lab/buildings) are true
        assert!(!has_any_builderbase_task(&v, &s));

        // Routine enabled with collect/clock_tower off -> nothing to run
        v.builder_base_enabled = true;
        v.builder_base_collect = false;
        s.clock_tower = false;
        assert!(!has_any_builderbase_task(&v, &s));

        // Routine enabled with bb_clear_obstacles only -> active
        v.bb_clear_obstacles = true;
        assert!(has_any_builderbase_task(&v, &s));
        v.bb_clear_obstacles = false;
        assert!(!has_any_builderbase_task(&v, &s));

        // Routine enabled with clock_tower only -> active
        s.clock_tower = true;
        assert!(has_any_builderbase_task(&v, &s));

        // Routine off, Attack on -> active
        v.builder_base_enabled = false;
        v.builder_base_attack = true;
        assert!(has_any_builderbase_task(&v, &s));

        // Attack off, Upgrade master off -> Walls alone must NOT trigger BB
        v.builder_base_attack = false;
        v.wallbb_enabled = true;
        assert!(!has_any_builderbase_task(&v, &s));

        // Upgrade master on with all 3 sub-toggles off -> nothing to run
        v.builder_base_upgrade = true;
        v.bb_buildings.enabled = false;
        v.bb_lab.enabled = false;
        v.wallbb_enabled = false;
        assert!(!has_any_builderbase_task(&v, &s));

        // Upgrade master on + Walls only -> active
        v.wallbb_enabled = true;
        assert!(has_any_builderbase_task(&v, &s));

        // Upgrade master on + Buildings only -> active
        v.wallbb_enabled = false;
        v.bb_buildings.enabled = true;
        assert!(has_any_builderbase_task(&v, &s));
    }
}