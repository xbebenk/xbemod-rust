//! Village management: collect, upgrade, CC, obstacles, shield.

use crate::bot::Bot;
use self::scenery::is_inside_diamond;
use self::size::get_village_size;
use anyhow::Result;
use std::path::Path;
use xbemod_vision::{Template, TemplateMatcher};
pub mod report;
pub mod size;
pub mod objects;
pub mod scenery;
pub mod view;

/// Zoom out the village view using a minitouch pinch-in script.
///
/// Generates a script file, pushes it to the device, and runs minitouch with
/// `-i -f`. Coordinates are scaled to the minitouch device resolution
/// (typically 760x1080 on MuMu).
pub async fn zoomout(bot: &mut Bot) -> Result<()> {
    // Device resolution for minitouch (MuMu Xiaomi Input: 760x1080).
    let (mw, mh) = (760u32, 1080u32);
    let sx = mw as f32 / 1080.0;
    let sy = mh as f32 / 720.0;
    let p = |x: i32, y: i32| -> (i32, i32) {
        (
            ((x as f32 * sx) as i32).clamp(0, mw as i32 - 1),
            ((y as f32 * sy) as i32).clamp(0, mh as i32 - 1),
        )
    };

    let (x1, y1) = p(516, 460);
    let (x2, y2) = p(206, 460);
    let (mx1, my1) = p(486, 460);
    let (mx2, my2) = p(226, 460);
    let (mx1b, my1b) = p(456, 460);
    let (mx2b, my2b) = p(266, 460);
    let (mx1c, my1c) = p(426, 460);
    let (mx2c, my2c) = p(296, 460);
    let (mx1d, my1d) = p(396, 460);
    let (mx2d, my2d) = p(326, 460);
    let (mx1e, my1e) = p(366, 460);
    let (mx2e, my2e) = p(326, 460);

    let script = format!(
        "r\nd 1 {} {} 200\nd 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nw 200\n\
         m 1 {} {} 200\nm 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nw 200\n\
         m 1 {} {} 200\nm 0 {} {} 200\nc\nw 200\n\
         m 0 {} {} 200\nm 1 {} {} 200\nc\nu 1\nu 0\nc",
        x1, y1, x2, y2,
        mx1, my1, mx2, my2,
        mx1b, my1b, mx2b, my2b,
        mx1c, my1c, mx2c, my2c,
        mx1d, my1d, mx2d, my2d,
        mx1e, my1e, mx2e, my2e,
    );

    // Write script to local temp file.
    let local_script = std::env::temp_dir().join("ZoomOut.minitouch");
    std::fs::write(&local_script, &script)?;
    tracing::info!("zoomout: script ({}) written to {}", script.lines().count(), local_script.display());
    tracing::debug!("zoomout script:\n{}", script);

    // Push minitouch binary (once) and run the script.
    xbemod_emulator::push_binary(&bot.adb_path, &bot.serial, &bot.minitouch_path).await?;
    xbemod_emulator::run_script(&bot.adb_path, &bot.serial, &local_script, "ZoomOut.minitouch").await?;

    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    Ok(())
}

