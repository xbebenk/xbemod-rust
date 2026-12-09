//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

use crate::auto_upgrade::runner::run_auto_upgrade;
use crate::screen::{wait_main_screen, CoCScreenConfig};
use crate::state::BotState;
use crate::village::collect_resources;
use crate::village::report::{run_village_report, VillageConfig};
use crate::village::view::converge_view;
use anyhow::Result;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xbemod_common::{BotConfig, Profile};
use xbemod_emulator::app::{get_pid, is_foreground, launch_app};
use xbemod_emulator::{
    build_control, detect_settings, launch_mumu, EmulatorControl, EmulatorState, MuMuPaths,
    TouchBackend,
};
use xbemod_vision::{ScreenCapture, SymbolOcr, TemplateMatcher};

use std::collections::HashMap;

#[derive(Default, Clone, Copy)]
struct AccountTimers {
    last_collect: Option<Instant>,
    last_upgrade_check: Option<Instant>,
}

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
    /// Optional MuMu paths for emulator-level health check & recovery.
    pub mumu_paths: Option<MuMuPaths>,
    /// Optional MuMu instance index for emulator-level health check & recovery.
    pub instance_index: Option<u32>,
    /// Whether the village view should be zoomed-out/centered before acting.
    pub needs_converge: bool,
    /// Cooldown trackers for periodic village tasks.
    pub last_collect: Option<Instant>,
    pub last_upgrade_check: Option<Instant>,
    pub cycle_interval: Duration,
    pub collect_interval: Duration,
    pub upgrade_interval: Duration,
    /// Cached village diamond (left, right, top, bottom) dari scenery hasil converge_view.
    pub village_diamond: Option<(i32, i32, i32, i32)>,
    pub switch_accounts: Vec<u32>, // misal: vec![1, 2, 3, 4], kosong = nonaktif
    account_cursor: usize,
    account_timers: HashMap<u32, AccountTimers>,
    just_switched_account: bool,
}

impl Bot {
    #[inline]
    fn run_state(&self) -> RunState {
        self.control
            .lock()
            .map(|g| *g)
            .unwrap_or(RunState::Stopped)
    }

