//! Village search, enemy/remaining loot OCR, and battle navigation.

use crate::attack::models::{LootInfo, SearchOutcome};
use crate::attack::roi::{AttackRoiConfig, OcrRegion};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::tap_rect_random;
use crate::helpers::pixels::draw_rect;
use crate::village::scenery::ScanScope;
use crate::village::size::get_village_size_with_scope;
use crate::screen::{
    capture_screen, detect_main_kind, detect_screen, detect_screen_in_context,
    dismiss_screen_step, dismiss_screen_step_with_image, wait_for_screen_step,
    wait_for_screen_step_in_context, MainKind, ScreenContext, ScreenStep,
};
use anyhow::{bail, Result};
use image::Rgba;
use std::path::Path;
use std::time::Duration;
use xbemod_common::SearchFilters;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, SymbolOcr};

fn crop_ocr(img: &Image, r: OcrRegion, invert: bool) -> ImageBuf {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x = r.0.clamp(0, (iw - 1).max(0)) as u32;
    let y = r.1.clamp(0, (ih - 1).max(0)) as u32;
    let w = (r.2 as i32).min(iw - x as i32).max(1) as u32;
    let h = (r.3 as i32).min(ih - y as i32).max(1) as u32;
    let sub = image::imageops::crop_imm(img, x, y, w, h).to_image();
    if !invert {
        return sub;
    }
    let mut out = ImageBuf::new(w, h);
    for (px, py, p) in sub.enumerate_pixels() {
        out.put_pixel(px, py, Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]));
    }
    out
}

/// Keep only white or bright event-yellow CoC loot digits on pure black background,
/// and remove tiny isolated scenery speckles (< 8 connected pixels).
pub fn isolate_loot_digits(img: &ImageBuf) -> ImageBuf {
    isolate_loot_digits_impl(img, 8, 1, false)
}

/// Scenery-proof enemy loot isolation: keeps white/cream-gold/event-yellow digits
/// that match digit size (>= 20px, height >= 8px) AND have CoC's dark outline (>= 35% of 2px ring).
pub fn isolate_enemy_loot_digits(img: &ImageBuf) -> ImageBuf {
    isolate_loot_digits_impl(img, 20, 8, true)
}

fn isolate_loot_digits_impl(
    img: &ImageBuf,
    min_area: usize,
    min_height: u32,
    require_dark_outline: bool,
) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    if w == 0 || h == 0 {
        return out;
    }
    let mut mask = vec![false; (w * h) as usize];
    for (x, y, p) in img.enumerate_pixels() {
        let (r, g, b) = (p[0], p[1], p[2]);
        let rg_close = (r as i16 - g as i16).abs() <= 28;
        let is_white = r >= 205 && g >= 205 && b >= 200;
        // Keep bright yellow AND pale-gold/cream digits (e.g. R=239 G=235 B=191 where G-B=44 < 55)
        let is_yellow = r >= 208 && g >= 208 && rg_close;
        if is_white || is_yellow {
            mask[(y * w + x) as usize] = true;
        }
    }

    let mut visited = vec![false; mask.len()];
    let mut border_stamp = vec![0u32; mask.len()];
    let mut comp_id = 0u32;
    let mut stack = Vec::new();
    let mut comp = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            let sidx = (sy * w + sx) as usize;
            if !mask[sidx] || visited[sidx] {
                continue;
            }
            visited[sidx] = true;
            stack.clear();
            comp.clear();
            stack.push((sx, sy));
            let (mut min_y, mut max_y) = (sy, sy);
            while let Some((cx, cy)) = stack.pop() {
                comp.push((cx, cy));
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(w - 1);
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(h - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = (ny * w + nx) as usize;
                        if mask[nidx] && !visited[nidx] {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let ch = max_y - min_y + 1;
            if comp.len() < min_area || ch < min_height {
                continue;
            }
            if require_dark_outline {
                comp_id += 1;
                let mut border_total = 0usize;
                let mut dark_border = 0usize;
                for &(px, py) in &comp {
                    let x0 = px.saturating_sub(2);
                    let x1 = (px + 2).min(w - 1);
                    let y0 = py.saturating_sub(2);
                    let y1 = (py + 2).min(h - 1);
                    for ny in y0..=y1 {
                        for nx in x0..=x1 {
                            let nidx = (ny * w + nx) as usize;
                            if !mask[nidx] && border_stamp[nidx] != comp_id {
                                border_stamp[nidx] = comp_id;
                                border_total += 1;
                                let p = img.get_pixel(nx, ny);
                                let mx = p[0].max(p[1]).max(p[2]);
                                if mx < 120 {
                                    dark_border += 1;
                                }
                            }
                        }
                    }
                }
                if border_total == 0 || dark_border * 100 < border_total * 35 {
                    continue;
                }
            }
            for &(px, py) in &comp {
                out.put_pixel(px, py, Rgba([255, 255, 255, 255]));
            }
        }
    }
    out
}

