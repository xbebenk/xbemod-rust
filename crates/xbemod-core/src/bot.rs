//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

use crate::auto_upgrade::models::{
    AutoUpgradeConfig, UpgradeSession,
};
use crate::auto_upgrade::assets::AutoUpgradeAssets;
use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::screen::{wait_main_screen, CoCScreenConfig};
use crate::state::BotState;
use anyhow::Result;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xbemod_common::{BotConfig, Profile};
use xbemod_emulator::app::{get_pid, is_foreground, launch_app};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ScreenCapture, SymbolOcr, TemplateMatcher};

/// Runtime control state shared with the CLI/GUI to drive the bot loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Bot is actively running its loop.
    Running,
    /// Bot is paused (skips actions, keeps the loop alive).
    Paused,
    /// Bot should stop and exit the loop.
    Stopped,
}

/// The main bot struct tying together profile, vision, emulator, and scheduler.
pub struct Bot {
    pub profile: Profile,
    pub config: BotConfig,
    pub emulator: Box<dyn EmulatorControl>,
    pub capture: Box<dyn ScreenCapture>,
    pub template_matcher: TemplateMatcher,
    pub state: BotState,
    pub last_action: Instant,
    /// Shared control state (Running / Paused / Stopped).
    pub control: Arc<Mutex<RunState>>,
    /// Path to adb executable (for game-liveness checks).
    pub adb_path: PathBuf,
    /// ADB serial of the running instance.
    pub serial: String,
    /// Android package name of the game.
    pub package: String,
    /// Path where screenshots are written before capture.
    pub screenshot_path: PathBuf,
    /// Screen-detection config (coords/colors/tolerance).
    pub screen_cfg: CoCScreenConfig,
    /// Local path to the minitouch binary to push to the device.
    pub minitouch_path: PathBuf,
    /// Auto-Upgrade OCR engine (RefCell for interior mutability).
    pub auto_upgrade_ocr: RefCell<SymbolOcr>,
    /// Auto-Upgrade ROI config.
    pub auto_upgrade_roi: crate::auto_upgrade::roi::AutoUpgradeRoiConfig,
    /// Auto-Upgrade loaded assets.
    pub auto_upgrade_assets: crate::auto_upgrade::assets::AutoUpgradeAssets,
    /// Auto-Upgrade config.
    pub auto_upgrade_config: crate::auto_upgrade::models::AutoUpgradeConfig,
    /// Auto-Upgrade session state (RefCell for interior mutability).
    pub auto_upgrade_session: RefCell<crate::auto_upgrade::models::UpgradeSession>,
}

impl Bot {
    /// Create a new Bot from a loaded profile.
    pub fn new(
        profile: Profile,
        emulator: Box<dyn EmulatorControl>,
        capture: Box<dyn ScreenCapture>,
    ) -> Self {
        let config = profile.config.clone();
        Self {
            profile,
            config,
            template_matcher: TemplateMatcher::default(),
            state: BotState::Idle,
            last_action: Instant::now(),
            emulator,
            capture,
            control: Arc::new(Mutex::new(RunState::Running)),
            adb_path: PathBuf::new(),
            serial: String::new(),
            package: String::new(),
            screenshot_path: PathBuf::new(),
            screen_cfg: CoCScreenConfig::default(),
            minitouch_path: PathBuf::new(),
            auto_upgrade_ocr: RefCell::new(SymbolOcr::new()),
            auto_upgrade_roi: crate::auto_upgrade::roi::AutoUpgradeRoiConfig::default(),
            auto_upgrade_assets: crate::auto_upgrade::assets::AutoUpgradeAssets::default(),
            auto_upgrade_config: crate::auto_upgrade::models::AutoUpgradeConfig::default(),
            auto_upgrade_session: RefCell::new(crate::auto_upgrade::models::UpgradeSession::default()),
        }
    }

