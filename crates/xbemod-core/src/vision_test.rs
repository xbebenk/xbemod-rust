//! Vision helpers for the GUI: read the builder upgrade menu via the clock anchor.

use std::path::Path;

use anyhow::Result;
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{Image, ScreenCapture, SymbolOcr, Template, TemplateMatcher};

/// One parsed upgrade row: clock Y position, OCR text, confidence.
#[derive(Debug, Clone, Default)]
pub struct UpgradeRow {
    pub y_clock: i32,
    pub text: String,
    pub confidence: f32,
}

/// Offset Y (relatif top-left corner tile) untuk crop nama upgrade.
const NAME_CROP_OFFSET_Y: i32 = 8;

/// Draw a rectangle outline on an RGBA image (2px thick).
fn draw_rect(img: &mut Image, x: i32, y: i32, w: u32, h: u32, color: (u8, u8, u8)) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 {
        return;
    }
    let mut px = *img.get_pixel(0, 0);
    px[0] = color.0;
    px[1] = color.1;
    px[2] = color.2;
    px[3] = 255;
    for t in 0..2 {
        for dx in 0..w {
            for yy in [y + t, y + h as i32 - 1 - t] {
                if yy >= 0 && (yy as u32) < ih {
                    let xx = x + dx as i32;
                    if xx >= 0 && (xx as u32) < iw {
                        img.put_pixel(xx as u32, yy as u32, px);
                    }
                }
            }
        }
        for dy in 0..h {
            for xx in [x + t, x + w as i32 - 1 - t] {
                if xx >= 0 && (xx as u32) < iw {
                    let yy = y + dy as i32;
                    if yy >= 0 && (yy as u32) < ih {
                        img.put_pixel(xx as u32, yy as u32, px);
                    }
                }
            }
        }
    }
}

/// Capture the screen, find all corner icons (Y anchors), OCR each row, and save a
/// debug image with green (corner) and blue (OCR crop) boxes.
pub async fn read_upgrade_menu(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    corner_path: &Path,
    font_dir: &Path,
    font_name: &str,
) -> Result<Vec<UpgradeRow>> {
    emulator.take_screenshot(screenshot_path).await?;
    let mut screen = capture.capture(None).await?;

    let corner = Template::load(corner_path)?.with_scales(vec![1.0]);
    let matcher = TemplateMatcher {
        min_confidence: 0.90,
        scales: vec![1.0],
        ..Default::default()
    };

    let (x0, y0, x1, y1) = (1030u32, 40u32, 1080u32, 630u32);
    let mut sub = image::imageops::crop_imm(&screen, x0, y0, x1 - x0, y1 - y0).to_image();
    let mut corners: Vec<xbemod_vision::Match> = Vec::new();

    // Cari semua kemunculan corner.png di sub-image dengan menghapus area yang sudah ketemu
    for _ in 0..15 {
        let found = matcher.find_all(&sub, &corner);
        let Some(mut m) = found.into_iter().next() else {
            break;
        };
        // Hapus (hitamkan) pita horizontal di sekitar match ini supaya iterasi berikutnya cari baris lain
        let clear_y0 = (m.y - 25).max(0) as u32;
        let clear_y1 = (m.y + m.h as i32 + 25).min(sub.height() as i32) as u32;
        for yy in clear_y0..clear_y1 {
            for xx in 0..sub.width() {
                sub.put_pixel(xx, yy, image::Rgba([0, 0, 0, 255]));
            }
        }
        m.x += x0 as i32;
        m.y += y0 as i32;
        corners.push(m);
    }
    corners.sort_by_key(|m| m.y);

    tracing::info!(
        "read_upgrade_menu: total corner terdeteksi = {}",
        corners.len()
    );

    let mut ocr = SymbolOcr::new();
    ocr.load_font(font_name, font_dir)?;

    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    let mut rows = Vec::with_capacity(corners.len());
    for (idx, m) in corners.iter().enumerate() {
        let (_cx, cy) = m.center();
        let crop_y = (m.y + NAME_CROP_OFFSET_Y).max(0);
        let crop = image::imageops::crop_imm(&screen, 730, crop_y as u32, 220, 26).to_image();
        let _ = crop.save(dbg_dir.join(format!("row_{}_crop.png", idx)));

        let res = ocr.recognize(&crop, font_name)?;
        tracing::info!(
            "[baris {}] m=({}, {}) corner_conf={:.3} crop_y={} -> text=\"{}\" (ocr_conf={:.2})",
            idx,
            m.x,
            m.y,
            m.confidence,
            crop_y,
            res.text,
            res.confidence
        );

        rows.push(UpgradeRow {
            y_clock: cy,
            text: res.text,
            confidence: res.confidence,
        });

        for offset in 0..2 {
            draw_rect(
                &mut screen,
                m.x - offset,
                m.y - offset,
                m.w as u32 + (offset as u32 * 2),
                m.h as u32 + (offset as u32 * 2),
                (0, 255, 0),
            );
            draw_rect(
                &mut screen,
                730 - offset,
                crop_y - offset,
                220 + (offset as u32 * 2),
                26 + (offset as u32 * 2),
                (0, 0, 255),
            );
        }
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("read_upgrade_menu: gagal simpan {}: {}", out.display(), e);
    } else {
        tracing::info!("read_upgrade_menu: debug disimpan ke {}", out.display());
    }

    Ok(rows)
}