fn parse_digits(s: &str) -> u64 {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

fn parse_loot_from_ocr(res: &xbemod_vision::ocr::OcrResult) -> u64 {
    if res.char_results.is_empty() {
        return parse_digits(&res.text);
    }
    let mut digits = String::new();
    let mut prev_end_x: Option<i32> = None;
    for (idx, cr) in res.char_results.iter().enumerate() {
        if let Some(px) = prev_end_x {
            let gap = cr.bbox.0 - px;
            let remaining = res.char_results.len() - idx;
            // Wide gap followed by <=2 trailing chars = event badge (e.g. [cupcake] 2x)
            if !digits.is_empty() && gap >= 18 && remaining <= 2 {
                break;
            }
        }
        if cr.ch.is_ascii_digit() {
            digits.push(cr.ch);
        }
        prev_end_x = Some(cr.bbox.0 + cr.bbox.2 as i32);
    }
    digits.parse().unwrap_or(0)
}

fn read_loot_field(
    ocr: &SymbolOcr,
    img: &Image,
    region: OcrRegion,
    font: &str,
    invert: bool,
    label: &str,
    debug_name: Option<&str>,
    require_outline: bool,
) -> u64 {
    let cropped = crop_ocr(img, region, invert);
    let processed = if invert {
        cropped.clone()
    } else if require_outline {
        isolate_enemy_loot_digits(&cropped)
    } else {
        isolate_loot_digits(&cropped)
    };
    if let Some(fname) = debug_name {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let stem = Path::new(fname)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(label);
        let _ = cropped.save(dir.join(format!("{}_raw.png", stem)));
        let _ = processed.save(dir.join(fname));
    }
    let active_font = if ocr.fonts.contains_key(font) {
        font
    } else {
        tracing::warn!("loot_ocr: font '{}' missing, falling back to 'coc-ms'", font);
        "coc-ms"
    };
    match ocr.recognize(&processed, active_font) {
        Ok(res) => {
            let val = parse_loot_from_ocr(&res);
            tracing::debug!(
                "loot_ocr[{}] region={:?} raw={:?} -> {} (conf={:.2})",
                label,
                region,
                res.text,
                val,
                res.confidence
            );
            val
        }
        Err(e) => {
            tracing::warn!("loot_ocr[{}] error: {}", label, e);
            0
        }
    }
}

fn save_loot_overlay(img: &Image, roi: &AttackRoiConfig, filename: &str) {
    let dir = xbemod_common::logs_path("attack_crops");
    let _ = std::fs::create_dir_all(&dir);
    let mut ov = img.clone();
    let (g, e, d) = (roi.enemy_gold, roi.enemy_elixir, roi.enemy_dark);
    draw_rect(&mut ov, g.0, g.1, g.2, g.3, (255, 215, 0, 255), 2);
    draw_rect(&mut ov, e.0, e.1, e.2, e.3, (255, 80, 220, 255), 2);
    draw_rect(&mut ov, d.0, d.1, d.2, d.3, (160, 80, 255, 255), 2);
    let _ = ov.save(dir.join(filename));
}

/// Read enemy loot (Gold, Elixir, Dark Elixir) during scouting on `AttackPage`.
pub fn read_enemy_loot(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> LootInfo {
    let analyzer = ColorAnalyzer::new();
    let has_dark = if roi.enemy_has_dark.is_calibrated() {
        analyzer.color_at(
            img,
            roi.enemy_has_dark.x,
            roi.enemy_has_dark.y,
            roi.enemy_has_dark.color,
            25,
        )
    } else {
        true
    };

    if save_debug {
        save_loot_overlay(img, roi, "enemy_loot_overlay.png");
    }

    let gold = read_loot_field(
        ocr,
        img,
        roi.enemy_gold,
        &roi.loot_font,
        roi.loot_invert,
        "enemy_gold",
        save_debug.then_some("enemy_gold.png"),
        true,
    );
    let elixir = read_loot_field(
        ocr,
        img,
        roi.enemy_elixir,
        &roi.loot_font,
        roi.loot_invert,
        "enemy_elixir",
        save_debug.then_some("enemy_elixir.png"),
        true,
    );
    let dark = if has_dark {
        read_loot_field(
            ocr,
            img,
            roi.enemy_dark,
            &roi.loot_font,
            roi.loot_invert,
            "enemy_dark",
            save_debug.then_some("enemy_dark.png"),
            true,
        )
    } else {
        0
    };

    LootInfo {
        gold,
        elixir,
        dark,
        ok: gold > 0 || elixir > 0,
    }
}

/// Post-battle loot, stars & victory flag read directly from the `ReturnHome` / `ReturnHomeLose` screen.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReturnHomeReportLoot {
    pub gain: LootInfo,
    pub bonus: LootInfo,
    pub won: Option<bool>,
    pub stars: Option<u8>,
}

fn is_lit_return_home_star(img: &Image, cx: u32, cy: u32) -> bool {
    let (w, h) = img.dimensions();
    let mut lit = 0u32;
    let mut total = 0u32;
    for dy in -3i32..=3 {
        for dx in -3i32..=3 {
            let px = cx as i32 + dx;
            let py = cy as i32 + dy;
            if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                continue;
            }
            total += 1;
            let p = img.get_pixel(px as u32, py as u32);
            let min_c = p[0].min(p[1]).min(p[2]);
            let max_c = p[0].max(p[1]).max(p[2]);
            // ReturnHome big earned stars settle to bright silver-white (#B0B8C8..#F0F4F8),
            // whereas unlit slots stay dark charcoal/background (<= ~95).
            if min_c >= 160 && (max_c - min_c) <= 55 {
                lit += 1;
            }
        }
    }
    total > 0 && lit * 2 >= total
}

/// Count lit big stars (0..=3) on the `ReturnHome` / `ReturnHomeLose` screen.
pub fn detect_return_home_stars(img: &Image, roi: &AttackRoiConfig) -> u8 {
    let mut count = 0u8;
    for p in &roi.return_home_stars {
        if p.is_calibrated() && is_lit_return_home_star(img, p.x, p.y) {
            count += 1;
        }
    }
    count
}

fn has_any_return_home_roi(roi: &AttackRoiConfig) -> bool {
    [
        roi.gain_gold,
        roi.gain_elixir,
        roi.gain_dark,
        roi.win_bonus_gold,
        roi.win_bonus_elixir,
        roi.win_bonus_dark,
    ]
    .iter()
    .any(|r| r.2 > 0 && r.3 > 0)
}

/// Read both gained loot (3 ROI) and optional Win Bonus (3 ROI) on `ReturnHome` / `ReturnHomeLose`.
/// Uncalibrated regions `(0,0,0,0)` safely return `0`.
pub fn read_return_home_loot(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    include_bonus: bool,
    save_debug: bool,
) -> ReturnHomeReportLoot {
    if save_debug {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let mut ov = img.clone();
        for (r, c) in [
            (roi.gain_gold, (255, 215, 0, 255)),
            (roi.gain_elixir, (255, 80, 220, 255)),
            (roi.gain_dark, (160, 80, 255, 255)),
            (roi.win_bonus_gold, (0, 255, 255, 255)),
            (roi.win_bonus_elixir, (80, 255, 120, 255)),
            (roi.win_bonus_dark, (255, 165, 0, 255)),
        ] {
            if r.2 > 0 && r.3 > 0 {
                draw_rect(&mut ov, r.0, r.1, r.2, r.3, c, 2);
            }
        }
        for p in &roi.return_home_stars {
            if p.is_calibrated() {
                let col = if is_lit_return_home_star(img, p.x, p.y) {
                    (0, 255, 0, 255)
                } else {
                    (255, 60, 60, 255)
                };
                draw_rect(&mut ov, p.x as i32 - 5, p.y as i32 - 5, 11, 11, col, 2);
            }
        }
        let _ = ov.save(dir.join("return_home_overlay.png"));
    }

    let read_opt = |r: OcrRegion, font: &str, invert: bool, label: &str, dbg: Option<&str>| -> u64 {
        if r.2 == 0 || r.3 == 0 {
            return 0;
        }
        read_loot_field(ocr, img, r, font, invert, label, dbg, false)
    };

    let gg = read_opt(roi.gain_gold, &roi.gain_font, roi.gain_invert, "gain_gold", save_debug.then_some("gain_gold.png"));
    let ge = read_opt(roi.gain_elixir, &roi.gain_font, roi.gain_invert, "gain_elixir", save_debug.then_some("gain_elixir.png"));
    let gd = read_opt(roi.gain_dark, &roi.gain_font, roi.gain_invert, "gain_dark", save_debug.then_some("gain_dark.png"));

    let (bg, be, bd) = if include_bonus {
        (
            read_opt(roi.win_bonus_gold, &roi.win_bonus_font, roi.win_bonus_invert, "win_bonus_gold", save_debug.then_some("win_bonus_gold.png")),
            read_opt(roi.win_bonus_elixir, &roi.win_bonus_font, roi.win_bonus_invert, "win_bonus_elixir", save_debug.then_some("win_bonus_elixir.png")),
            read_opt(roi.win_bonus_dark, &roi.win_bonus_font, roi.win_bonus_invert, "win_bonus_dark", save_debug.then_some("win_bonus_dark.png")),
        )
    } else {
        (0, 0, 0)
    };

    let rh_stars = detect_return_home_stars(img, roi);
    let bonus_ok = bg > 0 || be > 0 || bd > 0;
    let is_win = include_bonus || bonus_ok || rh_stars >= 1;
    let stars = if is_win { rh_stars.max(1) } else { rh_stars };

    ReturnHomeReportLoot {
        gain: LootInfo {
            gold: gg,
            elixir: ge,
            dark: gd,
            ok: gg > 0 || ge > 0 || gd > 0,
        },
        bonus: LootInfo {
            gold: bg,
            elixir: be,
            dark: bd,
            ok: bonus_ok,
        },
        won: Some(is_win),
        stars: Some(stars),
    }
}

