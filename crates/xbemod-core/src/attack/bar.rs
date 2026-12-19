//! Attack bar scanner (Rust port of AutoIt `GetAttackBar` / `PrepareAttack`).
//!
//! Scans the bottom unit bar on `AttackPage`, classifies Troops, Spells, Heroes,
//! Siege Machines, and Clan Castle, reads quantities (`xN`), and records header
//! pixels for live remaining-troop checks.

use crate::attack::models::{AttackBar, AttackSlot, UnitKind};
use crate::attack::roi::{AttackRoiConfig, OcrRegion};
use crate::helpers::pixels::draw_rect;
use image::Rgba;
use std::collections::HashMap;
use std::path::Path;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, SymbolOcr, Template, TemplateMatcher};

/// Loaded templates for scanning the battle attack bar.
#[derive(Default)]
pub struct AttackBarAssets {
    pub units: HashMap<String, Template>,
    pub unit_kinds: HashMap<String, UnitKind>,
    pub amount_x: Vec<(String, Template)>,
}

fn infer_unit_kind_from_path(base_dir: &Path, path: &Path, stem: &str) -> UnitKind {
    let rel = path.strip_prefix(base_dir).unwrap_or(path);
    for comp in rel.parent().into_iter().flat_map(|p| p.components()) {
        let seg = comp.as_os_str().to_string_lossy().to_ascii_lowercase();
        match seg.as_str() {
            "spell" | "spells" => return UnitKind::Spell,
            "hero" | "heroes" => return UnitKind::Hero,
            "siege" | "sieges" => return UnitKind::Siege,
            "cc" | "clancastle" => return UnitKind::ClanCastle,
            "troop" | "troops" => return UnitKind::Troop,
            _ => {}
        }
    }
    classify_unit(stem)
}

impl AttackBarAssets {
    /// Load all `.png` unit templates (recursively) and `AmountX*.png` prefix templates from `dir`.
    /// Missing directory or files log a warning and do not panic.
    pub fn load(dir: &Path) -> Self {
        let mut out = Self::default();
        if !xbemod_vision::assets::is_dir(dir) {
            tracing::warn!(
                "attack_bar: folder template {} belum ada (buat & isi PNG unit untuk scan bar)",
                dir.display()
            );
            return out;
        }

        let entries = match xbemod_vision::assets::list_files_recursive(dir) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("attack_bar: gagal baca {}: {}", dir.display(), e);
                return out;
            }
        };

        for path in entries {
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if stem.is_empty() {
                continue;
            }
            match Template::load(&path) {
                Ok(t) => {
                    if stem.starts_with("AmountX") {
                        out.amount_x.push((stem, t));
                    } else {
                        let kind = infer_unit_kind_from_path(dir, &path, &stem);
                        let canonical = canonical_unit_name(&stem).to_string();
                        out.unit_kinds.insert(stem.clone(), kind);
                        out.unit_kinds.entry(canonical).or_insert(kind);
                        out.units.insert(stem, t);
                    }
                }
                Err(e) => {
                    tracing::warn!("attack_bar: gagal muat {}: {}", path.display(), e);
                }
            }
        }

        tracing::info!(
            "attack_bar: loaded {} unit templates, {} AmountX templates dari {}",
            out.units.len(),
            out.amount_x.len(),
            dir.display()
        );
        out
    }

    pub fn kind_for(&self, stem: &str) -> UnitKind {
        self.unit_kinds
            .get(stem)
            .or_else(|| self.unit_kinds.get(canonical_unit_name(stem)))
            .copied()
            .unwrap_or_else(|| classify_unit(stem))
    }
}

/// Normalize variant suffixes (e.g. `Barbarian+`, `King_2` -> `Barbarian`, `King`).
fn canonical_unit_name(stem: &str) -> &str {
    let base = stem.split('_').next().unwrap_or(stem);
    base.trim_end_matches('+')
}

