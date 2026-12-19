//! Builder Base auto-upgrade: Master Builder (Buildings) & Star Laboratory.

use crate::auto_upgrade::actions::{close_builder_menu, is_gem_open};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate, UpgradeScore, UpgradeSession, UpgradeTab,
};
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::auto_upgrade::scoring::{
    check_lab_or_pet_resource, check_resource_for_upgrade, score_lab_candidates,
};
use crate::auto_upgrade::vision::{
    detect_active_drawer_tab, find_upgrade_rows, has_active_top_progress_bar,
    read_drawer_header_text, read_drawer_resources, scan_drawer_tab_rows,
};
use crate::bot::Bot;
use crate::builderbase::roi::{asset_paths, BuilderBaseRoiConfig};
use crate::helpers::click::{click_away, tap, tap_rect_random, wait_ms};
use crate::helpers::image_search::{match_in_rect, rect_bounds};
use crate::helpers::pixels::{check_pixel, grab_screen};
use crate::screen::{
    detect_main_kind, detect_screen, dismiss_screen_step_with_image, wait_for_screen_step, CoCScreenConfig,
    MainKind, ScreenStep,
};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_common::LabConfig;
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
    if let Some(t) = load_if_exists(asset_paths::UPGRADE_TAB_BUILDINGS) {
        assets.tab_buildings = Some(t);
    }
    if let Some(t) = load_if_exists(asset_paths::UPGRADE_TAB_LAB) {
        assets.tab_lab = Some(t);
    }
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

/// Detect active Builder Base drawer tab (`Buildings` vs `Laboratory`):
/// 1) BB/AutoUpgrade header template (`tab_buildings.png` / `tab_lab.png`)
/// 2) OCR header (`classify_bb_drawer_header`)
/// 3) Two-tab brightness fallback (`roi.tab_buildings` vs `roi.tab_lab`).
pub fn detect_bb_active_drawer_tab(
    screen: &Image,
    assets: &AutoUpgradeAssets,
    ocr: &SymbolOcr,
    roi: &AutoUpgradeRoiConfig,
) -> Option<UpgradeTab> {
    // 1. Header template match (preferred if user cropped BB headers)
    let (hx, hy, hw, hh) = roi.drawer_header_title;
    if hx >= 0
        && hy >= 0
        && (hx as u32).saturating_add(hw) <= screen.width()
        && (hy as u32).saturating_add(hh) <= screen.height()
    {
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
        if let Some((tab, _)) = best {
            return Some(tab);
        }
    }

    // 2. OCR header text
    if let Some(txt) = read_drawer_header_text(screen, ocr, roi) {
        if let Some(tab) = classify_bb_drawer_header(&txt) {
            return Some(tab);
        }
    }

    // 3. Fallback: two-tab brightness check
    let y = roi.tab_active_check_y;
    if y >= 0 && (y as u32) < screen.height() {
        let mut scores = Vec::with_capacity(2);
        for (tab, cx) in [
            (UpgradeTab::Buildings, roi.tab_buildings.0),
            (UpgradeTab::Laboratory, roi.tab_lab.0),
        ] {
            let mut sum = 0u32;
            let mut cnt = 0u32;
            for dy in -2..=2 {
                for dx in -12..=12 {
                    let px = cx + dx;
                    let py = y + dy;
                    if px >= 0
                        && py >= 0
                        && (px as u32) < screen.width()
                        && (py as u32) < screen.height()
                    {
                        let p = screen.get_pixel(px as u32, py as u32);
                        sum += p[0] as u32 + p[1] as u32 + p[2] as u32;
                        cnt += 1;
                    }
                }
            }
            scores.push((tab, if cnt > 0 { sum / cnt } else { 0 }));
        }
        scores.sort_by(|a, b| b.1.cmp(&a.1));
        if let (Some(best), Some(second)) = (scores.first(), scores.get(1)) {
            if best.1 >= 230 && best.1 >= second.1 + 12 {
                return Some(best.0);
            }
        }
    }

    // Final fallback to core detector
    detect_active_drawer_tab(screen, Some(assets), Some(ocr), roi)
}