/// Collect resources from the village.
///
/// Determine the village diamond via `get_village_size`, then for each resource
/// type (gold/elixir/dark) find all template matches, keep only those inside the
/// diamond, and tap the highest-confidence one (one per type, no double click).
pub async fn collect_resources(bot: &mut Bot) -> Result<()> {
    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let screen = bot.capture.capture(None).await?;

    // Pakai diamond cache hasil converge_view jika sudah ada; hitung hanya jika belum ada.
    let diamond = match bot.village_diamond {
        Some(d) => d,
        None => {
            let vs = get_village_size(&screen);
            match vs.diamond {
                Some(d) => {
                    bot.village_diamond = Some(d);
                    d
                }
                None => {
                    tracing::warn!("collect: diamond tidak diketahui, batalkan collect");
                    return Ok(());
                }
            }
        }
    };

    let (left, right, top, bottom) = diamond;
    let rx0 = left.max(0);
    let ry0 = top.max(0);
    let rx1 = right.min(screen.width() as i32);
    let ry1 = bottom.min(screen.height() as i32);
    if rx1 <= rx0 || ry1 <= ry0 {
        tracing::warn!("collect: batas diamond tidak valid {:?}", diamond);
        return Ok(());
    }
    let roi_img = image::imageops::crop_imm(
        &screen,
        rx0 as u32,
        ry0 as u32,
        (rx1 - rx0) as u32,
        (ry1 - ry0) as u32,
    )
    .to_image();

    let dir = Path::new("assets").join("templates").join("collect");
    let types = [
        ("gold", "gold.png"),
        ("elixir", "elixir.png"),
        ("dark", "dark.png"),
    ];
    let matcher = TemplateMatcher {
        min_confidence: 0.80,
        scales: vec![1.0],
        ..Default::default()
    };

    let mut targets: Vec<(String, i32, i32, f32)> = Vec::new();
    for (name, file) in types {
        let path = dir.join(file);
        if !path.exists() {
            tracing::warn!("collect: template {} tidak ada", path.display());
            continue;
        }
        let tmpl = match Template::load(&path) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("collect: gagal load {}: {}", path.display(), e);
                continue;
            }
        };

        let pick = matcher
            .find_all(&roi_img, &tmpl)
            .into_iter()
            .map(|m| {
                let (cx, cy) = m.center();
                (cx + rx0, cy + ry0, m.confidence)
            })
            .filter(|&(cx, cy, _)| is_inside_diamond(cx, cy, diamond))
            .max_by(|a, b| a.2.total_cmp(&b.2));

        if let Some((cx, cy, conf)) = pick {
            tracing::info!(
                "collect: pilih {} di ({},{}) conf={:.2}",
                name,
                cx,
                cy,
                conf
            );
            targets.push((name.to_string(), cx, cy, conf));
        } else {
            tracing::info!("collect: {} tidak ada match dalam diamond", name);
        }
    }

    for (name, x, y, conf) in &targets {
        tracing::info!("collect: tap {} di ({},{}) conf={:.2}", name, x, y, conf);
        bot.emulator.tap(*x, *y).await?;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    tracing::info!("collect: selesai, {} target diklik", targets.len());
    Ok(())
}

/// Upgrade buildings following the priority list.
pub async fn upgrade_buildings(bot: &mut Bot) -> Result<()> {
    let _screen = bot.capture.capture(None).await?;
    let config = bot.config.upgrade.priority.clone();
    for building_name in &config {
        tracing::debug!("Checking for building: {}", building_name);
    }
    Ok(())
}

/// Upgrade heroes.
pub async fn upgrade_heroes(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for hero upgrade");
    Ok(())
}

/// Upgrade walls.
pub async fn upgrade_walls(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for wall upgrade");
    Ok(())
}

/// Upgrade laboratory.
pub async fn upgrade_lab(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for lab upgrade");
    Ok(())
}

/// Upgrade pet house.
pub async fn upgrade_pet_house(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Checking for pet house upgrade");
    Ok(())
}

/// Request clan castle troops.
pub async fn request_cc(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Requesting clan castle troops");
    Ok(())
}

/// Donate troops to clan castle.
pub async fn donate_cc(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Donating to clan castle");
    Ok(())
}

/// Manage obstacles (remove trees/rocks).
pub async fn clear_obstacles(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Clearing obstacles");
    Ok(())
}

/// Manage shield state.
pub async fn manage_shield(_bot: &mut Bot) -> Result<()> {
    tracing::debug!("Managing shield");
    Ok(())
}

/// Switch to a different account/profile.
pub async fn switch_account(_bot: &mut Bot, profile: &str) -> Result<()> {
    tracing::info!("Switching to profile: {}", profile);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_module_present() {
        assert!(true);
    }
}