/// Read Win Bonus only on `ReturnHome` Victory screen.
pub fn read_win_bonus(
    img: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    save_debug: bool,
) -> LootInfo {
    read_return_home_loot(img, ocr, roi, true, save_debug).bonus
}


/// Evaluate whether `loot` satisfies `SearchFilters`.
pub fn matches_search_filters(loot: &LootInfo, filters: &SearchFilters) -> bool {
    if !loot.ok {
        return false;
    }
    loot.gold >= filters.min_gold
        && loot.elixir >= filters.min_elixir
        && loot.gold.saturating_add(loot.elixir) >= filters.min_gold_plus_elixir
        && loot.dark >= filters.min_dark_elixir
}

/// Navigate from `MainScreen` (Normal village) through Multiplayer -> ArmyOverview -> `Clouds` -> `AttackPage`.
pub async fn enter_search(bot: &mut Bot) -> Result<()> {
    const MAX_MAIN_RESTARTS: usize = 3;
    const MAX_ATTACK_BTN_CLICKS: usize = 3;
    const CLOUDS_MAX_WAIT_SECS: u64 = 60;

    let analyzer = ColorAnalyzer::new();

    for restart_idx in 1..=MAX_MAIN_RESTARTS {
        let mut img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let mut step = detect_screen(&analyzer, &img, &bot.screen_cfg);
        if step == ScreenStep::AttackPage {
            return Ok(());
        }
        if step != ScreenStep::MainScreen {
            tracing::info!(
                "enter_search: current screen {:?}, waiting/dismissing to MainScreen...",
                step
            );
            crate::screen::wait_main_screen(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                Duration::from_secs(30),
            )
            .await?;
            img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            step = detect_screen(&analyzer, &img, &bot.screen_cfg);
        }
        if step != ScreenStep::MainScreen {
            bail!("enter_search: expected MainScreen, got {:?}", step);
        }
        if detect_main_kind(&analyzer, &img, &bot.screen_cfg) != MainKind::Normal {
            bail!("enter_search: currently not on Normal home village");
        }

        let own_vs = crate::village::size::get_village_size(&img);
        if bot.needs_converge || !own_vs.is_measured() || own_vs.zoom > 1.15 {
            tracing::info!(
                "Search: ensuring home village converged before Attack (needs_converge={}, measured={}, zoom={:.3})...",
                bot.needs_converge,
                own_vs.is_measured(),
                own_vs.zoom
            );
            let res = crate::village::view::converge_view(bot, 5, 25, 0.9, 1.15, false).await?;
            if res.success || res.reason == "undershoot" {
                bot.needs_converge = false;
            }
            img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            step = detect_screen(&analyzer, &img, &bot.screen_cfg);
            if step != ScreenStep::MainScreen {
                tracing::info!(
                    "enter_search: screen after converge {:?}, waiting/dismissing to MainScreen...",
                    step
                );
                crate::screen::wait_main_screen(
                    &*bot.emulator,
                    &mut *bot.capture,
                    &bot.screenshot_path,
                    &bot.screen_cfg,
                    Duration::from_secs(30),
                )
                .await?;
                img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                step = detect_screen(&analyzer, &img, &bot.screen_cfg);
            }
            if step != ScreenStep::MainScreen
                || detect_main_kind(&analyzer, &img, &bot.screen_cfg) != MainKind::Normal
            {
                bail!(
                    "enter_search: gagal kembali ke MainScreen Normal setelah converge ({:?})",
                    step
                );
            }
        }

        // 1. MainScreen -> tap Attack button -> wait MultiplayerWindow (retry if interrupted by popup)
        const MAX_MP_OPEN_ATTEMPTS: usize = 3;
        let mut mp_img = None;
        for attempt in 1..=MAX_MP_OPEN_ATTEMPTS {
            tracing::info!(
                "Search: opening MultiplayerWindow... (attempt {}/{})",
                attempt,
                MAX_MP_OPEN_ATTEMPTS
            );
            tap_rect_random(&*bot.emulator, bot.attack_roi.main_attack_btn).await?;
            match wait_for_screen_step(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                ScreenStep::MultiplayerWindow,
                Duration::from_secs(8),
            )
            .await
            {
                Ok(found) => {
                    mp_img = Some(found);
                    break;
                }
                Err(e) => {
                    if crate::control::is_stopped_xbemod_error(&e)
                        || matches!(e, xbemod_common::XbeModError::UpdateRequired)
                    {
                        return Err(e.into());
                    }
                    let cur = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                    let cur_step = detect_screen_in_context(&analyzer, &cur, &bot.screen_cfg, ScreenContext::All);
                    if cur_step == ScreenStep::MultiplayerWindow {
                        mp_img = Some(cur);
                        break;
                    }
                    if attempt == MAX_MP_OPEN_ATTEMPTS {
                        return Err(e.into());
                    }
                    if cur_step != ScreenStep::MainScreen {
                        tracing::warn!(
                            "Search: MultiplayerWindow timeout ({}) due to screen {:?} (attempt {}/{}) -> recovering MainScreen & retrying...",
                            e,
                            cur_step,
                            attempt,
                            MAX_MP_OPEN_ATTEMPTS
                        );
                        crate::screen::wait_main_screen(
                            &*bot.emulator,
                            &mut *bot.capture,
                            &bot.screenshot_path,
                            &bot.screen_cfg,
                            Duration::from_secs(30),
                        )
                        .await?;
                    } else {
                        tracing::warn!(
                            "Search: MultiplayerWindow timeout ({}) still on MainScreen (attempt {}/{}) -> retrying Attack tap...",
                            e,
                            attempt,
                            MAX_MP_OPEN_ATTEMPTS
                        );
                    }
                }
            }
        }
        let mut mp_img = mp_img.ok_or_else(|| anyhow::anyhow!("enter_search: gagal membuka MultiplayerWindow"))?;

        // 2. MultiplayerWindow -> jika Find a Match masih cooldown (grey 9D9D9D), tunggu maks 10x5s sampai kuning (F9AE2B)
        let ready_px = bot.attack_roi.multiplayer_find_match_ready_px;
        let cooldown_px = bot.attack_roi.multiplayer_find_match_cooldown_px;
        let tol = bot.screen_cfg.tolerance;
        let is_grey = analyzer.color_at(&mp_img, cooldown_px.x, cooldown_px.y, cooldown_px.color, tol);
        let is_yellow = analyzer.color_at(&mp_img, ready_px.x, ready_px.y, ready_px.color, tol);
        if is_grey && !is_yellow {
            const MAX_COOLDOWN_ROUNDS: usize = 10;
            for round in 1..=MAX_COOLDOWN_ROUNDS {
                tracing::info!(
                    "Search: Find a Match button on cooldown (grey at {},{}), waiting 5s ({}/{})...",
                    cooldown_px.x,
                    cooldown_px.y,
                    round,
                    MAX_COOLDOWN_ROUNDS
                );
                sleep_control(Duration::from_secs(5)).await?;
                mp_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                if detect_screen_in_context(&analyzer, &mp_img, &bot.screen_cfg, ScreenContext::All)
                    != ScreenStep::MultiplayerWindow
                {
                    bail!("enter_search: keluar dari MultiplayerWindow saat menunggu cooldown Find a Match");
                }
                let now_yellow =
                    analyzer.color_at(&mp_img, ready_px.x, ready_px.y, ready_px.color, tol);
                let still_grey =
                    analyzer.color_at(&mp_img, cooldown_px.x, cooldown_px.y, cooldown_px.color, tol);
                let secondary_yellow = !still_grey && {
                    let p = bot.screen_cfg.multiplayer_window[0];
                    analyzer.color_at(&mp_img, p.x, p.y, p.color, tol)
                };
                if now_yellow || secondary_yellow {
                    tracing::info!("Search: Find a Match button active (yellow), clicking!");
                    break;
                }
                if round == MAX_COOLDOWN_ROUNDS {
                    bail!(
                        "enter_search: tombol Find a Match masih cooldown (grey) setelah menunggu {}s",
                        MAX_COOLDOWN_ROUNDS * 5
                    );
                }
            }
        }

        tracing::info!("Search: tap Find a Match...");
        tap_rect_random(&*bot.emulator, bot.attack_roi.multiplayer_find_match_btn).await?;
        sleep_control(Duration::from_millis(800)).await?;

        // 3. Tunggu ArmyOverviewWindow (atau langsung AttackPage / Clouds), lalu klik tombol Attack!
        let mut overview_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut confirm_taps = 0usize;
        let mut last_confirm_tap = tokio::time::Instant::now();
        let mut last_step: Option<ScreenStep> = None;
        let mut last_frame: Option<Image>;

        loop {
            overview_deadline += check_control().await?;
            let frame = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let cur = detect_screen(&analyzer, &frame, &bot.screen_cfg);
            if Some(cur) != last_step {
                tracing::info!("Search: screen transition {:?} -> {:?}", last_step, cur);
                last_step = Some(cur);
            }
            last_frame = Some(frame);

            match cur {
                ScreenStep::AttackPage => {
                    sleep_control(Duration::from_millis(bot.attack_roi.post_cloud_settle_ms)).await?;
                    return Ok(());
                }
                ScreenStep::Clouds => {
                    tracing::info!("Search: Clouds detected directly -> entering Clouds wait loop");
                    break;
                }
                ScreenStep::ArmyOverviewWindow => {
                    tracing::info!("Search: ArmyOverviewWindow detected, checking Request CC...");
                    let req_sent = match crate::donate::try_request_cc_in_army_overview(bot).await {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::warn!("Search: error checking Request CC in ArmyOverview: {}", e);
                            false
                        }
                    };
                    if req_sent {
                        let back_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
                        let mut back_on_overview = false;
                        while tokio::time::Instant::now() < back_deadline {
                            let f2 = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                            if detect_screen(&analyzer, &f2, &bot.screen_cfg) == ScreenStep::ArmyOverviewWindow {
                                back_on_overview = true;
                                break;
                            }
                            sleep_control(Duration::from_millis(200)).await?;
                        }
                        if !back_on_overview {
                            tracing::warn!("Search: not back on ArmyOverviewWindow after Send Request CC; re-checking loop.");
                            continue;
                        }
                    }
                    if bot.config.village.boost_super_troop {
                        use crate::village::super_troop::{
                            try_boost_super_troop_in_army_overview, ArmyOverviewBoostOutcome,
                        };
                        let prio = bot.config.village.effective_super_troop_priority();
                        match try_boost_super_troop_in_army_overview(bot, prio, false).await {
                            Ok(ArmyOverviewBoostOutcome::ActivateButtonNotFound { .. }) => {}
                            Ok(ArmyOverviewBoostOutcome::PaymentClicked { method, after_step, .. }) => {
                                tracing::info!(
                                    "Search: ArmyOverview Super Troop boosted via {} (after_step={:?})",
                                    method.as_str(),
                                    after_step
                                );
                                if after_step != ScreenStep::ArmyOverviewWindow {
                                    let back_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
                                    let mut back_on_overview = false;
                                    while tokio::time::Instant::now() < back_deadline {
                                        let f2 = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                                        if detect_screen(&analyzer, &f2, &bot.screen_cfg) == ScreenStep::ArmyOverviewWindow {
                                            back_on_overview = true;
                                            break;
                                        }
                                        sleep_control(Duration::from_millis(200)).await?;
                                    }
                                    if !back_on_overview {
                                        tracing::warn!("Search: not back on ArmyOverviewWindow after Super Troop boost; re-checking loop.");
                                        continue;
                                    }
                                }
                            }
                            Ok(ArmyOverviewBoostOutcome::MissingTemplate(p)) => {
                                tracing::warn!("Search: ArmyOverview boost Super Troop missing template: {}", p);
                            }
                            Ok(other) => {
                                tracing::warn!("Search: ArmyOverview Super Troop boost did not finish: {:?}", other);
                                continue;
                            }
                            Err(e) => {
                                tracing::warn!("Search: error checking Super Troop boost in ArmyOverview: {}", e);
                            }
                        }
                    }

                    // Klik tombol Attack -> delay 1s -> cek apakah tombol Attack masih ada (maks 3x klik)
                    let mut attack_btn_gone = false;
                    for click_idx in 1..=MAX_ATTACK_BTN_CLICKS {
                        tracing::info!(
                            "Search: ArmyOverviewWindow -> tap Attack! (#{}/{})",
                            click_idx,
                            MAX_ATTACK_BTN_CLICKS
                        );
                        tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                        sleep_control(Duration::from_secs(1)).await?;
                        let after_img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
                        let after_step = detect_screen(&analyzer, &after_img, &bot.screen_cfg);
                        if after_step != ScreenStep::ArmyOverviewWindow {
                            tracing::info!(
                                "Search: tombol Attack sudah hilang setelah klik #{} (screen={:?})",
                                click_idx,
                                after_step
                            );
                            attack_btn_gone = true;
                            break;
                        }
                        tracing::warn!(
                            "Search: tombol Attack (ArmyOverviewWindow) masih terlihat setelah 1s (klik #{}/{})",
                            click_idx,
                            MAX_ATTACK_BTN_CLICKS
                        );
                    }
                    if !attack_btn_gone {
                        bail!(
                            "enter_search: tombol Attack masih ada setelah {}x klik di ArmyOverviewWindow",
                            MAX_ATTACK_BTN_CLICKS
                        );
                    }
                    break;
                }
                ScreenStep::StartAttackWindow => {
                    tracing::info!("Search: StartAttackWindow detected, tapping confirm!");
                    tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                    sleep_control(Duration::from_secs(1)).await?;
                    break;
                }
                ScreenStep::OkCancelPage => {
                    if confirm_taps == 0 || last_confirm_tap.elapsed() >= Duration::from_millis(2500) {
                        confirm_taps += 1;
                        last_confirm_tap = tokio::time::Instant::now();
                        tracing::info!("Search: OkCancelPage (Break Shield?) detected, tapping OK (#{})", confirm_taps);
                        tap_rect_random(&*bot.emulator, bot.attack_roi.confirm_attack_ok_btn).await?;
                        sleep_control(Duration::from_secs(1)).await?;
                    }
                }
                ScreenStep::MultiplayerWindow => {
                    tracing::debug!("Search: still on MultiplayerWindow, waiting for transition...");
                }
                ScreenStep::Unknown => {
                    if !bot.screen_cfg.army_overview_window[0].is_calibrated() {
                        tracing::debug!(
                            "Search: Unknown screen (ArmyOverview not calibrated?), tapping army_overview_attack_btn placeholder"
                        );
                        tap_rect_random(&*bot.emulator, bot.attack_roi.army_overview_attack_btn).await?;
                        sleep_control(Duration::from_secs(1)).await?;
                        break;
                    }
                }
                other => {
                    tracing::debug!("Search: waiting for ArmyOverviewWindow (current={:?})", other);
                }
            }

            if tokio::time::Instant::now() >= overview_deadline {
                let saved_path = save_timeout_frame(bot, last_frame.as_ref(), "enter_search_overview_timeout");
                bail!(
                    "enter_search: timeout menunggu ArmyOverviewWindow (last_step={:?}, frame={})",
                    last_step,
                    saved_path.unwrap_or_else(|| "none".into())
                );
            }
            overview_deadline += sleep_control(Duration::from_millis(500)).await?;
        }

        // 4. Tombol Attack sudah hilang -> delay 1s -> menantikan Clouds -> AttackPage (cek per 1s; >60s Return Home & ulang MainScreen)
        sleep_control(Duration::from_secs(1)).await?;
        let post_attack_started = tokio::time::Instant::now();
        let mut cloud_started: Option<tokio::time::Instant> = None;
        let mut post_confirm_taps = 0usize;
        let mut main_screen_streak = 0usize;
        let mut post_last_step: Option<ScreenStep> = None;
        let mut post_last_frame: Option<Image>;

        loop {
            check_control().await?;
            let frame = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            let cur = detect_screen(&analyzer, &frame, &bot.screen_cfg);
            if Some(cur) != post_last_step {
                tracing::info!("Search: post-attack screen transition {:?} -> {:?}", post_last_step, cur);
                post_last_step = Some(cur);
            }
            post_last_frame = Some(frame);

            match cur {
                ScreenStep::AttackPage => {
                    sleep_control(Duration::from_millis(bot.attack_roi.post_cloud_settle_ms)).await?;
                    return Ok(());
                }
                ScreenStep::Clouds => {
                    main_screen_streak = 0;
                    let started = *cloud_started.get_or_insert_with(tokio::time::Instant::now);
                    let cloud_secs = started.elapsed().as_secs();
                    if started.elapsed() >= Duration::from_secs(CLOUDS_MAX_WAIT_SECS) {
                        tracing::warn!(
                            "Search: Clouds bertahan {}s (>= {}s) -> tap Return Home & ulang dari MainScreen (restart {}/{})",
                            cloud_secs,
                            CLOUDS_MAX_WAIT_SECS,
                            restart_idx,
                            MAX_MAIN_RESTARTS
                        );
                        tap_rect_random(&*bot.emulator, bot.screen_cfg.clouds_return_home_ok).await?;
                        sleep_control(Duration::from_secs(2)).await?;
                        crate::screen::wait_main_screen(
                            &*bot.emulator,
                            &mut *bot.capture,
                            &bot.screenshot_path,
                            &bot.screen_cfg,
                            Duration::from_secs(30),
                        )
                        .await?;
                        break;
                    }
                    tracing::debug!("Search: waiting in Clouds ({}s/{}s)...", cloud_secs, CLOUDS_MAX_WAIT_SECS);
                }
                ScreenStep::OkCancelPage => {
                    main_screen_streak = 0;
                    if post_confirm_taps < 3 {
                        post_confirm_taps += 1;
                        tracing::info!(
                            "Search: OkCancelPage (Break Shield?) after Attack, tapping OK (#{}/3)",
                            post_confirm_taps
                        );
                        tap_rect_random(&*bot.emulator, bot.attack_roi.confirm_attack_ok_btn).await?;
                    }
                }
                ScreenStep::MainScreen => {
                    main_screen_streak += 1;
                    if main_screen_streak >= 3 {
                        let _ = save_timeout_frame(bot, post_last_frame.as_ref(), "main_screen_kick");
                        bail!(
                            "enter_search: CoC kembali ke MainScreen setelah klik Attack (streak={})",
                            main_screen_streak
                        );
                    }
                }
                other => {
                    main_screen_streak = 0;
                    tracing::debug!("Search: waiting for Clouds/AttackPage (current={:?})", other);
                    if cloud_started.is_none()
                        && post_attack_started.elapsed() >= Duration::from_secs(CLOUDS_MAX_WAIT_SECS)
                    {
                        let saved_path = save_timeout_frame(bot, post_last_frame.as_ref(), "enter_search_timeout");
                        bail!(
                            "enter_search: timeout {}s waiting for Clouds/AttackPage (last_step={:?}, frame={})",
                            CLOUDS_MAX_WAIT_SECS,
                            post_last_step,
                            saved_path.unwrap_or_else(|| "none".into())
                        );
                    }
                }
            }

            sleep_control(Duration::from_secs(1)).await?;
        }

        if restart_idx < MAX_MAIN_RESTARTS {
            continue;
        }
        bail!(
            "enter_search: Clouds tetap macet >= {}s setelah {}x ulang dari MainScreen",
            CLOUDS_MAX_WAIT_SECS,
            MAX_MAIN_RESTARTS
        );
    }

    unreachable!("enter_search loop always returns or bails")
}

