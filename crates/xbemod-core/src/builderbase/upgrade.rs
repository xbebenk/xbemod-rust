//! Builder Base auto-upgrade: Master Builder (Buildings) & Star Laboratory.

use crate::auto_upgrade::actions::{close_builder_menu, is_gem_open};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate, UpgradeCategory, UpgradeScore,
    UpgradeSession, UpgradeTab,
};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::auto_upgrade::scoring::{
    check_lab_or_pet_resource, check_resource_for_upgrade, find_priority_index,
    score_lab_candidates,
};
use crate::auto_upgrade::vision::{
    find_upgrade_rows, has_active_top_progress_bar, read_drawer_resources, scan_drawer_tab_rows,
};
use crate::bot::Bot;
use crate::builderbase::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::helpers::click::{click_away, tap, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_in_rect, rect_bounds};
use crate::helpers::pixels::grab_screen;
use crate::screen::{
    detect_main_kind, detect_screen, dismiss_screen_step_with_image, CoCScreenConfig,
    MainKind, ScreenStep,
};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, Match, SymbolOcr, Template, TemplateMatcher};

/// Builder Base resource & Master Builder HUD snapshot.
#[derive(Debug, Clone, Default)]
pub struct BbVillageReport {
    pub gold: u64,
    pub elixir: u64,
    pub gems: u64,
    pub free_builders: u32,
    pub total_builders: u32,
    pub ok: bool,
}

/// Summary of a Builder Base upgrade pass.
#[derive(Debug, Clone, Default)]
pub struct BbUpgradeSummary {
    pub report: BbVillageReport,
    pub active_tab: Option<UpgradeTab>,
    pub drawer_header: Option<String>,
    pub buildings_candidates: usize,
    pub lab_candidates: usize,
    pub buildings_upgraded: usize,
    pub lab_upgraded: usize,
}

fn isolate_white_hud(img: &ImageBuf) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    for (px, py, p) in img.enumerate_pixels() {
        if p[0] >= 210 && p[1] >= 210 && p[2] >= 200 {
            out.put_pixel(px, py, *p);
        }
    }
    out
}

fn ocr_hud_u64(ocr: &SymbolOcr, screen: &Image, r: (i32, i32, u32, u32)) -> u64 {
    let (x, y, w, h) = r;
    if x < 0
        || y < 0
        || (x as u32).saturating_add(w) > screen.width()
        || (y as u32).saturating_add(h) > screen.height()
        || !ocr.fonts.contains_key("coc-ms")
    {
        return 0;
    }
    let crop = image::imageops::crop_imm(screen, x as u32, y as u32, w, h).to_image();
    let white = isolate_white_hud(&crop);
    ocr.recognize(&white, "coc-ms")
        .ok()
        .and_then(|res| {
            let d: String = res.text.chars().filter(|c| c.is_ascii_digit()).collect();
            (!d.is_empty()).then(|| d.parse::<u64>().ok()).flatten()
        })
        .unwrap_or(0)
}

fn ocr_builders_pair(ocr: &SymbolOcr, screen: &Image, r: (i32, i32, u32, u32)) -> (u32, u32) {
    let (x, y, w, h) = r;
    if x < 0
        || y < 0
        || (x as u32).saturating_add(w) > screen.width()
        || (y as u32).saturating_add(h) > screen.height()
        || !ocr.fonts.contains_key("coc-Builders")
    {
        return (0, 0);
    }
    let crop = image::imageops::crop_imm(screen, x as u32, y as u32, w, h).to_image();
    let white = isolate_white_hud(&crop);
    let Ok(res) = ocr.recognize(&white, "coc-Builders") else {
        return (0, 0);
    };
    let raw = res.text.trim();
    let Some(pos) = raw.find('#') else {
        return (0, 0);
    };
    let digits = |s: &str| -> u32 {
        s.chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    };
    (digits(&raw[..pos]), digits(&raw[pos + 1..]))
}