/// Classify a unit stem into Troop / Spell / Hero / Siege / ClanCastle.
pub fn classify_unit(stem: &str) -> UnitKind {
    let name = canonical_unit_name(stem);
    if matches!(
        name,
        "King"
            | "BarbarianKing"
            | "Queen"
            | "ArcherQueen"
            | "Warden"
            | "GrandWarden"
            | "Champion"
            | "RoyalChampion"
            | "MinionP"
            | "MinionPrince"
            | "Duke"
            | "DragonDuke"
    ) {
        return UnitKind::Hero;
    }
    if matches!(name, "Castle" | "ClanCastle") {
        return UnitKind::ClanCastle;
    }
    if matches!(
        name,
        "WallW"
            | "WallWrecker"
            | "BattleB"
            | "BattleBlimp"
            | "StoneS"
            | "StoneSlammer"
            | "SiegeB"
            | "SiegeBarracks"
            | "LogL"
            | "LogLauncher"
            | "FlameF"
            | "FlameFlinger"
            | "BattleD"
            | "BattleDrill"
            | "TroopL"
            | "TroopLauncher"
            | "SkyW"
    ) {
        return UnitKind::Siege;
    }
    if name.ends_with("Spell")
        || name.contains("Spell")
        || matches!(
            name,
            "BagOfFrostmites" | "BirthdayBoom" | "SantaSurprise" | "YellowCard"
        )
    {
        return UnitKind::Spell;
    }
    UnitKind::Troop
}

fn crop_safe(img: &Image, r: OcrRegion) -> ImageBuf {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x = r.0.clamp(0, (iw - 1).max(0)) as u32;
    let y = r.1.clamp(0, (ih - 1).max(0)) as u32;
    let w = (r.2 as i32).min(iw - x as i32).max(1) as u32;
    let h = (r.3 as i32).min(ih - y as i32).max(1) as u32;
    image::imageops::crop_imm(img, x, y, w, h).to_image()
}

/// Keep only near-white, low-saturation digit pixels and reject cyan/blue card highlights.
fn isolate_white_digits(img: &Image, min_rgb: u8) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    for (x, y, p) in img.enumerate_pixels() {
        let min_c = p[0].min(p[1]).min(p[2]);
        let max_c = p[0].max(p[1]).max(p[2]);
        if min_c >= min_rgb && max_c.saturating_sub(min_c) <= 45 {
            out.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    out
}

fn region_luma_chroma(
    img: &Image,
    x0: i32,
    y0: i32,
    w: u32,
    h: u32,
    ignore_transparent: bool,
) -> (f32, f32) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let rx0 = x0.max(0);
    let ry0 = y0.max(0);
    let rx1 = (x0 + w as i32).min(iw);
    let ry1 = (y0 + h as i32).min(ih);
    let mut sum_luma = 0.0f64;
    let mut sum_chroma = 0.0f64;
    let mut count = 0u64;
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            let p = img.get_pixel(x as u32, y as u32).0;
            if ignore_transparent && p[3] < 128 {
                continue;
            }
            let r = p[0] as f64;
            let g = p[1] as f64;
            let b = p[2] as f64;
            sum_luma += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum_chroma += r.max(g).max(b) - r.min(g).min(b);
            count += 1;
        }
    }
    if count == 0 {
        return (0.0, 0.0);
    }
    ((sum_luma / count as f64) as f32, (sum_chroma / count as f64) as f32)
}

fn slot_chroma_active(screen: &Image, cx: i32, cy: i32, mw: u32, mh: u32, tmpl: &Template) -> bool {
    let (tl, tc) = region_luma_chroma(&tmpl.image, 0, 0, tmpl.image.width(), tmpl.image.height(), true);
    let x0 = cx - (mw as i32) / 2;
    let y0 = cy - (mh as i32) / 2;
    let (pl, pc) = region_luma_chroma(screen, x0, y0, mw, mh, false);
    if pl < tl * 0.60 {
        return false;
    }
    if tc >= 10.0 && pc < (tc * 0.40).max(6.0) {
        return false;
    }
    true
}

// Live slot CC asli ~128-221 hits, sedangkan false-hit area Spell sempat tembus 15 hits.
const CLANCASTLE_BG_MIN_HITS: usize = 60;

/// Hitung piksel background biru-cyan khas kartu Clan Castle (`#31BED3 ± 30`) di sekitar match,
/// agar template kecil CC tidak false-positive di rumput/celah spell atau slot Siege lain.
fn clancastle_bg_cyan_hits(screen: &Image, cx: i32, cy: i32) -> usize {
    const TARGET_R: u8 = 0x31;
    const TARGET_G: u8 = 0xBE;
    const TARGET_B: u8 = 0xD3;
    const TOL: u8 = 30;

    let x0 = (cx - 35).max(0) as u32;
    let x1 = (cx + 35).min(screen.width() as i32 - 1).max(0) as u32;
    let y0 = (cy - 45).max(660).max(0) as u32;
    let y1 = (cy + 35).min(745).min(screen.height() as i32 - 1).max(0) as u32;
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }

    let mut count = 0usize;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let p = screen.get_pixel(x, y);
            if p[0].abs_diff(TARGET_R) <= TOL
                && p[1].abs_diff(TARGET_G) <= TOL
                && p[2].abs_diff(TARGET_B) <= TOL
            {
                count += 1;
            }
            x += 3;
        }
        y += 3;
    }
    count
}