fn save_timeout_frame(bot: &Bot, frame: Option<&Image>, label: &str) -> Option<String> {
    let img = frame?;
    let dir = xbemod_common::logs_path("vision_debug");
    let _ = std::fs::create_dir_all(&dir);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fname = format!("{}_{}.png", label, ts);
    let p = dir.join(fname);
    let _ = img.save(&p);
    if !bot.screenshot_path.as_os_str().is_empty() {
        let _ = img.save(&bot.screenshot_path);
    }
    Some(p.display().to_string())
}

/// Tap Next on `AttackPage` and wait until the next opponent village loads.
pub async fn click_next_base(bot: &mut Bot) -> Result<()> {
    let pre_next = crate::humanize::pre_next_search_delay(&bot.config.humanize);
    if !pre_next.is_zero() {
        tracing::debug!("Humanize: pre-Next scouting pause {}ms", pre_next.as_millis());
        sleep_control(pre_next).await?;
    }
    tracing::info!("Search: tap Next button {:?}", bot.attack_roi.next_btn);
    tap_rect_random(&*bot.emulator, bot.attack_roi.next_btn).await?;
    sleep_control(Duration::from_millis(1200)).await?;

    let timeout = Duration::from_secs(bot.attack_roi.attack_page_timeout_secs);
    wait_for_screen_step_in_context(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        ScreenStep::AttackPage,
        ScreenContext::Attack,
        timeout,
    )
    .await?;
    sleep_control(Duration::from_millis(bot.attack_roi.post_cloud_settle_ms)).await?;
    Ok(())
}

