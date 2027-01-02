//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

use crate::auto_upgrade::runner::run_auto_upgrade;
use crate::screen::{check_main_screen, wait_main_screen_kind, CoCScreenConfig, MainKind};
use crate::state::BotState;
use crate::village::collect_resources;
use crate::village::report::{
    detect_main_storage_full, run_village_report, should_halt_attack, VillageConfig,
};
use crate::village::view::converge_view;
use anyhow::Result;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xbemod_common::{BotConfig, HaltAttackAction, HaltAttackWhen, Profile};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ScreenCapture, SymbolOcr, TemplateMatcher};

use std::collections::HashMap;

#[derive(Default, Clone)]
struct AccountState {
    last_attack: Option<Instant>,
    last_collect: Option<Instant>,
    last_gembox_check: Option<Instant>,
    last_treasury_check: Option<Instant>,
    last_daily_bonus_check: Option<Instant>,
    last_achievements_check: Option<Instant>,
    last_free_magic_check: Option<Instant>,
    last_clan_capital_check: Option<Instant>,
    last_clear_obstacles_check: Option<Instant>,
    last_tombstones_check: Option<Instant>,
    last_loot_cart_check: Option<Instant>,
    last_upgrade_check: Option<Instant>,
    last_donate: Option<Instant>,
    last_donate_empty: Option<Instant>,
    last_builder_base: Option<Instant>,
    last_clock_tower: Option<Instant>,
    last_capital_attack: Option<Instant>,
    capital_disabled_no_miner: bool,
    last_clan_games_check: Option<Instant>,
    cg_current_event: Option<String>,
    cg_force_switch_requested: bool,
    cg_reward_claimed: bool,
    upgrade_session: crate::auto_upgrade::models::UpgradeSession,
    village_report: Option<crate::village::report::VillageReport>,
    detected_th_level: Option<u8>,
    last_cc_gold: Option<u64>,
    last_cc_gold_max: Option<u64>,
    main_wall_cache: Option<crate::auto_upgrade::walls::WallCostCache>,
    bb_wall_cache: Option<crate::auto_upgrade::walls::WallCostCache>,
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

/// Per-account Clan Capital Raid report cached for the GUI Accounts Status page.
#[derive(Debug, Clone, Default)]
pub struct CapitalAccountReport {
    pub cc_gold: Option<u64>,
    pub cc_medal: Option<u64>,
    pub cc_trophy: Option<u64>,
    pub cc_gold_gain: u64,
    pub battles_done: u32,
    pub remain_attacks: Option<u8>,
    pub total_miners_deployed: u32,
    pub total_frosts_cast: u32,
    pub last_status: Option<String>,
    pub last_raid_epoch_secs: Option<u64>,
}

/// Per-account runtime status & cumulative session stats shared with the GUI.
#[derive(Debug, Clone, Default)]
pub struct AccountRuntimeSnapshot {
    pub slot: u32,
    pub is_excluded: bool,
    pub exclude_reason: Option<String>,
    pub town_hall_level: Option<u8>,
    pub village_report: Option<crate::village::report::VillageReport>,
    pub gain_gold: u64,
    pub gain_elixir: u64,
    pub gain_dark: u64,
    pub attacks: u32,
    pub wins: u32,
    pub spent_gold: u64,
    pub spent_elixir: u64,
    pub spent_dark: u64,
    pub upgrades_started: u32,
    pub donated_items: u64,
    pub last_seen_epoch_secs: Option<u64>,
    pub capital: CapitalAccountReport,
    pub clan_games: crate::clan_games::ClanGamesAccountReport,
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
    pub village_report: Option<crate::village::report::VillageReport>,
    pub town_hall_level: Option<u8>,
    pub accounts: Vec<AccountRuntimeSnapshot>,
    pub account_cc_positions: std::collections::BTreeMap<u32, (f32, f32)>,
    pub account_super_troop_boosts: std::collections::BTreeMap<u32, std::collections::BTreeMap<String, u64>>,
    pub account_cc_golds: std::collections::BTreeMap<u32, u64>,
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
    /// Per-account flag: clear CC via ArmyOverview Trash before opening Request window.
    pub(crate) cc_request_need_trash: std::collections::BTreeSet<u32>,

    /// Whether the village view should be zoomed-out/centered before acting.
    pub needs_converge: bool,
    /// Cooldown trackers for periodic village tasks.
    pub last_attack: Option<Instant>,
    pub last_collect: Option<Instant>,
    pub last_gembox_check: Option<Instant>,
    pub last_treasury_check: Option<Instant>,
    pub last_daily_bonus_check: Option<Instant>,
    pub last_achievements_check: Option<Instant>,
    pub last_free_magic_check: Option<Instant>,
    pub last_clan_capital_check: Option<Instant>,
    pub last_clear_obstacles_check: Option<Instant>,
    pub last_tombstones_check: Option<Instant>,
    pub last_loot_cart_check: Option<Instant>,
    pub last_upgrade_check: Option<Instant>,
    pub last_donate: Option<Instant>,
    pub last_donate_empty: Option<Instant>,
    pub last_builder_base: Option<Instant>,
    pub last_clock_tower: Option<Instant>,
    pub last_capital_attack: Option<Instant>,
    pub capital_disabled_no_miner: bool,
    pub last_clan_games_check: Option<Instant>,
    pub cg_active_bb_challenge: bool,
    pub cg_active_mv_challenge: bool,
    pub cg_score_halted: bool,
    pub cg_mv_missed_progress_count: u8,
    pub cg_bb_missed_progress_count: u8,
    pub cg_purged_this_visit: bool,
    pub force_zoomout_on_converge: bool,
    pub cg_current_event: Option<String>,
    pub cg_force_switch_requested: bool,
    pub cg_reward_claimed: bool,
    pub cycle_interval: Duration,
    pub attack_interval: Duration,
    pub collect_interval: Duration,
    pub upgrade_interval: Duration,
    /// Cached village diamond (left, right, top, bottom) dari scenery hasil converge_view.
    pub village_diamond: Option<(i32, i32, i32, i32)>,
    /// Cached whether the active account has Dark Elixir storage (from MainScreen).
    pub has_dark_storage: Option<bool>,
    /// Cached Clan Capital Gold balance & max capacity from Forge OCR.
    pub last_cc_gold: Option<u64>,
    pub last_cc_gold_max: Option<u64>,
    /// Cache daftar cost Wall terakhir per akun untuk skip buka Builder Menu saat resource kurang.
    pub main_wall_cache: Option<crate::auto_upgrade::walls::WallCostCache>,
    pub bb_wall_cache: Option<crate::auto_upgrade::walls::WallCostCache>,
    pub switch_accounts: Vec<u32>, // misal: vec![1, 2, 3, 4], kosong = nonaktif
    /// Max registered slot in `config.general.switch_accounts` (including disabled slots).
    pub total_registered_accounts: Option<u32>,
    pub(crate) account_cursor: usize,
    account_timers: HashMap<u32, AccountState>,
    account_snapshots: std::collections::BTreeMap<u32, AccountRuntimeSnapshot>,
    just_switched_account: bool,
    pending_start_account: Option<u32>,
    pending_switch_target: Option<(u32, usize)>,
    pub session_started: Instant,
    pub attack_report: crate::attack::report::SessionLootReport,
    pub last_village_report: Option<crate::village::report::VillageReport>,
    visit_attacks_done: u8,
    last_log_cleanup: Instant,
    obstacle_stuck_restarts: u8,
    /// Re-entrancy guard while running clan chat Donate/Request routine.
    pub(crate) in_chat_routine: bool,
    /// Discord webhook notifier (non-blocking, with cooldowns).
    pub notifier: crate::notify::Notifier,
    last_loot_summary_notify: Option<Instant>,
    stop_reason: Option<String>,
    stop_is_fatal: bool,
    pub pending_attack_screenshot: Option<PathBuf>,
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
    pub(crate) fn check_abort(&self) -> Option<bool> {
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
        self.set_telemetry_step(xbemod_common::tr("step.converging_camera"));
        tracing::info!("Adjusting village camera (zoomout & center)...");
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
        if res.success || res.reason == "undershoot" {
            self.needs_converge = false;
        }
        Ok(None)
    }

    pub(crate) fn set_telemetry_step(&self, label: &str) {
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
        let now = Instant::now();
        self.last_preview = Some(now);
        if let Ok(mut g) = live_preview_sink().lock() {
            if g.telemetry.is_some() {
                g.last_sent = Some(now);
            }
        }
    }

    async fn maybe_refresh_preview(&mut self) {
        let sink_last = live_preview_sink().lock().ok().and_then(|g| g.last_sent);
        let latest = match (self.last_preview, sink_last) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let due = latest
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
        let cleaned = xbemod_common::cleanup_default_logs();
        if cleaned.removed_files > 0 {
            tracing::info!(
                "Logs cleanup: removed {} old/debug file(s) ({:.2} MB freed)",
                cleaned.removed_files,
                cleaned.freed_bytes as f64 / (1024.0 * 1024.0)
            );
        }

        let total_registered_accounts = config.general.switch_accounts.iter().copied().max();
        let switch_accounts = config.general.active_switch_accounts();
        let pending_start_account = config.general.start_account.and_then(|acc| {
            if config.general.is_account_enabled(acc) {
                Some(acc)
            } else {
                tracing::warn!(
                    "Ignoring start_account #{} because it is currently disabled in rotation",
                    acc
                );
                None
            }
        });
        let initial_cursor = pending_start_account
            .and_then(|acc| switch_accounts.iter().position(|&x| x == acc))
            .unwrap_or(0);
        let auto_upgrade_config =
            crate::auto_upgrade::models::AutoUpgradeConfig::from(&config.upgrade);
        let cycle_interval = Duration::from_secs(config.village.cycle_interval_secs.max(5));
        let collect_interval = Duration::from_secs(config.village.collect_interval_secs.max(30));
        let upgrade_interval = Duration::from_secs(config.village.upgrade_interval_secs.max(30));
        let notifier = crate::notify::Notifier::new(
            config.notify.clone(),
            config.general.profile_name.clone(),
            config.general.emulator.clone(),
            config.general.instance.clone(),
        );
        let initial_slot = if switch_accounts.is_empty() {
            pending_start_account.unwrap_or(1)
        } else {
            switch_accounts.get(initial_cursor).copied().unwrap_or(1)
        };
        let initial_cc_gold = config.general.account_cc_gold(initial_slot);
        let account_snapshots = {
            let mut map = std::collections::BTreeMap::new();
            if switch_accounts.is_empty() {
                let s = pending_start_account.unwrap_or(1);
                let mut snap = AccountRuntimeSnapshot {
                    slot: s,
                    town_hall_level: config.general.account_th(s),
                    ..Default::default()
                };
                snap.capital.cc_gold = config.general.account_cc_gold(s);
                map.insert(s, snap);
            } else {
                for &s in &switch_accounts {
                    map.entry(s).or_insert_with(|| {
                        let mut snap = AccountRuntimeSnapshot {
                            slot: s,
                            town_hall_level: config.general.account_th(s),
                            ..Default::default()
                        };
                        snap.capital.cc_gold = config.general.account_cc_gold(s);
                        snap
                    });
                }
            }
            map
        };
        let mut bot = Self {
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
            cc_request_need_trash: std::collections::BTreeSet::new(),

            needs_converge: true,
            last_attack: None,
            last_collect: None,
            last_gembox_check: None,
            last_treasury_check: None,
            last_daily_bonus_check: None,
            last_achievements_check: None,
            last_free_magic_check: None,
            last_clan_capital_check: None,
            last_clear_obstacles_check: None,
            last_tombstones_check: None,
            last_loot_cart_check: None,
            last_upgrade_check: None,
            last_donate: None,
            last_donate_empty: None,
            last_builder_base: None,
            last_clock_tower: None,
            last_capital_attack: None,
            capital_disabled_no_miner: false,
            last_clan_games_check: None,
            cg_active_bb_challenge: false,
            cg_active_mv_challenge: false,
            cg_score_halted: false,
            cg_mv_missed_progress_count: 0,
            cg_bb_missed_progress_count: 0,
            cg_purged_this_visit: false,
            force_zoomout_on_converge: false,
            cg_current_event: None,
            cg_force_switch_requested: false,
            cg_reward_claimed: false,
            cycle_interval,
            attack_interval: Duration::ZERO,
            collect_interval,
            upgrade_interval,
            village_diamond: None,
            has_dark_storage: None,
            last_cc_gold: initial_cc_gold,
            last_cc_gold_max: None,
            main_wall_cache: None,
            bb_wall_cache: None,
            switch_accounts,
            total_registered_accounts,
            account_cursor: initial_cursor,
            account_timers: HashMap::new(),
            account_snapshots,
            just_switched_account: false,
            pending_start_account,
            pending_switch_target: None,
            session_started: Instant::now(),
            attack_report: crate::attack::report::SessionLootReport::default(),
            last_village_report: None,
            visit_attacks_done: 0,
            last_log_cleanup: Instant::now(),
            obstacle_stuck_restarts: 0,
            in_chat_routine: false,
            notifier,
            last_loot_summary_notify: None,
            stop_reason: None,
            stop_is_fatal: false,
            pending_attack_screenshot: None,
        };
        bot.sync_account_th_to_runtime(None);
        bot
    }