/// Read Builder Gold, Builder Elixir, Gems, and Master Builders from a Builder Base `MainScreen` image.
pub fn read_bb_report_from_image(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &BuilderBaseRoiConfig,
    screen_cfg: &CoCScreenConfig,
) -> BbVillageReport {
    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, screen, screen_cfg) != ScreenStep::MainScreen
        || detect_main_kind(&analyzer, screen, screen_cfg) != MainKind::Builder
    {
        return BbVillageReport::default();
    }
    let gold = ocr_hud_u64(ocr, screen, roi.bb_gold_hud);
    let elixir = ocr_hud_u64(ocr, screen, roi.bb_elixir_hud);
    let gems = ocr_hud_u64(ocr, screen, roi.bb_gems_hud);
    let (free_builders, total_builders) = ocr_builders_pair(ocr, screen, roi.bb_builders_hud);
    BbVillageReport {
        gold,
        elixir,
        gems,
        free_builders,
        total_builders,
        ok: total_builders > 0,
    }
}

/// Load `AutoUpgradeAssets` with optional Builder Base overrides (`assets/templates/builderbase/upgrade/*.png`).
pub fn load_bb_upgrade_assets() -> AutoUpgradeAssets {
    let base = Path::new("assets").join("templates").join("auto_upgrade");
    let mut assets = AutoUpgradeAssets::load(&base);

    let load_if_exists = |path_str: &str| -> Option<Template> {
        let p = Path::new(path_str);
        if xbemod_vision::assets::exists(p) {
            Template::load(p).ok()
        } else {
            None
        }
    };

    if let Some(t) = load_if_exists(asset_paths::UPGRADE_RES_GOLD) {
        assets.resources.insert(ResourceType::Gold, t);
    }
    if let Some(t) = load_if_exists(asset_paths::UPGRADE_RES_ELIXIR) {
        assets.resources.insert(ResourceType::Elixir, t);
    }
    assets.tab_buildings = load_if_exists(asset_paths::UPGRADE_TAB_BUILDINGS);
    assets.tab_lab = load_if_exists(asset_paths::UPGRADE_TAB_LAB);
    if let Some(t) = load_if_exists(asset_paths::UPGRADE_BUTTON) {
        assets.upgrade_button = Some(t);
    }
    // Builder Base does not use Dark Elixir
    assets.resources.remove(&ResourceType::DarkElixir);
    assets
}

/// Classify Builder Base drawer header OCR text into `Buildings` or `Laboratory`.
pub fn classify_bb_drawer_header(header_text: &str) -> Option<UpgradeTab> {
    let norm: String = header_text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.contains("star")
        || norm.contains("lab")
        || norm.contains("research")
        || norm.contains("army")
    {
        Some(UpgradeTab::Laboratory)
    } else if norm.contains("master")
        || norm.contains("builder")
        || norm.contains("building")
        || norm.contains("suggested")
        || norm.contains("hero")
    {
        Some(UpgradeTab::Buildings)
    } else {
        None
    }
}

/// Detect active Builder Base drawer tab (`Buildings` vs `Laboratory`)
/// using header template (`tab_buildings.png` / `tab_lab.png`).
pub fn detect_bb_active_drawer_tab(
    screen: &Image,
    assets: &AutoUpgradeAssets,
    _ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
) -> Option<UpgradeTab> {
    let (hx, hy, hw, hh) = roi.drawer_header_title;
    if hx < 0
        || hy < 0
        || (hx as u32).saturating_add(hw) > screen.width()
        || (hy as u32).saturating_add(hh) > screen.height()
    {
        return None;
    }
    let region = (hx, hy, hx + hw as i32, hy + hh as i32);
    let matcher = TemplateMatcher {
        min_confidence: 0.85,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut best: Option<(UpgradeTab, f32)> = None;
    for (tab, opt) in [
        (UpgradeTab::Buildings, assets.tab_buildings.as_ref()),
        (UpgradeTab::Laboratory, assets.tab_lab.as_ref()),
    ] {
        if let Some(t) = opt {
            if let Some(m) = matcher.find_best_region(screen, t, region) {
                if best.map_or(true, |(_, c)| m.confidence > c) {
                    best = Some((tab, m.confidence));
                }
            }
        }
    }
    best.map(|(tab, _)| tab)
}
pub(crate) async fn open_bb_builder_menu(bot: &mut Bot, _bb_roi: &BuilderBaseRoiConfig) -> Result<bool> {
    crate::auto_upgrade::actions::open_main_builder(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.auto_upgrade_roi,
        &bot.screen_cfg,
    )
    .await
}
async fn dismiss_upgrade_modal(bot: &mut Bot, _roi: &AutoUpgradeRoiConfig) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
    if step == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step_with_image(&*bot.emulator, ScreenStep::UpgradeWindow, Some(&screen), &bot.screen_cfg).await?;
    } else {
        tracing::info!(
            "BB dismiss_upgrade_modal: screen is not UpgradeWindow (step={:?}); skipping click_away",
            step
        );
    }
    wait_ms(400).await;
    Ok(())
}