/// Cek apakah tombol `Boost Army` / `Boost Heroes` masih terlihat di atas Attack Bar saat scouting.
pub fn has_attack_boost_buttons(img: &Image) -> bool {
    let analyzer = ColorAnalyzer::new();
    let top_lavender = Rgba([0xCC, 0xC4, 0xFF, 255]);
    let bot_violet = Rgba([0x83, 0x6E, 0xF1, 255]);
    let bot_violet_l = Rgba([0x83, 0x6D, 0xF4, 255]);
    let tol = 35;

    let slot1 = (analyzer.color_at(img, 225, 580, top_lavender, tol)
        && analyzer.color_at(img, 225, 610, bot_violet, tol))
        || (analyzer.color_at(img, 165, 610, bot_violet_l, tol)
            && analyzer.color_at(img, 285, 610, bot_violet, tol));

    let slot2 = analyzer.color_at(img, 448, 580, top_lavender, tol)
        && analyzer.color_at(img, 448, 610, bot_violet, tol);

    slot1 || slot2
}

/// Jika tombol `Boost Army` / `Boost Heroes` terlihat di atas Attack Bar, tunggu hingga hilang
/// (saat countdown scouting selesai dan battle dimulai) agar tidak ter-tap ketika deploy.
pub async fn wait_until_boost_buttons_gone(
    bot: &mut Bot,
    initial_img: Option<&Image>,
) -> Result<()> {
    let first_has_boost = match initial_img {
        Some(img) => has_attack_boost_buttons(img),
        None => {
            let img =
                capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            has_attack_boost_buttons(&img)
        }
    };
    if !first_has_boost {
        return Ok(());
    }

    tracing::info!("Attack: Boost Army/Heroes button visible -> waiting for battle start until gone...");
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(35);

    loop {
        deadline += check_control().await?;
        deadline += sleep_control(Duration::from_millis(500)).await?;
        let frame =
            capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen_in_context(&analyzer, &frame, &bot.screen_cfg, ScreenContext::Attack) != ScreenStep::AttackPage {
            return Ok(());
        }
        if !has_attack_boost_buttons(&frame) {
            tracing::info!("Attack: Boost button gone (battle start) -> starting deploy!");
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            tracing::warn!("Attack: timeout 35s waiting for Boost button; continuing deploy");
            return Ok(());
        }
    }
}

