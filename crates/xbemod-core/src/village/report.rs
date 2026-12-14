//! Village report: read loot + builders from the main screen via OCR.
//!
//! All coordinates/colors live in [`VillageConfig`] so they can be tweaked in
//! one place if the game layout changes. The flow mirrors the original
//! VillageReport: ensure main screen, dismiss the Hero Journey popup, read
//! builder count, then read gold/elixir/dark-elixir/gems.

use std::path::Path;
use num_format::{Locale, ToFormattedString};
use std::time::Duration;
use xbemod_common::{HaltAttackWhen, Result};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, ScreenCapture, SymbolOcr};
use image::Rgba;

use crate::screen::{
    capture_screen, detect_main_kind, detect_screen, wait_main_screen, CoCScreenConfig, MainKind,
    PixelPoint, ScreenStep,
};

/// A rectangular OCR region: (x, y, width, height).
pub type Region = (i32, i32, u32, u32);

/// Coordinates/fonts for the village report. Edit here if the layout changes.
#[derive(Debug, Clone)]
pub struct VillageConfig {
    /// Gold text region.
    pub gold: Region,
    /// Elixir text region.
    pub elixir: Region,
    /// Dark elixir text region (only when a dark storage exists).
    pub dark: Region,
    /// Gems region when a dark storage exists.
    pub gems_with_dark: Region,
    /// Gems region when there is no dark storage.
    pub gems_no_dark: Region,
    /// Builders "free#total" region.
    pub builders: Region,
    /// Optional dark-elixir-storage pixel check.
    pub has_dark: Option<PixelPoint>,
    /// Own storage bar full pixels on MainScreen: [gold, elixir, dark].
    /// `PixelPoint::todo(...)` entries are skipped until calibrated.
    pub main_storage_full: [PixelPoint; 3],
    /// Optional Hero Journey popup: pixel + dismiss tap coordinate.
    pub hero_journey: Option<(PixelPoint, (i32, i32))>,
    /// Font used for resources/gems.
    pub font_resources: String,
    /// Font used for builders.
    pub font_builders: String,
    /// Invert the crop before OCR (white text on dark background).
    pub invert: bool,
    /// Per-channel tolerance for pixel checks.
    pub tolerance: u8,
}

impl Default for VillageConfig {
    fn default() -> Self {
        Self {
            gold: (850, 26, 175, 15),
            elixir: (850, 69, 175, 15),
            dark: (925, 113, 110, 15),
            gems_with_dark: (950, 157, 80, 15),
            gems_no_dark: (950, 113, 80, 15),
            builders: (954, 606, 48, 18),
            has_dark: Some(PixelPoint { x: 1050, y: 128, color: Rgba([0x3E, 0x31, 0x3B, 255]) }),
            main_storage_full: [
                PixelPoint::rgb(833, 41, 0xE7, 0xC0, 0x0D), // Gold bar full tip
                PixelPoint::rgb(833, 82, 0xC0, 0x27, 0xC0), // Elixir bar full tip
                PixelPoint::rgb(893, 128, 0x27, 0x0D, 0x33), // Dark Elixir full tip 270D33
            ],
            hero_journey: Some((
                PixelPoint { x: 830, y: 537, color: Rgba([0x6E, 0x5D, 0x55, 255]) },
                (830, 537),
            )),
            font_resources: "coc-ms".to_string(),
            font_builders: "coc-Builders".to_string(),
            invert: false,
            tolerance: 20,
        }
    }
}

/// Result of a village report.
#[derive(Debug, Clone, Default)]
pub struct VillageReport {
    pub gold: u64,
    pub elixir: u64,
    pub dark: u64,
    pub gems: u64,
    pub free_builders: u32,
    pub total_builders: u32,
    /// Whether the OCR reads were usable.
    pub ok: bool,
}