fn ocr_slot_amount_opt(
    img: &Image,
    ocr: &SymbolOcr,
    region: OcrRegion,
    font: &str,
    debug_crop_name: Option<&str>,
) -> (Option<u32>, usize) {
    let raw_crop = crop_safe(img, region);
    let crop = isolate_white_digits(&raw_crop, 215);
    let white_px = crop.pixels().filter(|p| p[0] == 255).count();
    if let Some(fname) = debug_crop_name {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = raw_crop.save(dir.join(fname));
    }
    let active_font = if ocr.fonts.contains_key(font) {
        font
    } else {
        tracing::warn!("attack_bar: font '{}' belum ada, fallback ke 'coc-ms'", font);
        "coc-ms"
    };
    match ocr.recognize(&crop, active_font) {
        Ok(res) => {
            let digits: String = res.text.chars().filter(|c| c.is_ascii_digit()).collect();
            let parsed = if digits.is_empty() {
                None
            } else {
                let val: u32 = digits.parse().unwrap_or(0);
                Some(if val == 111 { 10 } else { val })
            };
            if debug_crop_name.is_some() {
                tracing::info!(
                    "attack_bar OCR {:?} font={} raw={:?} -> {:?} (white_px={}, conf={:.2})",
                    region,
                    font,
                    res.text,
                    parsed,
                    white_px,
                    res.confidence
                );
            }
            (parsed, white_px)
        }
        Err(e) => {
            tracing::warn!("attack_bar: OCR count error ({}): {}", font, e);
            (None, white_px)
        }
    }
}

fn ocr_slot_amount(
    img: &Image,
    ocr: &SymbolOcr,
    region: OcrRegion,
    font: &str,
    debug_crop_name: Option<&str>,
) -> u32 {
    ocr_slot_amount_opt(img, ocr, region, font, debug_crop_name)
        .0
        .unwrap_or(0)
}