async fn open_bb_builder_menu(bot: &mut Bot, bb_roi: &BuilderBaseRoiConfig) -> Result<bool> {
    let analyzer = ColorAnalyzer::new();
    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let step = detect_screen(&analyzer, &screen, &bot.screen_cfg);

    if step == ScreenStep::BuilderMenu {
        return Ok(true);
    }

    if step == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step_with_image(&*bot.emulator, ScreenStep::UpgradeWindow, Some(&screen), &bot.screen_cfg).await?;
        wait_ms(400).await;
        screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &screen, &bot.screen_cfg) == ScreenStep::BuilderMenu {
            return Ok(true);
        }
    }

    let orange_ok = check_pixel(
        &screen,
        bb_roi.bb_builder_btn_pixel,
        bb_roi.bb_builder_btn_orange,
        35,
    );
    if orange_ok || step == ScreenStep::MainScreen {
        if !orange_ok {
            let px = screen
                .get_pixel(
                    bb_roi.bb_builder_btn_pixel.0 as u32,
                    bb_roi.bb_builder_btn_pixel.1 as u32,
                )
                .0;
            tracing::info!(
                "BB: opening Master Builder menu (fallback MainScreen; pixel {:?}=#{:02X}{:02X}{:02X})",
                bb_roi.bb_builder_btn_pixel,
                px[0],
                px[1],
                px[2]
            );
        } else {
            tracing::info!("BB: opening Master Builder menu");
        }
        tap_rect_random(&*bot.emulator, bb_roi.bb_builder_btn_rect).await?;
    }

    match wait_for_screen_step(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        ScreenStep::BuilderMenu,
        Duration::from_millis(2500),
    )
    .await
    {
        Ok(_) => Ok(true),
        Err(_) => {
            tracing::warn!("BB open_bb_builder_menu: BuilderMenu tidak muncul dalam 2500ms");
            Ok(false)
        }
    }
}

async fn dismiss_upgrade_modal(bot: &mut Bot, roi: &AutoUpgradeRoiConfig) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if detect_screen(&analyzer, &screen, &bot.screen_cfg) == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step_with_image(&*bot.emulator, ScreenStep::UpgradeWindow, Some(&screen), &bot.screen_cfg).await?;
    } else {
        click_away(&*bot.emulator, roi.cancel_btn).await?;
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

    if is_lab {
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
        let _ = ov.save(dbg_dir.join("bb_lab_upgrade_overlay.png"));
    }

    if let Some((matched_path, m)) = matched {
        tracing::info!(
            "BB {} upgrade button ditemukan ({}) di ({},{},{}x{}) conf={:.2}",
            if is_lab { "Star Lab" } else { "Buildings" },
            matched_path,
            m.x,
            m.y,
            m.w,
            m.h,
            m.confidence
        );
        tap_rect_random(&*bot.emulator, (m.x, m.y, m.w, m.h)).await?;
        return Ok(true);
    }

    tracing::warn!(
        "BB {} upgrade_button tidak ditemukan di {:?} untuk '{}' ({:?}); batal klik buta",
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
            "[BB TEST MODE] Popup {} terbuka untuk '{}' di ({}, {}), dismiss",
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
            "BB Gem window terbuka saat upgrade '{}', batal",
            candidate.name
        );
        click_away(&*bot.emulator, roi.cancel_btn).await?;
        wait_ms(400).await;
        return Ok(false);
    }

    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, &screen, &bot.screen_cfg) == ScreenStep::UpgradeWindow {
        let _ = dismiss_screen_step_with_image(&*bot.emulator, ScreenStep::UpgradeWindow, Some(&screen), &bot.screen_cfg).await?;
        wait_ms(350).await;
    }

    tracing::info!(
        "BB {} upgrade '{}' berhasil (res={:?}, cost={})",
        if is_lab { "Star Lab" } else { "Buildings" },
        candidate.name,
        candidate.resource,
        candidate.cost
    );
    Ok(true)
}

