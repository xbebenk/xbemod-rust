//! `test-upgrades` subcommand: read builder upgrade menu and print candidates.

use crate::setup::{setup_bot, load_ocr_fonts};
use xbemod_core::auto_upgrade::{
    assets::AutoUpgradeAssets,
    models::AutoUpgradeConfig,
    roi::AutoUpgradeRoiConfig,
};
use anyhow::Result;
use std::path::{Path, PathBuf};
use xbemod_core::auto_upgrade::models::UpgradeSession;
use xbemod_core::auto_upgrade::vision::find_upgrade_rows;
use xbemod_vision::Image;

/// Read the builder upgrade menu using corner icon as Y anchor.
pub async fn test_upgrades_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    // Load auto-upgrade assets & ROI config
    let assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));
    let roi = AutoUpgradeRoiConfig::default();

    // OCR engine for upgrade names
    let mut ocr = load_ocr_fonts()?;

    // Screenshot once
    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    let mut screen = bot.capture.capture(None).await?;

    // Run find_upgrade_rows
    let mut session = UpgradeSession::default();
    let config = AutoUpgradeConfig::default();
    let (candidates, _) = find_upgrade_rows(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &assets,
        &roi,
        &mut ocr,
        &mut session,
        &config,
        0, 0, 0, // gold, elixir, dark (dummy for scoring)
    )
    .await?;

    // Print results
    for c in &candidates {
        println!(
            "[baris] {} | {:?} | {} | {:?} | {:?}",
            c.name, c.resource, c.cost, c.score, c.category
        );
    }

    // Debug image with colored boxes
    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    for c in &candidates {
        // Draw name crop (blue)
        let crop_y = (c.anchor_y + 8).max(0) as u32;
        let (ncx, _ncy, ncw, nch) = AutoUpgradeRoiConfig::default().name_crop;
        draw_rect(
            &mut screen,
            ncx,
            crop_y as i32,
            ncw,
            nch,
            (0, 0, 255),
        );

        // Draw cost crop (yellow)
        let cost_y = c.anchor_y + 30;
        draw_rect(
            &mut screen,
            925,
            cost_y,
            118,
            22,
            (255, 255, 0),
        );

        // Draw resource icon crop (magenta)
        let icon_y = c.anchor_y + 27;
        draw_rect(
            &mut screen,
            1040,
            icon_y,
            30,
            29,
            (255, 0, 255),
        );
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("test_upgrades_cmd: gagal simpan {}: {}", out.display(), e);
    } else {
        tracing::info!("test_upgrades_cmd: debug disimpan ke {}", out.display());
    }

    Ok(())
}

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