/// Leave `AttackPage` (End Battle / Surrender if needed) and return safely to `MainScreen`.
pub async fn end_battle_and_return_home(bot: &mut Bot) -> Result<()> {
    end_battle_and_return_home_with_report(bot).await.map(|_| ())
}

/// Leave `AttackPage` (End Battle / Surrender if needed), read `ReturnHome` gain/bonus if calibrated,
/// and return safely to `MainScreen`.
pub async fn end_battle_and_return_home_with_report(bot: &mut Bot) -> Result<ReturnHomeReportLoot> {
    let analyzer = ColorAnalyzer::new();
    let timeout = Duration::from_secs(60);
    let mut deadline = tokio::time::Instant::now() + timeout;
    let mut last_end_tap: Option<tokio::time::Instant> = None;
    let mut report_loot = ReturnHomeReportLoot::default();
    let mut read_done = false;
    let mut tapped_return_home = false;

    loop {
        deadline += check_control().await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let step = if tapped_return_home {
            detect_screen(&analyzer, &img, &bot.screen_cfg)
        } else {
            detect_screen_in_context(&analyzer, &img, &bot.screen_cfg, ScreenContext::Attack)
        };

        match step {
            ScreenStep::MainScreen => return Ok(report_loot),
            ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose => {
                let is_victory_screen = step == ScreenStep::ReturnHome;
                if !read_done && (has_any_return_home_roi(&bot.attack_roi) || is_victory_screen) {
                    tracing::info!("ReturnHome detected ({:?}), waiting 6s to read loot...", step);
                    deadline += sleep_control(Duration::from_secs(6)).await?;
                    let settled = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await.unwrap_or(img);
                    let dbg = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
                    let ocr = bot.auto_upgrade_ocr.borrow();
                    report_loot = read_return_home_loot(&settled, &ocr, &bot.attack_roi, is_victory_screen, dbg);
                    tracing::info!(
                        "ReturnHome OCR: gain={}/{}/{} bonus={}/{}/{} stars={:?} won={:?}",
                        report_loot.gain.gold,
                        report_loot.gain.elixir,
                        report_loot.gain.dark,
                        report_loot.bonus.gold,
                        report_loot.bonus.elixir,
                        report_loot.bonus.dark,
                        report_loot.stars,
                        report_loot.won
                    );
                    drop(ocr);
                    bot.save_pending_attack_screenshot(&settled);
                    read_done = true;
                } else if !read_done {
                    let rh_stars = detect_return_home_stars(&img, &bot.attack_roi);
                    report_loot.stars = Some(rh_stars);
                    report_loot.won = Some(is_victory_screen || rh_stars >= 1);
                    bot.save_pending_attack_screenshot(&img);
                    read_done = true;
                }
                dismiss_screen_step(&*bot.emulator, step, &bot.screen_cfg).await?;
                tapped_return_home = true;
                deadline += Duration::from_secs(5);
            }
            ScreenStep::AttackPage => {
                if last_end_tap.map_or(true, |t| t.elapsed() >= Duration::from_secs(3)) {
                    tracing::info!("Attack: tap End Battle");
                    dismiss_screen_step(&*bot.emulator, ScreenStep::AttackPage, &bot.screen_cfg)
                        .await?;
                    last_end_tap = Some(tokio::time::Instant::now());
                    sleep_control(Duration::from_millis(700)).await?;
                    // Jika muncul popup konfirmasi Surrender (bukan fade auto-finish 100%), tap surrender_ok_btn.
                    let after =
                        capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path)
                            .await?;
                    let next_step = detect_screen_in_context(&analyzer, &after, &bot.screen_cfg, ScreenContext::Attack);
                    if matches!(next_step, ScreenStep::ConfirmSurrenderWindow | ScreenStep::OkCancelPage | ScreenStep::AttackPage) {
                        tracing::info!("Attack: tapping confirm Surrender OK (waiting 6s)...");
                        tap_rect_random(&*bot.emulator, bot.attack_roi.surrender_ok_btn).await?;
                        deadline += sleep_control(Duration::from_secs(6)).await?;
                        continue;
                    }
                }
            }
            ScreenStep::ConfirmSurrenderWindow | ScreenStep::OkCancelPage => {
                tracing::info!("Attack: {:?} detected -> tapping confirm Surrender OK (waiting 6s)...", step);
                tap_rect_random(&*bot.emulator, bot.attack_roi.surrender_ok_btn).await?;
                deadline += sleep_control(Duration::from_secs(6)).await?;
                continue;
            }
            other => {
                let resolved = if other == ScreenStep::Unknown
                    && crate::screen::is_star_bonus_page(&analyzer, &img, &bot.screen_cfg)
                {
                    ScreenStep::StarBonusPage
                } else {
                    other
                };
                dismiss_screen_step_with_image(&*bot.emulator, resolved, Some(&img), &bot.screen_cfg)
                    .await?;
            }
        }

        if tokio::time::Instant::now() >= deadline {
            bail!("end_battle_and_return_home: timeout menunggu kembali ke MainScreen");
        }
        deadline += sleep_control(Duration::from_millis(600)).await?;
    }
}

