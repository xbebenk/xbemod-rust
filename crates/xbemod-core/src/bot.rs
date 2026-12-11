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
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ScreenCapture, SymbolOcr, TemplateMatcher};

use std::collections::HashMap;

#[derive(Default, Clone)]
struct AccountState {
    last_attack: Option<Instant>,
    last_collect: Option<Instant>,
    last_upgrade_check: Option<Instant>,
    last_request: Option<Instant>,
    last_donate: Option<Instant>,
    upgrade_session: crate::auto_upgrade::models::UpgradeSession,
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

/// Live runtime snapshot shared with the GUI (step status, active slot, throttled preview).
#[derive(Debug, Clone, Default)]
pub struct BotTelemetry {
    pub active_account: Option<u32>,
    pub account_index: usize,
    pub account_total: usize,
    pub adb_serial: String,
    pub step_label: String,
    /// Downscaled RGBA preview: (width, height, rgba_bytes).
    pub preview_rgba: Option<(u32, u32, Vec<u8>)>,
    pub preview_seq: u64,
    pub session_elapsed_secs: u64,
    pub attack_report: crate::attack::report::SessionLootReport,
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
    /// Live telemetry & throttled preview shared with GUI.
    pub telemetry: Arc<Mutex<BotTelemetry>>,
    last_preview: Option<Instant>,
    /// Android package name of the game.
    pub package: String,
    /// Path where screenshots are written before capture.
    pub screenshot_path: PathBuf,
    /// Screen-detection config (coords/colors/tolerance).
    pub screen_cfg: CoCScreenConfig,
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
    /// Attack & Search ROI config (1080x760).
    pub attack_roi: crate::attack::roi::AttackRoiConfig,
    /// Loaded attack bar unit templates.
    pub attack_assets: crate::attack::bar::AttackBarAssets,
    /// Clan chat Request & Donate ROI config (1080x760).
    pub donate_roi: crate::donate::roi::DonateRoiConfig,

    /// Whether the village view should be zoomed-out/centered before acting.
    pub needs_converge: bool,
    /// Cooldown trackers for periodic village tasks.
    pub last_attack: Option<Instant>,
    pub last_collect: Option<Instant>,
    pub last_upgrade_check: Option<Instant>,
    pub last_request: Option<Instant>,
    pub last_donate: Option<Instant>,
    pub cycle_interval: Duration,
    pub attack_interval: Duration,
    pub collect_interval: Duration,
    pub upgrade_interval: Duration,
    /// Cached village diamond (left, right, top, bottom) dari scenery hasil converge_view.
    pub village_diamond: Option<(i32, i32, i32, i32)>,
    pub switch_accounts: Vec<u32>, // misal: vec![1, 2, 3, 4], kosong = nonaktif
    account_cursor: usize,
    account_timers: HashMap<u32, AccountState>,
    just_switched_account: bool,
    pending_start_account: Option<u32>,
    pub session_started: Instant,
    pub attack_report: crate::attack::report::SessionLootReport,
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

    async fn ensure_converged(&mut self) -> Result<Option<bool>> {
        if !self.needs_converge {
            return Ok(None);
        }
        self.set_telemetry_step("Converging camera");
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
            return Ok(Some(cont));
        }
        if !res.scenery.is_empty() {
            if let Some((_, diamond)) = crate::village::scenery::get_scenery_ref(&res.scenery)
                .map(crate::village::scenery::resolve_ref_1080)
            {
                self.village_diamond = Some(diamond);
            }
        }
        if !res.reason.starts_with("blocked:") {
            self.needs_converge = false;
        }
        Ok(None)
    }

    fn set_telemetry_step(&self, label: &str) {
        if let Ok(mut t) = self.telemetry.lock() {
            t.step_label = label.to_string();
        }
    }

    /// Downscale an image to 320x225 RGBA and publish it to `telemetry`.
    pub fn update_preview_from_image(&mut self, img: &xbemod_vision::Image) {
        let thumb = image::imageops::resize(img, 320, 225, image::imageops::FilterType::Nearest);
        let (w, h) = (thumb.width(), thumb.height());
        let raw = thumb.into_raw();
        if let Ok(mut t) = self.telemetry.lock() {
            t.preview_rgba = Some((w, h, raw));
            t.preview_seq = t.preview_seq.wrapping_add(1);
        }
        self.last_preview = Some(Instant::now());
    }