/// Scan the bottom attack bar on `AttackPage`, returning slots sorted left-to-right.
pub fn scan_attack_bar(
    screen: &Image,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    assets: &AttackBarAssets,
    save_debug: bool,
) -> AttackBar {
    if assets.units.is_empty() {
        tracing::warn!(
            "scan_attack_bar: tidak ada template unit di {:?}",
            roi.attack_bar_templates_dir
        );
        return AttackBar::default();
    }

    let unit_matcher = TemplateMatcher {
        min_confidence: roi.bar_min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };

    // 1. Precompute integral image 1x saja untuk bar_region, lalu match semua template unit.
    let Some(bar_cache) = TemplateMatcher::prepare_region_cache(screen, roi.bar_region) else {
        tracing::warn!("scan_attack_bar: bar_region {:?} tidak valid", roi.bar_region);
        return AttackBar::default();
    };

    let unit_list: Vec<(&String, &Template)> = assets.units.iter().collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(unit_list.len().max(1));
    let chunk_size = (unit_list.len() + threads - 1) / threads;

    let mut raw_hits: Vec<(String, i32, i32, u32, u32, f32, bool)> = Vec::new();
    let matcher_ref = &unit_matcher;
    let cache_ref = &bar_cache;
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(threads);
        for chunk in unit_list.chunks(chunk_size.max(1)) {
            handles.push(s.spawn(move || {
                let mut local = Vec::new();
                for &(stem, tmpl) in chunk {
                    for m in matcher_ref.find_all_region_cached_nms(cache_ref, tmpl) {
                        let (cx, cy) = m.center();
                        let active = slot_chroma_active(screen, cx, cy, m.w, m.h, tmpl);
                        local.push((
                            canonical_unit_name(stem).to_string(),
                            cx,
                            cy,
                            m.w,
                            m.h,
                            m.confidence,
                            active,
                        ));
                    }
                }
                local
            }));
        }
        for h in handles {
            if let Ok(local) = h.join() {
                raw_hits.extend(local);
            }
        }
    });

    let x_matcher = TemplateMatcher {
        min_confidence: roi.amount_x_min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };

    // 2. Untuk Troop/Spell, tolak slot abu-abu (x0) & validasi AmountX dulu SEBELUM deduplikasi
    //    agar false-match tanpa 'x' tidak menggeser Hero/CC yang berdekatan.
    let mut validated: Vec<(String, i32, i32, u32, u32, f32, bool, Option<(i32, i32, f32)>)> =
        Vec::with_capacity(raw_hits.len());
    for (name, cx, cy, mw, mh, conf, active) in raw_hits {
        let kind = assets.kind_for(&name);
        if kind == UnitKind::ClanCastle {
            let cyan_hits = clancastle_bg_cyan_hits(screen, cx, cy);
            if cyan_hits < CLANCASTLE_BG_MIN_HITS {
                tracing::debug!(
                    "attack_bar: abaikan kandidat ClanCastle di ({},{}) conf={:.2} karena background #31BED3±30 tidak cocok (hits={}/{})",
                    cx,
                    cy,
                    conf,
                    cyan_hits,
                    CLANCASTLE_BG_MIN_HITS
                );
                continue;
            }
            tracing::debug!(
                "attack_bar: validasi ClanCastle di ({},{}) conf={:.2} OK (#31BED3±30 hits={}/{})",
                cx,
                cy,
                conf,
                cyan_hits,
                CLANCASTLE_BG_MIN_HITS
            );
        }
        if kind.is_special() {
            validated.push((name, cx, cy, mw, mh, conf, active, None));
            continue;
        }
        if !active {
            tracing::debug!(
                "attack_bar: abaikan kandidat abu-abu {} di ({},{}) conf={:.2}",
                name,
                cx,
                cy,
                conf
            );
            continue;
        }
        let search_bounds = (
            (cx - 40).max(0),
            roi.amount_x_y_bounds.0,
            (cx + 45).min(screen.width() as i32),
            roi.amount_x_y_bounds.1,
        );
        let mut found_x: Option<(i32, i32, f32)> = None;
        if let Some(x_cache) = TemplateMatcher::prepare_region_cache(screen, search_bounds) {
            for (_, x_tmpl) in &assets.amount_x {
                if let Some(xm) = x_matcher.find_best_region_cached(&x_cache, x_tmpl) {
                    if found_x.map_or(true, |prev| xm.confidence > prev.2) {
                        found_x = Some((xm.x + xm.w as i32, xm.y, xm.confidence));
                    }
                }
            }
        }
        if found_x.is_none() && !assets.amount_x.is_empty() {
            tracing::debug!(
                "attack_bar: abaikan kandidat {} di ({},{}) conf={:.2} karena AmountX tidak ada",
                name,
                cx,
                cy,
                conf
            );
            continue;
        }
        validated.push((name, cx, cy, mw, mh, conf, active, found_x));
    }

    // 3. Deduplikasi per kolom X (confidence desc), lalu urutkan X asc.
    let dedup_x = roi.slot_dedup_x.max(48);
    validated.sort_by(|a, b| b.5.total_cmp(&a.5));
    let mut deduped: Vec<(String, i32, i32, u32, u32, f32, bool, Option<(i32, i32, f32)>)> = Vec::new();
    for hit in validated {
        let overlaps = deduped.iter().any(|k| (k.1 - hit.1).abs() < dedup_x);
        if !overlaps {
            deduped.push(hit);
        }
    }
    deduped.sort_by_key(|h| h.1);

    let analyzer = ColorAnalyzer::new();

    let mut overlay = if save_debug { Some(screen.clone()) } else { None };
    let mut slots = Vec::with_capacity(deduped.len());

    for (idx, (name, cx, cy, mw, mh, conf, active, found_x)) in deduped.into_iter().enumerate() {
        let kind = assets.kind_for(&name);

        let (amount, ocr_x, ocr_y, header_pos) = if kind.is_special() {
            let hx = cx + roi.special_header_pixel.0;
            let hy = roi.special_header_pixel.1;
            let amt = if active { 1u32 } else { 0u32 };
            (amt, cx, cy, (hx, hy))
        } else {
            let (crop_region, anchor_x) = if let Some((ax, ay, xconf)) = found_x {
                if save_debug {
                    tracing::info!(
                        "attack_bar[{} {}]: AmountX match at x={} y={} conf={:.2}",
                        idx,
                        name,
                        ax,
                        ay,
                        xconf
                    );
                }
                let r = (
                    ax + roi.amount_after_x_crop.0,
                    roi.amount_after_x_crop.1,
                    roi.amount_after_x_crop.2,
                    roi.amount_after_x_crop.3,
                );
                (r, ax)
            } else {
                let r = (
                    cx + roi.amount_fallback_crop.0,
                    roi.amount_fallback_crop.1,
                    roi.amount_fallback_crop.2,
                    roi.amount_fallback_crop.3,
                );
                (r, cx)
            };

            let crop_fname = save_debug.then(|| format!("bar_slot_{}_{}_qty.png", idx, name));
            let (parsed_qty, white_px) = ocr_slot_amount_opt(
                screen,
                ocr,
                crop_region,
                &roi.bar_font,
                crop_fname.as_deref(),
            );
            let qty = match parsed_qty {
                Some(0) => 0,
                Some(v) => v,
                None if white_px >= 3 => 1,
                None => 0,
            };
            if qty == 0 {
                tracing::debug!("attack_bar: skip {} di ({},{}) karena qty=0", name, cx, cy);
                continue;
            }
            if let Some(ov) = overlay.as_mut() {
                draw_rect(
                    ov,
                    crop_region.0,
                    crop_region.1,
                    crop_region.2,
                    crop_region.3,
                    (0, 220, 255, 255),
                    1,
                );
            }
            let hx = anchor_x + roi.normal_header_pixel.0;
            let hy = roi.normal_header_pixel.1;
            (qty, crop_region.0, crop_region.1, (hx, hy))
        };

        let header_pixel = if header_pos.0 >= 0 && header_pos.1 >= 0 {
            analyzer
                .pixel_color(screen, header_pos.0 as u32, header_pos.1 as u32)
                .map(|c| (header_pos.0 as u32, header_pos.1 as u32, c))
        } else {
            None
        };

        if let Some(ov) = overlay.as_mut() {
            draw_rect(
                ov,
                cx - (mw as i32) / 2,
                cy - (mh as i32) / 2,
                mw,
                mh,
                (0, 255, 0, 255),
                2,
            );
        }

        tracing::info!(
            "AttackBar[{}]: {} ({:?}) x{} at ({},{}) conf={:.2}",
            idx,
            name,
            kind,
            amount,
            cx,
            cy,
            conf
        );

        slots.push(AttackSlot {
            slot_index: idx,
            name,
            kind,
            amount,
            tap_x: cx,
            tap_y: roi.slot_tap_y,
            ocr_x,
            ocr_y,
            header_pixel,
        });
    }

    if let Some(ov) = overlay {
        let dir = xbemod_common::logs_path("attack_crops");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ov.save(dir.join("attack_bar_overlay.png"));
    }

    AttackBar { slots }
}

