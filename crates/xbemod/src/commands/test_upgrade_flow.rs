//! `test-upgrade-flow` subcommand: full auto-upgrade flow test.

use crate::setup::setup_bot;
use anyhow::Result;
use std::path::PathBuf;
use std::time::Duration;
use xbemod_core::auto_upgrade::runner::run_auto_upgrade;
use xbemod_core::{wait_main_screen, RunState};

/// Test builder upgrade flow: open builder menu -> search upgrade -> click upgrade -> stop.
pub async fn test_upgrade_flow_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    if let Ok(mut state) = bot.control.lock() {
        *state = RunState::Running;
    }

    bot.auto_upgrade_config.enabled = true;
    bot.auto_upgrade_config.town_hall_level = 14;

    wait_main_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(180),
    )
    .await?;

    run_auto_upgrade(&mut bot).await?;

    Ok(())
}