fn crop(img: &Image, r: Region, invert: bool) -> ImageBuf {
    let (x, y, w, h) = r;
    let sub = image::imageops::crop_imm(img, x as u32, y as u32, w, h).to_image();
    if !invert {
        return sub;
    }
    let mut out = ImageBuf::new(w, h);
    for (px, py, p) in sub.enumerate_pixels() {
        let c = *p;
        out.put_pixel(
            px,
            py,
            Rgba([255 - c[0], 255 - c[1], 255 - c[2], c[3]]),
        );
    }
    out
}

/// Keep only neutral bright-white HUD text pixels on pure black background
/// so bright yellow/gold progress bars (high R/G, low B) never merge with digits.
fn isolate_white_hud_text(img: &ImageBuf) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    for (px, py, p) in img.enumerate_pixels() {
        let (r, g, b) = (p[0], p[1], p[2]);
        if r >= 210 && g >= 210 && b >= 200 {
            out.put_pixel(px, py, *p);
        }
    }
    out
}

fn crop_for_ocr(img: &Image, r: Region, invert: bool) -> ImageBuf {
    let cropped = crop(img, r, invert);
    if invert {
        cropped
    } else {
        isolate_white_hud_text(&cropped)
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn read_number(ocr: &SymbolOcr, img: &Image, r: Region, font: &str, invert: bool) -> u64 {
    read_number_chars(ocr, img, r, font, invert).0
}

fn read_number_chars(
    ocr: &SymbolOcr,
    img: &Image,
    r: Region,
    font: &str,
    invert: bool,
) -> (u64, Vec<(char, i32, u32)>) {
    let cropped = crop_for_ocr(img, r, invert);
    match ocr.recognize(&cropped, font) {
        Ok(res) => {
            tracing::info!("ocr[{:?} {}] raw={:?} conf={:.2}", r, font, res.text, res.confidence);
            let boxes = res.char_results.iter().map(|c| (c.ch, c.bbox.0, c.bbox.2)).collect();
            (digits(&res.text).parse().unwrap_or(0), boxes)
        }
        Err(e) => {
            tracing::warn!("ocr[{:?} {}] error: {}", r, font, e);
            (0, Vec::new())
        }
    }
}

fn read_builders_chars(
    ocr: &SymbolOcr,
    img: &Image,
    r: Region,
    font: &str,
    invert: bool,
) -> ((u32, u32), Vec<(char, i32, u32)>) {
    let cropped = crop_for_ocr(img, r, invert);
    match ocr.recognize(&cropped, font) {
        Ok(res) => {
            let raw = res.text.trim();
            tracing::info!(
                "ocr[{:?} {}] raw={:?} conf={:.2}",
                r,
                font,
                raw,
                res.confidence
            );
            let boxes = res.char_results.iter().map(|c| (c.ch, c.bbox.0, c.bbox.2)).collect();
            if let Some(pos) = raw.find('#') {
                let a: u32 = digits(&raw[..pos]).parse().unwrap_or(0);
                let b: u32 = digits(&raw[pos + 1..]).parse().unwrap_or(0);
                ((a, b), boxes)
            } else {
                ((0, 0), boxes)
            }
        }
        Err(e) => {
            tracing::warn!("ocr[{:?} {}] error: {}", r, font, e);
            ((0, 0), Vec::new())
        }
    }
}

fn save_field_debug(
    img: &Image,
    dbg: &Path,
    stem: &str,
    r: Region,
    invert: bool,
    boxes: &[(char, i32, u32)],
) {
    let cropped = crop_for_ocr(img, r, invert);
    let _ = xbemod_vision::ocr::extract_glyph_crops(&cropped, &dbg.join("glyphs"), stem, 230);
    let mut ov = crop(img, r, false);
    let h = ov.height();
    for (_ch, x, w) in boxes {
        crate::helpers::pixels::draw_rect(&mut ov, *x, 0, *w, h, (255, 0, 0, 255), 1);
    }
    let _ = ov.save(dbg.join(format!("{}_overlay.png", stem)));
}

/// Capture the main screen and build a [`VillageReport`].
pub async fn run_village_report(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    ocr: &SymbolOcr,
    cfg: &VillageConfig,
    screen_cfg: &CoCScreenConfig,
    only: Option<&str>,
    ocr_debug: bool,
) -> Result<VillageReport> {
    // Make sure we are on the main screen (dismisses popups as needed).
    wait_main_screen(emulator, capture, screenshot_path, screen_cfg, Duration::from_secs(60)).await?;

    emulator.take_screenshot(screenshot_path).await?;
    let mut img = capture.capture(None).await?;

    // Dismiss Hero Journey popup if present.
    let analyzer = ColorAnalyzer::new();
    if let Some((point, tap)) = &cfg.hero_journey {
        let mut guard = 0;
        while analyzer.color_at(&img, point.x, point.y, point.color, cfg.tolerance) {
            guard += 1;
            if guard > 5 {
                break;
            }
            tracing::info!("Hero Journey popup detected; dismissing at ({},{}).", tap.0, tap.1);
            emulator.tap(tap.0, tap.1).await?;
            crate::control::sleep_control(Duration::from_millis(1500)).await?;
            emulator.take_screenshot(screenshot_path).await?;
            img = capture.capture(None).await?;
        }
    }

    let has_dark = cfg
        .has_dark
        .map(|p| analyzer.color_at(&img, p.x, p.y, p.color, cfg.tolerance))
        .unwrap_or(false);

    // Debug: save crops for inspection (only when --ocr-debug is set).
    if ocr_debug {
        let dbg = Path::new("Logs").join("village_crops");
        let _ = std::fs::create_dir_all(&dbg);
        let _ = crop(&img, cfg.gold, cfg.invert).save(dbg.join("gold.png"));
        let _ = crop(&img, cfg.elixir, cfg.invert).save(dbg.join("elixir.png"));
        let _ = crop(&img, cfg.dark, cfg.invert).save(dbg.join("dark.png"));
        let gems_region = if has_dark { cfg.gems_with_dark } else { cfg.gems_no_dark };
        let _ = crop(&img, gems_region, cfg.invert).save(dbg.join("gems.png"));
        let _ = crop(&img, cfg.builders, cfg.invert).save(dbg.join("builders.png"));
        // Also save non-inverted (original) versions for coordinate cross-check.
        let _ = crop(&img, cfg.gold, false).save(dbg.join("gold_orig.png"));
        let _ = crop(&img, cfg.elixir, false).save(dbg.join("elixir_orig.png"));
        let _ = crop(&img, cfg.dark, false).save(dbg.join("dark_orig.png"));
        let _ = crop(&img, gems_region, false).save(dbg.join("gems_orig.png"));
        let _ = crop(&img, cfg.builders, false).save(dbg.join("builders_orig.png"));
    }
    let dbg = Path::new("Logs").join("village_crops");

    let want = |f: &str| only.map(|o| o.eq_ignore_ascii_case(f) || o.eq_ignore_ascii_case("all")).unwrap_or(true);

    let gold = if want("gold") {
        let (v, boxes) = read_number_chars(ocr, &img, cfg.gold, &cfg.font_resources, cfg.invert);
        if ocr_debug {
            save_field_debug(&img, &dbg, "gold", cfg.gold, cfg.invert, &boxes);
        }
        v
    } else {
        0
    };

    let elixir = if want("elixir") {
        let (v, boxes) = read_number_chars(ocr, &img, cfg.elixir, &cfg.font_resources, cfg.invert);
        if ocr_debug {
            save_field_debug(&img, &dbg, "elixir", cfg.elixir, cfg.invert, &boxes);
        }
        v
    } else {
        0
    };

    let (dark, gems) = if has_dark {
        let d = if want("dark") {
            let (v, boxes) = read_number_chars(ocr, &img, cfg.dark, &cfg.font_resources, cfg.invert);
            if ocr_debug {
                save_field_debug(&img, &dbg, "dark", cfg.dark, cfg.invert, &boxes);
            }
            v
        } else {
            0
        };
        let g = if want("gems") {
            let (v, boxes) = read_number_chars(ocr, &img, cfg.gems_with_dark, &cfg.font_resources, cfg.invert);
            if ocr_debug {
                save_field_debug(&img, &dbg, "gems", cfg.gems_with_dark, cfg.invert, &boxes);
            }
            v
        } else {
            0
        };
        (d, g)
    } else {
        let g = if want("gems") {
            let (v, boxes) = read_number_chars(ocr, &img, cfg.gems_no_dark, &cfg.font_resources, cfg.invert);
            if ocr_debug {
                save_field_debug(&img, &dbg, "gems", cfg.gems_no_dark, cfg.invert, &boxes);
            }
            v
        } else {
            0
        };
        (0, g)
    };

    let (free_builders, total_builders) = if want("builders") {
        let ((free, total), boxes) = read_builders_chars(ocr, &img, cfg.builders, &cfg.font_builders, cfg.invert);
        if ocr_debug {
            save_field_debug(&img, &dbg, "builders", cfg.builders, cfg.invert, &boxes);
        }
        (free, total)
    } else {
        (0, 0)
    };

    let report = VillageReport {
        gold,
        elixir,
        dark,
        gems,
        free_builders,
        total_builders,
        ok: total_builders > 0,
    };

    tracing::info!(
        "Village report: [G] {} [E] {} [D] {} [GEM] {} builders {}/{} (ok={})",
        report.gold.to_formatted_string(&Locale::id),
        report.elixir.to_formatted_string(&Locale::id),
        report.dark.to_formatted_string(&Locale::id),
        report.gems.to_formatted_string(&Locale::id),
        report.free_builders,
        report.total_builders,
        report.ok
    );

    Ok(report)
}

/// Read current Elixir directly from an already-captured Normal `MainScreen` image.
/// Returns `None` if not on Normal `MainScreen`, font is missing, or OCR produces no digits.
pub fn read_main_elixir_from_image(
    img: &Image,
    ocr: &SymbolOcr,
    cfg: &VillageConfig,
    screen_cfg: &CoCScreenConfig,
) -> Option<u64> {
    let analyzer = ColorAnalyzer::new();
    if detect_screen(&analyzer, img, screen_cfg) != ScreenStep::MainScreen
        || detect_main_kind(&analyzer, img, screen_cfg) != MainKind::Normal
    {
        return None;
    }
    if !ocr.fonts.contains_key(&cfg.font_resources) {
        return None;
    }
    let cropped = crop_for_ocr(img, cfg.elixir, cfg.invert);
    let res = ocr.recognize(&cropped, &cfg.font_resources).ok()?;
    let d = digits(&res.text);
    if d.is_empty() {
        return None;
    }
    d.parse::<u64>().ok()
}

/// Snapshot of MainScreen storage fullness detected from `VillageConfig::main_storage_full`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MainStorageStatus {
    pub is_normal_main: bool,
    pub has_dark: bool,
    pub gold_full: bool,
    pub elixir_full: bool,
    pub dark_full: bool,
    pub gold_calibrated: bool,
    pub elixir_calibrated: bool,
    pub dark_calibrated: bool,
}

/// Detect whether Gold / Elixir / Dark Elixir storage bars are full on Normal MainScreen.
pub fn detect_main_storage_full(
    img: &Image,
    cfg: &VillageConfig,
    screen_cfg: &CoCScreenConfig,
) -> MainStorageStatus {
    let analyzer = ColorAnalyzer::new();
    let step = detect_screen(&analyzer, img, screen_cfg);
    let kind = if step == ScreenStep::MainScreen {
        detect_main_kind(&analyzer, img, screen_cfg)
    } else {
        MainKind::Unknown
    };
    if step != ScreenStep::MainScreen || kind != MainKind::Normal {
        return MainStorageStatus::default();
    }

    let has_dark = cfg
        .has_dark
        .map(|p| p.is_calibrated() && analyzer.color_at(img, p.x, p.y, p.color, cfg.tolerance))
        .unwrap_or(false);

    let g = cfg.main_storage_full[0];
    let e = cfg.main_storage_full[1];
    let d = cfg.main_storage_full[2];

    let gold_calibrated = g.is_calibrated();
    let elixir_calibrated = e.is_calibrated();
    let dark_calibrated = d.is_calibrated();

    let gold_full = gold_calibrated && analyzer.color_at(img, g.x, g.y, g.color, cfg.tolerance);
    let elixir_full = elixir_calibrated && analyzer.color_at(img, e.x, e.y, e.color, cfg.tolerance);
    let dark_full =
        has_dark && dark_calibrated && analyzer.color_at(img, d.x, d.y, d.color, cfg.tolerance);

    MainStorageStatus {
        is_normal_main: true,
        has_dark,
        gold_full,
        elixir_full,
        dark_full,
        gold_calibrated,
        elixir_calibrated,
        dark_calibrated,
    }
}

/// Evaluate whether `status` satisfies `when`.
pub fn should_halt_attack(status: &MainStorageStatus, when: HaltAttackWhen) -> bool {
    if !status.is_normal_main {
        return false;
    }
    match when {
        HaltAttackWhen::Disabled => false,
        HaltAttackWhen::GoldFull => status.gold_full,
        HaltAttackWhen::ElixirFull => status.elixir_full,
        HaltAttackWhen::DarkFull => status.has_dark && status.dark_full,
        HaltAttackWhen::GoldAndElixirFull => status.gold_full && status.elixir_full,
        HaltAttackWhen::AllFull => {
            status.gold_calibrated
                && status.elixir_calibrated
                && status.gold_full
                && status.elixir_full
                && (!status.has_dark || (status.dark_calibrated && status.dark_full))
        }
        HaltAttackWhen::AnyFull => {
            status.gold_full || status.elixir_full || (status.has_dark && status.dark_full)
        }
    }
}

fn px_hex(analyzer: &ColorAnalyzer, img: &Image, x: u32, y: u32) -> String {
    match analyzer.pixel_color(img, x, y) {
        Some(c) => format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]),
        None => "OOB".to_string(),
    }
}