/// Re-check remaining units in the attack bar (Rust port of AutoIt `$bRemaining = True`).
pub fn refresh_remaining_bar(
    screen: &Image,
    bar: &mut AttackBar,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
) {
    refresh_remaining_bar_with_troop_rescan(screen, bar, ocr, roi, false);
}

/// Like [`refresh_remaining_bar`], but when `rescan_zero_troops` is `true`, still checks
/// active `Troop` slots whose `amount` was decremented to `0` so leftover troops that missed
/// a red-zone/lagged tap can be detected and swept immediately after the main wave.
pub fn refresh_remaining_bar_with_troop_rescan(
    screen: &Image,
    bar: &mut AttackBar,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    rescan_zero_troops: bool,
) {
    let analyzer = ColorAnalyzer::new();
    for slot in &mut bar.slots {
        if slot.amount == 0 && !(rescan_zero_troops && slot.kind == UnitKind::Troop) {
            continue;
        }
        let Some((hx, hy, expected_color)) = slot.header_pixel else {
            continue;
        };
        let still_active = analyzer.color_at(screen, hx, hy, expected_color, roi.header_tolerance);
        if !still_active {
            slot.amount = 0;
            continue;
        }
        if !slot.kind.is_special() {
            let (cw, ch) = if slot.ocr_y == roi.amount_fallback_crop.1 {
                (roi.amount_fallback_crop.2, roi.amount_fallback_crop.3)
            } else {
                (roi.amount_after_x_crop.2, roi.amount_after_x_crop.3)
            };
            let r = (slot.ocr_x, slot.ocr_y, cw, ch);
            let white_px = isolate_white_digits(&crop_safe(screen, r), 200)
                .pixels()
                .filter(|p| p[0] == 255)
                .count();
            if white_px < 3 {
                slot.amount = 0;
            } else {
                let rem = ocr_slot_amount(screen, ocr, r, &roi.bar_font, None);
                if rem > 0 && (slot.amount == 0 || rem <= slot.amount) {
                    slot.amount = rem;
                }
            }
        }
    }
}