/// Cari & tap tombol Upgrade di popup konfirmasi Builder Base:
/// - `is_lab = true` (Star Lab): cari di pojok kanan-bawah modal `(680, 500, 360, 175)`.
/// - `is_lab = false` (Buildings/Heroes): pakai `bb_roi.upgrade_button_search_rect`.
/// Selalu match template sesuai resource kandidat (`Gold` vs `Elixir`), tidak pernah cross-match.
async fn tap_bb_upgrade_button(
    bot: &mut Bot,
    candidate: &UpgradeCandidate,
    assets: &AutoUpgradeAssets,
    bb_roi: &BuilderBaseRoiConfig,
    is_lab: bool,
) -> Result<bool> {
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
    if step != ScreenStep::UpgradeWindow {
        let dbg_dir = xbemod_common::logs_path("builderbase_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let ov_name = if is_lab { "bb_lab_upgrade_overlay.png" } else { "bb_bld_upgrade_overlay.png" };
        let _ = screen.save(dbg_dir.join(ov_name));
        tracing::warn!(
            "BB {} UpgradeWindow did not open for '{}' (step={:?}); aborting click",
            if is_lab { "Star Lab" } else { "Buildings" },
            candidate.name,
            step
        );
        return Ok(false);
    }

    let search_rect = if is_lab {
        (680, 500, 360, 175)
    } else {
        bb_roi.upgrade_button_search_rect
    };
    let bounds = rect_bounds(search_rect);

    let primary_path = match candidate.resource {
        ResourceType::Gold => asset_paths::UPGRADE_BUTTON_GOLD,
        _ => asset_paths::UPGRADE_BUTTON_ELIX,
    };

    let mut matched: Option<(&str, Match)> = None;
    let p = Path::new(primary_path);
    if xbemod_vision::assets::exists(p) {
        if let Ok(tmpl) = Template::load(p) {
            if let Some(m) = match_in_rect(&screen, &tmpl, bounds, 0.78) {
                matched = Some((primary_path, m));
            }
        }
    }

    if matched.is_none() {
        let generic_p = Path::new(asset_paths::UPGRADE_BUTTON);
        if xbemod_vision::assets::exists(generic_p) {
            if let Ok(tmpl) = Template::load(generic_p) {
                if let Some(m) = match_in_rect(&screen, &tmpl, bounds, 0.78) {
                    matched = Some((asset_paths::UPGRADE_BUTTON, m));
                }
            }
        } else if let Some(fallback_tmpl) = &assets.upgrade_button {
            if let Some(m) = match_in_rect(&screen, fallback_tmpl, bounds, 0.78) {
                matched = Some(("assets/auto_upgrade/upgrade_button.png", m));
            }
        }
    }

    let click_rect = matched.as_ref().map(|(_, m)| {
        if is_lab {
            (m.x, m.y, m.w, m.h)
        } else {
            (m.x.saturating_sub(150), m.y.saturating_sub(25), 95, 50)
        }
    });

    {
        let dbg_dir = xbemod_common::logs_path("builderbase_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let mut ov = screen.clone();
        crate::helpers::pixels::draw_rect(
            &mut ov,
            search_rect.0,
            search_rect.1,
            search_rect.2,
            search_rect.3,
            (0, 220, 255, 255),
            2,
        );
        if let Some((_, ref m)) = matched {
            crate::helpers::pixels::draw_rect(&mut ov, m.x, m.y, m.w, m.h, (0, 255, 90, 255), 2);
        }
        if let Some(cr) = click_rect {
            if !is_lab {
                crate::helpers::pixels::draw_rect(&mut ov, cr.0, cr.1, cr.2, cr.3, (255, 200, 0, 255), 2);
            }
        }
        let ov_name = if is_lab { "bb_lab_upgrade_overlay.png" } else { "bb_bld_upgrade_overlay.png" };
        let _ = ov.save(dbg_dir.join(ov_name));
    }

    if let (Some((matched_path, m)), Some(cr)) = (matched, click_rect) {
        tracing::info!(
            "BB {} upgrade button found ({}) at ({},{},{}x{}) conf={:.2} step={:?} -> tapping rect {:?}",
            if is_lab { "Star Lab" } else { "Buildings" },
            matched_path,
            m.x,
            m.y,
            m.w,
            m.h,
            m.confidence,
            step,
            cr
        );
        tap_rect_random(&*bot.emulator, cr).await?;
        return Ok(true);
    }

    tracing::warn!(
        "BB {} upgrade_button not found in {:?} for '{}' ({:?}); aborting blind click",
        if is_lab { "Star Lab" } else { "Buildings" },
        search_rect,
        candidate.name,
        candidate.resource
    );
    Ok(false)
}

async fn do_bb_upgrade_candidate(
    bot: &mut Bot,
    candidate: &UpgradeCandidate,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    bb_roi: &BuilderBaseRoiConfig,
    dry_run: bool,
    is_lab: bool,
) -> Result<bool> {
    tap(&*bot.emulator, candidate.click_x, candidate.click_y).await?;
    wait_ms(if is_lab { 950 } else { 1000 }).await;

    if dry_run {
        tracing::info!(
            "[BB TEST MODE] Popup {} opened for '{}' at ({}, {}), dismissing",
            if is_lab { "Star Lab" } else { "Buildings" },
            candidate.name,
            candidate.click_x,
            candidate.click_y
        );
        dismiss_upgrade_modal(bot, roi).await?;
        return Ok(false);
    }

    if !tap_bb_upgrade_button(bot, candidate, assets, bb_roi, is_lab).await? {
        dismiss_upgrade_modal(bot, roi).await?;
        return Ok(false);
    }
    wait_ms(550).await;

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_gem_open(&screen, roi).await {
        tracing::warn!(
            "BB Gem window opened while upgrading '{}', aborting",
            candidate.name
        );
        click_away(&*bot.emulator).await?;
        wait_ms(400).await;
        return Ok(false);
    }

    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, &screen, &bot.screen_cfg) == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step_with_image(&*bot.emulator, ScreenStep::UpgradeWindow, Some(&screen), &bot.screen_cfg).await?;
        wait_ms(350).await;
    }

    tracing::info!(
        "BB {} upgrade '{}' succeeded (res={:?}, cost={})",
        if is_lab { "Star Lab" } else { "Buildings" },
        candidate.name,
        candidate.resource,
        candidate.cost
    );
    Ok(true)
}