    async fn maybe_refresh_preview(&mut self) {
        let due = self
            .last_preview
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true);
        if !due {
            return;
        }
        if !self.screenshot_path.as_os_str().is_empty() {
            let _ = self.emulator.take_screenshot(&self.screenshot_path).await;
        }
        if let Ok(img) = self.capture.capture(None).await {
            self.update_preview_from_image(&img);
        } else {
            self.last_preview = Some(Instant::now());
        }
    }

    fn time_until_next_task(&self) -> Duration {
        let collect_rem = self
            .last_collect
            .map(|t| self.collect_interval.saturating_sub(t.elapsed()))
            .unwrap_or(Duration::ZERO);

        let upgrade_rem = if self.auto_upgrade_config.enabled {
            self.last_upgrade_check
                .map(|t| self.upgrade_interval.saturating_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO)
        } else {
            collect_rem
        };

        let mut min_rem = collect_rem.min(upgrade_rem);
        if self.config.search.enabled {
            let atk_rem = self
                .last_attack
                .map(|t| self.attack_interval.saturating_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO);
            min_rem = min_rem.min(atk_rem);
        }
        min_rem
    }

    /// Create a new Bot from a loaded profile.
    pub fn new(
        profile: Profile,
        emulator: Box<dyn EmulatorControl>,
        capture: Box<dyn ScreenCapture>,
    ) -> Self {
        let config = profile.config.clone();
        let package = config.general.package_name.clone();
        let switch_accounts = config.general.switch_accounts.clone();
        let pending_start_account = config.general.start_account;
        let initial_cursor = pending_start_account
            .and_then(|acc| switch_accounts.iter().position(|&x| x == acc))
            .unwrap_or(0);
        let auto_upgrade_config =
            crate::auto_upgrade::models::AutoUpgradeConfig::from(&config.upgrade);
        Self {
            profile,
            config,
            template_matcher: TemplateMatcher::default(),
            state: BotState::Idle,
            last_action: Instant::now(),
            emulator,
            capture,
            control: Arc::new(Mutex::new(RunState::Running)),
            telemetry: Arc::new(Mutex::new(BotTelemetry::default())),
            last_preview: None,
            package,
            screenshot_path: PathBuf::new(),
            screen_cfg: CoCScreenConfig::default(),
            auto_upgrade_ocr: RefCell::new(SymbolOcr::new()),
            auto_upgrade_roi: crate::auto_upgrade::roi::AutoUpgradeRoiConfig::default(),
            auto_upgrade_assets: crate::auto_upgrade::assets::AutoUpgradeAssets::default(),
            auto_upgrade_config,
            auto_upgrade_session: RefCell::new(crate::auto_upgrade::models::UpgradeSession::default()),
            attack_roi: crate::attack::roi::AttackRoiConfig::default(),
            attack_assets: crate::attack::bar::AttackBarAssets::default(),
            donate_roi: crate::donate::roi::DonateRoiConfig::default(),

            needs_converge: true,
            last_attack: None,
            last_collect: None,
            last_upgrade_check: None,
            last_request: None,
            last_donate: None,
            cycle_interval: Duration::from_secs(30),
            attack_interval: Duration::ZERO,
            collect_interval: Duration::from_secs(600),
            upgrade_interval: Duration::from_secs(300),
            village_diamond: None,
            switch_accounts,
            account_cursor: initial_cursor,
            account_timers: HashMap::new(),
            just_switched_account: false,
            pending_start_account,
            session_started: Instant::now(),
            attack_report: crate::attack::report::SessionLootReport::default(),
        }
    }

    /// Ensure emulator and game are both running, focused, and on a usable screen.
    pub async fn ensure_ready(&mut self) -> Result<()> {
        self.emulator.ensure_ready().await?;

        if let Err(e) = self.ensure_game_alive().await {
            if crate::control::is_stopped_error(&e) || self.run_state() == RunState::Stopped {
                return Err(e);
            }
            tracing::warn!("ensure_game_alive gagal ({}), mencoba recover emulator...", e);
            self.emulator.relaunch().await?;
            crate::control::check_control().await?;
            self.needs_converge = true;
            self.village_diamond = None;
            self.ensure_game_alive().await?;
        }

        Ok(())
    }

    /// Ensure the game is running and in the foreground; recover if not.
    pub async fn ensure_game_alive(&mut self) -> Result<()> {
        if self.package.is_empty() {
            return Ok(());
        }
        let launched = self.emulator.ensure_app_running(&self.package).await?;
        if !launched {
            return Ok(());
        }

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

    /// Wait for main screen with 2-tier freeze recovery if `wait_main_screen` times out:
    /// 1) Force-stop & relaunch the game app.
    /// 2) If still stuck, trigger full `emulator.relaunch()` and retry.
    async fn recover_main_screen(&mut self, timeout: Duration) -> Result<()> {
        let first = wait_main_screen(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
            &self.screen_cfg,
            timeout,
        )
        .await;

        let err = match first {
            Ok(()) => return Ok(()),
            Err(e) => {
                if crate::control::is_stopped_xbemod_error(&e) || self.run_state() == RunState::Stopped {
                    return Err(e.into());
                }
                e
            }
        };

        // Tahap 1: Restart app jika proses game masih hidup tapi freeze.
        if !self.package.is_empty() {
            tracing::warn!(
                "wait_main_screen gagal ({}); game kemungkinan freeze, restart app {}...",
                err,
                self.package
            );
            self.set_telemetry_step("Recovering frozen game (restart app)");
            if let Err(re) = self.emulator.restart_app(&self.package).await {
                tracing::warn!("restart_app gagal: {}", re);
            } else {
                crate::control::sleep_control(Duration::from_secs(3)).await?;
                self.needs_converge = true;
                self.village_diamond = None;
                match wait_main_screen(
                    &*self.emulator,
                    &mut *self.capture,
                    &self.screenshot_path,
                    &self.screen_cfg,
                    timeout,
                )
                .await
                {
                    Ok(()) => return Ok(()),
                    Err(e2) => {
                        if crate::control::is_stopped_xbemod_error(&e2)
                            || self.run_state() == RunState::Stopped
                        {
                            return Err(e2.into());
                        }
                        tracing::warn!("Restart app belum memulihkan main screen ({})", e2);
                    }
                }
            }
        }

        // Tahap 2: Full emulator relaunch.
        tracing::warn!("Memicu emulator.relaunch() untuk memulihkan game freeze...");
        self.set_telemetry_step("Recovering frozen game (relaunch emulator)");
        self.emulator.relaunch().await?;
        crate::control::check_control().await?;
        self.needs_converge = true;
        self.village_diamond = None;

        if !self.package.is_empty() {
            let launched = self.emulator.ensure_app_running(&self.package).await?;
            if launched {
                crate::control::sleep_control(Duration::from_secs(2)).await?;
            }
        }

        wait_main_screen(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
            &self.screen_cfg,
            timeout,
        )
        .await?;
        Ok(())
    }

    /// Enter the main bot loop. Runs until stopped.
    pub async fn run(&mut self) -> Result<()> {
        tracing::info!("Bot started for profile {}", self.profile.name);
        self.state = BotState::Running;
        if let Ok(mut t) = self.telemetry.lock() {
            t.adb_serial = self.emulator.serial().to_string();
            t.session_elapsed_secs = self.session_started.elapsed().as_secs();
            t.account_total = self.switch_accounts.len();
            t.step_label = "Starting".to_string();
        }

        loop {
            match self.run_state() {
                RunState::Stopped => break,
                RunState::Paused => {
                    self.set_telemetry_step("Paused");
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                RunState::Running => {}
            }

            let ctrl = self.control.clone();
            match crate::control::scope_control(ctrl, self.main_loop_iteration()).await {
                Ok(should_continue) => {
                    if !should_continue {
                        break;
                    }
                    if self.just_switched_account {
                        self.just_switched_account = false;
                        if self.account_cursor != 0 {
                            // Baru pindah akun & masih ada akun lain di putaran ini: lanjut cepat
                            self.sleep_responsive(Duration::from_secs(2)).await;
                        } else {
                            // Sudah kembali ke akun pertama: tunggu sampai task berikutnya jatuh tempo
                            let wait = self.cycle_interval.max(self.time_until_next_task());
                            tracing::info!(
                                "Putaran semua akun selesai (tidur {}s sebelum putaran berikutnya)",
                                wait.as_secs()
                            );
                            self.sleep_responsive(wait).await;
                        }
                    } else {
                        self.sleep_responsive(self.cycle_interval).await;
                    }
                }
                Err(e) => {
                    if crate::control::is_stopped_error(&e) || self.run_state() == RunState::Stopped {
                        tracing::info!("Bot stopped cleanly during active routine.");
                        break;
                    }
                    tracing::error!("Error in main loop iteration: {e:#}");
                    self.just_switched_account = false;
                    self.sleep_responsive(Duration::from_secs(5)).await;
                }
            }
        }

        self.set_telemetry_step("Stopped");
        self.state = BotState::Stopped;
        tracing::info!("Bot stopped for profile {}", self.profile.name);
        Ok(())
    }

    async fn sleep_responsive(&self, total: Duration) {
        let step = Duration::from_millis(500);
        let deadline = Instant::now() + total;
        while Instant::now() < deadline {
            if self.run_state() != RunState::Running {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            tokio::time::sleep(remaining.min(step)).await;
        }
    }

    /// Single iteration of the main loop.
    async fn main_loop_iteration(&mut self) -> Result<bool> {
        // 1. Pastikan emulator & CoC aktif
        self.set_telemetry_step("Checking emulator & game");
        self.ensure_ready().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        anyhow::ensure!(
            !self.screenshot_path.as_os_str().is_empty(),
            "screenshot_path belum diset pada Bot"
        );

        // 2. Pastikan berada di main screen (menutup popup jika ada; recover jika freeze)
        self.set_telemetry_step("Waiting main screen");
        self.recover_main_screen(Duration::from_secs(120)).await?;
        self.state = BotState::OnMainScreen;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 2.5. Opsional: pindah ke akun awal pilihan user (`start_account`) saat bot baru start
        if let Some(start_account) = self.pending_start_account {
            tracing::info!(
                "Initial account sync: switching ke akun awal #{} sebelum routine",
                start_account
            );
            crate::village::switch_account(self, start_account).await?;
            if let Some(pos) = self.switch_accounts.iter().position(|&x| x == start_account) {
                self.account_cursor = pos;
            }
            self.needs_converge = true;
            self.village_diamond = None;
            self.pending_start_account = None;

            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }

            self.recover_main_screen(Duration::from_secs(120)).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        if let Ok(mut t) = self.telemetry.lock() {
            t.adb_serial = self.emulator.serial().to_string();
            t.session_elapsed_secs = self.session_started.elapsed().as_secs();
            if !self.switch_accounts.is_empty() {
                t.active_account = Some(self.switch_accounts[self.account_cursor]);
                t.account_index = self.account_cursor;
                t.account_total = self.switch_accounts.len();
            } else {
                t.active_account = None;
                t.account_index = 0;
                t.account_total = 0;
            }
        }

        if !self.switch_accounts.is_empty() {
            let active_slot = self.switch_accounts[self.account_cursor];
            tracing::info!(
                "=== Menjalankan akun slot #{} ({}/{}) ===",
                active_slot,
                self.account_cursor + 1,
                self.switch_accounts.len()
            );
        }

        self.maybe_refresh_preview().await;

        // 2.6. Pastikan kamera sudah zoomout & ter-center (ukur village) sebelum attack/routine
        if let Some(cont) = self.ensure_converged().await? {
            return Ok(cont);
        }

        // 3. Attack / Search dulu (bila search.enabled) supaya loot langsung bisa dipakai upgrade
        let should_attack = self.config.search.enabled
            && self
                .last_attack
                .map(|t| t.elapsed() >= self.attack_interval)
                .unwrap_or(true);
        if should_attack {
            self.set_telemetry_step("Searching & attacking");
            if let Some(summary) = crate::attack::run_attack_cycle(self).await? {
                let active_acc = self.switch_accounts.get(self.account_cursor).copied();
                let entry = self.attack_report.record_attack(active_acc, &summary);
                let elapsed_secs = self.session_started.elapsed().as_secs();
                crate::attack::report::log_and_persist_attack_report(
                    &entry,
                    &self.attack_report,
                    elapsed_secs,
                );
                if let Ok(mut t) = self.telemetry.lock() {
                    t.attack_report = self.attack_report.clone();
                    t.session_elapsed_secs = elapsed_secs;
                }
            }
            self.last_attack = Some(Instant::now());
            self.needs_converge = true;
            self.village_diamond = None;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            self.recover_main_screen(Duration::from_secs(60)).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 4. Collect resources (re-converge jika kamera di-reset setelah attack)
        let should_collect = self
            .last_collect
            .map(|t| t.elapsed() >= self.collect_interval)
            .unwrap_or(true);
        if should_collect {
            if let Some(cont) = self.ensure_converged().await? {
                return Ok(cont);
            }

            self.set_telemetry_step("Collecting resources");
            collect_resources(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            self.last_collect = Some(Instant::now());
        }

        // 4.5. Clan Chat Request & Donate (badge detector + request cooldown)
        if self.config.donate.request_enabled || self.config.donate.donate_enabled {
            self.set_telemetry_step("Checking Clan Chat (Request/Donate)");
            crate::donate::maybe_run_chat_routine(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 4.5. Clan Chat Request & Donate (badge detector + request cooldown)
        if self.config.donate.request_enabled || self.config.donate.donate_enabled {
            self.set_telemetry_step("Checking Clan Chat (Request/Donate)");
            crate::donate::maybe_run_chat_routine(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 5. Village report & Auto-Upgrade (berdasarkan cooldown)
        let should_upgrade = self
            .last_upgrade_check
            .map(|t| t.elapsed() >= self.upgrade_interval)
            .unwrap_or(true);
        if should_upgrade {
            self.set_telemetry_step("Village report & auto-upgrade");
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

            if !self.auto_upgrade_config.enabled {
                tracing::info!("Skip auto-upgrade: nonaktif di konfigurasi");
            } else if !report.ok {
                tracing::warn!(
                    "Skip auto-upgrade: village report gagal membaca total builder (ok=false)"
                );
            } else if report.free_builders == 0 && !self.auto_upgrade_config.use_builder_potion {
                tracing::info!(
                    "Skip auto-upgrade: builders 0/{} (use_builder_potion=false)",
                    report.total_builders
                );
            } else {
                if report.free_builders == 0 {
                    tracing::info!(
                        "Builders 0/{}, masuk auto-upgrade untuk cek Builder Potion/Apprentice",
                        report.total_builders
                    );
                }
                run_auto_upgrade(self).await?;
            }
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            if report.ok {
                self.last_upgrade_check = Some(Instant::now());
            }
        }

        // 6. Switch ke akun berikutnya (jika mode multi-account aktif)
        if self.switch_accounts.len() > 1 {
            let current_account = self.switch_accounts[self.account_cursor];
            let next_cursor = (self.account_cursor + 1) % self.switch_accounts.len();
            let next_account = self.switch_accounts[next_cursor];

            // Simpan timer & session akun saat ini
            self.account_timers.insert(
                current_account,
                AccountState {
                    last_attack: self.last_attack,
                    last_collect: self.last_collect,
                    last_upgrade_check: self.last_upgrade_check,
                    last_request: self.last_request,
                    last_donate: self.last_donate,
                    upgrade_session: self.auto_upgrade_session.borrow().clone(),
                },
            );

            self.set_telemetry_step(&format!("Switching to slot #{}", next_account));
            tracing::info!(
                "Rotasi akun: slot #{} ({}/{}) -> slot #{} ({}/{})",
                current_account,
                self.account_cursor + 1,
                self.switch_accounts.len(),
                next_account,
                next_cursor + 1,
                self.switch_accounts.len()
            );
            crate::village::switch_account(self, next_account).await?;

            // Pindah cursor & muat state akun tujuan
            self.account_cursor = next_cursor;
            let next_state = self
                .account_timers
                .get(&next_account)
                .cloned()
                .unwrap_or_default();
            self.last_attack = next_state.last_attack;
            self.last_collect = next_state.last_collect;
            self.last_upgrade_check = next_state.last_upgrade_check;
            self.last_request = next_state.last_request;
            self.last_donate = next_state.last_donate;
            *self.auto_upgrade_session.borrow_mut() = next_state.upgrade_session;

            // Wajib reset kamera & diamond untuk desa akun baru
            self.needs_converge = true;
            self.village_diamond = None;
            self.just_switched_account = true;

            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        if self.switch_accounts.len() <= 1 {
            let collect_rem = self
                .last_collect
                .map(|t| self.collect_interval.saturating_sub(t.elapsed()).as_secs())
                .unwrap_or(0);
            let upgrade_rem = self
                .last_upgrade_check
                .map(|t| self.upgrade_interval.saturating_sub(t.elapsed()).as_secs())
                .unwrap_or(0);
            tracing::info!(
                "Iterasi selesai (tidur {}s; collect berikutnya ~{}s, cek upgrade berikutnya ~{}s)",
                self.cycle_interval.as_secs(),
                collect_rem,
                upgrade_rem
            );
        }

        self.maybe_refresh_preview().await;
        self.set_telemetry_step("Waiting next cycle");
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
