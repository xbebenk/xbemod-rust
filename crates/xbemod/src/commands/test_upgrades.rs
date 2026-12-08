//! `test-upgrades` subcommand: read builder upgrade menu and print candidates.

use crate::setup::setup_bot;
use anyhow::Result;
use image::imageops;
use std::path::{Path, PathBuf};
use xbemod_core::auto_upgrade::models::{ResourceType, UpgradeSession};
use xbemod_core::auto_upgrade::vision::find_upgrade_rows;
use xbemod_core::helpers::pixels::draw_rect;

/// Read the builder upgrade menu using corner icon as Y anchor.
pub async fn test_upgrades_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    let mut session = UpgradeSession::default();
    let (candidates, _) = {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        // Pakai u64::MAX agar kandidat tidak tersaring Disabled karena resource dianggap 0
        find_upgrade_rows(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            &mut ocr,
            &mut session,
            &bot.auto_upgrade_config,
            u64::MAX,
            u64::MAX,
            0,
        )
        .await?
    };

    println!("Ditemukan {} kandidat:", candidates.len());
    for c in &candidates {
        println!(
            "[baris] {} | {:?} | {} | {:?} | {:?}",
            c.name, c.resource, c.cost, c.score, c.category
        );
    }

    // Ambil screenshot setelah find_upgrade_rows (tanpa take_screenshot ulang)
    let mut screen = bot.capture.capture(None).await?;

    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    std::fs::create_dir_all(&dbg_dir)?;

    let (ncx, _ncy, ncw, nch) = bot.auto_upgrade_roi.name_crop;
    let (sw, sh) = (screen.width() as i32, screen.height() as i32);

    for (idx, c) in candidates.iter().enumerate() {
        // 1. Name crop (samakan offset Y dengan NAME_CROP_OFFSET_Y di vision.rs)
        let crop_y = c.anchor_y + 8;
        if ncx >= 0
            && crop_y >= 0
            && ncx + ncw as i32 <= sw
            && crop_y + nch as i32 <= sh
        {
            let name_crop =
                imageops::crop_imm(&screen, ncx as u32, crop_y as u32, ncw, nch).to_image();
            if let Err(e) = name_crop.save(dbg_dir.join(format!("cand_{:02}_y{}_name.png", idx, c.anchor_y))) {
                tracing::warn!("Gagal simpan name crop row {}: {}", idx, e);
            }
        }
        draw_rect(&mut screen, ncx, crop_y, ncw, nch, (0, 120, 255, 255), 2); // Biru: name

        // 2. Cost crop (ambil dari auto_upgrade_roi.resource_cost sesuai tipe resource)
        let cost_roi = match c.resource {
            ResourceType::Gold => Some(bot.auto_upgrade_roi.resource_cost.gold_cost),
            ResourceType::Elixir => Some(bot.auto_upgrade_roi.resource_cost.elixir_cost),
            ResourceType::DarkElixir => Some(bot.auto_upgrade_roi.resource_cost.dark_cost),
            _ => None,
        };
        if let Some((ccx, ccy, ccw, cch)) = cost_roi {
            let cost_y = c.anchor_y + ccy;
            draw_rect(&mut screen, ccx, cost_y, ccw, cch, (0, 220, 0, 255), 2); // Hijau: cost
        }

        // 3. Icon region (sesuai read_resource_cost di vision.rs: x=1040..1070, y=+27..+56)
        let icon_y = c.anchor_y + 27;
        draw_rect(&mut screen, 1040, icon_y, 30, 29, (255, 60, 60, 255), 2); // Merah: icon
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("test_upgrades_cmd: gagal simpan {}: {}", out.display(), e);
    } else {
        tracing::info!("test_upgrades_cmd: debug disimpan ke {}", out.display());
    }

    Ok(())
}