    /// Jika bot sedang Paused/Stopped, kembalikan `Some(should_continue)`
    /// untuk keluar lebih awal dari `main_loop_iteration`.
    #[inline]
    fn check_abort(&self) -> Option<bool> {
        match self.run_state() {
            RunState::Running => None,
            RunState::Paused => Some(true),
            RunState::Stopped => Some(false),
        }
    }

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
            mumu_paths: None,
            instance_index: None,
            needs_converge: true,
            last_collect: None,
            last_upgrade_check: None,
            cycle_interval: Duration::from_secs(30),
            collect_interval: Duration::from_secs(600),
            upgrade_interval: Duration::from_secs(300),
            village_diamond: None,
            switch_accounts: Vec::new(),
            account_cursor: 0,
            account_timers: HashMap::new(),
            just_switched_account: false,
        }
    }

    /// Ensure emulator and game are both running, focused, and on a usable screen.
    pub async fn ensure_ready(&mut self) -> Result<()> {
        if let (Some(paths), Some(index)) = (self.mumu_paths.clone(), self.instance_index) {
            let emu_running = match detect_settings(&paths, index).await {
                Ok(s) => s.state == EmulatorState::Running,
                Err(_) => false,
            };
            if !emu_running {
                self.recover_emulator(&paths, index).await?;
            }
        }

        if let Err(e) = self.ensure_game_alive().await {
            if let (Some(paths), Some(index)) = (self.mumu_paths.clone(), self.instance_index) {
                tracing::warn!("ensure_game_alive gagal ({}), mencoba recover emulator...", e);
                self.recover_emulator(&paths, index).await?;
                self.ensure_game_alive().await?;
            } else {
                return Err(e);
            }
        }

        Ok(())
    }

    /// Relaunch MuMu instance and rebuild the emulator controller.
    async fn recover_emulator(&mut self, paths: &MuMuPaths, index: u32) -> Result<()> {
        tracing::warn!(
            "Emulator instance {} tidak aktif; mencoba launch ulang...",
            index
        );
        let info = launch_mumu(paths, index, self.config.general.auto_launch).await?;
        self.serial = info.serial.clone();

        let touch_backend = match self.config.general.input_mode {
            xbemod_common::InputMode::Minitouch => TouchBackend::Minitouch,
            xbemod_common::InputMode::LegacyAdb => TouchBackend::LegacyAdb,
        };
        let minitouch = if self.minitouch_path.as_os_str().is_empty() {
            "tools/minitouch/minitouch".to_string()
        } else {
            self.minitouch_path.to_string_lossy().into_owned()
        };
        self.emulator = Box::new(
            build_control(paths, &info).with_touch_backend(touch_backend, &minitouch),
        );
        self.needs_converge = true;
        self.village_diamond = None;
        Ok(())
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
        self.needs_converge = true;
        self.village_diamond = None;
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
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                RunState::Running => {}
            }

            match self.main_loop_iteration().await {
                Ok(should_continue) => {
                    if !should_continue {
                        break;
                    }
                    if self.just_switched_account && self.account_cursor != 0 {
                        // Baru pindah akun & masih ada akun lain di putaran ini: lanjut cepat
                        self.just_switched_account = false;
                        self.sleep_responsive(Duration::from_secs(2)).await;
                    } else {
                        self.just_switched_account = false;
                        self.sleep_responsive(self.cycle_interval).await;
                    }
                }
                Err(e) => {
                    tracing::error!("Error in main loop iteration: {e:#}");
                    self.just_switched_account = false;
                    self.sleep_responsive(Duration::from_secs(5)).await;
                }
            }
        }

        self.state = BotState::Stopped;
        tracing::info!("Bot stopped for profile {}", self.profile.name);
        Ok(())
    }

    async fn sleep_responsive(&self, total: Duration) {
        let step = Duration::from_millis(500);
        let deadline = Instant::now() + total;
        while Instant::now() < deadline {
            if !matches!(*self.control.lock().unwrap(), RunState::Running) {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            tokio::time::sleep(remaining.min(step)).await;
        }
    }

    /// Single iteration of the main loop.
    async fn main_loop_iteration(&mut self) -> Result<bool> {
        // 1. Pastikan emulator & CoC aktif
        self.ensure_ready().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        anyhow::ensure!(
            !self.screenshot_path.as_os_str().is_empty(),
            "screenshot_path belum diset pada Bot"
        );

        // 2. Pastikan berada di main screen (menutup popup jika ada)
        wait_main_screen(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
            &self.screen_cfg,
            Duration::from_secs(120),
        )
        .await?;
        self.state = BotState::OnMainScreen;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 3. Zoom-out & center kamera saat baru start atau habis restart game
        if self.needs_converge {
            tracing::info!("Menyesuaikan kamera desa (zoomout & center)...");
            let res = converge_view(self, 6, 25, 0.9, 1.2, false).await?;
            tracing::info!(
                "converge_view: success={} zoom={:.3} centered={} reason={}",
                res.success,
                res.zoom,
                res.centered,
                res.reason
            );
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            if !res.scenery.is_empty() {
                if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&res.scenery)
                    .map(crate::village::scenery::resolve_ref_1080)
                {
                    self.village_diamond = Some(diamond);
                }
            }
            self.needs_converge = false;
        }

        // 4. Collect resources (berdasarkan cooldown)
        let should_collect = self
            .last_collect
            .map(|t| t.elapsed() >= self.collect_interval)
            .unwrap_or(true);
        if should_collect {
            collect_resources(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            self.last_collect = Some(Instant::now());
        }

        // 5. Village report & Auto-Upgrade (berdasarkan cooldown)
        let should_upgrade = self
            .last_upgrade_check
            .map(|t| t.elapsed() >= self.upgrade_interval)
            .unwrap_or(true);
        if should_upgrade {
            let report = {
                let ocr = self.auto_upgrade_ocr.borrow();
                run_village_report(
                    &*self.emulator,
                    &mut *self.capture,
                    &self.screenshot_path,
                    &ocr,
                    &VillageConfig::default(),
                    &self.screen_cfg,
                    None,
                    false,
                )
                .await?
            };
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }

            if self.auto_upgrade_config.enabled
                && report.ok
                && (report.free_builders > 0 || self.auto_upgrade_config.use_builder_potion)
            {
                run_auto_upgrade(self).await?;
            }
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            self.last_upgrade_check = Some(Instant::now());
        }

        // 6. Switch ke akun berikutnya (jika mode multi-account aktif)
        if self.switch_accounts.len() > 1 {
            let current_account = self.switch_accounts[self.account_cursor];
            let next_cursor = (self.account_cursor + 1) % self.switch_accounts.len();
            let next_account = self.switch_accounts[next_cursor];

            // Simpan timer akun saat ini
            self.account_timers.insert(
                current_account,
                AccountTimers {
                    last_collect: self.last_collect,
                    last_upgrade_check: self.last_upgrade_check,
                },
            );

            tracing::info!(
                "Rotasi akun: {} -> {}",
                current_account,
                next_account
            );
            crate::village::switch_account(self, next_account).await?;

            // Pindah cursor & muat timer akun tujuan
            self.account_cursor = next_cursor;
            let next_timers = self
                .account_timers
                .get(&next_account)
                .copied()
                .unwrap_or_default();
            self.last_collect = next_timers.last_collect;
            self.last_upgrade_check = next_timers.last_upgrade_check;

            // Wajib reset kamera & diamond untuk desa akun baru
            self.needs_converge = true;
            self.village_diamond = None;
            self.just_switched_account = true;

            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        self.last_action = Instant::now();
        Ok(true)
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