    /// Ensure emulator and game are both running, focused, and on a usable screen.
    /// Opportunistic chat badge check + donate/request combo on MainScreen (Normal or BuilderBase).
    pub(crate) async fn maybe_check_chat_on_main_screen(&mut self) -> Result<()> {
        if self.in_chat_routine {
            return Ok(());
        }
        if !self.config.donate.request_enabled && !self.config.donate.donate_enabled {
            return Ok(());
        }
        crate::donate::maybe_run_chat_routine(self).await
    }

    pub async fn ensure_ready(&mut self) -> Result<()> {
        self.emulator.ensure_ready().await?;

        if let Err(e) = self.ensure_game_alive().await {
            if crate::control::is_stopped_error(&e) || self.run_state() == RunState::Stopped {
                return Err(e);
            }
            let is_capture_timeout = e.to_string().contains("screencap timed out");
            if is_capture_timeout {
                tracing::warn!(
                    "ensure_game_alive hit capture timeout ({}); retrying once in 3s before emulator recovery...",
                    e
                );
                crate::control::sleep_control(Duration::from_secs(3)).await?;
                match self.ensure_game_alive().await {
                    Ok(()) => return Ok(()),
                    Err(e_retry) => {
                        if crate::control::is_stopped_error(&e_retry)
                            || self.run_state() == RunState::Stopped
                        {
                            return Err(e_retry);
                        }
                        tracing::warn!(
                            "ensure_game_alive retry failed ({}), attempting emulator recovery...",
                            e_retry
                        );
                    }
                }
            } else {
                tracing::warn!("ensure_game_alive failed ({}), attempting emulator recovery...", e);
            }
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
        wait_main_screen_kind(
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

    /// Wait for main screen (`MainKind`) with 2-tier freeze recovery if `wait_main_screen_kind` times out.
    async fn recover_main_screen_kind(&mut self, timeout: Duration) -> Result<MainKind> {
        let first = wait_main_screen_kind(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
            &self.screen_cfg,
            timeout,
        )
        .await;

        let err = match first {
            Ok(kind) => return Ok(kind),
            Err(e) => {
                if crate::control::is_stopped_xbemod_error(&e)
                    || matches!(e, xbemod_common::XbeModError::UpdateRequired)
                    || crate::screen::is_obstacle_stuck_xbemod_error(&e)
                    || self.run_state() == RunState::Stopped
                {
                    return Err(e.into());
                }
                e
            }
        };

        // Tahap 1: Restart app jika proses game masih hidup tapi freeze.
        if !self.package.is_empty() {
            tracing::warn!(
                "wait_main_screen failed ({}); game may be frozen, restarting app {}...",
                err,
                self.package
            );
            self.set_telemetry_step(xbemod_common::tr("step.recover_restart_app"));
            if let Err(re) = self.emulator.restart_app(&self.package).await {
                tracing::warn!("restart_app failed: {}", re);
            } else {
                crate::control::sleep_control(Duration::from_secs(3)).await?;
                self.needs_converge = true;
                self.village_diamond = None;
                let post_restart_timeout = timeout.max(Duration::from_secs(120));
                match wait_main_screen_kind(
                    &*self.emulator,
                    &mut *self.capture,
                    &self.screenshot_path,
                    &self.screen_cfg,
                    post_restart_timeout,
                )
                .await
                {
                    Ok(kind) => return Ok(kind),
                    Err(e2) => {
                        if crate::control::is_stopped_xbemod_error(&e2)
                            || matches!(e2, xbemod_common::XbeModError::UpdateRequired)
                            || self.run_state() == RunState::Stopped
                        {
                            return Err(e2.into());
                        }
                        tracing::warn!("App restart did not recover main screen yet ({})", e2);
                    }
                }
            }
        }

        // Tahap 2: Full emulator relaunch.
        tracing::warn!("Triggering emulator.relaunch() to recover frozen game...");
        self.set_telemetry_step(xbemod_common::tr("step.recover_relaunch_emu"));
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

        let kind = wait_main_screen_kind(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
            &self.screen_cfg,
            timeout,
        )
        .await?;
        Ok(kind)
    }

    async fn recover_main_screen(&mut self, timeout: Duration) -> Result<()> {
        self.recover_main_screen_kind(timeout).await.map(|_| ())
    }

    /// Ensure the game is specifically on Main Village (`MainKind::Normal`).
    async fn ensure_main_village(&mut self, timeout: Duration) -> Result<()> {
        let kind = self.recover_main_screen_kind(timeout).await?;
        if kind == MainKind::Builder {
            tracing::warn!("Bot is in Builder Base when Main Village is required!");
            if !crate::builderbase::switch_to_main_village(self, timeout).await? {
                tracing::warn!("ensure_main_village: failed to return via boat, retrying recovery");
                let _ = self.recover_main_screen_kind(timeout).await?;
            }
        }
        Ok(())
    }

    async fn is_on_main_village_now(&mut self) -> bool {
        if let Ok(img) = crate::screen::capture_screen(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
        )
        .await
        {
            let analyzer = xbemod_vision::ColorAnalyzer::new();
            if check_main_screen(&analyzer, &img, &self.screen_cfg) == Some(MainKind::Normal) {
                let vcfg = VillageConfig::default();
                let hd = vcfg
                    .has_dark
                    .map(|p| p.is_calibrated() && analyzer.color_at(&img, p.x, p.y, p.color, vcfg.tolerance))
                    .unwrap_or(true);
                self.has_dark_storage = Some(hd);
                return true;
            }
            return false;
        }
        false
    }

    /// Capture & store ReturnHome PNG for the upcoming `AttackLoot` Discord notification.
    pub(crate) fn save_pending_attack_screenshot(&mut self, img: &xbemod_vision::Image) {
        self.clear_pending_attack_screenshot();
        if !self.notifier.should_capture_attack_screenshot() {
            return;
        }
        self.pending_attack_screenshot = crate::notify::save_temp_image_png(img);
    }

    pub(crate) fn clear_pending_attack_screenshot(&mut self) {
        if let Some(p) = self.pending_attack_screenshot.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    fn epoch_now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub(crate) fn current_snapshot_slot(&self) -> u32 {
        self.active_account_slot()
            .or(self.pending_start_account)
            .unwrap_or(1)
    }

    pub(crate) fn sync_account_snapshots_to_telemetry(&self) {
        if let Ok(mut t) = self.telemetry.lock() {
            t.accounts = self.account_snapshots.values().cloned().collect();
        }
    }

    /// Seed initial per-account snapshots when restarting the bot for the same profile/instance.
    /// Transient exclusion flags are cleared so storage-full checks are re-evaluated fresh.
    pub fn seed_account_snapshots(&mut self, snapshots: Vec<AccountRuntimeSnapshot>) {
        for mut snap in snapshots {
            snap.is_excluded = false;
            snap.exclude_reason = None;
            self.account_snapshots.insert(snap.slot, snap);
        }
        self.sync_account_snapshots_to_telemetry();
    }

    fn update_account_snapshot(&mut self, slot: u32, f: impl FnOnce(&mut AccountRuntimeSnapshot)) {
        let th_fallback = self.config.general.account_th(slot);
        let entry = self.account_snapshots.entry(slot).or_insert_with(|| {
            AccountRuntimeSnapshot {
                slot,
                town_hall_level: th_fallback,
                ..Default::default()
            }
        });
        f(entry);
        self.sync_account_snapshots_to_telemetry();
    }

    pub(crate) fn record_upgrade_spent(
        &mut self,
        resource: crate::auto_upgrade::models::ResourceType,
        cost: u64,
    ) {
        let slot = self.current_snapshot_slot();
        let now = Self::epoch_now_secs();
        self.update_account_snapshot(slot, |snap| {
            match resource {
                crate::auto_upgrade::models::ResourceType::Gold => {
                    snap.spent_gold = snap.spent_gold.saturating_add(cost);
                }
                crate::auto_upgrade::models::ResourceType::Elixir => {
                    snap.spent_elixir = snap.spent_elixir.saturating_add(cost);
                }
                crate::auto_upgrade::models::ResourceType::DarkElixir => {
                    snap.spent_dark = snap.spent_dark.saturating_add(cost);
                }
                _ => {}
            }
            snap.upgrades_started = snap.upgrades_started.saturating_add(1);
            snap.last_seen_epoch_secs = Some(now);
        });
    }

    pub(crate) fn record_donate_items(&mut self, items: u64) {
        if items == 0 {
            return;
        }
        let slot = self.current_snapshot_slot();
        let now = Self::epoch_now_secs();
        self.update_account_snapshot(slot, |snap| {
            snap.donated_items = snap.donated_items.saturating_add(items);
            snap.last_seen_epoch_secs = Some(now);
        });
    }

    fn send_exclude_discord_alert(
        &mut self,
        slot: u32,
        halt_when: xbemod_common::HaltAttackWhen,
        remaining_accounts: usize,
    ) {
        use crate::notify::{format_number, NotifyEvent, NotifyMessage, NotifySeverity};
        let label = self.config.general.account_label(slot);
        let vr_txt = self
            .account_snapshots
            .get(&slot)
            .and_then(|s| s.village_report.as_ref())
            .map(|r| {
                format!(
                    " | Resource terakhir: G={} E={} D={} Gems={} Builders={}/{}",
                    format_number(r.gold),
                    format_number(r.elixir),
                    format_number(r.dark),
                    format_number(r.gems),
                    r.free_builders,
                    r.total_builders
                )
            })
            .unwrap_or_default();
        let desc = if remaining_accounts == 0 {
            format!(
                "Akun {} (slot terakhir) dikeluarkan dari switch karena {:?}{}. Bot dihentikan.",
                label, halt_when, vr_txt
            )
        } else {
            format!(
                "Akun {} dikeluarkan dari rotasi multi-account karena {:?}{} (sisa {} akun aktif).",
                label, halt_when, vr_txt, remaining_accounts
            )
        };
        self.notifier.send(NotifyMessage {
            event: NotifyEvent::ManualAction,
            severity: NotifySeverity::Warning,
            title: format!("Akun Excluded (Storage Full): {}", label),
            description: desc,
            fields: Vec::new(),
            screenshot_path: None,
            ping: true,
            delete_screenshot_after_send: false,
            cooldown_key: Some(format!("exclude_acc:{}:{}", slot, self.notifier.account_key())),
            cooldown: Duration::from_secs(4 * 3600),
        });
    }

    pub(crate) fn record_village_report(&mut self, report: crate::village::report::VillageReport) {
        if report.ok || report.gold > 0 || report.elixir > 0 {
            self.last_village_report = Some(report.clone());
            if let Ok(mut t) = self.telemetry.lock() {
                t.village_report = Some(report.clone());
            }
            let slot = self.current_snapshot_slot();
            let now = Self::epoch_now_secs();
            self.update_account_snapshot(slot, |snap| {
                snap.village_report = Some(report);
                snap.last_seen_epoch_secs = Some(now);
            });
        }
    }

    pub(crate) fn record_cc_gold(&mut self, gold: u64) {
        self.last_cc_gold = Some(gold);
        let slot = self.current_snapshot_slot();
        self.config.general.set_account_cc_gold(slot, Some(gold));
        let now = Self::epoch_now_secs();
        self.update_account_snapshot(slot, |snap| {
            snap.capital.cc_gold = Some(gold);
            snap.last_seen_epoch_secs = Some(now);
        });
        if let Ok(mut t) = self.telemetry.lock() {
            t.account_cc_golds.insert(slot, gold);
        }
    }

    pub(crate) fn record_capital_hud(&mut self, report: &crate::capital::CapitalReport) {
        let slot = self.current_snapshot_slot();
        let now = Self::epoch_now_secs();
        let gold = report.cc_gold.value;
        let medal = report.cc_medal.value;
        let trophy = report.cc_trophy.value;
        if gold.is_none() && medal.is_none() && trophy.is_none() {
            return;
        }
        if let Some(v) = gold {
            self.record_cc_gold(v);
        }
        self.update_account_snapshot(slot, |snap| {
            if let Some(v) = medal {
                snap.capital.cc_medal = Some(v);
            }
            if let Some(v) = trophy {
                snap.capital.cc_trophy = Some(v);
            }
            snap.capital.last_raid_epoch_secs = Some(now);
            snap.last_seen_epoch_secs = Some(now);
        });
    }

    pub(crate) fn record_capital_battle(
        &mut self,
        miners_deployed: u32,
        frosts_cast: u32,
        remain_after: Option<u8>,
    ) {
        let slot = self.current_snapshot_slot();
        let now = Self::epoch_now_secs();
        self.update_account_snapshot(slot, |snap| {
            snap.capital.battles_done += 1;
            snap.capital.total_miners_deployed += miners_deployed;
            snap.capital.total_frosts_cast += frosts_cast;
            if let Some(r) = remain_after {
                snap.capital.remain_attacks = Some(r);
            }
            snap.capital.last_status = Some("Raiding".to_string());
            snap.capital.last_raid_epoch_secs = Some(now);
            snap.last_seen_epoch_secs = Some(now);
        });
    }

    pub(crate) fn record_capital_outcome(
        &mut self,
        status: &str,
        remain_attacks: Option<u8>,
        report_before: Option<&crate::capital::CapitalReport>,
        report_after: Option<&crate::capital::CapitalReport>,
    ) {
        let slot = self.current_snapshot_slot();
        let now = Self::epoch_now_secs();
        let gain = match (
            report_before.and_then(|r| r.cc_gold.value),
            report_after.and_then(|r| r.cc_gold.value),
        ) {
            (Some(b), Some(a)) => a.saturating_sub(b),
            _ => 0,
        };
        let latest = report_after.or(report_before);
        self.update_account_snapshot(slot, |snap| {
            if let Some(r) = latest {
                if let Some(v) = r.cc_gold.value {
                    snap.capital.cc_gold = Some(v);
                }
                if let Some(v) = r.cc_medal.value {
                    snap.capital.cc_medal = Some(v);
                }
                if let Some(v) = r.cc_trophy.value {
                    snap.capital.cc_trophy = Some(v);
                }
            }
            snap.capital.cc_gold_gain += gain;
            if let Some(rem) = remain_attacks {
                snap.capital.remain_attacks = Some(rem);
            }
            snap.capital.last_status = Some(status.to_string());
            snap.capital.last_raid_epoch_secs = Some(now);
            snap.last_seen_epoch_secs = Some(now);
        });
    }

    pub(crate) fn active_account_slot(&self) -> Option<u32> {
        self.switch_accounts.get(self.account_cursor).copied()
    }

    fn sync_account_th_to_runtime(&mut self, detected: Option<u8>) {
        let prev_th = self.auto_upgrade_config.town_hall_level;
        let saved_slot_th = self
            .active_account_slot()
            .and_then(|slot| self.config.general.account_th(slot));
        let th = detected
            .or(saved_slot_th)
            .unwrap_or(self.config.upgrade.town_hall_level);
        self.auto_upgrade_config.town_hall_level = th;
        if detected.is_some() && th > prev_th {
            self.main_wall_cache = None;
        }
        self.auto_upgrade_config.walls.max_level = if th > 0 {
            crate::village::townhall::max_wall_for_th(th)
        } else {
            self.config.upgrade.walls.max_level
        };
        if let Ok(mut t) = self.telemetry.lock() {
            t.town_hall_level = (th > 0).then_some(th);
        }
        if th > 0 {
            let slot = self.current_snapshot_slot();
            self.update_account_snapshot(slot, |snap| {
                snap.town_hall_level = Some(th);
            });
        }
    }

    pub(crate) fn update_cached_elixir(&mut self, elixir: u64) {
        if let Some(ref mut r) = self.last_village_report {
            r.elixir = elixir;
            let updated = r.clone();
            if let Ok(mut t) = self.telemetry.lock() {
                t.village_report = Some(updated.clone());
            }
            let slot = self.current_snapshot_slot();
            self.update_account_snapshot(slot, |snap| {
                snap.village_report = Some(updated);
            });
        }
    }

    async fn read_village_report(&mut self) -> Result<crate::village::report::VillageReport> {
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
            .await
        }?;
        self.record_village_report(report.clone());
        Ok(report)
    }

    fn any_upgrade_module_eligible(&self, free_builders: u32) -> bool {
        let cfg = &self.auto_upgrade_config;
        cfg.enabled
            && (free_builders > 0
                || cfg.use_builder_potion
                || cfg.use_lab_potion
                || cfg.lab.enabled
                || cfg.blacksmith.enabled
                || cfg.pet_house.enabled)
    }

    async fn run_wall_upgrade_phase(&mut self) -> Result<bool> {
        if !self.auto_upgrade_config.walls.enabled {
            return Ok(false);
        }
        self.set_telemetry_step(xbemod_common::tr("step.village_report_wall"));
        let report = self.read_village_report().await?;
        if self.check_abort().is_some() {
            return Ok(false);
        }
        if !report.ok {
            tracing::warn!("Skip Wall Upgrade: village report failed to read total builders (ok=false)");
            return Ok(false);
        }
        if report.free_builders == 0 {
            tracing::info!(
                "Skip Wall Upgrade: builders 0/{} (butuh >= 1 builder)",
                report.total_builders
            );
            return Ok(false);
        }
        let upgraded = crate::auto_upgrade::walls::run_wall_upgrade(self).await?;
        self.last_upgrade_check = Some(Instant::now());
        Ok(upgraded)
    }

    async fn run_upgrade_phase(&mut self) -> Result<bool> {
        self.set_telemetry_step(xbemod_common::tr("step.village_report_upgrade"));
        let report = self.read_village_report().await?;
        if self.check_abort().is_some() {
            return Ok(false);
        }

        let mut ran_upgrade = false;
        if !self.auto_upgrade_config.enabled {
            tracing::info!("Skip auto-upgrade: disabled in config");
        } else if !report.ok {
            tracing::warn!(
                "Skip auto-upgrade: village report failed to read total builders (ok=false)"
            );
        } else if !self.any_upgrade_module_eligible(report.free_builders) {
            tracing::info!(
                "Skip auto-upgrade: builders 0/{} (use_builder_potion=false, use_lab_potion=false, lab/blacksmith/pet_house=false)",
                report.total_builders
            );
        } else {
            if report.free_builders == 0 {
                tracing::info!(
                    "Builders 0/{}, entering auto-upgrade to check Potion/Lab/Blacksmith/PetHouse",
                    report.total_builders
                );
            }
            run_auto_upgrade(self).await?;
            ran_upgrade = true;
        }
        if report.ok {
            self.last_upgrade_check = Some(Instant::now());
        }
        Ok(ran_upgrade)
    }

    async fn inspect_main_storage_status(&mut self) -> Result<(bool, crate::village::report::MainStorageStatus)> {
        let halt_when = self.config.search.halt_attack_when;
        let vcfg = VillageConfig::default();
        let frame = crate::screen::capture_screen(
            &*self.emulator,
            &mut *self.capture,
            &self.screenshot_path,
        )
        .await?;
        let status = detect_main_storage_full(&frame, &vcfg, &self.screen_cfg);
        if status.is_normal_main {
            self.has_dark_storage = Some(status.has_dark);
        }
        Ok((should_halt_attack(&status, halt_when), status))
    }

    async fn check_storage_halted(&mut self) -> Result<(bool, crate::village::report::MainStorageStatus)> {
        if self.config.search.halt_attack_when == HaltAttackWhen::Disabled {
            return Ok((false, crate::village::report::MainStorageStatus::default()));
        }
        self.inspect_main_storage_status().await
    }

    /// FirstCheck routine: MainScreen -> Converge -> VillageReport + TH ->
    /// (if halted & builder ready -> Auto-Upgrade -> VillageReport & check halt -> Converge zoom).
    async fn first_check_routine(&mut self) -> Result<(bool, bool, Option<bool>)> {
        self.set_telemetry_step(xbemod_common::tr("step.first_check_main"));
        if !self.is_on_main_village_now().await {
            self.ensure_main_village(Duration::from_secs(120)).await?;
        }
        if let Some(cont) = self.check_abort() {
            return Ok((false, false, Some(cont)));
        }

        if let Some(cont) = self.ensure_converged().await? {
            return Ok((false, false, Some(cont)));
        }

        if self.config.village.collect_treasury
            && self
                .last_treasury_check
                .map(|t| t.elapsed() >= self.collect_interval)
                .unwrap_or(true)
        {
            self.set_telemetry_step(xbemod_common::tr("step.collect_treasury"));
            match crate::village::treasury::collect_treasury_for_bot(
                self,
                xbemod_common::save_debug_images(self.config.advanced.debug_images),
            )
            .await
            {
                Ok(res) => {
                    match res {
                        crate::village::treasury::TreasuryOutcome::Collected { .. }
                        | crate::village::treasury::TreasuryOutcome::CollectBtnDisabled { .. }
                        | crate::village::treasury::TreasuryOutcome::CollectBtnNotFound { .. } => {
                            self.last_treasury_check = Some(Instant::now());
                        }
                        crate::village::treasury::TreasuryOutcome::TreasuryBtnNotFound { .. }
                        | crate::village::treasury::TreasuryOutcome::CcNotFound { .. }
                        | crate::village::treasury::TreasuryOutcome::MissingTemplate(_) => {}
                    }
                }
                Err(e) => {
                    tracing::warn!("FirstCheck: collect_treasury failed ({})", e);
                }
            }
            if let Some(cont) = self.check_abort() {
                return Ok((false, false, Some(cont)));
            }
        }

        if self.config.village.sell_magic_items {
            tracing::info!(
                "FirstCheck: running Sell Magic Items (selected={})",
                self.config.village.sell_magic_items_list.len()
            );
            match crate::village::magic_items::sell_magic_items(self).await {
                Ok(sold) => {
                    tracing::info!("FirstCheck: Sell Magic Items done (sold={})", sold);
                }
                Err(e) => {
                    let is_obstacle_stuck = e.chain().any(|cause| {
                        cause
                            .downcast_ref::<xbemod_common::XbeModError>()
                            .map(crate::screen::is_obstacle_stuck_xbemod_error)
                            .unwrap_or(false)
                    });
                    if is_obstacle_stuck {
                        return Err(e);
                    }
                    tracing::warn!("FirstCheck: Sell Magic Items failed ({:#})", e);
                }
            }
            if let Some(cont) = self.check_abort() {
                return Ok((false, false, Some(cont)));
            }
        }

        self.set_telemetry_step(xbemod_common::tr("step.first_check_report"));
        if let Err(e) = crate::village::townhall::detect_own_th_level(
            self,
            xbemod_common::save_debug_images(self.config.advanced.debug_images),
        )
        .await
        {
            let is_obstacle_stuck = e.chain().any(|cause| {
                cause
                    .downcast_ref::<xbemod_common::XbeModError>()
                    .map(crate::screen::is_obstacle_stuck_xbemod_error)
                    .unwrap_or(false)
            });
            if is_obstacle_stuck {
                return Err(e);
            }
            tracing::warn!("FirstCheck: failed to detect own TH ({})", e);
        }
        let report = self.read_village_report().await?;
        if let Some(cont) = self.check_abort() {
            return Ok((false, false, Some(cont)));
        }
        tracing::info!(
            "FirstCheck: TH{} (max_wall={}) | builders {}/{} (report_ok={})",
            self.auto_upgrade_config.town_hall_level,
            self.auto_upgrade_config.walls.max_level,
            report.free_builders,
            report.total_builders,
            report.ok
        );

        let halt_when = self.config.search.halt_attack_when;
        let (mut halted, status) = self.check_storage_halted().await?;
        let mut upgraded = false;

        let can_try_wall = report.ok
            && self.auto_upgrade_config.walls.enabled
            && report.free_builders > 0
            && (self.auto_upgrade_config.walls.use_gold
                || self.auto_upgrade_config.walls.use_elixir);
        let can_try_upgrade = report.ok && self.any_upgrade_module_eligible(report.free_builders);
        let wall_cfg = &self.auto_upgrade_config.walls;
        let gold_or_elix_full = (wall_cfg.use_gold && status.gold_full)
            || (wall_cfg.use_elixir && status.elixir_full);
        let gold_or_elix_above_min = (wall_cfg.use_gold && report.gold > wall_cfg.min_gold)
            || (wall_cfg.use_elixir && report.elixir > wall_cfg.min_elixir);
        let (early_wall_affordable, early_wall_reason) = if !can_try_wall {
            (false, "cannot_try_wall")
        } else if let Some(cache) = self.main_wall_cache.as_ref() {
            if crate::auto_upgrade::walls::main_cache_allows_upgrade(
                cache,
                report.gold,
                report.elixir,
                wall_cfg,
                wall_cfg.use_gold,
                wall_cfg.use_elixir,
            ) {
                (true, "cache_affordable")
            } else {
                (false, "cache_unaffordable")
            }
        } else if gold_or_elix_full {
            (true, "no_cache_gold_or_elix_full")
        } else if gold_or_elix_above_min {
            (true, "no_cache_above_min")
        } else {
            (false, "no_cache_below_min")
        };

        if (halted && (can_try_wall || can_try_upgrade)) || early_wall_affordable {
            let run_wall_now = can_try_wall && (halted || early_wall_affordable);
            let run_auto_now = halted && can_try_upgrade;
            tracing::info!(
                "FirstCheck: early upgrade triggered (halted={} halt_when={:?} G={} E={} D={} early_wall={}({}) G_val={} minG={} E_val={} minE={}) -> wall={}, auto_upgrade={}",
                halted,
                halt_when,
                status.gold_full,
                status.elixir_full,
                status.dark_full,
                early_wall_affordable,
                early_wall_reason,
                report.gold,
                wall_cfg.min_gold,
                report.elixir,
                wall_cfg.min_elixir,
                run_wall_now,
                run_auto_now
            );
            if run_wall_now {
                self.set_telemetry_step(xbemod_common::tr("step.first_check_wall"));
                if crate::auto_upgrade::walls::run_wall_upgrade(self).await? {
                    upgraded = true;
                }
                if let Some(cont) = self.check_abort() {
                    return Ok((halted, upgraded, Some(cont)));
                }
            }
            if run_auto_now {
                self.set_telemetry_step(xbemod_common::tr("step.first_check_upgrade"));
                run_auto_upgrade(self).await?;
                upgraded = true;
            }
            if report.ok {
                self.last_upgrade_check = Some(Instant::now());
            }
            if let Some(cont) = self.check_abort() {
                return Ok((halted, upgraded, Some(cont)));
            }

            self.recover_main_screen(Duration::from_secs(60)).await?;
            if let Some(cont) = self.check_abort() {
                return Ok((halted, upgraded, Some(cont)));
            }

            // Habis upgrade village kadang auto-zoom -> wajib re-converge sebelum cek ulang.
            self.needs_converge = true;
            self.village_diamond = None;
            if let Some(cont) = self.ensure_converged().await? {
                return Ok((halted, upgraded, Some(cont)));
            }

            let post_report = self.read_village_report().await?;
            tracing::info!(
                "FirstCheck post-upgrade: builders {}/{} (ok={})",
                post_report.free_builders,
                post_report.total_builders,
                post_report.ok
            );
            let (still_halted, _) = self.check_storage_halted().await?;
            halted = still_halted;
            if !halted {
                tracing::info!("FirstCheck: resources decreased after Auto-Upgrade; continuing normally!");
            }
        } else {
            let wall_cache_str = match &self.main_wall_cache {
                Some(c) => format!("costs={:?},no_elix={:?}", c.costs, c.elix_unsupported_costs),
                None => "None".to_string(),
            };
            tracing::info!(
                "FirstCheck: skipping early upgrade (halted={} [G={} E={} D={} when={:?}], report_ok={}, builders={}/{}, G={} minG={}, E={} minE={}, walls_en={}, can_wall={}, early_wall={}({}), can_auto={}, wall_cache=[{}])",
                halted,
                status.gold_full,
                status.elixir_full,
                status.dark_full,
                halt_when,
                report.ok,
                report.free_builders,
                report.total_builders,
                report.gold,
                self.auto_upgrade_config.walls.min_gold,
                report.elixir,
                self.auto_upgrade_config.walls.min_elixir,
                self.auto_upgrade_config.walls.enabled,
                can_try_wall,
                early_wall_affordable,
                early_wall_reason,
                can_try_upgrade,
                wall_cache_str
            );
        }

        if report.ok && !can_try_upgrade {
            // Sudah dibaca dan memang tidak ada builder/module upgrade yang eligible pada iterasi ini.
            self.last_upgrade_check = Some(Instant::now());
        }

        if halted {
            tracing::warn!(
                "FirstCheck: storage still full ({:?}); setting halted=true (action={:?})",
                halt_when,
                self.config.search.halt_attack_action
            );
        }

        Ok((halted, upgraded, None))
    }

    /// Attack loop: up to `attacks_per_cycle` (1..=10) iterations of
    /// Search -> Attack -> Request/Donate -> VillageReport -> OwnStorage/Halt check.
    /// Returns `(did_attack, mid_halted, abort_signal)`.
    async fn attack_loop(&mut self, entry_halted: bool) -> Result<(bool, bool, Option<bool>)> {
        let max_attacks = self.config.search.attacks_per_cycle.clamp(1, 10);
        let cg_purge_cap = (self
            .config
            .village
            .clan_games_config
            .effective_purge_only_max_mv_attacks() as usize)
            .min(max_attacks as usize);
        let mut did_attack = false;
        let mut mid_halted = false;
        let start_idx = self.visit_attacks_done.min(max_attacks);

        for idx in start_idx..max_attacks {
            if let Some(cont) = self.check_abort() {
                return Ok((did_attack, mid_halted, Some(cont)));
            }
            if self.cg_score_halted
                && crate::clan_games::is_cg_runtime_active(self)
                && cg_purge_cap < (max_attacks as usize)
                && (idx as usize) >= cg_purge_cap
            {
                tracing::info!(
                    "attack_loop: Clan Games purge-only mode active (score_halted=true) -> capping MV attacks to {}/{} this visit for faster account switch",
                    cg_purge_cap,
                    max_attacks
                );
                break;
            }

            if self.has_dark_storage.is_none() {
                let _ = self.inspect_main_storage_status().await;
            }
            if !self.cg_active_mv_challenge {
                let cg_out = self
                    .clan_games_routine(crate::clan_games::CgRunScope::MainOnly)
                    .await?;
                if let Some(cont) = self.check_abort() {
                    return Ok((did_attack, mid_halted, Some(cont)));
                }
                if self.cg_force_switch_requested {
                    tracing::info!("Clan Games: force_switch_if_no_event -> skipping MV attack; finishing normal routine before switching");
                    break;
                }
                if cg_out == crate::clan_games::CgRoutineOutcome::SkipMvGoToBb {
                    tracing::info!("Clan Games: skipping MV attack, proceeding directly to Builder Base");
                    break;
                }
                if cg_out == crate::clan_games::CgRoutineOutcome::SkipMvNoChallenge {
                    tracing::info!("Clan Games: no matching challenge (or cooldown) -> skipping MV attack, continuing normal routine");
                    break;
                }
                if self.cg_score_halted && crate::clan_games::is_cg_runtime_active(self) {
                    if cg_purge_cap < (max_attacks as usize) && (idx as usize) >= cg_purge_cap {
                        tracing::info!(
                            "attack_loop: Clan Games entered purge-only mode (score_halted=true) -> capping MV attacks to {}/{} this visit for faster account switch",
                            cg_purge_cap,
                            max_attacks
                        );
                        break;
                    } else if (max_attacks as usize) > cg_purge_cap {
                        tracing::info!(
                            "attack_loop: Clan Games purge-only mode active (score_halted=true) -> attack cap lowered from {} to {} for this visit",
                            max_attacks,
                            cg_purge_cap
                        );
                    }
                }
            } else {
                tracing::info!(
                    "Clan Games: skipping CG window before MV attack {}/{} (active MV challenge, missed={}/2)",
                    idx + 1,
                    max_attacks,
                    self.cg_mv_missed_progress_count
                );
            }
            if (entry_halted || mid_halted)
                && !(self.should_bypass_halt_for_cg() && self.cg_active_mv_challenge)
            {
                tracing::info!(
                    "attack_loop: storage full & no active MV Clan Games challenge (score_halted={}); stopping MV attack.",
                    self.cg_score_halted
                );
                mid_halted = true;
                break;
            }
            if idx == 0 {
                if let Err(e) = crate::village::super_troop::ensure_super_troop_boosted_for_bot(self).await {
                    tracing::warn!("attack_loop: ensure_super_troop_boosted_for_bot failed: {}", e);
                }
            }
            self.set_telemetry_step(&xbemod_common::tr_fmt("step.attack", &[("idx", &(idx + 1).to_string()), ("max", &max_attacks.to_string())]));
            let Some(summary) = crate::attack::run_attack_cycle(self).await? else {
                tracing::info!(
                    "attack_loop: attack {}/{} ended without battle (no troops / aborted); ending attack loop.",
                    idx + 1,
                    max_attacks
                );
                break;
            };

            did_attack = true;
            self.visit_attacks_done = idx + 1;
            let active_acc = self.switch_accounts.get(self.account_cursor).copied();
            let entry = self.attack_report.record_attack(active_acc, &summary);
            let attack_shot = self.pending_attack_screenshot.take();
            self.notifier.notify_attack_loot(&entry, attack_shot);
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
            let atk_slot = active_acc.unwrap_or_else(|| self.current_snapshot_slot());
            let now_atk = Self::epoch_now_secs();
            let g_gold = entry.gained_loot.gold.saturating_add(entry.bonus_loot.gold);
            let g_elix = entry.gained_loot.elixir.saturating_add(entry.bonus_loot.elixir);
            let g_dark = entry.gained_loot.dark.saturating_add(entry.bonus_loot.dark);
            let won = entry.won.unwrap_or(false);
            self.update_account_snapshot(atk_slot, |snap| {
                snap.gain_gold = snap.gain_gold.saturating_add(g_gold);
                snap.gain_elixir = snap.gain_elixir.saturating_add(g_elix);
                snap.gain_dark = snap.gain_dark.saturating_add(g_dark);
                snap.attacks = snap.attacks.saturating_add(1);
                if won {
                    snap.wins = snap.wins.saturating_add(1);
                }
                snap.last_seen_epoch_secs = Some(now_atk);
            });

            self.last_attack = Some(Instant::now());
            self.needs_converge = true;
            self.village_diamond = None;
            if let Some(cont) = self.check_abort() {
                return Ok((did_attack, mid_halted, Some(cont)));
            }

            self.recover_main_screen(Duration::from_secs(60)).await?;
            if let Some(cont) = self.check_abort() {
                return Ok((did_attack, mid_halted, Some(cont)));
            }

            // Check bottom-right `Challenge Progress` popup right after returning Home (before Chat/Donate).
            let cg_post_out = crate::clan_games::check_post_attack_progress(
                self,
                crate::clan_games::CgRunScope::MainOnly,
            )
            .await?;
            if let Some(cont) = self.check_abort() {
                return Ok((did_attack, mid_halted, Some(cont)));
            }
            if self.cg_force_switch_requested {
                tracing::info!("Clan Games: force_switch_if_no_event after Completed! -> skipping remaining MV attacks; finishing normal routine before switching");
                break;
            }
            if cg_post_out == crate::clan_games::CgRoutineOutcome::SkipMvGoToBb {
                tracing::info!("Clan Games: Completed! -> picked BB challenge, skipping remaining MV attacks");
                break;
            }
            if cg_post_out == crate::clan_games::CgRoutineOutcome::SkipMvNoChallenge {
                tracing::info!("Clan Games: Completed! -> no matching challenge, skipping remaining MV attacks");
                break;
            }

            if self.config.donate.request_enabled || self.config.donate.donate_enabled {
                self.set_telemetry_step(&xbemod_common::tr_fmt(
                    "step.post_attack_chat",
                    &[
                        ("idx", &(idx + 1).to_string()),
                        ("max", &max_attacks.to_string()),
                    ],
                ));
                crate::donate::maybe_run_chat_routine(self).await?;
                if let Some(cont) = self.check_abort() {
                    return Ok((did_attack, mid_halted, Some(cont)));
                }
            }

            self.set_telemetry_step(&xbemod_common::tr_fmt(
                "step.post_attack_report",
                &[
                    ("idx", &(idx + 1).to_string()),
                    ("max", &max_attacks.to_string()),
                ],
            ));
            let post_report = self.read_village_report().await?;
            if let Some(cont) = self.check_abort() {
                return Ok((did_attack, mid_halted, Some(cont)));
            }

            let halt_when = self.config.search.halt_attack_when;
            let (halted_now, st) = self.inspect_main_storage_status().await?;
            tracing::info!(
                "Post-attack {}/{}: storage G={} E={} D={} (has_dark={}) | halt_when={:?} -> halted={} | builders {}/{}",
                idx + 1,
                max_attacks,
                st.gold_full,
                st.elixir_full,
                st.dark_full,
                st.has_dark,
                halt_when,
                halted_now,
                post_report.free_builders,
                post_report.total_builders
            );
            if halted_now {
                if self.should_bypass_halt_for_cg() && self.cg_active_mv_challenge {
                    tracing::info!(
                        "attack_loop: storage full ({:?}) after attack #{}/{}, but MV Clan Games challenge active -> continuing attack.",
                        halt_when,
                        idx + 1,
                        max_attacks
                    );
                    mid_halted = true;
                } else {
                    tracing::warn!(
                        "attack_loop: storage full ({:?}) after attack #{}/{}; stopping remaining attacks this cycle.",
                        halt_when,
                        idx + 1,
                        max_attacks
                    );
                    mid_halted = true;
                    break;
                }
            }
            if self.cg_score_halted
                && crate::clan_games::is_cg_runtime_active(self)
                && cg_purge_cap < (max_attacks as usize)
                && ((idx as usize) + 1) >= cg_purge_cap
            {
                tracing::info!(
                    "attack_loop: Clan Games purge-only cap reached ({}/{}, configured={}) -> stopping MV attacks for faster account switch",
                    idx + 1,
                    cg_purge_cap,
                    max_attacks
                );
                break;
            }
            if let Some(cont) = self.maybe_human_idle_pause("post-attack").await {
                return Ok((did_attack, mid_halted, Some(cont)));
            }
        }

        self.visit_attacks_done = 0;
        Ok((did_attack, mid_halted, None))
    }

    async fn check_daily_bonus(&mut self) -> Result<()> {
        if !self.config.village.daily_bonus {
            return Ok(());
        }
        let now = Instant::now();
        if !is_cooldown_due(self.last_daily_bonus_check, self.collect_interval, now) {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.daily_bonus"));
        match crate::village::daily_bonus::claim_daily_bonus(self).await {
            Ok(claimed) => {
                if claimed > 0 {
                    tracing::info!("Daily Bonus: {} reward(s) claimed.", claimed);
                }
            }
            Err(e) => {
                tracing::warn!("Daily Bonus failed: {e:#}");
            }
        }
        self.last_daily_bonus_check = Some(Instant::now());
        Ok(())
    }

    async fn check_free_magic_items(&mut self) -> Result<()> {
        if !self.config.village.free_magic_items {
            return Ok(());
        }
        let now = Instant::now();
        if !is_cooldown_due(self.last_free_magic_check, self.collect_interval, now) {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.free_magic_items"));
        match crate::village::free_magic_items::collect_free_magic_items(self).await {
            Ok(used) => {
                if used > 0 {
                    tracing::info!("Free Magic Items: {} item(s) used.", used);
                }
            }
            Err(e) => {
                tracing::warn!("Free Magic Items failed: {e:#}");
            }
        }
        self.last_free_magic_check = Some(Instant::now());
        Ok(())
    }

    async fn check_achievements(&mut self) -> Result<()> {
        if !self.config.village.achievements {
            return Ok(());
        }
        let now = Instant::now();
        if !is_cooldown_due(self.last_achievements_check, self.collect_interval, now) {
            if let Some(last) = self.last_achievements_check {
                let rem = self
                    .collect_interval
                    .saturating_sub(now.saturating_duration_since(last))
                    .as_secs();
                tracing::debug!("Achievements: cooldown active (~{}s left), skipping", rem);
            }
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.achievements"));
        crate::village::achievements::check_achievements_if_badge(self).await?;
        self.last_achievements_check = Some(Instant::now());
        Ok(())
    }

    async fn collect_clan_capital_gold(&mut self) -> Result<()> {
        if !self.config.village.clan_capital_gold && !self.config.village.clan_capital_contribute {
            return Ok(());
        }
        let now = Instant::now();
        if !is_cooldown_due(self.last_clan_capital_check, self.collect_interval, now) {
            return Ok(());
        }
        if self.config.village.clan_capital_gold {
            self.set_telemetry_step(xbemod_common::tr("step.cc_forge_gold"));
            match crate::village::clan_capital::collect_clan_capital_gold(self).await {
                Ok(true) => {
                    tracing::info!("Clan Capital Gold: claimed.");
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!("Clan Capital Gold failed: {e:#}");
                }
            }
        }
        self.maybe_contribute_capital_gold().await?;
        self.last_clan_capital_check = Some(Instant::now());
        Ok(())
    }

    async fn check_trader(&mut self) -> Result<()> {
        if !self.config.village.trader_enabled && !self.config.village.trader_buy_raid {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.trader"));
        match crate::village::trader::run_trader_routine(self).await {
            Ok(msg) => {
                tracing::info!("Trader done: {}", msg);
            }
            Err(e) => {
                tracing::warn!("Trader failed: {e:#}");
            }
        }
        Ok(())
    }

    async fn maybe_contribute_capital_gold(&mut self) -> Result<()> {
        if !self.config.village.clan_capital_contribute {
            return Ok(());
        }
        let min_gold = self.config.village.min_cc_gold_to_upgrade;
        match self.last_cc_gold {
            Some(g) if g == 0 || g < min_gold => {
                tracing::info!(
                    "Capital Contribute: skip (last_cc_gold={} < min={})",
                    g,
                    min_gold
                );
                return Ok(());
            }
            None => {
                tracing::info!(
                    "Capital Contribute: skipped (last_cc_gold=None; waiting for Forge/Raid reading)"
                );
                return Ok(());
            }
            Some(g) => {
                tracing::info!(
                    "Capital Contribute: last_cc_gold={} >= min={} -> entering Capital Map",
                    g,
                    min_gold
                );
            }
        }
        self.set_telemetry_step(xbemod_common::tr("step.cc_contribute"));
        match crate::capital::run_capital_auto_upgrade(self, min_gold).await {
            Ok(res) => {
                tracing::info!(
                    "Capital Contribute: count={} gold={:?}->{:?} returned_home={} reason={}",
                    res.contributions,
                    res.start_gold,
                    res.end_gold,
                    res.returned_home,
                    res.reason
                );
            }
            Err(e) => {
                tracing::warn!("Capital Contribute failed: {e:#}");
            }
        }
        Ok(())
    }

    async fn check_clear_obstacles(&mut self) -> Result<()> {
        let cfg = &self.config.village;
        if !cfg.clear_obstacles && !cfg.clear_obstacles_event && !cfg.clear_obstacles_stone {
            return Ok(());
        }
        let now = Instant::now();
        if !is_cooldown_due(self.last_clear_obstacles_check, self.collect_interval, now) {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.clear_obstacles"));
        match crate::village::obstacles::clear_obstacles(self).await {
            Ok(n) => {
                if n > 0 {
                    tracing::info!("Clear Obstacles: {} obstacle(s) removed.", n);
                }
            }
            Err(e) => {
                tracing::warn!("Clear Obstacles failed: {e:#}");
            }
        }
        self.last_clear_obstacles_check = Some(Instant::now());
        Ok(())
    }

    async fn check_clear_tombstones(&mut self) -> Result<()> {
        if !self.config.village.clear_tombstones {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.clear_tombstones"));
        match crate::village::tombstones::clear_tombstones(self).await {
            Ok(true) => {
                tracing::info!("Clear Tombstones: tombstones cleared.");
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("Clear Tombstones failed: {e:#}");
            }
        }
        self.last_tombstones_check = Some(Instant::now());
        Ok(())
    }

    async fn check_collect_loot_cart(&mut self) -> Result<()> {
        if !self.config.village.collect_loot_cart {
            return Ok(());
        }
        self.set_telemetry_step(xbemod_common::tr("step.collect_loot_cart"));
        match crate::village::loot_cart::collect_loot_cart(self).await {
            Ok(true) => {
                tracing::info!("Collect Loot Cart: claimed.");
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("Collect Loot Cart failed: {e:#}");
            }
        }
        self.last_loot_cart_check = Some(Instant::now());
        Ok(())
    }

    pub(crate) fn record_clan_games_status(
        &mut self,
        score: Option<u32>,
        limit: Option<u32>,
        status: Option<String>,
        reward_claimed: Option<bool>,
    ) {
        let slot = self.current_snapshot_slot();
        let now_secs = Self::epoch_now_secs();
        self.update_account_snapshot(slot, |snap| {
            if score.is_some() { snap.clan_games.last_score = score; }
            if limit.is_some() { snap.clan_games.score_limit = limit; }
            if status.is_some() { snap.clan_games.last_status = status; }
            if let Some(rc) = reward_claimed { snap.clan_games.reward_claimed = rc; }
            snap.clan_games.last_updated_epoch_secs = Some(now_secs);
            snap.last_seen_epoch_secs = Some(now_secs);
        });
    }

    pub(crate) fn should_bypass_halt_for_cg(&self) -> bool {
        crate::clan_games::is_cg_runtime_active(self) && !self.cg_score_halted
    }

    async fn clan_games_routine(
        &mut self,
        scope: crate::clan_games::CgRunScope,
    ) -> Result<crate::clan_games::CgRoutineOutcome> {
        crate::clan_games::run_clan_games_routine(self, scope).await
    }

    async fn builderbase_routine(&mut self) -> Result<()> {
        crate::builderbase::run_builderbase_routine(self).await
    }

    async fn capital_attack_routine(&mut self) -> Result<()> {
        if !self.config.village.capital_attack_enabled || self.capital_disabled_no_miner {
            return Ok(());
        }
        let interval = Duration::from_secs(self.config.village.capital_attack_interval_secs.max(60));
        let now = Instant::now();
        if !is_cooldown_due(self.last_capital_attack, interval, now) {
            return Ok(());
        }

        let acc_slot = self.switch_accounts.get(self.account_cursor).copied().unwrap_or(0);
        self.set_telemetry_step(xbemod_common::tr("step.capital_raid"));

        let outcome = crate::capital::run_capital_routine(self).await?;
        self.last_capital_attack = Some(Instant::now());

        let fmt_report = |rep: &Option<crate::capital::CapitalReport>| -> String {
            match rep {
                Some(r) => format!(
                    "Gold: {} | Medal: {} | Trophy: {}",
                    r.cc_gold.value.map(|v| v.to_string()).unwrap_or_else(|| "-".to_string()),
                    r.cc_medal.value.map(|v| v.to_string()).unwrap_or_else(|| "-".to_string()),
                    r.cc_trophy.value.map(|v| v.to_string()).unwrap_or_else(|| "-".to_string()),
                ),
                None => "Report unavailable".to_string(),
            }
        };

        match outcome {
            crate::capital::CapitalRoutineOutcome::Completed {
                battles_run,
                remain_attacks,
                report_before,
                report_after,
            } => {
                let st = if remain_attacks == Some(0) { "Done" } else { "OK" };
                self.record_capital_outcome(
                    st,
                    remain_attacks,
                    report_before.as_ref(),
                    report_after.as_ref(),
                );
                if battles_run > 0 {
                    let rep_str = fmt_report(&report_after.or(report_before));
                    let remain_str = remain_attacks
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let detail = xbemod_common::tr_fmt(
                        "notify.capital_done_detail",
                        &[
                            ("battles", &battles_run.to_string()),
                            ("remain", &remain_str),
                            ("report", &rep_str),
                        ],
                    );
                    self.notifier.notify_capital_raid_summary(
                        xbemod_common::tr("notify.capital_done_title"),
                        &detail,
                    );
                }
            }
            crate::capital::CapitalRoutineOutcome::RaidNeedsStart { report } => {
                self.record_capital_outcome("NeedsStart", None, report.as_ref(), None);
                if crate::capital::is_raid_weekend_notify_day() {
                    let detail = xbemod_common::tr_fmt(
                        "notify.capital_needs_start_detail",
                        &[("report", &fmt_report(&report))],
                    );
                    self.notifier.notify_manual_action(
                        xbemod_common::tr("notify.capital_needs_start_title"),
                        &detail,
                        Some(format!("capital_needs_start_{}", acc_slot)),
                        Duration::from_secs(6 * 3600),
                        None,
                    );
                } else {
                    tracing::info!(
                        "Capital routine: RaidNeedsStart outside Fri-Sun weekend; suppressing Discord alert"
                    );
                }
            }
            crate::capital::CapitalRoutineOutcome::NoSuperMiner { battles_run, report } => {
                self.record_capital_outcome("NoMiner", None, report.as_ref(), None);
                self.capital_disabled_no_miner = true;
                let auto_scope = if self.switch_accounts.len() <= 1 {
                    self.config.village.capital_attack_enabled = false;
                    xbemod_common::tr("notify.capital_disabled_single")
                } else {
                    xbemod_common::tr("notify.capital_disabled_multi")
                };
                let rep_str = fmt_report(&report);
                tracing::warn!(
                    "Capital routine: super_miner.png not found in AttackNow window (battles_done={}). {}",
                    battles_run,
                    rep_str
                );
                let detail = xbemod_common::tr_fmt(
                    "notify.capital_no_miner_detail",
                    &[
                        ("battles", &battles_run.to_string()),
                        ("scope", auto_scope),
                        ("report", &rep_str),
                    ],
                );
                self.notifier.notify_manual_action(
                    xbemod_common::tr("notify.capital_no_miner_title"),
                    &detail,
                    Some(format!("capital_no_miner_{}", acc_slot)),
                    Duration::from_secs(6 * 3600),
                    None,
                );
            }
            crate::capital::CapitalRoutineOutcome::StorageAlmostFull {
                battles_run,
                report,
                screenshot_path,
            } => {
                self.record_capital_outcome("GoldFull", None, report.as_ref(), None);
                let cc_gold_str = report
                    .as_ref()
                    .and_then(|r| r.cc_gold.value)
                    .or(self.last_cc_gold)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".to_string());
                let rep_str = fmt_report(&report);
                tracing::warn!(
                    "Capital routine: Capital Gold storage almost full (gold={}, battles_done={}). {}",
                    cc_gold_str,
                    battles_run,
                    rep_str
                );
                let detail = xbemod_common::tr_fmt(
                    "notify.capital_gold_full_detail",
                    &[
                        ("gold", &cc_gold_str),
                        ("battles", &battles_run.to_string()),
                        ("report", &rep_str),
                    ],
                );
                self.notifier.notify_manual_action(
                    xbemod_common::tr("notify.capital_gold_full_title"),
                    &detail,
                    Some(format!("capital_gold_full_{}", acc_slot)),
                    Duration::from_secs(6 * 3600),
                    screenshot_path,
                );
            }
            crate::capital::CapitalRoutineOutcome::NotReady { report } => {
                self.record_capital_outcome("NotReady", None, report.as_ref(), None);
            }
            crate::capital::CapitalRoutineOutcome::SwitchFailed => {
                self.record_capital_outcome("SwitchFail", None, None, None);
            }
        }

        let _ = self.recover_main_screen(Duration::from_secs(45)).await;
        Ok(())
    }

    async fn switch_or_halt_at_end(&mut self, halted: bool) -> Result<Option<bool>> {
        let mut excluded_current_account = false;
        let mut excluded_account_id: Option<u32> = None;

        if halted {
            let halt_when = self.config.search.halt_attack_when;
            match self.config.search.halt_attack_action {
                HaltAttackAction::SkipAttack => {}
                HaltAttackAction::StopBot => {
                    if self.switch_accounts.len() <= 1 {
                        if self.should_bypass_halt_for_cg() {
                            tracing::info!(
                                "Halt Attack ({:?}): StopBot held temporarily while Clan Games active & below limit.",
                                halt_when
                            );
                        } else {
                            tracing::warn!(
                                "Halt Attack ({:?}): storage full in single-account mode; stopping bot at end of loop.",
                                halt_when
                            );
                            self.stop_reason = Some(format!("Storage penuh (Halt Attack: {:?})", halt_when));
                            self.stop_is_fatal = false;
                            if let Ok(mut ctrl) = self.control.lock() {
                                *ctrl = RunState::Stopped;
                            }
                            return Ok(Some(false));
                        }
                    }
                    tracing::warn!(
                        "Halt Attack ({:?}): multi-account active, switching StopBot to normal rotation.",
                        halt_when
                    );
                }
                HaltAttackAction::ExcludeFromSwitch => {
                    if self.switch_accounts.len() > 1 {
                        let removed = self.switch_accounts.remove(self.account_cursor);
                        if self.account_cursor >= self.switch_accounts.len() {
                            self.account_cursor = 0;
                        }
                        excluded_current_account = true;
                        excluded_account_id = Some(removed);
                        let remaining = self.switch_accounts.len();
                        if let Ok(mut t) = self.telemetry.lock() {
                            t.account_total = remaining;
                        }
                        let now_ex = Self::epoch_now_secs();
                        self.update_account_snapshot(removed, |snap| {
                            snap.is_excluded = true;
                            snap.exclude_reason = Some(format!("{:?}", halt_when));
                            snap.last_seen_epoch_secs = Some(now_ex);
                        });
                        self.send_exclude_discord_alert(removed, halt_when, remaining);
                        tracing::warn!(
                            "Halt Attack ({:?}): slot #{} removed from switch rotation ({} account(s) left).",
                            halt_when,
                            removed,
                            remaining
                        );
                    } else if self.switch_accounts.len() == 1 {
                        let removed = self.switch_accounts.remove(0);
                        let now_ex = Self::epoch_now_secs();
                        self.update_account_snapshot(removed, |snap| {
                            snap.is_excluded = true;
                            snap.exclude_reason = Some(format!("{:?}", halt_when));
                            snap.last_seen_epoch_secs = Some(now_ex);
                        });
                        self.send_exclude_discord_alert(removed, halt_when, 0);
                        tracing::warn!(
                            "Halt Attack ({:?}): slot #{} (last account) storage full; stopping bot.",
                            halt_when,
                            removed
                        );
                        self.stop_reason = Some(format!(
                            "Akun terakhir (slot #{}) storage penuh ({:?})",
                            removed, halt_when
                        ));
                        self.stop_is_fatal = false;
                        if let Ok(mut ctrl) = self.control.lock() {
                            *ctrl = RunState::Stopped;
                        }
                        return Ok(Some(false));
                    }
                }
            }
        }

        if excluded_current_account {
            let next_cursor = self.account_cursor % self.switch_accounts.len();
            let next_account = self.switch_accounts[next_cursor];
            let prev = excluded_account_id.unwrap_or(next_account);
            tracing::info!(
                "Account rotation (slot #{} removed) -> slot #{} ({}/{})",
                prev,
                next_account,
                next_cursor + 1,
                self.switch_accounts.len()
            );
            return self.apply_switch_to_account(next_account, next_cursor, None).await;
        } else if self.switch_accounts.len() > 1 {
            self.cg_force_switch_requested = false;
            let current_account = self.switch_accounts[self.account_cursor];
            let next_cursor = (self.account_cursor + 1) % self.switch_accounts.len();
            let next_account = self.switch_accounts[next_cursor];
            tracing::info!(
                "Account rotation: slot #{} ({}/{}) -> slot #{} ({}/{})",
                current_account,
                self.account_cursor + 1,
                self.switch_accounts.len(),
                next_account,
                next_cursor + 1,
                self.switch_accounts.len()
            );
            return self
                .apply_switch_to_account(next_account, next_cursor, Some(current_account))
                .await;
        }

        Ok(None)
    }

    async fn apply_switch_to_account(
        &mut self,
        next_account: u32,
        next_cursor: usize,
        save_current_slot: Option<u32>,
    ) -> Result<Option<bool>> {
        if let Some(current_account) = save_current_slot {
            let cur_th = (self.auto_upgrade_config.town_hall_level > 0)
                .then_some(self.auto_upgrade_config.town_hall_level);
            self.account_timers.insert(
                current_account,
                AccountState {
                    last_attack: self.last_attack,
                    last_collect: self.last_collect,
                    last_gembox_check: self.last_gembox_check,
                    last_treasury_check: self.last_treasury_check,
                    last_daily_bonus_check: self.last_daily_bonus_check,
                    last_achievements_check: self.last_achievements_check,
                    last_free_magic_check: self.last_free_magic_check,
                    last_clan_capital_check: self.last_clan_capital_check,
                    last_clear_obstacles_check: self.last_clear_obstacles_check,
                    last_tombstones_check: self.last_tombstones_check,
                    last_loot_cart_check: self.last_loot_cart_check,
                    last_upgrade_check: self.last_upgrade_check,
                            last_donate: self.last_donate,
                    last_donate_empty: self.last_donate_empty,
                    last_builder_base: self.last_builder_base,
                    last_clock_tower: self.last_clock_tower,
                    last_capital_attack: self.last_capital_attack,
                    capital_disabled_no_miner: self.capital_disabled_no_miner,
                    last_clan_games_check: self.last_clan_games_check,
                    cg_current_event: self.cg_current_event.clone(),
                    cg_force_switch_requested: self.cg_force_switch_requested,
                    cg_reward_claimed: self.cg_reward_claimed,
                    upgrade_session: self.auto_upgrade_session.borrow().clone(),
                    village_report: self.last_village_report.clone(),
                    detected_th_level: cur_th,
                    last_cc_gold: self.last_cc_gold,
                    last_cc_gold_max: self.last_cc_gold_max,
                    main_wall_cache: self.main_wall_cache.clone(),
                    bb_wall_cache: self.bb_wall_cache.clone(),
                },
            );
        }

        self.pending_switch_target = Some((next_account, next_cursor));
        self.set_telemetry_step(&xbemod_common::tr_fmt("step.switch_account", &[("slot", &next_account.to_string())]));
        crate::village::switch_account(self, next_account).await?;
        self.pending_switch_target = None;

        self.account_cursor = next_cursor;
        let next_state = self
            .account_timers
            .get(&next_account)
            .cloned()
            .unwrap_or_default();
        self.last_attack = next_state.last_attack;
        self.last_collect = next_state.last_collect;
        self.last_gembox_check = next_state.last_gembox_check;
        self.last_treasury_check = next_state.last_treasury_check;
        self.last_daily_bonus_check = next_state.last_daily_bonus_check;
        self.last_achievements_check = next_state.last_achievements_check;
        self.last_free_magic_check = next_state.last_free_magic_check;
        self.last_clan_capital_check = next_state.last_clan_capital_check;
        self.last_clear_obstacles_check = next_state.last_clear_obstacles_check;
        self.last_tombstones_check = next_state.last_tombstones_check;
        self.last_loot_cart_check = next_state.last_loot_cart_check;
        self.last_upgrade_check = next_state.last_upgrade_check;
        self.last_donate = next_state.last_donate;
        self.last_donate_empty = next_state.last_donate_empty;
        self.last_builder_base = next_state.last_builder_base;
        self.last_clock_tower = next_state.last_clock_tower;
        self.last_capital_attack = next_state.last_capital_attack;
        self.capital_disabled_no_miner = next_state.capital_disabled_no_miner;
        self.last_clan_games_check = next_state.last_clan_games_check;
        // Reset per-visit Clan Games state on every account switch.
        self.cg_active_bb_challenge = false;
        self.cg_active_mv_challenge = false;
        self.cg_score_halted = false;
        self.cg_mv_missed_progress_count = 0;
        self.cg_bb_missed_progress_count = 0;
        self.cg_purged_this_visit = false;
        self.force_zoomout_on_converge = false;
        self.cg_current_event = next_state.cg_current_event;
        self.cg_force_switch_requested = next_state.cg_force_switch_requested;
        self.cg_reward_claimed = next_state.cg_reward_claimed;
        *self.auto_upgrade_session.borrow_mut() = next_state.upgrade_session;
        self.last_village_report = next_state.village_report;
        if let Ok(mut t) = self.telemetry.lock() {
            t.village_report = self.last_village_report.clone();
        }
        self.notifier.update_account(Some(self.config.general.account_label(next_account)));
        self.sync_account_th_to_runtime(next_state.detected_th_level);
        self.last_cc_gold = next_state
            .last_cc_gold
            .or_else(|| self.config.general.account_cc_gold(next_account));
        self.last_cc_gold_max = next_state.last_cc_gold_max;
        self.main_wall_cache = next_state.main_wall_cache;
        self.bb_wall_cache = next_state.bb_wall_cache;

        self.visit_attacks_done = 0;
        self.needs_converge = true;
        self.village_diamond = None;
        self.has_dark_storage = None;
        self.just_switched_account = true;

        if let Some(cont) = self.check_abort() {
            return Ok(Some(cont));
        }
        Ok(None)
    }

    /// Enter the main bot loop. Runs until stopped.
    pub async fn run(&mut self) -> Result<()> {
        tracing::info!("Bot started for profile {}", self.profile.name);
        let _sleep_guard = xbemod_common::SleepInhibitorGuard::new();
        let _preview_guard = LivePreviewSinkGuard::install(Arc::clone(&self.telemetry));
        self.state = BotState::Running;
        self.last_loot_summary_notify = Some(Instant::now());
        self.stop_reason = None;
        self.stop_is_fatal = false;
        let acc_label = self
            .switch_accounts
            .get(self.account_cursor)
            .map(|&slot| self.config.general.account_label(slot));
        self.notifier.update_account(acc_label);
        xbemod_common::set_current_language(self.config.general.language);
        self.notifier.notify_bot_started();
        if let Ok(mut t) = self.telemetry.lock() {
            t.adb_serial = self.emulator.serial().to_string();
            t.session_elapsed_secs = self.session_started.elapsed().as_secs();
            t.account_total = self.switch_accounts.len();
            t.step_label = xbemod_common::tr("step.starting").to_string();
        }

        let mut schedule_sleeping = false;
        loop {
            match self.run_state() {
                RunState::Stopped => break,
                RunState::Paused => {
                    self.set_telemetry_step(xbemod_common::tr("step.paused"));
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                RunState::Running => {}
            }

            if self.config.scheduler.daily_schedule_enabled {
                let now = crate::clan_games::schedule::local_now();
                if !self.config.scheduler.is_within_active_window(now.hour, now.minute) {
                    if !schedule_sleeping {
                        tracing::info!(
                            "Scheduler: outside daily active window ({:02}:{:02} not in {}..{}) -> pausing loop",
                            now.hour,
                            now.minute,
                            self.config.scheduler.daily_active_start,
                            self.config.scheduler.daily_active_end
                        );
                        schedule_sleeping = true;
                    }
                    self.set_telemetry_step(&xbemod_common::tr_fmt(
                        "step.scheduled_pause",
                        &[
                            ("start", &self.config.scheduler.daily_active_start),
                            ("end", &self.config.scheduler.daily_active_end),
                        ],
                    ));
                    self.sleep_responsive(Duration::from_secs(15)).await;
                    continue;
                } else if schedule_sleeping {
                    tracing::info!(
                        "Scheduler: entered daily active window ({:02}:{:02} in {}..{}) -> resuming loop",
                        now.hour,
                        now.minute,
                        self.config.scheduler.daily_active_start,
                        self.config.scheduler.daily_active_end
                    );
                    schedule_sleeping = false;
                }
            } else {
                schedule_sleeping = false;
            }

            if let Some(interval) = self.notifier.loot_summary_interval() {
                if self
                    .last_loot_summary_notify
                    .map(|t| t.elapsed() >= interval)
                    .unwrap_or(true)
                {
                    let elapsed = self.session_started.elapsed().as_secs();
                    self.notifier.notify_loot_summary(
                        xbemod_common::tr("notify.loot_summary_title"),
                        &self.attack_report,
                        elapsed,
                    );
                    self.last_loot_summary_notify = Some(Instant::now());
                }
            }

            if self.last_log_cleanup.elapsed() >= Duration::from_secs(6 * 3600) {
                let cleaned = xbemod_common::cleanup_default_logs();
                if cleaned.removed_files > 0 {
                    tracing::info!(
                        "Logs cleanup (periodic): removed {} old/debug file(s) ({:.2} MB freed)",
                        cleaned.removed_files,
                        cleaned.freed_bytes as f64 / (1024.0 * 1024.0)
                    );
                }
                self.last_log_cleanup = Instant::now();
            }

            const MAX_OBSTACLE_COC_RESTARTS: u8 = 2;
            let ctrl = self.control.clone();
            match crate::control::scope_control(ctrl, self.main_loop_iteration()).await {
                Ok(should_continue) => {
                    self.obstacle_stuck_restarts = 0;
                    if !should_continue {
                        break;
                    }
                    if self.just_switched_account {
                        self.just_switched_account = false;
                        if self.account_cursor != 0 {
                            // Baru pindah akun & masih ada akun lain di putaran ini: jeda human-like antar-akun
                            let sw_delay = crate::humanize::account_switch_delay(&self.config.humanize);
                            tracing::debug!(
                                "Humanize: account-switch settle pause {}ms",
                                sw_delay.as_millis()
                            );
                            self.sleep_responsive(sw_delay).await;
                        } else {
                            // Sudah kembali ke akun pertama: tunggu sampai task berikutnya jatuh tempo + jitter
                            let base_wait = self.cycle_interval.max(self.time_until_next_task());
                            let wait = crate::humanize::jitter_duration(base_wait, &self.config.humanize);
                            tracing::info!(
                                "All accounts cycle finished (sleeping {}s before next cycle)",
                                wait.as_secs()
                            );
                            self.sleep_responsive(wait).await;
                        }
                    } else {
                        let wait = crate::humanize::jitter_duration(self.cycle_interval, &self.config.humanize);
                        self.sleep_responsive(wait).await;
                    }
                }
                Err(e) => {
                    if crate::control::is_stopped_error(&e) || self.run_state() == RunState::Stopped {
                        tracing::info!("Bot stopped cleanly during active routine.");
                        break;
                    }
                    let is_update_required = e.chain().any(|cause| {
                        matches!(
                            cause.downcast_ref::<xbemod_common::XbeModError>(),
                            Some(xbemod_common::XbeModError::UpdateRequired)
                        )
                    });
                    if is_update_required {
                        tracing::error!("Game requires an update; stopping bot.");
                        self.stop_reason =
                            Some(xbemod_common::tr("notify.update_required_reason").to_string());
                        self.stop_is_fatal = true;
                        let shot = (!self.screenshot_path.as_os_str().is_empty())
                            .then(|| self.screenshot_path.clone());
                        self.notifier.notify_error(
                            crate::notify::NotifyEvent::UpdateRequired,
                            xbemod_common::tr("notify.update_required_title"),
                            xbemod_common::tr("notify.update_required_detail"),
                            shot,
                            true,
                        );
                        if let Ok(mut ctrl) = self.control.lock() {
                            *ctrl = RunState::Stopped;
                        }
                        break;
                    }
                    let is_obstacle_stuck = e.chain().any(|cause| {
                        cause
                            .downcast_ref::<xbemod_common::XbeModError>()
                            .map(crate::screen::is_obstacle_stuck_xbemod_error)
                            .unwrap_or(false)
                    });
                    if is_obstacle_stuck {
                        if !self.package.is_empty()
                            && self.obstacle_stuck_restarts < MAX_OBSTACLE_COC_RESTARTS
                        {
                            self.obstacle_stuck_restarts += 1;
                            let attempt = self.obstacle_stuck_restarts;
                            tracing::warn!(
                                "Stuck on obstacle/unknown (restart CoC {}/{}): {e:#}",
                                attempt,
                                MAX_OBSTACLE_COC_RESTARTS
                            );
                            self.set_telemetry_step(&xbemod_common::tr_fmt(
                                "step.obstacle_restart",
                                &[
                                    ("attempt", &attempt.to_string()),
                                    ("max", &MAX_OBSTACLE_COC_RESTARTS.to_string()),
                                ],
                            ));
                            self.just_switched_account = false;
                            self.needs_converge = true;
                            self.village_diamond = None;
                            if let Err(re) = self.emulator.restart_app(&self.package).await {
                                tracing::warn!("restart_app during OBSTACLE_STUCK failed: {}", re);
                            } else {
                                self.sleep_responsive(Duration::from_secs(3)).await;
                            }
                            continue;
                        }
                        tracing::error!(
                            "Bot stopped automatically because it is still stuck on obstacle/unknown after {}x CoC restarts: {e:#}",
                            self.obstacle_stuck_restarts
                        );
                        let count_str = self.obstacle_stuck_restarts.to_string();
                        self.stop_reason = Some(xbemod_common::tr_fmt(
                            "notify.obstacle_stuck_reason",
                            &[("count", &count_str)],
                        ));
                        self.stop_is_fatal = true;
                        let shot = (!self.screenshot_path.as_os_str().is_empty())
                            .then(|| self.screenshot_path.clone());
                        let err_str = format!("{e:#}");
                        self.notifier.notify_error(
                            crate::notify::NotifyEvent::BotError,
                            xbemod_common::tr("notify.obstacle_stuck_title"),
                            &xbemod_common::tr_fmt(
                                "notify.obstacle_stuck_detail",
                                &[("count", &count_str), ("err", &err_str)],
                            ),
                            shot,
                            true,
                        );
                        if let Ok(mut ctrl) = self.control.lock() {
                            *ctrl = RunState::Stopped;
                        }
                        break;
                    }
                    tracing::error!("Error in main loop iteration: {e:#}");
                    if !self.screenshot_path.as_os_str().is_empty() {
                        if let Ok(fresh) = self.capture.capture(None).await {
                            let _ = fresh.save(&self.screenshot_path);
                        }
                    }
                    let shot = (!self.screenshot_path.as_os_str().is_empty())
                        .then(|| self.screenshot_path.clone());
                    self.notifier.notify_error(
                        crate::notify::NotifyEvent::BotError,
                        xbemod_common::tr("notify.main_loop_error_title"),
                        &format!("{e:#}"),
                        shot,
                        false,
                    );
                    self.just_switched_account = false;
                    self.sleep_responsive(Duration::from_secs(5)).await;
                }
            }
        }

        self.clear_pending_attack_screenshot();
        self.set_telemetry_step(xbemod_common::tr("step.stopped"));
        self.state = BotState::Stopped;
        let elapsed_secs = self.session_started.elapsed().as_secs();
        let reason = self
            .stop_reason
            .clone()
            .unwrap_or_else(|| xbemod_common::tr("notify.reason_manual").to_string());
        self.notifier
            .notify_bot_stopped(&reason, &self.attack_report, elapsed_secs, self.stop_is_fatal);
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

    /// Occasional short idle pause (3-8s) to break rigid robotic cadence between routines.
    async fn maybe_human_idle_pause(&mut self, context: &str) -> Option<bool> {
        let Some(ms) = crate::humanize::occasional_idle_pause_ms(&self.config.humanize) else {
            return None;
        };
        tracing::info!(
            "Humanize: occasional idle pause {:.1}s ({})",
            ms as f32 / 1000.0,
            context
        );
        self.set_telemetry_step(xbemod_common::tr("step.human_idle"));
        self.sleep_responsive(Duration::from_millis(ms)).await;
        self.check_abort()
    }

    /// Single iteration of the main loop.
    async fn main_loop_iteration(&mut self) -> Result<bool> {
        // 1. Pastikan emulator & CoC aktif
        self.sync_account_snapshots_to_telemetry();
        self.set_telemetry_step(xbemod_common::tr("step.check_emu_game"));
        self.ensure_ready().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        anyhow::ensure!(
            !self.screenshot_path.as_os_str().is_empty(),
            "screenshot_path belum diset pada Bot"
        );

        // 2. Pastikan berada di Main Village (menutup obstacles jika ada; recover jika freeze)
        self.set_telemetry_step(xbemod_common::tr("step.waiting_main"));
        self.ensure_main_village(Duration::from_secs(120)).await?;
        self.state = BotState::OnMainScreen;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 2.2. Jika switch akun di akhir putaran sebelumnya sempat gagal, selesaikan dulu (jangan attack ulang akun lama)
        if let Some((target_acc, target_cursor)) = self.pending_switch_target {
            tracing::warn!(
                "Resuming pending account switch to slot #{} before starting new routine...",
                target_acc
            );
            if let Some(cont) = self.apply_switch_to_account(target_acc, target_cursor, None).await? {
                return Ok(cont);
            }
            self.ensure_main_village(Duration::from_secs(120)).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 2.5. Opsional: pindah ke akun awal pilihan user (`start_account`) saat bot baru start
        if let Some(start_account) = self.pending_start_account {
            tracing::info!(
                "Initial account sync: switching to start account #{} before routine",
                start_account
            );
            crate::village::switch_account(self, start_account).await?;
            if let Some(pos) = self.switch_accounts.iter().position(|&x| x == start_account) {
                self.account_cursor = pos;
            }
            self.needs_converge = true;
            self.village_diamond = None;
            self.pending_start_account = None;
            self.last_village_report = None;
            self.main_wall_cache = None;
            self.bb_wall_cache = None;
            if let Ok(mut t) = self.telemetry.lock() {
                t.village_report = None;
            }
            self.sync_account_th_to_runtime(None);

            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }

            self.ensure_main_village(Duration::from_secs(120)).await?;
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
                "=== Running account slot #{} ({}/{}) ===",
                active_slot,
                self.account_cursor + 1,
                self.switch_accounts.len()
            );
        }

        self.cg_score_halted = false;
        self.maybe_refresh_preview().await;

        // 3. FirstCheck routine (MainScreen -> Converge -> VillageReport + TH -> Upgrade-if-halted + Re-converge)
        let (mut halted, upgraded_in_first_check, abort_cont) =
            self.first_check_routine().await?;
        if let Some(cont) = abort_cont {
            return Ok(cont);
        }

        // 4. Clan Chat awal (RequestCC <-> DonateCC dalam 1x buka chat; tetap jalan walau halt_attack aktif)
        if self.config.donate.request_enabled || self.config.donate.donate_enabled {
            self.set_telemetry_step(xbemod_common::tr("step.check_chat"));
            crate::donate::maybe_run_chat_routine(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        let mut did_attack = false;
        let cg_bypass_halt = halted
            && self.config.search.enabled
            && self.should_bypass_halt_for_cg();
        if !halted || cg_bypass_halt {
            if cg_bypass_halt {
                tracing::info!(
                    "FirstCheck: halted=true ({:?}), but Clan Games active & below limit -> continuing attack_loop for MV challenge.",
                    self.config.search.halt_attack_when
                );
            }
            // 5. Attack loop (1..=10x per cycle: Search -> Attack -> Request/Donate)
            let due_attack = self.config.search.enabled
                && self
                    .last_attack
                    .map(|t| t.elapsed() >= self.attack_interval)
                    .unwrap_or(true);
            if due_attack {
                let (attacked, mid_halted, atk_abort) = self.attack_loop(halted).await?;
                did_attack = attacked;
                if mid_halted {
                    halted = true;
                }
                if let Some(cont) = atk_abort {
                    return Ok(cont);
                }
            }
        } else {
            self.visit_attacks_done = 0;
            tracing::info!(
                "FirstCheck: halted=true (action={:?}); skipping attack this cycle.",
                self.config.search.halt_attack_action
            );
        }

        // 6. Collect resources (skip jika halted & skip_collect_when_full aktif)
        let skip_collect_full = halted && self.config.search.skip_collect_when_full;
        if skip_collect_full {
            tracing::info!("Skip Collect Resources: storage full (skip_collect_when_full=true).");
        }
        let should_collect = self.config.village.collect_enabled
            && !skip_collect_full
            && self
                .last_collect
                .map(|t| t.elapsed() >= self.collect_interval)
                .unwrap_or(true);
        if should_collect {
            if let Some(cont) = self.ensure_converged().await? {
                return Ok(cont);
            }
            self.set_telemetry_step(xbemod_common::tr("step.collect_resources"));
            collect_resources(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
            self.last_collect = Some(Instant::now());
        }

        self.maybe_check_chat_on_main_screen().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 7. Safe Housekeeping Tasks (shuffled when humanize.shuffle_housekeeping=true)
        let hk_order = crate::humanize::housekeeping_task_order(&self.config.humanize);
        if self.config.humanize.enabled && self.config.humanize.shuffle_housekeeping {
            tracing::debug!("Humanize: housekeeping order = {:?}", hk_order);
        }
        for task in hk_order {
            match task {
                crate::humanize::HousekeepingTask::Gembox => {
                    if self.config.village.collect_gembox
                        && is_cooldown_due(self.last_gembox_check, self.collect_interval, Instant::now())
                    {
                        self.set_telemetry_step(xbemod_common::tr("step.collect_gembox"));
                        let _ = crate::village::gembox::collect_gembox(self).await?;
                        self.last_gembox_check = Some(Instant::now());
                    }
                }
                crate::humanize::HousekeepingTask::ClearTombstones => {
                    if self.config.village.clear_tombstones
                        && is_cooldown_due(self.last_tombstones_check, self.collect_interval, Instant::now())
                    {
                        if let Some(cont) = self.ensure_converged().await? {
                            return Ok(cont);
                        }
                        self.check_clear_tombstones().await?;
                    }
                }
                crate::humanize::HousekeepingTask::CollectLootCart => {
                    if self.config.village.collect_loot_cart
                        && is_cooldown_due(self.last_loot_cart_check, self.collect_interval, Instant::now())
                    {
                        if let Some(cont) = self.ensure_converged().await? {
                            return Ok(cont);
                        }
                        self.check_collect_loot_cart().await?;
                    }
                }
                crate::humanize::HousekeepingTask::DailyBonus => {
                    self.check_daily_bonus().await?;
                }
                crate::humanize::HousekeepingTask::Achievements => {
                    self.check_achievements().await?;
                }
                crate::humanize::HousekeepingTask::ClanCapitalGold => {
                    self.collect_clan_capital_gold().await?;
                }
                crate::humanize::HousekeepingTask::ClearObstacles => {
                    self.check_clear_obstacles().await?;
                }
            }
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }
        self.check_free_magic_items().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }
        self.check_trader().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }
        self.maybe_check_chat_on_main_screen().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }
        if let Some(cont) = self.maybe_human_idle_pause("between-routines").await {
            return Ok(cont);
        }

        // 8. Check Wall Upgrade (duluan) lalu Auto-Upgrade terpadu (jalan jika baru selesai attack atau cooldown due)
        let upgrade_due = self
            .last_upgrade_check
            .map(|t| t.elapsed() >= self.upgrade_interval)
            .unwrap_or(true);
        let upgrade_window_due = did_attack || (!upgraded_in_first_check && upgrade_due);
        let mut ran_upgrade_end = false;
        if self.auto_upgrade_config.walls.enabled && upgrade_window_due {
            if self.run_wall_upgrade_phase().await? {
                ran_upgrade_end = true;
            }
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }
        if self.auto_upgrade_config.enabled && upgrade_window_due {
            if self.run_upgrade_phase().await? {
                ran_upgrade_end = true;
            }
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }
        if halted && ran_upgrade_end {
            let _ = self.recover_main_screen(Duration::from_secs(60)).await;
            let (still_halted, _) = self.check_storage_halted().await?;
            if !still_halted {
                tracing::info!("Post-upgrade: resources decreased; resetting halted=false before switch/halt.");
            }
            halted = still_halted;
        }

        self.maybe_check_chat_on_main_screen().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 8b. Clan Games routine (skip reopening if a challenge is active or switch already requested)
        if !self.cg_active_bb_challenge
            && !self.cg_active_mv_challenge
            && !self.cg_force_switch_requested
        {
            let _ = self
                .clan_games_routine(crate::clan_games::CgRunScope::BbOnly)
                .await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 9. Builder Base routine
        self.builderbase_routine().await?;
        self.maybe_check_chat_on_main_screen().await?;
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 9b. Clan Capital Raid routine
        self.capital_attack_routine().await?;

        // 9c. Best-effort pre-switch Clan Games purge (only when no active challenge & auto_purge enabled)
        if self.switch_accounts.len() > 1 {
            let _ = crate::clan_games::try_purge_before_switch(self).await?;
            if let Some(cont) = self.check_abort() {
                return Ok(cont);
            }
        }

        // 9d. Final chat/request check right before switching account (blind request check when switching)
        if self.switch_accounts.len() > 1 {
            if !self.in_chat_routine
                && (self.config.donate.request_enabled || self.config.donate.donate_enabled)
            {
                self.set_telemetry_step(xbemod_common::tr("step.check_chat"));
                crate::donate::run_pre_switch_chat_routine(self).await?;
            }
        } else {
            self.maybe_check_chat_on_main_screen().await?;
        }
        if let Some(cont) = self.check_abort() {
            return Ok(cont);
        }

        // 10. Switch account / eksekusi flag halted di ujung loop
        self.cg_force_switch_requested = false;
        if let Some(cont) = self.switch_or_halt_at_end(halted).await? {
            return Ok(cont);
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
                "Iteration done (sleeping {}s; next collect ~{}s, next upgrade check ~{}s)",
                self.cycle_interval.as_secs(),
                collect_rem,
                upgrade_rem
            );
        }

        self.cg_score_halted = false;
        self.maybe_refresh_preview().await;
        self.set_telemetry_step(xbemod_common::tr("step.waiting_next_cycle"));
        self.last_action = Instant::now();
        Ok(true)
    }
}

fn is_cooldown_due(last_run: Option<Instant>, interval: Duration, now: Instant) -> bool {
    last_run
        .map(|t| now.saturating_duration_since(t) >= interval)
        .unwrap_or(true)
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

    #[test]
    fn is_cooldown_due_respects_interval() {
        let base = Instant::now();
        let interval = Duration::from_secs(600);
        assert!(is_cooldown_due(None, interval, base));
        assert!(!is_cooldown_due(
            Some(base),
            interval,
            base + Duration::from_secs(599)
        ));
        assert!(is_cooldown_due(
            Some(base),
            interval,
            base + Duration::from_secs(600)
        ));
    }
}

struct LivePreviewSink {
    telemetry: Option<Arc<Mutex<BotTelemetry>>>,
    last_sent: Option<Instant>,
}

fn live_preview_sink() -> &'static Mutex<LivePreviewSink> {
    static SINK: std::sync::OnceLock<Mutex<LivePreviewSink>> = std::sync::OnceLock::new();
    SINK.get_or_init(|| {
        Mutex::new(LivePreviewSink {
            telemetry: None,
            last_sent: None,
        })
    })
}

struct LivePreviewSinkGuard;

impl LivePreviewSinkGuard {
    fn install(telemetry: Arc<Mutex<BotTelemetry>>) -> Self {
        if let Ok(mut g) = live_preview_sink().lock() {
            g.telemetry = Some(telemetry);
            g.last_sent = None;
        }
        Self
    }
}

impl Drop for LivePreviewSinkGuard {
    fn drop(&mut self) {
        if let Ok(mut g) = live_preview_sink().lock() {
            g.telemetry = None;
        }
    }
}

/// Piggyback live dashboard preview on already-captured frames, throttled to every 5s.
pub(crate) fn publish_live_preview_if_due(img: &xbemod_vision::Image) {
    const PREVIEW_INTERVAL: Duration = Duration::from_secs(5);
    let telemetry = {
        let Ok(mut g) = live_preview_sink().lock() else {
            return;
        };
        let Some(tel) = g.telemetry.as_ref().map(Arc::clone) else {
            return;
        };
        let due = g
            .last_sent
            .map(|t| t.elapsed() >= PREVIEW_INTERVAL)
            .unwrap_or(true);
        if !due {
            return;
        }
        g.last_sent = Some(Instant::now());
        tel
    };
    let thumb = image::imageops::resize(img, 320, 225, image::imageops::FilterType::Nearest);
    let (w, h) = (thumb.width(), thumb.height());
    let raw = thumb.into_raw();
    if let Ok(mut t) = telemetry.lock() {
        t.preview_rgba = Some((w, h, raw));
        t.preview_seq = t.preview_seq.wrapping_add(1);
    };
}