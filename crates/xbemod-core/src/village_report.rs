//! Village report: read loot + builders from the main screen via OCR.
//!
//! All coordinates/colors live in [`VillageConfig`] so they can be tweaked in
//! one place if the game layout changes. The flow mirrors the original
//! VillageReport: ensure main screen, dismiss the Hero Journey popup, read
//! builder count, then read gold/elixir/dark-elixir/gems.

use std::path::Path;
use std::time::Duration;
use xbemod_common::Result;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ImageBuf, ScreenCapture, SymbolOcr};
use image::Rgba;

use crate::screen::{wait_main_screen, PixelPoint, CoCScreenConfig};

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
            hero_journey: Some((
                PixelPoint { x: 830, y: 537, color: Rgba([0x6E, 0x5D, 0x55, 255]) },
                (830, 537),
            )),
            font_resources: "coc-ms".to_string(),
            font_builders: "coc-Builders".to_string(),
            invert: true,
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
    let cropped = crop(img, r, invert);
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

fn draw_rect(img: &mut Image, x: i32, y: i32, w: u32, h: u32, color: Rgba<u8>) {
    let (iw, ih) = img.dimensions();
    for dx in 0..w {
        for yy in [y, y + h as i32 - 1] {
            if yy >= 0 && (yy as u32) < ih {
                let xx = x + dx as i32;
                if xx >= 0 && (xx as u32) < iw {
                    img.put_pixel(xx as u32, yy as u32, color);
                }
            }
        }
    }
    for dy in 0..h {
        for xx in [x, x + w as i32 - 1] {
            if xx >= 0 && (xx as u32) < iw {
                let yy = y + dy as i32;
                if yy >= 0 && (yy as u32) < ih {
                    img.put_pixel(xx as u32, yy as u32, color);
                }
            }
        }
    }
}

fn read_builders(ocr: &SymbolOcr, img: &Image, r: Region, font: &str, invert: bool) -> (u32, u32) {
    let cropped = crop(img, r, invert);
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
            if let Some(pos) = raw.find('#') {
                let a: u32 = digits(&raw[..pos]).parse().unwrap_or(0);
                let b: u32 = digits(&raw[pos + 1..]).parse().unwrap_or(0);
                (a, b)
            } else {
                (0, 0)
            }
        }
        Err(e) => {
            tracing::warn!("ocr[{:?} {}] error: {}", r, font, e);
            (0, 0)
        }
    }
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
            tokio::time::sleep(Duration::from_millis(1500)).await;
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

    let mut gold_boxes: Vec<(char, i32, u32)> = Vec::new();
    let gold = if want("gold") {
        let (v, b) = read_number_chars(ocr, &img, cfg.gold, &cfg.font_resources, cfg.invert);
        gold_boxes = b;
        v
    } else {
        0
    };

    // Overlay recognized char boxes on the original (non-inverted) gold crop.
    if want("gold") {
        let mut ov = crop(&img, cfg.gold, false);
        let h = ov.height();
        for (_ch, x, w) in &gold_boxes {
            draw_rect(&mut ov, *x, 0, *w, h, Rgba([255, 0, 0, 255]));
        }
        let _ = ov.save(dbg.join("gold_overlay.png"));
    }

    let elixir = if want("elixir") { read_number(ocr, &img, cfg.elixir, &cfg.font_resources, cfg.invert) } else { 0 };
    let (dark, gems) = if has_dark {
        (
            if want("dark") { read_number(ocr, &img, cfg.dark, &cfg.font_resources, cfg.invert) } else { 0 },
            if want("gems") { read_number(ocr, &img, cfg.gems_with_dark, &cfg.font_resources, cfg.invert) } else { 0 },
        )
    } else {
        (
            0,
            if want("gems") { read_number(ocr, &img, cfg.gems_no_dark, &cfg.font_resources, cfg.invert) } else { 0 },
        )
    };
    let (free_builders, total_builders) = if want("builders") {
        read_builders(ocr, &img, cfg.builders, &cfg.font_builders, cfg.invert)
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
        "Village report: [G]{} [E]{} [D]{} [GEM]{} builders {}/{}",
        report.gold,
        report.elixir,
        report.dark,
        report.gems,
        report.free_builders,
        report.total_builders
    );

    Ok(report)
}