pub(crate) async fn switch_bb_tab(
    bot: &mut Bot,
    assets: &AutoUpgradeAssets,
    roi: &AutoUpgradeRoiConfig,
    target: UpgradeTab,
) -> Result<bool> {
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    {
        let ocr = bot.auto_upgrade_ocr.borrow();
        if detect_bb_active_drawer_tab(&screen, assets, &ocr, roi) == Some(target) {
            return Ok(true);
        }
    }

    let tab_rect = match target {
        UpgradeTab::Buildings => roi.tab_buildings,
        UpgradeTab::Laboratory => roi.tab_lab,
        _ => return Ok(false),
    };

    let mut last_detected = None;
    for attempt in 1..=2 {
        tracing::info!(
            "BB BuilderMenu: switch tab -> {:?} (attempt {}/2) tap random rect {:?}",
            target,
            attempt,
            tab_rect
        );
        tap_rect_random(&*bot.emulator, tab_rect).await?;
        crate::control::sleep_control(Duration::from_millis(500)).await?;
        let fresh = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let ocr = bot.auto_upgrade_ocr.borrow();
        let detected = detect_bb_active_drawer_tab(&fresh, assets, &ocr, roi);
        if detected == Some(target) {
            return Ok(true);
        }
        last_detected = detected;
    }
    tracing::info!(
        "BB BuilderMenu: tab {:?} inactive after tapping rect {:?} (detected={:?}, roi={:?})",
        target,
        tab_rect,
        last_detected,
        roi.drawer_header_title
    );
    Ok(false)
}

