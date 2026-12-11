//! `test-donate` subcommand: one-shot Clan Chat Request & Donate test.

use crate::setup::setup_bot;
use anyhow::{anyhow, Result};
use clap::Args;
use std::path::PathBuf;
use std::time::Duration;
use xbemod_core::donate::{
    check_chat_badge, close_clan_chat, open_clan_chat, run_donate_cc_in_open_chat,
    run_request_cc_in_open_chat,
};
use xbemod_core::{detect_screen, wait_main_screen, RunState, ScreenStep};
use xbemod_vision::ColorAnalyzer;

#[derive(Args)]
pub struct TestDonateArgs {
    /// Only check the unread red badge on MainScreen without opening chat.
    #[arg(long)]
    pub badge_only: bool,
    /// Skip CC Request step (test Donate only).
    #[arg(long)]
    pub no_request: bool,
    /// Skip CC Donate step (test Request only).
    #[arg(long)]
    pub no_donate: bool,
    /// Skip Donate if `chat_new_badge` is calibrated and currently false.
    #[arg(long)]
    pub respect_badge: bool,
}

pub async fn test_donate_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    args: TestDonateArgs,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;
    if let Ok(mut state) = bot.control.lock() {
        *state = RunState::Running;
    }

    println!(
        "\n== Test Donate (profile=\"{}\") ==",
        bot.profile.name
    );
    println!(
        "Config: request_enabled={} donate_enabled={} troops={:?} spells={:?} sieges={:?}",
        bot.config.donate.request_enabled,
        bot.config.donate.donate_enabled,
        bot.config.donate.donate_troops,
        bot.config.donate.donate_spells,
        bot.config.donate.donate_sieges,
    );

    if !bot.screenshot_path.as_os_str().is_empty() {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    }
    let mut screen = bot.capture.capture(None).await?;
    let analyzer = ColorAnalyzer::new();
    let mut step = detect_screen(&analyzer, &screen, &bot.screen_cfg);

    if step != ScreenStep::MainScreen && step != ScreenStep::ChatDrawer {
        println!("Current screen={:?}, waiting up to 30s for MainScreen...", step);
        wait_main_screen(
            &*bot.emulator,
            &mut *bot.capture,
            &bot.screenshot_path,
            &bot.screen_cfg,
            Duration::from_secs(30),
        )
        .await?;
        if !bot.screenshot_path.as_os_str().is_empty() {
            bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        }
        screen = bot.capture.capture(None).await?;
        step = detect_screen(&analyzer, &screen, &bot.screen_cfg);
    }

    if step == ScreenStep::MainScreen {
        let badge = check_chat_badge(&screen, &bot.screen_cfg);
        println!("MainScreen chat_new_badge: {:?}", badge);
        if args.badge_only {
            return Ok(());
        }
        if args.respect_badge && badge == Some(false) && args.no_request {
            println!("No red badge detected (--respect-badge), skipping.");
            return Ok(());
        }
    } else if args.badge_only {
        println!("Not on MainScreen (current={:?}); cannot check badge.", step);
        return Ok(());
    }

    if !open_clan_chat(&mut bot).await? {
        return Err(anyhow!("Failed to open Clan Chat drawer"));
    }

    if !args.no_request {
        let sent = run_request_cc_in_open_chat(&mut bot).await?;
        println!("Request CC sent: {}", sent);
    }

    let do_donate = !args.no_donate
        && !(args.respect_badge
            && step == ScreenStep::MainScreen
            && check_chat_badge(&screen, &bot.screen_cfg) == Some(false));
    if do_donate {
        let served = run_donate_cc_in_open_chat(&mut bot).await?;
        println!("Donate CC requests served: {}", served);
    } else if !args.no_donate {
        println!("Donate skipped (--respect-badge & badge=false).");
    }

    close_clan_chat(&mut bot).await?;
    println!("Finished test-donate (returned to MainScreen).");
    Ok(())
}