/// Fast hero-only rescan inside `bar_region` to sync shifted `Hero` tap coordinates right after
/// an event card alters the bar (without waiting 7.5s for full `merge_post_event_bar`).
pub fn sync_hero_positions(
    screen: &Image,
    bar: &mut AttackBar,
    roi: &AttackRoiConfig,
    assets: &AttackBarAssets,
) -> usize {
    if assets.units.is_empty() {
        return 0;
    }
    let Some(bar_cache) = TemplateMatcher::prepare_region_cache(screen, roi.bar_region) else {
        return 0;
    };
    let matcher = TemplateMatcher {
        min_confidence: (roi.bar_min_confidence - 0.05).max(0.68),
        scales: vec![1.0],
        ..Default::default()
    };
    let mut found: Vec<(String, i32, f32)> = Vec::new();
    for (stem, tmpl) in &assets.units {
        let name = canonical_unit_name(stem);
        if classify_unit(name) != UnitKind::Hero {
            continue;
        }
        for m in matcher.find_all_region_cached(&bar_cache, tmpl) {
            let (cx, _) = m.center();
            found.push((name.to_string(), cx, m.confidence));
        }
    }
    found.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut updated = 0usize;
    for slot in &mut bar.slots {
        if slot.kind != UnitKind::Hero {
            continue;
        }
        if let Some((_, nx, _)) = found.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&slot.name)) {
            if slot.tap_x != *nx {
                tracing::info!(
                    "AttackBar (hero sync): {} geser tap_x {} -> {}",
                    slot.name,
                    slot.tap_x,
                    nx
                );
                slot.tap_x = *nx;
                slot.tap_y = roi.slot_tap_y;
                updated += 1;
            }
        }
    }
    updated
}

/// Re-scan the attack bar after an event card (`BattleCardChoice`) and merge any newly
/// appeared or refilled slots (e.g. event troops/spells) without re-arming deployed Heroes.
/// Returns indices in `bar.slots` that were newly added or refilled.
pub fn merge_post_event_bar(
    screen: &Image,
    bar: &mut AttackBar,
    ocr: &SymbolOcr,
    roi: &AttackRoiConfig,
    assets: &AttackBarAssets,
) -> Vec<usize> {
    let scanned = scan_attack_bar(screen, ocr, roi, assets, false);
    merge_scanned_slots(bar, scanned.slots)
}