/// Run the scouting loop: OCR enemy loot -> compare filters -> Next until match or cap.
pub async fn run_village_search(bot: &mut Bot) -> Result<SearchOutcome> {
    if !bot.config.search.enabled {
        return Ok(SearchOutcome::AbortedDisabled);
    }

    enter_search(bot).await?;

    let max_searches = bot.config.search.max_searches.max(1);
    let filters = &bot.config.search.filters;
    tracing::info!("=======================================================");
    tracing::info!(
        "Aim: [G]:{:>7} [E]:{:>7} [G+E]:{:>7} [D]:{:>5} (Max: {}) for: {}",
        filters.min_gold,
        filters.min_elixir,
        filters.min_gold_plus_elixir,
        filters.min_dark_elixir,
        max_searches,
        bot.config.attack.strategy
    );
    tracing::info!("=======================================================");

    let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
    let mut last_loot = LootInfo::default();
    let mut unmeasured_streak = 0usize;

    for attempt in 1..=max_searches {
        check_control().await?;
        let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        let loot = {
            let ocr = bot.auto_upgrade_ocr.borrow();
            read_enemy_loot(&img, &ocr, &bot.attack_roi, save_debug)
        };
        last_loot = loot;

        tracing::info!(
            "  {:>2}> [G]:{:>7} [E]:{:>7} [D]:{:>5}",
            attempt,
            loot.gold,
            loot.elixir,
            loot.dark
        );

        if matches_search_filters(&loot, &bot.config.search.filters) {
            let mut vs = get_village_size_with_scope(&img, ScanScope::AllSceneries);
            if !vs.is_measured() {
                unmeasured_streak += 1;
                if unmeasured_streak >= 3 {
                    tracing::warn!(
                        "      Target loot matched (#{}/{}), measure failed {}x in a row (scenery={}, tree_found={}) -> zoom_out once & re-measure...",
                        attempt,
                        max_searches,
                        unmeasured_streak,
                        vs.scenery,
                        !vs.tree.template.is_empty()
                    );
                    if let Err(e) = bot.emulator.zoom_out(false).await {
                        tracing::warn!("Search: zoom_out on AttackPage failed: {}", e);
                    } else {
                        bot.needs_converge = true;
                        sleep_control(Duration::from_millis(700)).await?;
                        let zoomed_img = capture_screen(
                            &*bot.emulator,
                            &mut *bot.capture,
                            &bot.screenshot_path,
                        )
                        .await?;
                        let analyzer = ColorAnalyzer::new();
                        if detect_screen_in_context(&analyzer, &zoomed_img, &bot.screen_cfg, ScreenContext::Attack)
                            == ScreenStep::AttackPage
                        {
                            vs = get_village_size_with_scope(&zoomed_img, ScanScope::AllSceneries);
                        }
                    }
                    unmeasured_streak = 0;
                }
            }

            if !vs.is_measured() {
                tracing::warn!(
                    "      Target loot matched (#{}/{}), but village size measurement failed (scenery={}, tree_found={}) -> skipping base (Next)",
                    attempt,
                    max_searches,
                    vs.scenery,
                    !vs.tree.template.is_empty()
                );
                if attempt < max_searches {
                    click_next_base(bot).await?;
                }
                continue;
            }

            tracing::warn!("      Target Base Found! (#{}/{})", attempt, max_searches);
            tracing::warn!("=================== Search Complete ===================");
            return Ok(SearchOutcome::Found {
                searches: attempt,
                loot,
            });
        }

        if attempt < max_searches {
            click_next_base(bot).await?;
        }
    }

    tracing::warn!(
        "Search: reached {} search limit with no matching target; returning to village",
        max_searches
    );
    end_battle_and_return_home(bot).await?;
    Ok(SearchOutcome::AbortedMaxSearches {
        searches: max_searches,
        last_loot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attack_boost_buttons_detected_only_when_purple_slots_present() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([110, 145, 65, 255]));
        assert!(!has_attack_boost_buttons(&img));

        // Slot 2 (Boost Heroes)
        img.put_pixel(448, 580, Rgba([0xCC, 0xC4, 0xFF, 255]));
        img.put_pixel(448, 610, Rgba([0x83, 0x6E, 0xF1, 255]));
        assert!(has_attack_boost_buttons(&img));
    }

    #[test]
    fn return_home_stars_detects_lit_silver_stars() {
        let roi = AttackRoiConfig::default();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 40, 40, 255]));
        assert_eq!(detect_return_home_stars(&img, &roi), 0);

        for idx in 0..2 {
            let p = roi.return_home_stars[idx];
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    img.put_pixel((p.x as i32 + dx) as u32, (p.y as i32 + dy) as u32, Rgba([205, 212, 224, 255]));
                }
            }
        }
        assert_eq!(detect_return_home_stars(&img, &roi), 2);
    }
    use xbemod_vision::ocr::{CharResult, OcrResult};

    #[test]
    fn isolate_loot_keeps_white_and_yellow_rejects_wood() {
        let mut img = ImageBuf::from_pixel(16, 5, Rgba([238, 192, 138, 255])); // sandy wood bg
        // 3x3 event-yellow + 3x3 white + 3x3 cream-gold stroke (>= 8px connected component)
        for y in 1..=3 {
            for x in 1..=3 {
                img.put_pixel(x, y, Rgba([255, 250, 95, 255]));
                img.put_pixel(x + 3, y, Rgba([255, 255, 255, 255]));
                img.put_pixel(x + 11, y, Rgba([239, 235, 191, 255]));
            }
        }
        img.put_pixel(8, 2, Rgba([230, 195, 75, 255]));  // anti-aliased yellow halo
        img.put_pixel(10, 1, Rgba([255, 255, 255, 255])); // isolated 1px sparkle noise
        let iso = isolate_loot_digits(&img);
        assert_eq!(iso.get_pixel(0, 0).0[0], 0);
        assert_eq!(iso.get_pixel(2, 2).0[0], 255);
        assert_eq!(iso.get_pixel(5, 2).0[0], 255);
        assert_eq!(iso.get_pixel(13, 2).0[0], 255);
        assert_eq!(iso.get_pixel(8, 2).0[0], 0);
        assert_eq!(iso.get_pixel(10, 1).0[0], 0);
    }

    #[test]
    fn parse_loot_ignores_trailing_2x_event_badge() {
        let mk = |ch: char, x: i32| CharResult { ch, template_name: String::new(), confidence: 0.95, bbox: (x, 0, 10, 20) };
        let res = OcrResult {
            text: "3091846?2".to_string(),
            confidence: 0.95,
            char_results: vec![
                mk('3', 2), mk('0', 16), mk('9', 27), mk('1', 38),
                mk('8', 52), mk('4', 63), mk('6', 74),
                mk('2', 108),
            ],
        };
        assert_eq!(parse_loot_from_ocr(&res), 3_091_846);
    }

    #[test]
    fn isolate_enemy_loot_requires_dark_outline_and_digit_height() {
        // Bright snowy scenery background
        let mut img = ImageBuf::from_pixel(28, 16, Rgba([185, 192, 198, 255]));
        // Real digit stroke (3x10) wrapped in CoC dark outline (< 55)
        for y in 2..=13 {
            for x in 2..=6 {
                img.put_pixel(x, y, Rgba([20, 20, 20, 255]));
            }
        }
        for y in 3..=12 {
            for x in 3..=5 {
                img.put_pixel(x, y, Rgba([239, 235, 191, 255]));
            }
        }
        // Large un-outlined white snow patch (5x10 = 50px) on bright scenery -> must be rejected
        for y in 3..=12 {
            for x in 12..=16 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        // Short 2px-tall outlined noise -> must be rejected (< min_height 8)
        for y in 1..=4 {
            for x in 20..=25 {
                img.put_pixel(x, y, Rgba([20, 20, 20, 255]));
            }
        }
        for y in 2..=3 {
            for x in 21..=24 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let iso = isolate_enemy_loot_digits(&img);
        assert_eq!(iso.get_pixel(4, 7).0[0], 255);
        assert_eq!(iso.get_pixel(14, 7).0[0], 0);
        assert_eq!(iso.get_pixel(22, 2).0[0], 0);
    }
}

#[cfg(test)]
mod filter_sum_tests {
    use super::*;

    #[test]
    fn gold_plus_elixir_filter_works() {
        let loot = LootInfo {
            gold: 900_000,
            elixir: 650_000,
            dark: 5_000,
            ok: true,
            ..Default::default()
        };

        let mut f = SearchFilters {
            min_gold: 0,
            min_elixir: 0,
            min_gold_plus_elixir: 1_500_000,
            min_dark_elixir: 0,
        };
        assert!(matches_search_filters(&loot, &f));

        f.min_gold_plus_elixir = 1_600_000;
        assert!(!matches_search_filters(&loot, &f));

        f.min_gold_plus_elixir = 1_500_000;
        f.min_elixir = 700_000;
        assert!(!matches_search_filters(&loot, &f));
    }
}