/// Vision Tester: capture a screen and inspect `main_storage_full` + `has_dark`,
/// saving raw + overlay to `Logs/village_crops/main_storage_overlay.png`.
pub async fn inspect_main_storage(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &VillageConfig,
    screen_cfg: &CoCScreenConfig,
) -> Result<String> {
    let img = capture_screen(emulator, capture, screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let status = detect_main_storage_full(&img, cfg, screen_cfg);

    let dbg_dir = Path::new("Logs").join("village_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = img.save(dbg_dir.join("main_storage_raw.png"));

    let mut ov = img.clone();
    let labels = ["G", "E", "D"];
    let hits = [status.gold_full, status.elixir_full, status.dark_full];
    let mut parts = Vec::new();
    for (idx, p) in cfg.main_storage_full.iter().enumerate() {
        let actual = px_hex(&analyzer, &img, p.x, p.y);
        let state = if !p.is_calibrated() {
            "TODO".to_string()
        } else if hits[idx] {
            "FULL".to_string()
        } else {
            "OK".to_string()
        };
        parts.push(format!("{}({},{} {}={})", labels[idx], p.x, p.y, state, actual));
        let col = if !p.is_calibrated() {
            (180, 180, 180, 255)
        } else if hits[idx] {
            (0, 255, 0, 255)
        } else {
            (255, 165, 0, 255)
        };
        crate::helpers::pixels::draw_rect(&mut ov, p.x as i32 - 3, p.y as i32 - 3, 7, 7, col, 2);
    }
    if let Some(hd) = cfg.has_dark {
        let actual = px_hex(&analyzer, &img, hd.x, hd.y);
        let col = if status.has_dark {
            (0, 220, 255, 255)
        } else {
            (255, 60, 60, 255)
        };
        crate::helpers::pixels::draw_rect(&mut ov, hd.x as i32 - 3, hd.y as i32 - 3, 7, 7, col, 2);
        parts.push(format!("has_dark={}({}@{},{})", status.has_dark, actual, hd.x, hd.y));
    }
    let _ = ov.save(dbg_dir.join("main_storage_overlay.png"));

    Ok(format!(
        "normal_main={} | {} | saved Logs/village_crops/main_storage_overlay.png",
        status.is_normal_main,
        parts.join(" | ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_vision::ImageBuf;

    fn normal_main_img(vcfg: &VillageConfig, scfg: &CoCScreenConfig) -> ImageBuf {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        for p in &scfg.main {
            img.put_pixel(p.x, p.y, p.color);
        }
        if scfg.main_top_right.is_calibrated() {
            img.put_pixel(scfg.main_top_right.x, scfg.main_top_right.y, scfg.main_top_right.color);
        }
        if scfg.main_bottom_right.is_calibrated() {
            img.put_pixel(scfg.main_bottom_right.x, scfg.main_bottom_right.y, scfg.main_bottom_right.color);
        }
        for p in &scfg.main_village_attack {
            if p.is_calibrated() {
                img.put_pixel(p.x, p.y, p.color);
            }
        }
        img.put_pixel(scfg.main_mode.x, scfg.main_mode.y, scfg.main_mode.color);
        if let Some(hd) = vcfg.has_dark {
            img.put_pixel(hd.x, hd.y, hd.color);
        }
        img
    }

    #[test]
    fn halt_attack_modes_with_and_without_dark() {
        let mut vcfg = VillageConfig::default();
        vcfg.main_storage_full[2] = PixelPoint::rgb(893, 128, 0x9E, 0x35, 0xA8);
        let mut scfg = CoCScreenConfig::default();
        scfg.main_mode = PixelPoint::rgb(1060, 60, 0xB8, 0x30, 0xD1);

        // Not MainScreen -> never halt
        let blank = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        let s0 = detect_main_storage_full(&blank, &vcfg, &scfg);
        assert!(!s0.is_normal_main);
        assert!(!should_halt_attack(&s0, HaltAttackWhen::AnyFull));

        // Normal MainScreen with Gold + Elixir full, Dark not full (has_dark = true)
        let mut img = normal_main_img(&vcfg, &scfg);
        let g = vcfg.main_storage_full[0];
        let e = vcfg.main_storage_full[1];
        let d = vcfg.main_storage_full[2];
        img.put_pixel(g.x, g.y, g.color);
        img.put_pixel(e.x, e.y, e.color);

        let st = detect_main_storage_full(&img, &vcfg, &scfg);
        assert!(st.is_normal_main && st.has_dark && st.gold_full && st.elixir_full && !st.dark_full);
        assert!(!should_halt_attack(&st, HaltAttackWhen::Disabled));
        assert!(should_halt_attack(&st, HaltAttackWhen::GoldFull));
        assert!(should_halt_attack(&st, HaltAttackWhen::ElixirFull));
        assert!(!should_halt_attack(&st, HaltAttackWhen::DarkFull));
        assert!(should_halt_attack(&st, HaltAttackWhen::GoldAndElixirFull));
        assert!(!should_halt_attack(&st, HaltAttackWhen::AllFull));
        assert!(should_halt_attack(&st, HaltAttackWhen::AnyFull));

        // Fill Dark -> AllFull triggers
        img.put_pixel(d.x, d.y, d.color);
        let st_all = detect_main_storage_full(&img, &vcfg, &scfg);
        assert!(should_halt_attack(&st_all, HaltAttackWhen::AllFull));
        assert!(should_halt_attack(&st_all, HaltAttackWhen::DarkFull));

        // TH1-6 without Dark Elixir bar -> AllFull needs Gold + Elixir only
        let mut no_dark = normal_main_img(&vcfg, &scfg);
        if let Some(hd) = vcfg.has_dark {
            no_dark.put_pixel(hd.x, hd.y, Rgba([0, 0, 0, 255]));
        }
        no_dark.put_pixel(g.x, g.y, g.color);
        no_dark.put_pixel(e.x, e.y, e.color);
        let st_nd = detect_main_storage_full(&no_dark, &vcfg, &scfg);
        assert!(!st_nd.has_dark);
        assert!(!should_halt_attack(&st_nd, HaltAttackWhen::DarkFull));
        assert!(should_halt_attack(&st_nd, HaltAttackWhen::AllFull));
    }
}