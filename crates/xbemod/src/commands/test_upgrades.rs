//! `test-upgrades` subcommand: read builder upgrade menu and print candidates.

use crate::setup::setup_bot;
use anyhow::Result;
use std::path::{Path, PathBuf};
use xbemod_core::auto_upgrade::models::UpgradeSession;
use xbemod_core::auto_upgrade::vision::find_upgrade_rows;
use xbemod_core::helpers::pixels::draw_rect;

/// Read the builder upgrade menu using corner icon as Y anchor.
pub async fn test_upgrades_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    let mut screen = bot.capture.capture(None).await?;

    let mut session = UpgradeSession::default();
    let (candidates, _) = {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        find_upgrade_rows(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.auto_upgrade_assets,
            &bot.auto_upgrade_roi,
            &mut ocr,
            &mut session,
            &bot.auto_upgrade_config,
            0, 0, 0,
        )
        .await?
    };

    for c in &candidates {
        println!(
            "[baris] {} | {:?} | {} | {:?} | {:?}",
            c.name, c.resource, c.cost, c.score, c.category
        );
    }

    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let (ncx, _ncy, ncw, nch) = bot.auto_upgrade_roi.name_crop;

    for c in &candidates {
        let crop_y = (c.anchor_y + 8).max(0);
        draw_rect(&mut screen, ncx, crop_y, ncw, nch, (0, 0, 255, 255), 2);

        let cost_y = c.anchor_y + 30;
        draw_rect(&mut screen, 925, cost_y, 118, 22, (0, 0, 255, 255), 2);

        let icon_y = c.anchor_y + 27;
        draw_rect(&mut screen, 1040, icon_y, 30, 29, (0, 0, 255, 255), 2);
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("test_upgrades_cmd: gagal simpan {}: {}", out.display(), e);
    } else {
        tracing::info!("test_upgrades_cmd: debug disimpan ke {}", out.display());
    }

    Ok(())
}