fn merge_scanned_slots(bar: &mut AttackBar, scanned_slots: Vec<AttackSlot>) -> Vec<usize> {
    let mut updated_indices = Vec::new();
    let mut matched_existing = vec![false; bar.slots.len()];

    for mut cand in scanned_slots {
        if cand.kind == UnitKind::Hero {
            let hero_pos = bar
                .slots
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    !matched_existing[*i]
                        && s.kind == UnitKind::Hero
                        && s.name.eq_ignore_ascii_case(&cand.name)
                })
                .min_by_key(|(_, s)| (s.tap_x - cand.tap_x).abs())
                .map(|(i, _)| i);
            if let Some(pos) = hero_pos {
                matched_existing[pos] = true;
                let existing = &mut bar.slots[pos];
                // Sync shifted coordinates (useful for both undeployed heroes and active ability taps)
                existing.tap_x = cand.tap_x;
                existing.tap_y = cand.tap_y;
                existing.ocr_x = cand.ocr_x;
                existing.ocr_y = cand.ocr_y;
                existing.header_pixel = cand.header_pixel;
                continue;
            }
            if cand.amount == 0
                || bar
                    .slots
                    .iter()
                    .any(|s| s.kind == UnitKind::Hero && s.name.eq_ignore_ascii_case(&cand.name))
            {
                continue;
            }
        } else {
            if cand.amount == 0 {
                continue;
            }
            // Match by unit name first (nearest tap_x if duplicates exist) so inserted event
            // troops/spells shifting the bar never collide with old x-coordinates.
            let same_name_pos = bar
                .slots
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    !matched_existing[*i]
                        && s.kind == cand.kind
                        && s.name.eq_ignore_ascii_case(&cand.name)
                })
                .min_by_key(|(_, s)| (s.tap_x - cand.tap_x).abs())
                .map(|(i, _)| i);

            if let Some(pos) = same_name_pos {
                matched_existing[pos] = true;
                let existing = &mut bar.slots[pos];
                existing.tap_x = cand.tap_x;
                existing.tap_y = cand.tap_y;
                existing.ocr_x = cand.ocr_x;
                existing.ocr_y = cand.ocr_y;
                existing.header_pixel = cand.header_pixel;
                if (existing.amount == 0 && !existing.kind.is_special())
                    || (!existing.kind.is_special() && cand.amount > existing.amount)
                {
                    existing.amount = cand.amount;
                    updated_indices.push(pos);
                }
                continue;
            }
        }

        let new_idx = bar.slots.len();
        cand.slot_index = new_idx;
        tracing::info!(
            "AttackBar (post-event): slot baru {} ({:?}) x{} di ({},{})",
            cand.name,
            cand.kind,
            cand.amount,
            cand.tap_x,
            cand.tap_y
        );
        bar.slots.push(cand);
        matched_existing.push(true);
        updated_indices.push(new_idx);
    }

    updated_indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_units_correctly() {
        assert_eq!(classify_unit("King"), UnitKind::Hero);
        assert_eq!(classify_unit("BarbarianKing"), UnitKind::Hero);
        assert_eq!(classify_unit("DragonDuke+"), UnitKind::Hero);
        assert_eq!(classify_unit("Duke+"), UnitKind::Hero);
        assert_eq!(classify_unit("Castle"), UnitKind::ClanCastle);
        assert_eq!(classify_unit("ClanCastle"), UnitKind::ClanCastle);
        assert_eq!(classify_unit("LogL"), UnitKind::Siege);
        assert_eq!(classify_unit("BattleBlimp"), UnitKind::Siege);
        assert_eq!(classify_unit("LSpell_2"), UnitKind::Spell);
        assert_eq!(classify_unit("HealingSpell"), UnitKind::Spell);
        assert_eq!(classify_unit("SantaSurprise"), UnitKind::Spell);
        assert_eq!(classify_unit("Healer"), UnitKind::Troop);
        assert_eq!(classify_unit("EDrag"), UnitKind::Troop);
        assert_eq!(classify_unit("ElectroDragon"), UnitKind::Troop);
    }

    #[test]
    fn refresh_remaining_bar_clears_slot_when_digits_gone() {
        let roi = AttackRoiConfig::default();
        let ocr = SymbolOcr::new();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 60, 90, 255]));
        let hx = 100u32;
        let hy = roi.normal_header_pixel.1 as u32;
        let hdr_col = Rgba([90, 140, 210, 255]);
        img.put_pixel(hx, hy, hdr_col);
        let mut bar = AttackBar {
            slots: vec![AttackSlot {
                slot_index: 0,
                name: "Barb".to_string(),
                kind: UnitKind::Troop,
                amount: 45,
                tap_x: 115,
                tap_y: roi.slot_tap_y,
                ocr_x: 114,
                ocr_y: roi.amount_after_x_crop.1,
                header_pixel: Some((hx, hy, hdr_col)),
            }],
        };
        refresh_remaining_bar(&img, &mut bar, &ocr, &roi);
        assert_eq!(bar.slots[0].amount, 0);
    }

    #[test]
    fn merge_post_event_bar_skips_deployed_heroes_and_keeps_active_slots() {
        let roi = AttackRoiConfig::default();
        let ocr = SymbolOcr::new();
        let assets = AttackBarAssets::default();
        let img = ImageBuf::from_pixel(1080, 760, Rgba([40, 60, 90, 255]));
        let mut bar = AttackBar {
            slots: vec![AttackSlot {
                slot_index: 0,
                name: "King".to_string(),
                kind: UnitKind::Hero,
                amount: 0,
                tap_x: 374,
                tap_y: 682,
                ocr_x: 374,
                ocr_y: 682,
                header_pixel: None,
            }],
        };
        let added = merge_post_event_bar(&img, &mut bar, &ocr, &roi, &assets);
        assert!(added.is_empty());
        assert_eq!(bar.slots[0].amount, 0);
    }

    #[test]
    fn merge_scanned_slots_handles_shifted_slots_and_middle_event_insert() {
        let mut bar = AttackBar {
            slots: vec![
                AttackSlot {
                    slot_index: 0,
                    name: "EDrag".to_string(),
                    kind: UnitKind::Troop,
                    amount: 0,
                    tap_x: 94,
                    tap_y: 695,
                    ocr_x: 94,
                    ocr_y: 652,
                    header_pixel: None,
                },
                AttackSlot {
                    slot_index: 1,
                    name: "King".to_string(),
                    kind: UnitKind::Hero,
                    amount: 0,
                    tap_x: 374,
                    tap_y: 682,
                    ocr_x: 374,
                    ocr_y: 682,
                    header_pixel: None,
                },
                AttackSlot {
                    slot_index: 2,
                    name: "RSpell".to_string(),
                    kind: UnitKind::Spell,
                    amount: 1,
                    tap_x: 557,
                    tap_y: 708,
                    ocr_x: 557,
                    ocr_y: 652,
                    header_pixel: None,
                },
                AttackSlot {
                    slot_index: 3,
                    name: "LSpell".to_string(),
                    kind: UnitKind::Spell,
                    amount: 0,
                    tap_x: 899,
                    tap_y: 703,
                    ocr_x: 899,
                    ocr_y: 652,
                    header_pixel: None,
                },
            ],
        };

        let scanned = vec![
            // Event troop inserted at far left where EDrag used to sit
            AttackSlot {
                slot_index: 0,
                name: "SQGiwiz".to_string(),
                kind: UnitKind::Troop,
                amount: 6,
                tap_x: 94,
                tap_y: 695,
                ocr_x: 94,
                ocr_y: 652,
                header_pixel: None,
            },
            // Deployed King shifted right
            AttackSlot {
                slot_index: 1,
                name: "King".to_string(),
                kind: UnitKind::Hero,
                amount: 0,
                tap_x: 415,
                tap_y: 682,
                ocr_x: 415,
                ocr_y: 682,
                header_pixel: None,
            },
            // Second event troop inserted between Hero and Spell
            AttackSlot {
                slot_index: 2,
                name: "IceWizard".to_string(),
                kind: UnitKind::Troop,
                amount: 4,
                tap_x: 495,
                tap_y: 695,
                ocr_x: 495,
                ocr_y: 652,
                header_pixel: None,
            },
            // LSpell granted +4 and shifted left to old RSpell spot
            AttackSlot {
                slot_index: 3,
                name: "LSpell".to_string(),
                kind: UnitKind::Spell,
                amount: 4,
                tap_x: 560,
                tap_y: 703,
                ocr_x: 560,
                ocr_y: 652,
                header_pixel: None,
            },
            // Existing RSpell x1 shifted right
            AttackSlot {
                slot_index: 4,
                name: "RSpell".to_string(),
                kind: UnitKind::Spell,
                amount: 1,
                tap_x: 640,
                tap_y: 708,
                ocr_x: 640,
                ocr_y: 652,
                header_pixel: None,
            },
        ];

        let updated = merge_scanned_slots(&mut bar, scanned);
        assert_eq!(updated, vec![4, 5, 3]);
        assert_eq!(bar.slots[1].amount, 0);
        assert_eq!(bar.slots[1].tap_x, 415);
        assert_eq!(bar.slots[2].amount, 1);
        assert_eq!(bar.slots[2].tap_x, 640);
        assert_eq!(bar.slots[3].amount, 4);
        assert_eq!(bar.slots[3].tap_x, 560);
        assert_eq!(bar.slots[4].name, "SQGiwiz");
        assert_eq!(bar.slots[4].amount, 6);
        assert_eq!(bar.slots[5].name, "IceWizard");
        assert_eq!(bar.slots[5].amount, 4);
    }

    #[test]
    fn isolate_white_digits_rejects_cyan_event_glow() {
        let mut img = ImageBuf::from_pixel(10, 10, Rgba([0, 0, 0, 255]));
        // Bright cyan glow around event troop border (high G/B, lower R)
        img.put_pixel(1, 1, Rgba([130, 235, 250, 255]));
        // Pure white digit core
        img.put_pixel(5, 5, Rgba([248, 250, 252, 255]));
        let bin = isolate_white_digits(&img, 215);
        assert_eq!(bin.get_pixel(1, 1).0[0], 0);
        assert_eq!(bin.get_pixel(5, 5).0[0], 255);
    }

    #[test]
    fn clancastle_bg_cyan_hits_separates_card_from_false_hits() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 80, 45, 255]));
        let (cx, cy) = (450, 700);
        // Background polos (rumput) -> 0 hits
        assert_eq!(clancastle_bg_cyan_hits(&img, cx, cy), 0);

        // False-hit kecil mirip celah spell (~20 sampel cyan) harus di bawah threshold
        let cyan_tol = Rgba([0x31 + 10, 0xBE - 10, 0xD3 - 10, 255]);
        for y in 690..705 {
            for x in 440..452 {
                img.put_pixel(x, y, cyan_tol);
            }
        }
        let small_hits = clancastle_bg_cyan_hits(&img, cx, cy);
        assert!(small_hits > 0 && small_hits < CLANCASTLE_BG_MIN_HITS, "small_hits={small_hits}");

        // Kartu CC dengan latar cyan + ikon tengah menutupi bagian dalam (~172 sampel) harus lolos
        for y in 675..725 {
            for x in 425..475 {
                img.put_pixel(x, y, cyan_tol);
            }
        }
        for y in 685..715 {
            for x in 435..465 {
                img.put_pixel(x, y, Rgba([180, 175, 165, 255]));
            }
        }
        let card_hits = clancastle_bg_cyan_hits(&img, cx, cy);
        assert!(card_hits >= CLANCASTLE_BG_MIN_HITS, "card_hits={card_hits}");
    }
}