/// Skor kandidat bangunan Builder Base berdasarkan `BbBuildingsConfig`:
/// 1. `"Wall"` selalu `Disabled` (ditangani runner khusus `wallbb_enabled`)
/// 2. Priority list user (index 0 paling tinggi: `10_000 - idx`)
/// 3. Fallback (`upgrade_any = true`): `100` (pertahankan urutan CoC dari atas ke bawah)
/// 4. Jika tidak cocok & `upgrade_any = false` -> `Disabled`
pub fn score_bb_buildings_candidates(
    candidates: &mut [UpgradeCandidate],
    cfg: &xbemod_common::BbBuildingsConfig,
) {
    for c in candidates.iter_mut() {
        if c.name.eq_ignore_ascii_case("wall") {
            c.score = UpgradeScore::Disabled;
            c.category = UpgradeCategory::EssentialDisabled;
        } else if let Some(idx) = find_priority_index(&c.name, &cfg.priority) {
            c.score = UpgradeScore::Value(10_000u32.saturating_sub(idx as u32));
            c.category = UpgradeCategory::Priority;
        } else if cfg.upgrade_any {
            c.score = UpgradeScore::Value(100);
            c.category = UpgradeCategory::Common;
        } else {
            c.score = UpgradeScore::Disabled;
            c.category = UpgradeCategory::EssentialDisabled;
        }
    }
}

fn build_bb_upgrade_config(bot: &Bot, dry_run: bool) -> AutoUpgradeConfig {
    AutoUpgradeConfig {
        enabled: true,
        test_mode: dry_run || bot.auto_upgrade_config.test_mode,
        town_hall_level: 0,
        stay_at_th_level: 0,
        chk_rush_th: false,
        smart_min_gold: 0,
        smart_min_elixir: 0,
        upgrade_other_defenses: true,
        walls: xbemod_common::WallConfig {
            enabled: bot.auto_upgrade_config.walls.enabled,
            max_level: 10,
            ..Default::default()
        },
        lab: bot.config.village.bb_lab.clone(),
        ..Default::default()
    }
}