async fn switch_bb_tab(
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

    let (tx, ty) = match target {
        UpgradeTab::Buildings => roi.tab_buildings,
        UpgradeTab::Laboratory => roi.tab_lab,
        _ => return Ok(false),
    };

    for attempt in 1..=2 {
        tracing::info!(
            "BB BuilderMenu: switch tab -> {:?} (attempt {}/2) tap ({},{})",
            target,
            attempt,
            tx,
            ty
        );
        tap(&*bot.emulator, tx, ty).await?;
        crate::control::sleep_control(Duration::from_millis(500)).await?;
        let fresh = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let ocr = bot.auto_upgrade_ocr.borrow();
        if detect_bb_active_drawer_tab(&fresh, assets, &ocr, roi) == Some(target) {
            return Ok(true);
        }
    }
    Ok(false)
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
        lab: LabConfig {
            enabled: bot.auto_upgrade_config.lab.enabled,
            upgrade_any: true,
            ..Default::default()
        },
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

    if report.ok && free_builders == 0 && !cfg.lab.enabled {
        tracing::info!(
            "BB Upgrade: Master Builder 0/{} & Star Lab nonaktif, skip",
            report.total_builders
        );
        return Ok(summary);
    }

    // 2. Open BB Builder Menu
    if !open_bb_builder_menu(bot, bb_roi).await? {
        tracing::warn!("BB Upgrade: gagal membuka Master Builder Menu");
        return Ok(summary);
    }

    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let ocr = bot.auto_upgrade_ocr.borrow();
        summary.active_tab = detect_bb_active_drawer_tab(&screen, &assets, &ocr, &roi);
        summary.drawer_header = read_drawer_header_text(&screen, &ocr, &roi);
        if let Some((dg, de, _)) = read_drawer_resources(&screen, &ocr, &roi, Some(false)) {
            gold = dg;
            elixir = de;
        }
    }

    let mut session = UpgradeSession::default();

    // 3. Tab Buildings (Master Builder)
    let can_build = !report.ok || free_builders > 0 || dry_run;
    if can_build && switch_bb_tab(bot, &assets, &roi, UpgradeTab::Buildings).await? {
        let mut same_cost = 0u32;
        let mut last_bottom: Option<(ResourceType, u64)> = None;

        'bb_scroll: for scroll_idx in 1..=8 {
            crate::control::check_control_or(&bot.control).await?;

            if let Ok(scr) = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await {
                let ocr = bot.auto_upgrade_ocr.borrow();
                if let Some((dg, de, _)) = read_drawer_resources(&scr, &ocr, &roi, Some(false)) {
                    gold = dg;
                    elixir = de;
                }
            }

            let (candidates, bottom_cost) = {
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

            summary.buildings_candidates += candidates.len();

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

            for candidate in candidates {
                crate::control::check_control_or(&bot.control).await?;
                if !check_resource_for_upgrade(&candidate, gold, elixir, 0, &cfg) {
                    continue;
                }
                if dry_run {
                    tracing::info!(
                        "[BB TEST MODE] Kandidat Buildings ditemukan: {} (res={:?}, cost={})",
                        candidate.name,
                        candidate.resource,
                        candidate.cost
                    );
                    break 'bb_scroll;
                }
                if report.ok && free_builders == 0 {
                    break 'bb_scroll;
                }

                let ok = do_bb_upgrade_candidate(
                    bot,
                    &candidate,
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
                    match candidate.resource {
                        ResourceType::Gold => gold = gold.saturating_sub(candidate.cost as u64),
                        ResourceType::Elixir => elixir = elixir.saturating_sub(candidate.cost as u64),
                        _ => {}
                    }
                    free_builders = free_builders.saturating_sub(1);
                    if report.ok && free_builders == 0 {
                        break 'bb_scroll;
                    }
                    crate::control::sleep_control(Duration::from_millis(500)).await?;
                    if !open_bb_builder_menu(bot, bb_roi).await? {
                        break 'bb_scroll;
                    }
                    same_cost = 0;
                    last_bottom = None;
                    continue 'bb_scroll;
                }
            }

            if scroll_idx < 8 {
                let (sx, sy_start, sy_end) = roi.list_swipe;
                let _ = bot.emulator.swipe(sx, sy_start, sx, sy_end, 800).await;
                crate::control::sleep_control(Duration::from_millis(900)).await?;
            }
        }
    }

    // 4. Tab Star Laboratory (jika aktif)
    if cfg.lab.enabled
        && open_bb_builder_menu(bot, bb_roi).await?
        && switch_bb_tab(bot, &assets, &roi, UpgradeTab::Laboratory).await?
    {
        let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if has_active_top_progress_bar(&screen, &roi) {
            tracing::info!("BB Star Lab: riset sedang berjalan (progress bar aktif), skip");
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
            rows.retain(|c| c.score != UpgradeScore::Disabled);
            rows.retain(|c| check_lab_or_pet_resource(c, elixir, 0, &cfg));
            rows.sort_by(|a, b| b.score.cmp(&a.score));

            if let Some(target) = rows.into_iter().next() {
                if dry_run {
                    tracing::info!(
                        "[BB TEST MODE] Kandidat Star Lab ditemukan: {} (cost={})",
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