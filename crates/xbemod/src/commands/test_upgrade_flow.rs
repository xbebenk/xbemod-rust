//! `test-upgrade-flow` subcommand: full auto-upgrade flow test.

use std::path::PathBuf;
use crate::setup::{setup_bot, load_ocr_fonts, OcrFonts};
use xbemod_vision::SymbolOcr;
use xbemod_core::auto_upgrade::{
    assets::AutoUpgradeAssets,
    models::AutoUpgradeConfig,
    roi::AutoUpgradeRoiConfig,
};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_core::{wait_main_screen, minitouch_swipe};
use xbemod_core::auto_upgrade::run_auto_upgrade;
use xbemod_core::bot::RunState;

/// Test builder upgrade flow: open builder menu -> search upgrade -> click upgrade -> stop.
pub async fn test_upgrade_flow_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    // Ensure bot is in Running state (runner.rs checks is_bot_running)
    if let Ok(mut state) = bot.control.lock() {
        *state = RunState::Running;
    }

    // Enable auto-upgrade config & set TH level (>= 9 for Apprentice to run)
    bot.auto_upgrade_config.enabled = true;
    bot.auto_upgrade_config.town_hall_level = 14; // adjust for your test account
    // bot.auto_upgrade_config.test_mode = true; // uncomment to test clicks without real upgrade

    // Wait for main screen
    wait_main_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(180),
    )
    .await?;

    // Load OCR fonts
    {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        let fonts = crate::setup::OcrFonts::default();
        ocr.load_font("coc-ms", &fonts.coc_ms)?;
        ocr.load_font("coc-Builders", &fonts.coc_builders)?;
        ocr.load_font("coc-upgrademenu-name", &fonts.coc_upgrademenu_name)?;
        ocr.load_font("coc-upgrademenu-cost", &fonts.coc_upgrademenu_cost)?;
    }

    // Load auto-upgrade assets
    bot.auto_upgrade_assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));

    // Run the actual auto-upgrade entry from runner.rs
    run_auto_upgrade(&mut bot).await?;

    Ok(())
}