    /// Ensure the game is running and in the foreground; recover if not.
    ///
    /// If the game died or lost focus, it is (re)launched and the bot waits
    /// for the main screen again before continuing.
    pub async fn ensure_game_alive(&mut self) -> Result<()> {
        if self.adb_path.as_os_str().is_empty() || self.serial.is_empty() || self.package.is_empty() {
            return Ok(());
        }
        let pid = get_pid(&self.adb_path, &self.serial, &self.package).await?;
        let foreground = match pid {
            Some(_) => is_foreground(&self.adb_path, &self.serial, &self.package).await?,
            None => false,
        };

        if pid.is_some() && foreground {
            return Ok(());
        }

        tracing::warn!(
            "Game not ready (pid={:?}, foreground={}); recovering...",
            pid,
            foreground
        );
        launch_app(&self.adb_path, &self.serial, &self.package).await?;

        let emu = &*self.emulator;
        let cap = &mut *self.capture;
        wait_main_screen(
            emu,
            cap,
            &self.screenshot_path,
            &self.screen_cfg,
            Duration::from_secs(120),
        )
        .await?;
        Ok(())
    }

    /// Enter the main bot loop. Runs until stopped.
    pub async fn run(&mut self) -> Result<()> {
        tracing::info!("Bot started for profile {}", self.profile.name);
        self.state = BotState::Running;

        loop {
            // Copy the state and drop the guard before doing any work, so the
            // CLI/GUI input thread can acquire the lock (e.g. while paused).
            let run_state = *self.control.lock().unwrap();
            match run_state {
                RunState::Stopped => break,
                RunState::Paused => {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    continue;
                }
                RunState::Running => {}
            }

            match self.main_loop_iteration().await {
                Ok(should_continue) => {
                    if !should_continue {
                        break;
                    }
                }
                Err(e) => {
                    tracing::error!("Main loop error: {}", e);
                    self.state = BotState::Error(e.to_string());
                    // Brief backoff before retrying
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            }
        }

        self.state = BotState::Stopped;
        tracing::info!("Bot stopped for profile {}", self.profile.name);
        Ok(())
    }

    /// Single iteration of the main loop.
    async fn main_loop_iteration(&mut self) -> Result<bool> {
        // Always verify the game is alive and focused before looking at the screen.
        self.ensure_game_alive().await?;

        // 1. Capture screen via emulator ADB and save to shared folder
        let shared_path = self
            .config
            .general
            .shared_folder_path
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from("C:\\Users\\xbe\\Documents\\MuMuSharedFolder"))
            .join("screenshot.png");
        self.emulator.take_screenshot(&shared_path).await?;

        // 2. Capture (read) the screen from shared folder
        let screen = self.capture.capture(None).await?;

        // 2. Detect current game state (main screen, village, attack, etc.)
        let state = self.detect_state(&screen).await?;

        // 3. Dispatch based on state
        match state {
            GameState::MainScreen => self.handle_main_screen(&screen).await?,
            GameState::Village => self.handle_village(&screen).await?,
            GameState::Attacking => self.handle_attack(&screen).await?,
            GameState::Searching => self.handle_search(&screen).await?,
            GameState::Unknown => {
                tracing::warn!("Unknown game state, waiting...");
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }

        Ok(true)
    }

    /// Detect the current game state from the screen.
    async fn detect_state(&self, _screen: &xbemod_vision::Image) -> Result<GameState> {
        // Placeholder: use template matching to detect UI elements
        Ok(GameState::Unknown)
    }

    async fn handle_main_screen(&mut self, _screen: &xbemod_vision::Image) -> Result<()> {
        tracing::debug!("On main screen");
        self.state = BotState::OnMainScreen;
        Ok(())
    }

    async fn handle_village(&mut self, _screen: &xbemod_vision::Image) -> Result<()> {
        tracing::debug!("In village");
        self.state = BotState::InVillage;
        Ok(())
    }

    async fn handle_attack(&mut self, _screen: &xbemod_vision::Image) -> Result<()> {
        tracing::debug!("Attacking");
        self.state = BotState::Attacking;
        Ok(())
    }

    async fn handle_search(&mut self, _screen: &xbemod_vision::Image) -> Result<()> {
        tracing::debug!("Searching for base");
        self.state = BotState::Searching;
        Ok(())
    }
}

/// Detected high-level game state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    MainScreen,
    Village,
    Attacking,
    Searching,
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamestate_default() {
        assert_eq!(GameState::Unknown, GameState::Unknown);
    }
}