/// Run Builder Base upgrade pass (Master Builder Buildings + Star Laboratory).
pub async fn run_builder_base_upgrade(
    bot: &mut Bot,
    bb_roi: &BuilderBaseRoiConfig,
    dry_run: bool,
) -> Result<BbUpgradeSummary> {
    let mut summary = BbUpgradeSummary::default();
    let cfg = build_bb_upgrade_config(bot, dry_run);
    let assets = load_bb_upgrade_assets();
    let roi = bb_roi.as_auto_upgrade_roi(&bot.auto_upgrade_roi);

    // 1. Read Builder Base MainScreen HUD
    let initial_screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let report = {
        let ocr = bot.auto_upgrade_ocr.borrow();
        read_bb_report_from_image(&initial_screen, &ocr, bb_roi, &bot.screen_cfg)
    };
    let mut gold = report.gold;
    let mut elixir = report.elixir;
    let mut free_builders = report.free_builders;
    tracing::info!(
        "BB Report: BG={} BE={} GEM={} MasterBuilders={}/{} (ok={})",
        gold,
        elixir,
        report.gems,
        report.free_builders,
        report.total_builders,
        report.ok
    );
    summary.report = report.clone();

    let bb_bld_cfg = bot.config.village.bb_buildings.clone();
    let bld_wants_run =
        bb_bld_cfg.enabled && (!bb_bld_cfg.priority.is_empty() || bb_bld_cfg.upgrade_any);
    if (!bld_wants_run || (!dry_run && report.ok && free_builders == 0)) && !cfg.lab.enabled {
        tracing::info!(
            "BB Upgrade: Buildings (enabled={}, free={}/{}) & Star Lab inactive, skipping",
            bb_bld_cfg.enabled,
            free_builders,
            report.total_builders
        );
        return Ok(summary);
    }

    // 2. Open BB Builder Menu
    if !open_bb_builder_menu(bot, bb_roi).await? {
        tracing::warn!("BB Upgrade: failed to open Master Builder Menu");
        return Ok(summary);
    }

    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let ocr = bot.auto_upgrade_ocr.borrow();
        summary.active_tab = detect_bb_active_drawer_tab(&screen, &assets, &ocr, &roi);
        summary.drawer_header = summary.active_tab.map(|t| format!("{:?}", t));
        if let Some((dg, de, _)) = read_drawer_resources(&screen, &ocr, &roi, Some(false)) {
            gold = dg;
            elixir = de;
        }
    }

    let mut session = UpgradeSession::default();

    // 3. Tab Buildings (Master Builder)
    let can_build = bld_wants_run && (!report.ok || free_builders > 0 || dry_run);

    if can_build {
        let max_rounds: usize = if dry_run { 1 } else { 2 };
        for _round in 0..max_rounds {
            if !dry_run && report.ok && free_builders == 0 {
                break;
            }
            if !open_bb_builder_menu(bot, bb_roi).await? {
                break;
            }
            if !switch_bb_tab(bot, &assets, &roi, UpgradeTab::Buildings).await? {
                break;
            }

            let has_priority = !bb_bld_cfg.priority.is_empty();
            let mut same_cost = 0u32;
            let mut last_bottom: Option<(ResourceType, u64)> = None;
            let mut last_scanned_page = 1usize;
            let mut best: Option<(usize, UpgradeCandidate)> = None;

            for scroll_idx in 1..=8usize {
                crate::control::check_control_or(&bot.control).await?;
                last_scanned_page = scroll_idx;

                if let Ok(scr) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    if let Some((dg, de, _)) = read_drawer_resources(&scr, &ocr, &roi, Some(false)) {
                        gold = dg;
                        elixir = de;
                    }
                }

                let (mut candidates, bottom_cost) = {
                    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
                    find_upgrade_rows(
                        &*bot.emulator,
                        &mut *bot.capture,
                        &bot.screenshot_path,
                        &assets,
                        &roi,
                        &mut ocr,
                        &mut session,
                        &cfg,
                        gold,
                        elixir,
                        0,
                    )
                    .await?
                };

                // Kembalikan urutan asli atas-ke-bawah sebelum scoring BB
                candidates.sort_by_key(|c| c.anchor_y);
                score_bb_buildings_candidates(&mut candidates, &bb_bld_cfg);
                summary.buildings_candidates += candidates.len();

                let raw_desc: Vec<String> = candidates
                    .iter()
                    .map(|c| format!("{}(cost={},score={:?})", c.name, c.cost, c.score))
                    .collect();

                candidates.retain(|c| c.score != UpgradeScore::Disabled);
                candidates.retain(|c| check_resource_for_upgrade(c, gold, elixir, 0, &cfg));
                candidates.sort_by(|a, b| b.score.cmp(&a.score));

                tracing::info!(
                    "BB Buildings p{}: prio={:?} any={} bg={} be={} raw=[{}] eligible={}",
                    scroll_idx,
                    bb_bld_cfg.priority,
                    bb_bld_cfg.upgrade_any,
                    gold,
                    elixir,
                    raw_desc.join(", "),
                    candidates.len()
                );

                if let Some(top) = candidates.into_iter().next() {
                    let is_better = best
                        .as_ref()
                        .map_or(true, |(_, cur)| top.score > cur.score);
                    if is_better {
                        best = Some((scroll_idx, top));
                    }
                }

                // Tanpa custom priority: langsung ambil kandidat eligible teratas di halaman ini.
                // Dengan custom priority: stop lebih awal jika prioritas #1 (score 10_000) sudah ketemu.
                if let Some((_, ref cur_best)) = best {
                    if !has_priority || cur_best.score == UpgradeScore::Value(10_000) {
                        break;
                    }
                }

                if let Some((res, cost)) = bottom_cost {
                    if let Some((lr, lc)) = last_bottom {
                        if res == lr && cost == lc {
                            same_cost += 1;
                            if same_cost > 1 {
                                break;
                            }
                        } else {
                            same_cost = 0;
                        }
                    }
                    last_bottom = Some((res, cost));
                }

                if scroll_idx < 8 {
                    let (sx, sy_start, sy_end) = roi.list_swipe;
                    let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 800).await;
                    crate::control::sleep_control(Duration::from_millis(900)).await?;
                }
            }

            let Some((best_page, mut chosen)) = best else {
                break;
            };

            // Jika target terbaik ada di halaman sebelumnya, buka ulang menu & swipe ke halaman target
            if best_page != last_scanned_page {
                tracing::info!(
                    "BB Buildings: navigating back to page {} for '{}' (currently p{})",
                    best_page,
                    chosen.name,
                    last_scanned_page
                );
                close_builder_menu(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &roi,
                    &bot.screen_cfg,
                )
                .await?;
                crate::control::sleep_control(Duration::from_millis(350)).await?;
                if !open_bb_builder_menu(bot, bb_roi).await?
                    || !switch_bb_tab(bot, &assets, &roi, UpgradeTab::Buildings).await?
                {
                    break;
                }
                for _ in 1..best_page {
                    let (sx, sy_start, sy_end) = roi.list_swipe;
                    let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 800).await;
                    crate::control::sleep_control(Duration::from_millis(900)).await?;
                }
                let (mut fresh_cands, _) = {
                    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
                    find_upgrade_rows(
                        &*bot.emulator,
                        &mut *bot.capture,
                        &bot.screenshot_path,
                        &assets,
                        &roi,
                        &mut ocr,
                        &mut session,
                        &cfg,
                        gold,
                        elixir,
                        0,
                    )
                    .await?
                };
                score_bb_buildings_candidates(&mut fresh_cands, &bb_bld_cfg);
                if let Some(matched) = fresh_cands
                    .into_iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&chosen.name) && c.score != UpgradeScore::Disabled)
                {
                    chosen = matched;
                }
            }

            tracing::info!(
                "BB Buildings: selected='{}' (page={}, score={:?}, res={:?}, cost={})",
                chosen.name,
                best_page,
                chosen.score,
                chosen.resource,
                chosen.cost
            );

            if dry_run {
                tracing::info!(
                    "[BB TEST MODE] Buildings candidate found: {} (res={:?}, cost={})",
                    chosen.name,
                    chosen.resource,
                    chosen.cost
                );
                break;
            }

            let ok = do_bb_upgrade_candidate(
                bot,
                &chosen,
                &assets,
                &roi,
                bb_roi,
                false,
                false,
            )
            .await?;
            if ok {
                summary.buildings_upgraded += 1;
                session.found_new_upgrade = true;
                match chosen.resource {
                    ResourceType::Gold => gold = gold.saturating_sub(chosen.cost as u64),
                    ResourceType::Elixir => elixir = elixir.saturating_sub(chosen.cost as u64),
                    _ => {}
                }
                free_builders = free_builders.saturating_sub(1);
                crate::control::sleep_control(Duration::from_millis(500)).await?;
            } else {
                break;
            }
        }
    } else if !bb_bld_cfg.enabled {
        tracing::info!("BB Buildings: disabled by config, skip");
    } else if !bb_bld_cfg.upgrade_any && bb_bld_cfg.priority.is_empty() {
        tracing::info!("BB Buildings: priority empty & upgrade_any=false, skipping");
    }
    // 4. Tab Star Laboratory (jika aktif)
    if cfg.lab.enabled
        && open_bb_builder_menu(bot, bb_roi).await?
        && switch_bb_tab(bot, &assets, &roi, UpgradeTab::Laboratory).await?
    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if has_active_top_progress_bar(&screen, &roi) {
            tracing::info!("BB Star Lab: research in progress (active progress bar), skipping");
        } else {
            let mut rows: Vec<UpgradeCandidate> = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                if let Some((_, de, _)) = read_drawer_resources(&screen, &ocr, &roi, Some(false)) {
                    elixir = de;
                }
                scan_drawer_tab_rows(&screen, UpgradeTab::Laboratory, &assets, &roi, &ocr)
            };
            summary.lab_candidates = rows.len();
            score_lab_candidates(&mut rows, &cfg.lab);
            let raw_desc: Vec<String> = rows
                .iter()
                .map(|c| format!("{}(cost={},score={:?})", c.name, c.cost, c.score))
                .collect();
            rows.retain(|c| c.score != UpgradeScore::Disabled);
            rows.retain(|c| check_lab_or_pet_resource(c, elixir, 0, &cfg));
            rows.sort_by(|a, b| b.score.cmp(&a.score));
            tracing::info!(
                "BB Star Lab: prio={:?} any={} elixir={} raw=[{}] eligible={}",
                cfg.lab.priority,
                cfg.lab.upgrade_any,
                elixir,
                raw_desc.join(", "),
                rows.len()
            );

            if let Some(target) = rows.into_iter().next() {
                tracing::info!(
                    "BB Star Lab: selected={} (cost={}, score={:?})",
                    target.name,
                    target.cost,
                    target.score
                );
                if dry_run {
                    tracing::info!(
                        "[BB TEST MODE] Star Lab candidate found: {} (cost={})",
                        target.name,
                        target.cost
                    );
                } else {
                    let ok = do_bb_upgrade_candidate(
                        bot,
                        &target,
                        &assets,
                        &roi,
                        bb_roi,
                        false,
                        true,
                    )
                    .await?;
                    if ok {
                        summary.lab_upgraded += 1;
                    }
                }
            }
        }
    }

    // 5. Close BuilderMenu cleanly
    close_builder_menu(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &roi,
        &bot.screen_cfg,
    )
    .await?;

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_upgrade::models::UpgradeSection;

    fn cand(name: &str, anchor_y: i32) -> UpgradeCandidate {
        UpgradeCandidate {
            resource: ResourceType::Gold,
            click_x: 900,
            click_y: anchor_y + 30,
            anchor_y,
            name: name.to_string(),
            cost: 100_000,
            score: UpgradeScore::Value(1),
            category: UpgradeCategory::Common,
            section: UpgradeSection::Normal,
            ore_cost: None,
        }
    }

    #[test]
    fn bb_buildings_scoring_respects_priority_and_upgrade_any() {
        let cfg = xbemod_common::BbBuildingsConfig {
            enabled: true,
            priority: vec![
                "Builder Hall".to_string(),
                "Clock Tower".to_string(),
                "Star Laboratory".to_string(),
            ],
            upgrade_any: true,
        };
        let mut cs = vec![
            cand("Wall", 100),
            cand("Cannon", 200),
            cand("Star Laboratory", 300),
            cand("Clock Tower", 400),
            cand("BuilderHall", 500),
        ];
        score_bb_buildings_candidates(&mut cs, &cfg);
        assert_eq!(cs[0].score, UpgradeScore::Disabled);
        assert_eq!(cs[1].score, UpgradeScore::Value(100));
        assert!(cs[4].score > cs[3].score);
        assert!(cs[3].score > cs[2].score);
        assert!(cs[2].score > cs[1].score);

        let strict = xbemod_common::BbBuildingsConfig {
            upgrade_any: false,
            ..cfg
        };
        score_bb_buildings_candidates(&mut cs, &strict);
        assert_eq!(cs[1].score, UpgradeScore::Disabled);
        assert!(cs[2].score > UpgradeScore::Value(0));
    }
}