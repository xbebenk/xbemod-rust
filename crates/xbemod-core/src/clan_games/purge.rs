//! Clan Games challenge purge (Start -> wait up to 8s for Trash -> ConfirmAttackWindow OK).

use std::path::Path;

use anyhow::Result;

use crate::bot::Bot;
use crate::clan_games::board::{find_start_btn, is_cooldown_popup_open};
use crate::clan_games::roi::{ClanGamesRoiConfig, CG_UI_TEMPLATES_DIR};
use crate::helpers::click::{tap, wait_ms};
use crate::helpers::image_search::rect_bounds;
use crate::helpers::pixels::grab_screen;
use crate::screen::{detect_screen, ScreenStep};

/// Result of attempting to purge one challenge tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurgeOutcome {
    Purged,
    Cooldown,
    Failed,
}

/// Start and immediately trash the challenge tile at `(x, y)`.
///
/// Safety:
/// - Waits up to 8s for `trash_btn.png` after clicking `Start`.
/// - Confirms via the shared `ConfirmAttackWindow` green OK button `(660, 495)`.
/// - Never clicks the gem button on the `Challenge Cooldown` popup.
pub async fn purge_tile(
    bot: &mut Bot,
    x: i32,
    y: i32,
    roi: &ClanGamesRoiConfig,
) -> Result<PurgeOutcome> {
    let trash_path = Path::new(CG_UI_TEMPLATES_DIR).join("trash_btn.png");
    if !xbemod_vision::assets::exists(&trash_path) {
        tracing::warn!("Clan Games purge: missing {}", trash_path.display());
        return Ok(PurgeOutcome::Failed);
    }
    let trash_tmpl = xbemod_vision::Template::load(&trash_path)?;
    let trash_matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.75,
        ..Default::default()
    };
    let start_bounds = rect_bounds(roi.start_btn_rect);

    tap(&*bot.emulator, x, y).await?;
    wait_ms(900).await;

    let pop = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let Some(sm) = find_start_btn(&pop, roi) else {
        tracing::warn!("Clan Games purge: start_btn not found for ({},{})", x, y);
        return Ok(PurgeOutcome::Failed);
    };
    let (sx, sy) = sm.center();
    tap(&*bot.emulator, sx, sy).await?;

    // Poll up to 8s for the red Trash button (server animation can take ~5s).
    let mut trash_hit = None;
    for _ in 0..16 {
        wait_ms(500).await;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if let Some(tm) = trash_matcher.find_best_region(&s, &trash_tmpl, start_bounds) {
            trash_hit = Some(tm);
            break;
        }
    }
    let Some(tm) = trash_hit else {
        tracing::warn!("Clan Games purge: trash_btn did not appear within 8s");
        return Ok(PurgeOutcome::Failed);
    };
    let (tx, ty) = tm.center();
    tap(&*bot.emulator, tx, ty).await?;

    // Confirm via the shared ConfirmAttackWindow green OK button (660, 495).
    let analyzer = xbemod_vision::ColorAnalyzer::new();
    let mut confirmed = false;
    for _ in 0..9 {
        wait_ms(350).await;
        let s = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        if detect_screen(&analyzer, &s, &bot.screen_cfg) == ScreenStep::ConfirmAttackWindow {
            let (ox, oy) = roi.confirm_ok_btn;
            tap(&*bot.emulator, ox, oy).await?;
            confirmed = true;
            break;
        }
    }
    if !confirmed {
        tracing::warn!("Clan Games purge: ConfirmAttackWindow did not appear");
        return Ok(PurgeOutcome::Failed);
    }

    wait_ms(800).await;
    let after = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if is_cooldown_popup_open(&after, roi) {
        tracing::info!("Clan Games purge: challenge trashed -> cooldown popup active");
        return Ok(PurgeOutcome::Cooldown);
    }
    tracing::info!("Clan Games purge: challenge trashed");
    Ok(PurgeOutcome::Purged)
}