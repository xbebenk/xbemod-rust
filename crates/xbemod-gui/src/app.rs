//! egui ConfigApp implementation with modern sidebar, KPI dashboard, and styled log viewer.

use eframe::egui::{self, Margin, RichText, Rounding, Stroke};
use egui_phosphor::regular as icons;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use xbemod_common::{list_profiles, validate_config, BotConfig, Profile};
use xbemod_core::{Bot, BotTelemetry, CoCScreenConfig, RunState};
use xbemod_emulator::{
    build_cached_session, connect_mumu_session, connect_mumu_session_with_progress,
    detect_mumu_paths, detect_settings, get_window_rect, launch_mumu, set_renderer,
    set_resolution, set_window, stop_instance, CachedEmulatorEndpoint, EmulatorSessionConfig,
    EmulatorSettings, MuMuPaths, RendererMode,
};

use crate::theme::{
    apply_modern_theme, ACCENT, ACCENT_HOVER, BG_APP, BG_CARD, BG_CONTROL, BG_INPUT, BG_SIDEBAR,
    BORDER_SUBTLE, DANGER, DANGER_SOLID, INFO, SUCCESS, SUCCESS_SOLID, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY, WARNING,
};
use crate::widgets;

/// A single log entry shown in the Logs tab.
#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: String,
    pub message: String,
    pub time: String,
}

fn build_colored_log_job(msg: &str, base_color: egui::Color32, font_size: f32) -> egui::text::LayoutJob {
    let font = egui::FontId::monospace(font_size);
    let tokens: &[(&str, egui::Color32)] = &[
        ("[MISS]", DANGER),
        ("match=false", DANGER),
        ("-> false", DANGER),
        ("OUT_OF_BOUNDS", DANGER),
        ("OBSTACLE_STUCK", DANGER),
        ("OBSTACLE:", DANGER),
        ("UNKNOWN", DANGER),
        ("[LOW]", WARNING),
        ("[PROBE]", WARNING),
        ("near-miss", WARNING),
        ("COLLISION", WARNING),
        ("[HIT]", SUCCESS),
        ("[OK]", SUCCESS),
        ("match=true", SUCCESS),
        ("-> true", SUCCESS),
        ("MAIN SCREEN", SUCCESS),
        ("[IMAGE]", INFO),
        ("[OCR]", INFO),
        ("[PIXEL]", INFO),
        ("[CLICK-RECT]", INFO),
        ("[CLICK]", INFO),
        ("[SCREEN-TMPL]", INFO),
        ("(cached)", TEXT_MUTED),
    ];

    let mut job = egui::text::LayoutJob::default();
    let mut rest = msg;
    while !rest.is_empty() {
        let mut best: Option<(usize, usize, egui::Color32)> = None;
        for &(pat, col) in tokens {
            if let Some(pos) = rest.find(pat) {
                if best.map_or(true, |(bp, _, _)| pos < bp) {
                    best = Some((pos, pat.len(), col));
                }
            }
        }
        match best {
            Some((pos, len, col)) => {
                if pos > 0 {
                    job.append(
                        &rest[..pos],
                        0.0,
                        egui::TextFormat::simple(font.clone(), base_color),
                    );
                }
                job.append(
                    &rest[pos..pos + len],
                    0.0,
                    egui::TextFormat::simple(font.clone(), col),
                );
                rest = &rest[pos + len..];
            }
            None => {
                job.append(rest, 0.0, egui::TextFormat::simple(font.clone(), base_color));
                break;
            }
        }
    }
    job
}

static GLOBAL_LOGS: OnceLock<Arc<Mutex<Vec<LogEntry>>>> = OnceLock::new();
static LOG_LEVEL_HANDLER: OnceLock<Box<dyn Fn(bool) + Send + Sync>> = OnceLock::new();

/// Register a callback from the binary crate to switch runtime tracing verbosity (e.g. DEBUG toggle).
pub fn set_log_level_handler(handler: Box<dyn Fn(bool) + Send + Sync>) {
    let _ = LOG_LEVEL_HANDLER.set(handler);
}

fn apply_runtime_debug_flag(enabled: bool) {
    if let Some(cb) = LOG_LEVEL_HANDLER.get() {
        cb(enabled);
    }
}

/// Shared global log buffer connected to both GUI actions and `tracing` events.
pub fn global_log_buffer() -> Arc<Mutex<Vec<LogEntry>>> {
    GLOBAL_LOGS
        .get_or_init(|| Arc::new(Mutex::new(Vec::new())))
        .clone()
}

static GLOBAL_LOG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Monotonic sequence number incremented on every `push_global_log` (even after 1000-entry cap).
pub fn global_log_seq() -> u64 {
    GLOBAL_LOG_SEQ.load(std::sync::atomic::Ordering::Relaxed)
}

fn local_hms_now() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SysTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        extern "system" {
            fn GetLocalTime(st: *mut SysTime);
        }
        let mut st = SysTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
    }
    #[cfg(not(windows))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| {
                let s = d.as_secs() % 86400;
                format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
            })
            .unwrap_or_else(|_| "??:??:??".to_string())
    }
}

/// Append a log entry into the global GUI log buffer (capped at 1000 entries).
pub fn push_global_log(level: &str, message: &str) {
    let buf_arc = global_log_buffer();
    let mut buffer = buf_arc.lock().unwrap();
    let time = local_hms_now();
    buffer.push(LogEntry {
        level: level.to_string(),
        message: message.to_string(),
        time,
    });
    if buffer.len() > 1000 {
        buffer.remove(0);
    }
    GLOBAL_LOG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn init_bot_ocr_only(bot: &mut Bot) -> anyhow::Result<()> {
    let ocr_dir = std::path::Path::new("assets").join("ocr_symbols");
    let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
    let loaded = ocr.load_fonts_dir(&ocr_dir)?;
    tracing::debug!("Loaded {} OCR font folder(s) from {}", loaded, ocr_dir.display());
    ocr.min_confidence = 0.60;
    Ok(())
}

fn init_bot_assets(bot: &mut Bot) -> anyhow::Result<()> {
    let assets_dir = std::path::Path::new("assets");
    bot.auto_upgrade_assets = xbemod_core::auto_upgrade::assets::AutoUpgradeAssets::load(
        &assets_dir.join("templates").join("auto_upgrade"),
    );
    bot.attack_assets = xbemod_core::attack::AttackBarAssets::load(
        &assets_dir.join("templates").join("attack_bar"),
    );
    init_bot_ocr_only(bot)
}

/// Mutable UI state for the Emulator tab.
pub struct EmulatorTabState {
    pub instance: String,
    pub status: String,
    pub detected: Option<EmulatorSettings>,
    pub window: Option<(i32, i32, u32, u32)>,
    pub res_w: u32,
    pub res_h: u32,
    pub res_dpi: u32,
    pub renderer: String,
    pub density: u32,
    pub new_name: String,
    pub win_x: i32,
    pub win_y: i32,
    pub win_w: u32,
    pub win_h: u32,
    pub pending: bool,
    pub rx: Option<std::sync::mpsc::Receiver<String>>,
}

impl Default for EmulatorTabState {
    fn default() -> Self {
        Self {
            instance: "0".to_string(),
            status: String::new(),
            detected: None,
            window: None,
            res_w: 1080,
            res_h: 760,
            res_dpi: 160,
            renderer: "vk".to_string(),
            density: 160,
            new_name: String::new(),
            win_x: 0,
            win_y: 0,
            win_w: 1080,
            win_h: 720,
            pending: false,
            rx: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisionTarget {
    Screen,
    Village,
    BuilderBase,
    Attack,
    Upgrade,
    Donate,
    Capital,
    ClanGames,
    Lab,
}

struct VisionTaskResult {
    target: VisionTarget,
    level: &'static str,
    status: String,
    log: Option<String>,
    scenery: Option<String>,
    detected_th: Option<(u8, u8)>,
}

impl VisionTaskResult {
    fn ok(target: VisionTarget, status: String) -> Self {
        Self {
            target,
            level: "INFO",
            log: Some(format!("VisionTester: {}", status)),
            status,
            scenery: None,
            detected_th: None,
        }
    }

    fn err(target: VisionTarget, msg: String) -> Self {
        Self {
            target,
            level: "ERROR",
            log: Some(format!("VisionTester: {}", msg)),
            status: msg,
            scenery: None,
            detected_th: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct VisionSessionKey {
    emulator: String,
    install_dir: String,
    adb_path: String,
    shared_folder_path: Option<PathBuf>,
    instance: String,
    package_name: String,
    input_mode: xbemod_common::InputMode,
    use_shared_folder_capture: bool,
    skip_disk_screenshot: bool,
}

impl VisionSessionKey {
    fn from_cfg(cfg: &EmulatorSessionConfig) -> Self {
        Self {
            emulator: cfg.emulator.clone(),
            install_dir: cfg.install_dir.clone(),
            adb_path: cfg.adb_path.clone(),
            shared_folder_path: cfg.shared_folder_path.clone(),
            instance: cfg.instance.trim().to_string(),
            package_name: cfg.package_name.clone(),
            input_mode: cfg.input_mode,
            use_shared_folder_capture: cfg.use_shared_folder_capture,
            skip_disk_screenshot: cfg.skip_disk_screenshot,
        }
    }
}

/// Format GUI window caption: `<profile> - <emulator> - <instance> | xbeMod v<version> - CoC`.
pub fn format_window_title(profile_name: &str, emulator: &str, instance: &str) -> String {
    let prof = if profile_name.trim().is_empty() {
        "xbemod"
    } else {
        profile_name.trim()
    };
    let emu = if emulator.trim().is_empty() {
        "MuMu"
    } else {
        emulator.trim()
    };
    let inst = if instance.trim().is_empty() {
        "0"
    } else {
        instance.trim()
    };
    format!(
        "{} - {} - {} | xbeMod v{} - CoC",
        prof,
        emu,
        inst,
        env!("CARGO_PKG_VERSION")
    )
}

#[derive(Clone, Debug)]
struct LockAlertModal {
    title: String,
    message: String,
    show_open_emulator_btn: bool,
}

struct VisionTaskOutcome {
    result: VisionTaskResult,
    new_cache: Option<(VisionSessionKey, CachedEmulatorEndpoint)>,
    invalidate_cache: bool,
}

/// The main configuration application.
pub struct ConfigApp {
    pub profile: Option<Profile>,
    pub config: BotConfig,
    pub active_tab: usize,
    pub running: bool,
    pub stopping: bool,
    pub paused: bool,
    pub emu_hidden: bool,
    pub log_buffer: Arc<Mutex<Vec<LogEntry>>>,
    pub show_window: bool,
    tray: Option<crate::tray::TrayController>,
    pub emu: EmulatorTabState,
    pub bot_control: Option<Arc<Mutex<RunState>>>,
    pub sidebar_collapsed: bool,
    pub log_collapsed: bool,
    pub log_filter: String,
    pub log_show_info: bool,
    pub log_show_warn: bool,
    pub log_show_error: bool,
    pub log_show_debug: bool,
    pub log_wrap: bool,
    pub log_auto_scroll: bool,
    pub log_font_size: f32,
    last_log_seq: u64,
    last_log_max_offset: f32,
    hovered_log_row: Option<usize>,
    pub vision_status: String,
    pub vision_village_dry_run: bool,
    pub vision_switch_account_slot: u32,
    pub vision_gembox_margin_x: i32,
    pub vision_gembox_margin_y: i32,
    pub vision_obs_normal: bool,
    pub vision_obs_event: bool,
    pub vision_obs_stone: bool,
    pub vision_obs_min_conf: f32,
    pub vision_builderbase_status: String,
    pub vision_builderbase_collect_tap: bool,
    pub vision_builderbase_obstacles_stone: bool,
    pub vision_builderbase_upgrade_dry_run: bool,
    pub vision_capital_status: String,
    pub vision_clan_games_status: String,
    pub vision_cg_probe_start: bool,
    pub vision_cg_auto_trash: bool,
    pub vision_cg_tap_new_challenge: bool,
    pub vision_capital_pan_before_scan: bool,
    pub vision_capital_raid_dry_run: bool,
    pub vision_screen_status: String,
    pub vision_lab: crate::vision_lab_ui::VisionLabState,
    pub vision_attack_status: String,
    pub vision_upgrade_status: String,
    pub vision_upgrade_dry_run: bool,
    pub vision_donate_include_request: bool,
    pub vision_donate_status: String,
    pub vision_scenery: String,
    pub vision_all_sceneries: bool,
    pub vision_category: usize,
    vision_pending: bool,
    vision_control: Option<Arc<Mutex<RunState>>>,
    vision_rx: Option<std::sync::mpsc::Receiver<VisionTaskOutcome>>,
    cached_vision_session: Option<(VisionSessionKey, CachedEmulatorEndpoint)>,
    pub profiles_dir: PathBuf,
    pub new_profile_name: String,
    pub config_status: String,
    pub config_status_err: bool,
    pub adb_shell_status: String,
    pub prefs_dir_input: String,
    pub prefs_relaunch: bool,
    pub prefs_pending: bool,
    pub prefs_status: String,
    pub prefs_status_err: bool,
    prefs_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    pub notify_test_pending: bool,
    pub notify_test_status: String,
    pub notify_test_err: bool,
    notify_test_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    last_window_state: Option<crate::WindowState>,
    last_window_save: Option<std::time::Instant>,
    window_state_dirty: bool,
    pub(crate) list_drafts: HashMap<String, String>,
    pub(crate) bot_telemetry: Option<Arc<Mutex<BotTelemetry>>>,
    last_telemetry_key: Option<(String, String, String)>,
    preview_texture: Option<egui::TextureHandle>,
    preview_seq: u64,
    idle_preview_rgba: Option<(u32, u32, Vec<u8>)>,
    idle_adb_serial: String,
    preview_dirty: bool,
    last_attack_report: Option<xbemod_core::SessionLootReport>,
    last_accounts_snapshot: Vec<xbemod_core::AccountRuntimeSnapshot>,
    last_village_report: Option<xbemod_core::village::report::VillageReport>,
    last_session_elapsed_secs: u64,
    last_active_account: Option<u32>,
    last_run_was_single_account: bool,
    attack_report_filter_account: Option<u32>,
    profile_lock: Option<xbemod_common::InstanceLockGuard>,
    lock_alert_modal: Option<LockAlertModal>,
    cg_challenge_search: String,
    last_window_title: String,
    update_checker: crate::update_check::UpdateCheckerState,
    auto_start_deadline: Option<std::time::Instant>,
    rt: tokio::runtime::Runtime,
}

struct NavItem {
    section: Option<&'static str>,
    icon: &'static str,
    title: &'static str,
    subtitle: &'static str,
}

const NAV_DASHBOARD: usize = 0;
const NAV_LOGS: usize = 1;
const NAV_ATTACK_REPORT: usize = 2;
const NAV_ACCOUNTS: usize = 3;
const NAV_EMULATOR: usize = 12;
const NAV_ABOUT: usize = 14;

const NAV: &[NavItem] = &[
    NavItem {
        section: Some("nav.section.monitor"),
        icon: icons::HOUSE,
        title: "nav.dashboard.title",
        subtitle: "nav.dashboard.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::TERMINAL_WINDOW,
        title: "nav.logs.title",
        subtitle: "nav.logs.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::COINS,
        title: "nav.attack_report.title",
        subtitle: "nav.attack_report.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::USER,
        title: "nav.accounts.title",
        subtitle: "nav.accounts.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::SCAN,
        title: "nav.vision.title",
        subtitle: "nav.vision.subtitle",
    },
    NavItem {
        section: Some("nav.section.automation"),
        icon: icons::TREE,
        title: "nav.village.title",
        subtitle: "nav.village.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::COMPASS,
        title: "nav.builder_base.title",
        subtitle: "nav.builder_base.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::SPARKLE,
        title: "nav.clan_games.title",
        subtitle: "nav.clan_games.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::SWORD,
        title: "nav.attack_search.title",
        subtitle: "nav.attack_search.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::HAMMER,
        title: "nav.upgrades.title",
        subtitle: "nav.upgrades.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::SHIELD,
        title: "nav.donate.title",
        subtitle: "nav.donate.subtitle",
    },
    NavItem {
        section: Some("nav.section.system"),
        icon: icons::SLIDERS,
        title: "nav.general_accounts.title",
        subtitle: "nav.general_accounts.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::MONITOR,
        title: "nav.emulator.title",
        subtitle: "nav.emulator.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::CPU,
        title: "nav.notify_advanced.title",
        subtitle: "nav.notify_advanced.subtitle",
    },
    NavItem {
        section: None,
        icon: icons::INFO,
        title: "nav.about.title",
        subtitle: "nav.about.subtitle",
    },
];

const PROFILES_DIR: &str = "Profiles";

impl ConfigApp {
    pub fn new(cc: &eframe::CreationContext<'_>, profile: Option<Profile>) -> Self {
        let initial_sidebar_collapsed = profile
            .as_ref()
            .and_then(|p| crate::load_window_state_for_profile(&p.root))
            .map(|ws| ws.sidebar_collapsed)
            .unwrap_or(false);
        apply_modern_theme(&cc.egui_ctx);
        let config = profile
            .as_ref()
            .map(|p| p.config.clone())
            .unwrap_or_default();
        xbemod_common::set_current_language(config.general.language);
        let mut emu = EmulatorTabState::default();
        if let Some(p) = &profile {
            emu.instance = p.config.general.instance.clone();
            xbemod_common::set_logs_dir(&p.logs_path);
        }
        let profiles_dir = profile
            .as_ref()
            .and_then(|p| p.root.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(PROFILES_DIR));
        let active_name = profile
            .as_ref()
            .map(|p| p.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| config.general.profile_name.clone());
        let _prefs_dir_input = Self::default_prefs_dir(&profiles_dir, &active_name)
            .to_string_lossy()
            .to_string();
        let log_show_debug = config.general.debug_log;
        apply_runtime_debug_flag(log_show_debug);
        let hwnd: Option<isize> = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|wh| match wh.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            })
        };
        let tray = crate::tray::TrayController::try_new(cc.egui_ctx.clone(), hwnd);

        let mut app = Self {
            profile,
            config,
            active_tab: NAV_DASHBOARD,
            running: false,
            stopping: false,
            paused: false,
            emu_hidden: false,
            log_buffer: global_log_buffer(),
            show_window: true,
            tray,
            emu,
            bot_control: None,
            sidebar_collapsed: initial_sidebar_collapsed,
            log_collapsed: false,
            log_filter: String::new(),
            log_show_info: true,
            log_show_warn: true,
            log_show_error: true,
            log_show_debug,
            log_wrap: true,
            log_auto_scroll: true,
            log_font_size: 12.0,
            last_log_seq: 0,
            last_log_max_offset: 0.0,
            hovered_log_row: None,
            vision_status: String::new(),
            vision_village_dry_run: true,
            vision_switch_account_slot: 1,
            vision_gembox_margin_x: xbemod_core::village::gembox::DEFAULT_GEMBOX_MARGIN_X,
            vision_gembox_margin_y: xbemod_core::village::gembox::DEFAULT_GEMBOX_MARGIN_Y,
            vision_obs_normal: true,
            vision_obs_event: false,
            vision_obs_stone: false,
            vision_obs_min_conf: xbemod_core::village::obstacles::OBSTACLE_MIN_CONF,
            vision_builderbase_status: String::new(),
            vision_builderbase_collect_tap: false,
            vision_builderbase_obstacles_stone: false,
            vision_builderbase_upgrade_dry_run: true,
            vision_capital_status: String::new(),
            vision_clan_games_status: String::new(),
            vision_cg_probe_start: false,
            vision_cg_auto_trash: false,
            vision_cg_tap_new_challenge: false,
            vision_capital_pan_before_scan: true,
            vision_capital_raid_dry_run: true,
            vision_screen_status: String::new(),
            vision_lab: crate::vision_lab_ui::VisionLabState::default(),
            vision_attack_status: String::new(),
            vision_upgrade_status: String::new(),
            vision_upgrade_dry_run: false,
            vision_donate_include_request: false,
            vision_donate_status: String::new(),
            vision_scenery: String::new(),
            vision_all_sceneries: true,
            vision_category: 0,
            vision_pending: false,
            vision_control: None,
            vision_rx: None,
            cached_vision_session: None,
            profiles_dir,
            new_profile_name: String::new(),
            config_status: String::new(),
            config_status_err: false,
            adb_shell_status: String::new(),
            prefs_dir_input: String::new(),
            prefs_relaunch: true,
            prefs_pending: false,
            prefs_status: String::new(),
            prefs_status_err: false,
            prefs_rx: None,
            notify_test_pending: false,
            notify_test_status: String::new(),
            notify_test_err: false,
            notify_test_rx: None,
            last_window_state: None,
            last_window_save: None,
            window_state_dirty: false,
            list_drafts: HashMap::new(),
            bot_telemetry: None,
            last_telemetry_key: None,
            preview_texture: None,
            preview_seq: 0,
            idle_preview_rgba: None,
            idle_adb_serial: String::new(),
            preview_dirty: false,
            last_attack_report: None,
            last_accounts_snapshot: Vec::new(),
            last_village_report: None,
            last_session_elapsed_secs: 0,
            last_active_account: None,
            last_run_was_single_account: false,
            attack_report_filter_account: None,
            profile_lock: None,
            lock_alert_modal: None,
            cg_challenge_search: String::new(),
            last_window_title: String::new(),
            update_checker: crate::update_check::UpdateCheckerState::new(),
            auto_start_deadline: None,
            rt: tokio::runtime::Runtime::new().expect("failed to build tokio runtime"),
        };
        if app.config.scheduler.auto_start {
            let secs = app.config.scheduler.auto_start_delay_secs.max(1);
            app.auto_start_deadline =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(secs));
            tracing::info!("GUI: Auto-Start armed (countdown={}s)", secs);
        }
        app.sync_emulator_visibility();
        app
    }

    pub fn new_with_startup(
        cc: &eframe::CreationContext<'_>,
        startup: xbemod_common::GuiProfileStartup,
    ) -> Self {
        let mut app = Self::new(cc, Some(startup.profile));
        app.profile_lock = Some(startup.lock);
        if let Some(from) = startup.redirected_from {
            let active = app
                .profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let detail = if startup.created_new {
                xbemod_common::tr_fmt(
                    "modals.redirected_created",
                    &[("from", &from), ("active", &active)],
                )
            } else {
                xbemod_common::tr_fmt(
                    "modals.redirected_existing",
                    &[("from", &from), ("active", &active)],
                )
            };
            app.add_log(
                "WARN",
                &xbemod_common::tr_fmt(
                    "modals.redirected_log",
                    &[("from", &from), ("active", &active)],
                ),
            );
            app.set_config_status(
                xbemod_common::tr_fmt(
                    "modals.redirected_status",
                    &[("active", &active), ("from", &from)],
                ),
                false,
            );
            app.lock_alert_modal = Some(LockAlertModal {
                title: xbemod_common::tr("modals.multi_instance_title").to_string(),
                message: detail,
                show_open_emulator_btn: true,
            });
        }
        app
    }

    pub(crate) fn set_config_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.config_status = msg.into();
        self.config_status_err = is_err;
    }

    pub(crate) fn add_log(&self, level: &str, message: &str) {
        if message.starts_with("VisionTester") {
            match level {
                "ERROR" => tracing::error!("{}", message),
                "WARN" => tracing::warn!("{}", message),
                _ => tracing::info!("{}", message),
            }
            return;
        }
        let mut buffer = self.log_buffer.lock().unwrap();
        let time = local_hms_now();
        buffer.push(LogEntry {
            level: level.to_string(),
            message: message.to_string(),
            time,
        });
        if buffer.len() > 1000 {
            buffer.remove(0);
        }
    }

    /// Keep `self.config.general.instance` synchronized with `self.emu.instance`.
    pub(crate) fn sync_instance_to_config(&mut self) {
        self.config.general.instance = self.emu.instance.trim().to_string();
    }

    /// Build a validated Profile reflecting the current in-memory GUI `self.config`.
    pub(crate) fn build_runtime_profile(&mut self) -> anyhow::Result<Profile> {
        self.sync_instance_to_config();
        validate_config(&self.config)?;
        let mut profile = self
            .profile
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no profile loaded"))?;
        profile.config = self.config.clone();
        Ok(profile)
    }

    /// Build an `EmulatorSessionConfig` from current GUI `self.config.general`.
    fn session_config_from_gui(&mut self) -> EmulatorSessionConfig {
        self.sync_instance_to_config();
        let mut sess_cfg = EmulatorSessionConfig::from(&self.config.general);
        let use_shared = self
            .config
            .general
            .background_mode
            .eq_ignore_ascii_case("SharedFolder");
        sess_cfg.use_shared_folder_capture = use_shared;
        sess_cfg.skip_disk_screenshot = !use_shared;
        sess_cfg.headless = self.config.advanced.headless;
        sess_cfg
    }

    /// Save `self.config` to the active profile (or create one from `profile_name`).
    pub(crate) fn save_current_profile(&mut self) -> anyhow::Result<()> {
        self.sync_instance_to_config();
        validate_config(&self.config)?;
        if !self.running
            && xbemod_common::is_emulator_in_use(
                &self.profiles_dir,
                &self.config.general.emulator,
                &self.config.general.instance,
            )
        {
            let msg = xbemod_common::tr_fmt(
                "modals.emulator_conflict_msg",
                &[
                    ("emulator", &self.config.general.emulator),
                    ("instance", &self.config.general.instance),
                ],
            );
            self.lock_alert_modal = Some(LockAlertModal {
                title: xbemod_common::tr("modals.emulator_conflict_title").to_string(),
                message: msg.clone(),
                show_open_emulator_btn: true,
            });
            anyhow::bail!(msg);
        }

        let mut profile = match self.profile.take() {
            Some(p) => p,
            None => Profile::load(self.profiles_dir.join(&self.config.general.profile_name))?,
        };
        self.config.general.profile_name = profile.name.clone();
        profile.config = self.config.clone();
        profile.save()?;
        let name = profile.name.clone();
        let path = profile.config_path.display().to_string();
        self.profile = Some(profile);

        let msg = xbemod_common::tr_fmt("modals.saved_log", &[("name", &name), ("path", &path)]);
        self.add_log("INFO", &msg);
        self.set_config_status(
            xbemod_common::tr_fmt("modals.saved_status", &[("path", &path)]),
            false,
        );
        Ok(())
    }

    /// Persist the last active multi-account slot as `start_account` when the bot stops.
    ///
    /// Only updates `profile.config.general.start_account` on disk so unsaved edits to
    /// other fields are left untouched and no emulator-conflict modal is triggered.
    fn sync_start_account_from_last_active(&mut self) {
        if self.config.general.switch_accounts.is_empty() {
            return;
        }
        let Some(slot) = self.last_active_account else {
            return;
        };
        if !self.config.general.switch_accounts.contains(&slot) {
            return;
        }
        if self.config.general.start_account == Some(slot) {
            return;
        }
        self.config.general.start_account = Some(slot);
        if let Some(profile) = self.profile.as_mut() {
            profile.config.general.start_account = Some(slot);
            if let Err(e) = profile.save() {
                tracing::warn!(
                    "Failed to persist start_account={} after stop: {}",
                    slot,
                    e
                );
            } else {
                tracing::info!(
                    "Auto-synced start_account to last active slot #{} and saved to config",
                    slot
                );
            }
        }
    }

    /// Create and select a brand-new profile folder with `config.toml`.
    pub(crate) fn create_profile(&mut self, name: &str) -> anyhow::Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            anyhow::bail!("profile name must not be empty");
        }
        let target = self.profiles_dir.join(trimmed);
        if target.join("config.toml").exists() {
            anyhow::bail!("profile '{}' already exists", trimmed);
        }
        let Some(new_lock) = xbemod_common::try_acquire_profile_lock(&target)? else {
            anyhow::bail!("profile '{}' sedang digunakan oleh instance lain", trimmed);
        };
        let mut profile = Profile::load(&target)?;
        profile.config.general.profile_name = trimmed.to_string();
        profile.save()?;
        self.emu.instance = profile.config.general.instance.clone();
        self.config = profile.config.clone();
        xbemod_common::set_current_language(self.config.general.language);
        xbemod_common::set_logs_dir(&profile.logs_path);
        self.profile_lock = Some(new_lock);
        self.profile = Some(profile);
        let msg = xbemod_common::tr_fmt("modals.created_log", &[("name", trimmed)]);
        self.add_log("INFO", &msg);
        self.set_config_status(msg, false);
        Ok(())
    }

    /// Build a lightweight one-shot Bot (no heavy template loading) for Vision Tester / village actions.
    fn make_action_bot(&mut self) -> anyhow::Result<Bot> {
        self.make_action_bot_with(false, false)
    }

    fn matching_vision_cache(
        &self,
        sess_cfg: &EmulatorSessionConfig,
    ) -> Option<CachedEmulatorEndpoint> {
        let key = VisionSessionKey::from_cfg(sess_cfg);
        self.cached_vision_session
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, ep)| ep.clone())
    }

    fn make_action_bot_with(&mut self, load_ocr: bool, load_attack_bar: bool) -> anyhow::Result<Bot> {
        let profile = self.build_runtime_profile()?;
        let sess_cfg = self.session_config_from_gui();
        if !self.running
            && xbemod_common::is_emulator_in_use(
                &self.profiles_dir,
                &sess_cfg.emulator,
                &sess_cfg.instance,
            )
        {
            anyhow::bail!(
                "Emulator {} instance {} sedang dijalankan oleh instance lain!",
                sess_cfg.emulator,
                sess_cfg.instance
            );
        }

        let session = if let Some(ep) = self.matching_vision_cache(&sess_cfg) {
            build_cached_session(&ep, &sess_cfg)
        } else {
            let s = self.rt.block_on(connect_mumu_session(&sess_cfg))?;
            if let Ok(ep) = CachedEmulatorEndpoint::from_session(&s, &sess_cfg) {
                self.cached_vision_session = Some((VisionSessionKey::from_cfg(&sess_cfg), ep));
            }
            s
        };
        let mut bot = Bot::new(profile, session.emulator, session.capture);
        bot.package = session.package;
        bot.screenshot_path = session.screenshot_path;
        bot.screen_cfg = CoCScreenConfig::default();
        if load_ocr {
            init_bot_ocr_only(&mut bot)?;
        }
        if load_attack_bar {
            let dir = std::path::Path::new("assets").join("templates").join("attack_bar");
            bot.attack_assets = xbemod_core::attack::AttackBarAssets::load(&dir);
        }
        Ok(bot)
    }

    fn dispatch_vision_lab_action(&mut self, action: crate::vision_lab_ui::LabAction) {
        use crate::vision_lab_ui::LabAction;
        match action {
            LabAction::OpenDebugDir => {
                self.open_logs_subdir(Some(xbemod_core::vision_lab::LAB_DEBUG_SUBDIR));
            }
            LabAction::OcrProbe(req) => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    true,
                    false,
                    "Running OCR Probe...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_ocr_probe(&mut b, req).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::TemplateProbe(req) => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Running Template Probe...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_template_probe(&mut b, req).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::TemplateGroupProbe(req) => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Scanning Template Group...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_template_group_probe(&mut b, req).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::ColorProbe(req) => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Running Color Probe...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_color_probe(&mut b, req).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::SaveScreenshot => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Saving full screenshot...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_save_screenshot(&mut b).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::SaveCrop { x, y, w, h } => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Saving ROI crop...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_save_crop(&mut b, x, y, w, h).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::Tap { x, y, times, delay_ms } => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Running Tap test...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_tap(&mut b, x, y, times, delay_ms).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::Swipe { x1, y1, x2, y2, duration_ms } => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Running Swipe test...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_swipe(&mut b, x1, y1, x2, y2, duration_ms).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::ClickAway => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Running ClickAway...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_click_away(&mut b).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
            LabAction::Back => {
                self.spawn_vision_task(
                    VisionTarget::Lab,
                    false,
                    false,
                    "Sending Back key...",
                    move |mut b| async move {
                        let msg = xbemod_core::vision_lab::lab_back(&mut b).await?;
                        Ok(VisionTaskResult::ok(VisionTarget::Lab, msg))
                    },
                );
            }
        }
    }

    fn apply_vision_status(&mut self, target: VisionTarget, status: String) {
        match target {
            VisionTarget::Screen => self.vision_screen_status = status,
            VisionTarget::Village => self.vision_status = status,
            VisionTarget::BuilderBase => self.vision_builderbase_status = status,
            VisionTarget::Attack => self.vision_attack_status = status,
            VisionTarget::Upgrade => self.vision_upgrade_status = status,
            VisionTarget::Donate => self.vision_donate_status = status,
            VisionTarget::Capital => self.vision_capital_status = status,
            VisionTarget::ClanGames => self.vision_clan_games_status = status,
            VisionTarget::Lab => self.vision_lab.status = status,
        }
    }

    fn spawn_vision_task<F, Fut>(
        &mut self,
        target: VisionTarget,
        load_ocr: bool,
        load_attack_bar: bool,
        running_label: &str,
        work: F,
    ) where
        F: FnOnce(Bot) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<VisionTaskResult>>,
    {
        if self.running || self.vision_pending {
            return;
        }
        let profile = match self.build_runtime_profile() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("error: {}", e);
                self.add_log("ERROR", &msg);
                self.apply_vision_status(target, msg);
                return;
            }
        };
        let sess_cfg = self.session_config_from_gui();
        let sess_key = VisionSessionKey::from_cfg(&sess_cfg);
        let cached_ep = self.matching_vision_cache(&sess_cfg);
        let rt_handle = self.rt.handle().clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.vision_rx = Some(rx);
        let vision_ctrl = Arc::new(Mutex::new(RunState::Running));
        self.vision_control = Some(Arc::clone(&vision_ctrl));
        self.vision_pending = true;
        self.apply_vision_status(target, running_label.to_string());

        std::thread::spawn(move || {
            let used_cache = cached_ep.is_some();
            let out = rt_handle.block_on(async move {
                let (session, new_ep) = match cached_ep {
                    Some(ep) => (build_cached_session(&ep, &sess_cfg), None),
                    None => {
                        let s = connect_mumu_session(&sess_cfg).await?;
                        let ep = CachedEmulatorEndpoint::from_session(&s, &sess_cfg).ok();
                        (s, ep)
                    }
                };
                let mut bot = Bot::new(profile, session.emulator, session.capture);
                bot.control = Arc::clone(&vision_ctrl);
                bot.package = session.package;
                bot.screenshot_path = session.screenshot_path;
                bot.screen_cfg = CoCScreenConfig::default();
                if load_ocr {
                    init_bot_ocr_only(&mut bot)?;
                }
                if matches!(target, VisionTarget::Upgrade | VisionTarget::BuilderBase) {
                    let dir = std::path::Path::new("assets").join("templates").join("auto_upgrade");
                    bot.auto_upgrade_assets =
                        xbemod_core::auto_upgrade::assets::AutoUpgradeAssets::load(&dir);
                }
                if load_attack_bar {
                    let dir = std::path::Path::new("assets").join("templates").join("attack_bar");
                    bot.attack_assets = xbemod_core::attack::AttackBarAssets::load(&dir);
                }
                if *vision_ctrl.lock().unwrap() == RunState::Stopped {
                    anyhow::bail!("Vision test dihentikan oleh user.");
                }
                let res = xbemod_core::control::scope_control(
                    Arc::clone(&vision_ctrl),
                    work(bot),
                )
                .await?;
                Ok::<_, anyhow::Error>((res, new_ep))
            });
            let outcome = match out {
                Ok((r, new_ep)) => VisionTaskOutcome {
                    result: r,
                    new_cache: new_ep.map(|ep| (sess_key, ep)),
                    invalidate_cache: false,
                },
                Err(e) => {
                    let msg = if used_cache {
                        format!(
                            "error: {} — pastikan MuMu & CoC ready (cache di-reset, klik ulang untuk reconnect)",
                            e
                        )
                    } else {
                        format!("error: {}", e)
                    };
                    VisionTaskOutcome {
                        result: VisionTaskResult::err(target, msg),
                        new_cache: None,
                        invalidate_cache: used_cache,
                    }
                }
            };
            let _ = tx.send(outcome);
        });
    }

    fn profile_names(&self) -> Vec<String> {
        list_profiles(&self.profiles_dir).unwrap_or_default()
    }

    fn set_debug_log_enabled(&mut self, enabled: bool) {
        self.log_show_debug = enabled;
        self.config.general.debug_log = enabled;
        apply_runtime_debug_flag(enabled);
        if let Some(profile) = &mut self.profile {
            profile.config.general.debug_log = enabled;
            if let Err(e) = profile.save() {
                tracing::warn!("Failed to save debug_log to profile: {}", e);
            }
        }
    }

    pub(crate) fn set_ui_language(&mut self, lang: xbemod_common::UiLanguage) {
        self.config.general.language = lang;
        xbemod_common::set_current_language(lang);
        if let Some(profile) = &mut self.profile {
            profile.config.general.language = lang;
            if let Err(e) = profile.save() {
                tracing::warn!("Failed to save UI language to profile: {}", e);
            }
        }
    }

    pub(crate) fn default_prefs_dir(profiles_dir: &std::path::Path, profile_name: &str) -> PathBuf {
        let name = if profile_name.trim().is_empty() {
            "xbemod"
        } else {
            profile_name.trim()
        };
        profiles_dir.join(name).join("shared_prefs")
    }

    pub(crate) fn reset_prefs_dir_to_profile(&mut self) {
        let active = self
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.config.general.profile_name.clone());
        self.prefs_dir_input = Self::default_prefs_dir(&self.profiles_dir, &active)
            .to_string_lossy()
            .to_string();
    }

    fn reload_profile(&mut self, name: &str) {
        if self.profile.as_ref().map(|p| p.name.as_str()) == Some(name) {
            return;
        }
        let target_dir = self.profiles_dir.join(name);
        let new_lock = match xbemod_common::try_acquire_profile_lock(&target_dir) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                let msg = xbemod_common::tr_fmt("modals.profile_in_use_msg", &[("name", name)]);
                self.add_log("WARN", &msg);
                self.set_config_status(msg.clone(), true);
                self.lock_alert_modal = Some(LockAlertModal {
                    title: xbemod_common::tr("modals.profile_in_use_title").to_string(),
                    message: msg,
                    show_open_emulator_btn: false,
                });
                return;
            }
            Err(e) => {
                let msg = xbemod_common::tr_fmt(
                    "modals.lock_error",
                    &[("name", name), ("err", &e.to_string())],
                );
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
                return;
            }
        };

        let prev_name = self
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| self.config.general.profile_name.clone());
        let prev_default = Self::default_prefs_dir(&self.profiles_dir, &prev_name)
            .to_string_lossy()
            .to_string();
        let keep_following = self.prefs_dir_input.trim().is_empty()
            || self.prefs_dir_input.trim() == prev_default;

        match Profile::load(&target_dir) {
            Ok(p) => {
                self.emu.instance = p.config.general.instance.clone();
                if keep_following {
                    self.prefs_dir_input = Self::default_prefs_dir(&self.profiles_dir, &p.name)
                        .to_string_lossy()
                        .to_string();
                }
                self.log_show_debug = p.config.general.debug_log;
                apply_runtime_debug_flag(self.log_show_debug);
                self.config = p.config.clone();
                xbemod_common::set_current_language(self.config.general.language);
                xbemod_common::set_current_language(self.config.general.language);
                self.flush_window_state();
                let next_sidebar_collapsed = crate::load_window_state_for_profile(&p.root)
                    .map(|ws| ws.sidebar_collapsed);
                xbemod_common::set_logs_dir(&p.logs_path);
                self.profile_lock = Some(new_lock);
                self.profile = Some(p);
                if let Some(collapsed) = next_sidebar_collapsed {
                    self.sidebar_collapsed = collapsed;
                }
                self.window_state_dirty = false;
                self.sync_emulator_visibility();
                let msg = xbemod_common::tr_fmt("modals.loaded_log", &[("name", name)]);
                self.add_log("INFO", &msg);
                self.set_config_status(msg, false);
            }
            Err(e) => {
                drop(new_lock);
                let msg = xbemod_common::tr_fmt(
                    "modals.load_error",
                    &[("name", name), ("err", &e.to_string())],
                );
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
            }
        }
    }

    #[allow(dead_code)]
    pub(crate) fn card(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        add: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        self.card_with_icon(ui, "", title, None, add);
    }

    pub(crate) fn card_with_icon(
        &mut self,
        ui: &mut egui::Ui,
        icon: &str,
        title: &str,
        subtitle: Option<&str>,
        add: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        widgets::section_card(ui, icon, title, subtitle, |ui| add(self, ui));
    }
}

impl eframe::App for ConfigApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let active = self
            .profile
            .as_ref()
            .map(|p| p.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.config.general.profile_name);
        let inst = if self.emu.instance.trim().is_empty() {
            self.config.general.instance.as_str()
        } else {
            self.emu.instance.as_str()
        };
        let desired_title = format_window_title(active, &self.config.general.emulator, inst);
        if desired_title != self.last_window_title {
            self.last_window_title = desired_title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(desired_title));
        }
        self.poll_bg_messages();
        self.update_checker.maybe_start_initial(ctx);
        self.update_checker.poll();
        self.poll_tray_events(ctx);
        if let Some(deadline) = self.auto_start_deadline {
            if self.running || self.vision_pending || !self.config.scheduler.auto_start {
                self.auto_start_deadline = None;
            } else if deadline > std::time::Instant::now() {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            } else {
                self.auto_start_deadline = None;
                tracing::info!("GUI: Auto-Start countdown finished -> starting bot");
                self.start_bot();
            }
        }
        self.track_window_state(ctx);

        // Top header bar (exact_height prevents egui TopBottomPanel ratchet drift and snaps cleanly between 1-row and 2-row).
        let (interact_y, btn_pad_y) = {
            let sp = &ctx.style().spacing;
            (sp.interact_size.y, sp.button_padding.y)
        };
        let row_h = interact_y.max(18.0 + btn_pad_y * 2.0).max(24.0);
        let pad_y = 6.0_f32;
        let row_gap = 4.0_f32;
        let wide = ctx.available_rect().width() >= 560.0;
        let header_h = if wide {
            row_h + pad_y * 2.0 + 2.0
        } else {
            row_h * 2.0 + row_gap + pad_y * 2.0 + 2.0
        };

        egui::TopBottomPanel::top("header")
            .exact_height(header_h)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(16.0, pad_y)),
            )
            .show(ctx, |ui| {
                let total_w = ui.available_width().max(0.0);
                if wide {
                    ui.allocate_ui_with_layout(
                        egui::vec2(total_w, row_h),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            self.render_header_actions(ctx, ui);
                            ui.add_space(10.0);
                            let rem_w = ui.available_width().max(0.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(rem_w, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    self.render_header_profile_controls(ui, true);
                                    if ui.available_width() > 48.0 {
                                        ui.separator();
                                        let max_w = ui.available_width().max(0.0);
                                        self.render_header_status_pill(ui, max_w, row_h);
                                    }
                                },
                            );
                        },
                    );
                } else {
                    // Row 1: Instance + Status pill (left) | Action buttons (right)
                    ui.allocate_ui_with_layout(
                        egui::vec2(total_w, row_h),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            self.render_header_actions(ctx, ui);
                            ui.add_space(8.0);
                            let rem_w = ui.available_width().max(0.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(rem_w, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    self.render_header_instance_control(ui);
                                    if ui.available_width() > 48.0 {
                                        ui.separator();
                                        let max_w = ui.available_width().max(0.0);
                                        self.render_header_status_pill(ui, max_w, row_h);
                                    }
                                },
                            );
                        },
                    );
                    ui.add_space(row_gap);
                    // Row 2: Profile selector + Create + Save + Reload
                    ui.allocate_ui_with_layout(
                        egui::vec2(total_w, row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            self.render_header_profile_controls(ui, false);
                        },
                    );
                }
            });

        // Left navigation sidebar (collapsible + vertically scrollable).
        let sidebar_w = if self.sidebar_collapsed { 62.0 } else { 204.0 };
        let side_pad_x = if self.sidebar_collapsed { 8.0 } else { 10.0 };
        egui::SidePanel::left("nav")
            .exact_width(sidebar_w)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(side_pad_x, 12.0)),
            )
            .show(ctx, |ui| {
                // Brand block + collapse/expand toggle
                if self.sidebar_collapsed {
                    ui.vertical_centered(|ui| {
                        let btn = egui::Button::new(
                            RichText::new(icons::CARET_RIGHT)
                                .size(15.0)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_CONTROL)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(7.0))
                        .min_size(egui::vec2(ui.available_width(), 30.0));
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(xbemod_common::tr("sidebar.expand_hint"))
                            .clicked()
                        {
                            self.sidebar_collapsed = false;
                            if let Some(ws) = &mut self.last_window_state {
                                ws.sidebar_collapsed = false;
                            }
                            self.window_state_dirty = true;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(icons::ROBOT).size(22.0).color(ACCENT_HOVER));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("xbeMod").size(16.0).strong().color(TEXT_PRIMARY));
                                widgets::status_badge(ui, "CoC", ACCENT);
                            });
                            ui.label(
                                RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn = egui::Button::new(
                                RichText::new(icons::CARET_LEFT)
                                    .size(14.0)
                                    .color(TEXT_MUTED),
                            )
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(6.0))
                            .min_size(egui::vec2(24.0, 24.0));
                            if ui
                                .add(btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(xbemod_common::tr("sidebar.collapse_hint"))
                                .clicked()
                            {
                                self.sidebar_collapsed = true;
                                if let Some(ws) = &mut self.last_window_state {
                                    ws.sidebar_collapsed = true;
                                }
                                self.window_state_dirty = true;
                            }
                        });
                    });
                }

                ui.add_space(10.0);
                let (drect, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().hline(drect.x_range(), drect.center().y, Stroke::new(1.0_f32, BORDER_SUBTLE));
                ui.add_space(8.0);

                let log_count = self.log_buffer.lock().unwrap().len();
                let attack_count = self
                    .bot_telemetry
                    .as_ref()
                    .and_then(|arc| arc.lock().ok())
                    .map(|t| t.attack_report.total_attacks)
                    .filter(|&n| n > 0)
                    .or_else(|| self.last_attack_report.as_ref().map(|r| r.total_attacks).filter(|&n| n > 0))
                    .unwrap_or(0);

                ui.scope(|ui| {
                    let scroll = &mut ui.style_mut().spacing.scroll;
                    scroll.floating = true;
                    scroll.bar_width = 2.0;
                    scroll.floating_width = 2.0;
                    scroll.floating_allocated_width = 0.0;
                    scroll.bar_outer_margin = 1.0;
                    scroll.dormant_background_opacity = 0.0;
                    scroll.active_background_opacity = 0.0;
                    scroll.interact_background_opacity = 0.0;
                    scroll.dormant_handle_opacity = 0.22;
                    scroll.active_handle_opacity = 0.45;
                    scroll.interact_handle_opacity = 0.70;

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                        for (i, item) in NAV.iter().enumerate() {
                            if let Some(sec) = item.section {
                                if i > 0 {
                                    ui.add_space(6.0);
                                    if self.sidebar_collapsed {
                                        let (srect, _) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 1.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().hline(
                                            srect.x_range(),
                                            srect.center().y,
                                            Stroke::new(1.0_f32, BORDER_SUBTLE),
                                        );
                                        ui.add_space(6.0);
                                    }
                                }
                                if !self.sidebar_collapsed {
                                    ui.label(
                                        RichText::new(xbemod_common::tr(sec))
                                            .size(10.5)
                                            .strong()
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(2.0);
                                }
                            }
                            let acct_badge = self.bot_telemetry.as_ref().and_then(|arc| arc.lock().ok()).and_then(|t| {
                                if t.accounts.is_empty() {
                                    return None;
                                }
                                let excl = t.accounts.iter().filter(|a| a.is_excluded).count();
                                if excl > 0 {
                                    Some(xbemod_common::tr_fmt(
                                        "nav.accounts.full_badge",
                                        &[("count", &excl.to_string())],
                                    ))
                                } else if t.accounts.len() > 1 {
                                    Some(format!("{}/{}", t.accounts.len(), t.accounts.len()))
                                } else {
                                    None
                                }
                            });
                            let badge = if i == NAV_LOGS && log_count > 0 {
                                Some(log_count.to_string())
                            } else if i == NAV_ATTACK_REPORT && attack_count > 0 {
                                Some(attack_count.to_string())
                            } else if i == NAV_ACCOUNTS {
                                acct_badge
                            } else if i == NAV_ABOUT {
                                self.update_checker.available_badge().map(|v| v.to_string())
                            } else {
                                None
                            };
                            let nav_title = xbemod_common::tr(item.title);
                            let mut resp = widgets::nav_button_ex(
                                ui,
                                item.icon,
                                nav_title,
                                badge.as_deref(),
                                self.active_tab == i,
                                self.sidebar_collapsed,
                            );
                            if self.sidebar_collapsed {
                                let nav_sub = xbemod_common::tr(item.subtitle);
                                let tip = match badge.as_deref() {
                                    Some(b) => format!("{} ({}) — {}", nav_title, b, nav_sub),
                                    None => format!("{} — {}", nav_title, nav_sub),
                                };
                                resp = resp.on_hover_text(tip);
                            }
                            if resp.clicked() {
                                self.active_tab = i;
                            }
                            ui.add_space(2.0);
                        }
                    });
                });
            });

        // Compact 1-line status footer; full logs live in the Logs navbar tab.
        egui::TopBottomPanel::bottom("logpanel")
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(14.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (count, latest) = {
                        let buffer = self.log_buffer.lock().unwrap();
                        (buffer.len(), buffer.last().cloned())
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}  {} ({})",
                                    icons::TERMINAL,
                                    xbemod_common::tr("footer.logs_btn"),
                                    count
                                ))
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_CONTROL)
                            .rounding(Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        self.active_tab = NAV_LOGS;
                    }
                    ui.separator();
                    if let Some(e) = latest {
                        ui.label(RichText::new(&e.time).size(11.5).monospace().color(TEXT_MUTED));
                        widgets::level_badge(ui, &e.level);
                        let color = match e.level.as_str() {
                            "ERROR" => DANGER,
                            "WARN" => WARNING,
                            _ => TEXT_SECONDARY,
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(&e.message).size(12.0).monospace().color(color),
                            )
                            .truncate(),
                        );
                    } else {
                        ui.label(
                            RichText::new(xbemod_common::tr("footer.no_logs"))
                                .color(TEXT_MUTED),
                        );
                    }
                });
            });

        // Central panel with page header & cards.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_APP)
                    .inner_margin(Margin::symmetric(22.0, 18.0)),
            )
            .show(ctx, |ui| {
                let nav = &NAV[self.active_tab.min(NAV.len() - 1)];
                ui.horizontal(|ui| {
                    ui.label(RichText::new(nav.icon).size(22.0).color(ACCENT_HOVER));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new(xbemod_common::tr(nav.title))
                                .size(20.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(xbemod_common::tr(nav.subtitle))
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(12.0);

                match self.active_tab {
                    0 => self.dashboard_tab(ctx, ui),
                    1 => self.logs_tab(ui),
                    2 => self.attack_report_tab(ui),
                    3 => self.accounts_status_tab(ui),
                    4 => self.vision_tab(ui),
                    5 => self.village_tab(ui),
                    6 => self.builder_base_tab(ui),
                    7 => self.clan_games_tab(ui),
                    8 => self.attack_search_tab(ui),
                    9 => self.upgrades_tab(ui),
                    10 => self.donate_tab(ui),
                    11 => self.general_accounts_tab(ui),
                    12 => self.card_with_icon(
                        ui,
                        icons::MONITOR,
                        xbemod_common::tr("emulator.card.title"),
                        Some(xbemod_common::tr("emulator.card.subtitle")),
                        |s, ui| {
                            s.emulator_tab(ui);
                        },
                    ),
                    13 => self.notify_advanced_tab(ui),
                    14 => self.about_tab(ui),
                    _ => {}
                }
            });

        if let Some(modal) = self.lock_alert_modal.clone() {
            let mut close = false;
            let mut go_emu = false;
            egui::Window::new(&modal.title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(440.0);
                    ui.label(
                        RichText::new(&modal.message)
                            .size(13.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if modal.show_open_emulator_btn
                            && ui.button(xbemod_common::tr("modals.open_emulator_tab")).clicked()
                        {
                            go_emu = true;
                            close = true;
                        }
                        if ui.button(xbemod_common::tr("modals.understood")).clicked() {
                            close = true;
                        }
                    });
                });
            if go_emu {
                self.active_tab = NAV_EMULATOR;
            }
            if close {
                self.lock_alert_modal = None;
            }
        }

        if self.running || self.emu.pending || self.vision_pending || self.prefs_pending || self.notify_test_pending {
            let ms = if self.vision_pending { 50 } else { 200 };
            ctx.request_repaint_after(std::time::Duration::from_millis(ms));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_window_state();
        if let Err(e) = self.save_current_profile() {
            tracing::warn!("Auto-save on exit skipped: {}", e);
        }
    }
}

impl ConfigApp {
    fn poll_tray_events(&mut self, ctx: &egui::Context) {
        let actions = self
            .tray
            .as_ref()
            .map(|t| t.poll())
            .unwrap_or_default();
        for action in actions {
            match action {
                crate::tray::TrayAction::ShowWindow => {
                    self.show_window = true;
                    if let Some(t) = &self.tray {
                        t.restore_window();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::TrayAction::HideWindow => {
                    self.show_window = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    if let Some(t) = &self.tray {
                        t.hide_window();
                    }
                }
                crate::tray::TrayAction::ExitApp => {
                    if self.running {
                        self.stop_bot();
                    }
                    self.flush_window_state();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn render_header_actions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let icon_sz = egui::vec2(26.0, 22.0);
        let solid_icon_btn = |ui: &mut egui::Ui, icon: &str, fill: egui::Color32, tip: &str| {
            ui.add(
                egui::Button::new(RichText::new(icon).size(13.0).color(egui::Color32::WHITE))
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(5.0))
                    .min_size(icon_sz),
            )
            .on_hover_text(tip)
        };
        let ghost_icon_btn = |ui: &mut egui::Ui, icon: &str, col: egui::Color32, tip: &str| {
            ui.add(
                egui::Button::new(RichText::new(icon).size(13.0).color(col))
                    .rounding(Rounding::same(5.0))
                    .min_size(icon_sz),
            )
            .on_hover_text(tip)
        };

        if self.running {
            if self.stopping {
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new(icons::STOP).size(13.0).color(TEXT_MUTED))
                        .rounding(Rounding::same(5.0))
                        .min_size(icon_sz),
                )
                .on_hover_text(xbemod_common::tr("header.stopping"));
            } else {
                if solid_icon_btn(ui, icons::STOP, DANGER_SOLID, xbemod_common::tr("header.stop_bot")).clicked() {
                    self.stop_bot();
                }
                let pause_clicked = if self.paused {
                    solid_icon_btn(ui, icons::PLAY, SUCCESS_SOLID, xbemod_common::tr("header.resume")).clicked()
                } else {
                    ghost_icon_btn(ui, icons::PAUSE, TEXT_PRIMARY, xbemod_common::tr("header.pause")).clicked()
                };
                if pause_clicked {
                    self.toggle_pause_bot();
                }
            }
        } else if self.vision_pending {
            if solid_icon_btn(ui, icons::STOP, DANGER_SOLID, xbemod_common::tr("header.stop_vision")).clicked() {
                self.stop_vision_test();
            }
        } else {
            if self.auto_start_deadline.is_some()
                && solid_icon_btn(
                    ui,
                    icons::STOP,
                    DANGER_SOLID,
                    xbemod_common::tr("header.cancel_auto_start"),
                )
                .clicked()
            {
                self.auto_start_deadline = None;
                tracing::info!("GUI: Auto-Start countdown cancelled by user");
            }
            if solid_icon_btn(ui, icons::PLAY, SUCCESS_SOLID, xbemod_common::tr("header.start_bot")).clicked() {
                self.auto_start_deadline = None;
                self.start_bot();
            }
        }

        let (vis_icon, vis_tip) = if self.emu_hidden {
            (icons::EYE, xbemod_common::tr("header.show_emu"))
        } else {
            (icons::EYE_SLASH, xbemod_common::tr("header.hide_emu"))
        };
        if ghost_icon_btn(ui, vis_icon, TEXT_SECONDARY, vis_tip).clicked() {
            self.toggle_emulator_visibility();
        }

        let min_tip = if self.tray.is_some() {
            xbemod_common::tr("header.minimize_tray")
        } else {
            xbemod_common::tr("header.minimize_window")
        };
        if ghost_icon_btn(ui, icons::MINUS, TEXT_SECONDARY, min_tip).clicked() {
            if let Some(t) = &self.tray {
                self.show_window = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                t.hide_window();
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        let dbg = xbemod_common::debug_flags();
        let active_cnt = [dbg.is_image(), dbg.is_pixel(), dbg.is_ocr(), dbg.is_click()]
            .into_iter()
            .filter(|&b| b)
            .count();
        let dbg_label = if active_cnt > 0 {
            format!("{} {}", icons::BUG, active_cnt)
        } else {
            icons::BUG.to_string()
        };
        let dbg_tip = if active_cnt > 0 {
            xbemod_common::tr_fmt("header.debug_count", &[("count", &active_cnt.to_string())])
        } else {
            xbemod_common::tr("header.debug_hint").to_string()
        };
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 22.0;
            ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
            if active_cnt > 0 {
                let st = &mut ui.style_mut().visuals.widgets;
                st.inactive.bg_fill = ACCENT.linear_multiply(0.28);
                st.inactive.bg_stroke = Stroke::new(1.0_f32, WARNING);
                st.inactive.fg_stroke = Stroke::new(1.0_f32, WARNING);
                st.hovered.bg_fill = ACCENT.linear_multiply(0.45);
                st.hovered.bg_stroke = Stroke::new(1.0_f32, WARNING);
            }
            ui.menu_button(RichText::new(dbg_label).size(13.0), |ui| {
                ui.set_min_width(250.0);
                self.render_debug_popover_menu(ui);
            })
            .response
            .on_hover_text(dbg_tip);
        });
    }

    fn open_logs_subdir(&self, sub: Option<&str>) {
        let dir = match sub {
            Some(s) => xbemod_common::logs_path(s),
            None => xbemod_common::logs_dir(),
        };
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
        }
    }

    fn clear_logs_subdir(&mut self, sub: &str, label: &str) {
        let dir = xbemod_common::logs_path(sub);
        let dir_str = dir.display().to_string();
        if dir.exists() {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => self.add_log(
                    "INFO",
                    &xbemod_common::tr_fmt("modals.debug_cleared", &[("label", label), ("dir", &dir_str)]),
                ),
                Err(e) => self.add_log(
                    "WARN",
                    &xbemod_common::tr_fmt(
                        "modals.debug_clear_err",
                        &[("label", label), ("dir", &dir_str), ("err", &e.to_string())],
                    ),
                ),
            }
        } else {
            self.add_log(
                "INFO",
                &xbemod_common::tr_fmt("modals.debug_already_empty", &[("label", label), ("dir", &dir_str)]),
            );
        }
    }

    fn render_debug_popover_menu(&mut self, ui: &mut egui::Ui) {
        let dbg = xbemod_common::debug_flags();
        let img_on = dbg.is_image();
        let px_on = dbg.is_pixel();
        let ocr_on = dbg.is_ocr();
        let clk_on = dbg.is_click();

        ui.label(
            RichText::new(xbemod_common::tr("header.debug_menu_title"))
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::subtab_pill(ui, "", "Image", img_on).clicked() {
                dbg.set_image(!img_on);
            }
            if widgets::subtab_pill(ui, "", "Pixel", px_on).clicked() {
                dbg.set_pixel(!px_on);
            }
            if widgets::subtab_pill(ui, "", "OCR", ocr_on).clicked() {
                dbg.set_ocr(!ocr_on);
            }
            if widgets::subtab_pill(ui, "", "Click", clk_on).clicked() {
                dbg.set_click(!clk_on);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if widgets::subtab_pill(
                ui,
                "",
                xbemod_common::tr("header.debug_all"),
                img_on && px_on && ocr_on && clk_on,
            )
            .clicked()
            {
                dbg.set_all(true);
            }
            if widgets::subtab_pill(ui, "", xbemod_common::tr("header.debug_off"), !dbg.any()).clicked() {
                dbg.set_all(false);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("OCR:").size(11.5).color(TEXT_MUTED));
            if ui
                .button(format!("{} {}", icons::FOLDER_OPEN, xbemod_common::tr("common.open")))
                .clicked()
            {
                self.open_logs_subdir(Some("ocr_debug"));
            }
            if ui
                .button(
                    RichText::new(format!("{} {}", icons::TRASH, xbemod_common::tr("common.clear")))
                        .color(DANGER),
                )
                .clicked()
            {
                self.clear_logs_subdir("ocr_debug", xbemod_common::tr("modals.ocr_debug_label"));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Image:").size(11.5).color(TEXT_MUTED));
            if ui
                .button(format!("{} {}", icons::FOLDER_OPEN, xbemod_common::tr("common.open")))
                .clicked()
            {
                self.open_logs_subdir(Some("image_debug"));
            }
            if ui
                .button(
                    RichText::new(format!("{} {}", icons::TRASH, xbemod_common::tr("common.clear")))
                        .color(DANGER),
                )
                .clicked()
            {
                self.clear_logs_subdir("image_debug", xbemod_common::tr("modals.image_debug_label"));
            }
        });
        if ui
            .button(format!("{}  {}", icons::FOLDER_OPEN, xbemod_common::tr("header.open_logs_dir")))
            .clicked()
        {
            self.open_logs_subdir(None);
        }
    }

    fn render_header_instance_control(&mut self, ui: &mut egui::Ui) {
        let locked = self.running || self.emu.pending;
        ui.add_enabled_ui(!locked, |ui| {
            ui.label(
                RichText::new(xbemod_common::tr("header.instance"))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            let inst_resp = ui.add(
                egui::TextEdit::singleline(&mut self.emu.instance).desired_width(28.0),
            );
            if inst_resp.changed() {
                self.sync_instance_to_config();
            }
        });
    }

    fn render_header_profile_controls(&mut self, ui: &mut egui::Ui, include_instance: bool) {
        let locked = self.running || self.emu.pending;
        ui.add_enabled_ui(!locked, |ui| {
            ui.label(
                RichText::new(xbemod_common::tr("header.profile"))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            let names = self.profile_names();
            let current = self
                .profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let mut selected = current.clone();
            egui::ComboBox::from_id_source("profile_sel")
                .selected_text(if current.is_empty() {
                    xbemod_common::tr("header.select_profile").into()
                } else {
                    current.clone()
                })
                .show_ui(ui, |ui| {
                    for n in &names {
                        let is_cur = *n == current;
                        let in_use = !is_cur
                            && xbemod_common::is_profile_locked(&self.profiles_dir.join(n));
                        let label = if in_use {
                            xbemod_common::tr_fmt("header.in_use_suffix", &[("name", n)])
                        } else {
                            n.clone()
                        };
                        ui.add_enabled_ui(!in_use, |ui| {
                            ui.selectable_value(&mut selected, n.clone(), label);
                        });
                    }
                });
            if selected != current && !selected.is_empty() {
                self.reload_profile(&selected);
            }

            ui.menu_button(icons::PLUS, |ui| {
                ui.set_min_width(220.0);
                ui.label(
                    RichText::new(xbemod_common::tr("header.create_profile_title"))
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.new_profile_name)
                            .desired_width(140.0)
                            .hint_text(xbemod_common::tr("header.profile_name_hint")),
                    );
                    let enter =
                        resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button(xbemod_common::tr("header.create_btn")).clicked() || enter {
                        let name = self.new_profile_name.clone();
                        match self.create_profile(&name) {
                            Ok(()) => {
                                self.new_profile_name.clear();
                                ui.close_menu();
                            }
                            Err(e) => {
                                let msg = xbemod_common::tr_fmt(
                                    "modals.create_error",
                                    &[("err", &e.to_string())],
                                );
                                self.add_log("ERROR", &msg);
                                self.set_config_status(msg, true);
                            }
                        }
                    }
                });
            })
            .response
            .on_hover_text(xbemod_common::tr("header.create_profile_hint"));

            let icon_sz = egui::vec2(26.0, 22.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(icons::FLOPPY_DISK)
                            .size(13.0)
                            .color(egui::Color32::WHITE),
                    )
                    .fill(ACCENT)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(5.0))
                    .min_size(icon_sz),
                )
                .on_hover_text(xbemod_common::tr("header.save_btn"))
                .clicked()
            {
                if let Err(e) = self.save_current_profile() {
                    let msg = xbemod_common::tr_fmt("modals.save_error", &[("err", &e.to_string())]);
                    self.add_log("ERROR", &msg);
                    self.set_config_status(msg, true);
                }
            }

            if ui
                .add_enabled(
                    !current.is_empty(),
                    egui::Button::new(
                        RichText::new(icons::ARROWS_CLOCKWISE)
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    )
                    .rounding(Rounding::same(5.0))
                    .min_size(icon_sz),
                )
                .on_hover_text(xbemod_common::tr("header.reload_btn"))
                .clicked()
            {
                self.reload_profile(&current);
            }

            if include_instance {
                ui.separator();
                ui.label(
                    RichText::new(xbemod_common::tr("header.instance"))
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                let inst_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.emu.instance).desired_width(28.0),
                );
                if inst_resp.changed() {
                    self.sync_instance_to_config();
                }
            }
        });
    }

    fn render_header_status_pill(&self, ui: &mut egui::Ui, max_w: f32, row_h: f32) {
        let (status_txt, color) = if self.config_status_err {
            (self.config_status.clone(), DANGER)
        } else if self.running && (self.stopping || self.paused) {
            let txt = if self.config_status.is_empty() {
                if self.stopping {
                    xbemod_common::tr("header.status_stopping").to_string()
                } else {
                    xbemod_common::tr("header.status_paused").to_string()
                }
            } else {
                self.config_status.clone()
            };
            (txt, WARNING)
        } else if self.running {
            let txt = if self.config_status.is_empty() {
                xbemod_common::tr("header.status_running").to_string()
            } else {
                self.config_status.clone()
            };
            (txt, SUCCESS)
        } else if let Some(deadline) = self.auto_start_deadline {
            let rem = deadline
                .saturating_duration_since(std::time::Instant::now())
                .as_secs()
                .max(1);
            (
                xbemod_common::tr_fmt("header.status_auto_start", &[("secs", &rem.to_string())]),
                WARNING,
            )
        } else if !self.config_status.is_empty() {
            (self.config_status.clone(), SUCCESS)
        } else {
            (xbemod_common::tr("header.status_idle").to_string(), TEXT_MUTED)
        };
        ui.allocate_ui_with_layout(
            egui::vec2(max_w, row_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                egui::Frame::none()
                    .fill(color.linear_multiply(0.16))
                    .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.45)))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(Margin::symmetric(7.0, 2.0))
                    .show(ui, |ui| {
                        ui.set_max_width((max_w - 16.0).max(0.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(&status_txt).size(11.0).color(color),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&status_txt);
                    });
            },
        );
    }

    fn track_window_state(&mut self, ctx: &egui::Context) {
        let (outer, inner, minimized) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.outer_rect, vp.inner_rect, vp.minimized.unwrap_or(false))
        });
        if minimized || !self.show_window {
            return;
        }
        let (Some(outer), Some(inner)) = (outer, inner) else {
            return;
        };
        let state = crate::WindowState {
            x: outer.min.x,
            y: outer.min.y,
            width: inner.width(),
            height: inner.height(),
            sidebar_collapsed: self.sidebar_collapsed,
        };
        if !state.is_valid_to_save() {
            return;
        }
        let changed = self
            .last_window_state
            .as_ref()
            .map(|prev| !prev.approx_eq(&state))
            .unwrap_or(true);
        if changed {
            self.last_window_state = Some(state);
            self.window_state_dirty = true;
        }
        if self.window_state_dirty {
            let due = self
                .last_window_save
                .map(|t| t.elapsed() >= std::time::Duration::from_millis(800))
                .unwrap_or(true);
            if due {
                self.flush_window_state();
            }
        }
    }

    fn flush_window_state(&mut self) {
        if self.window_state_dirty {
            if let (Some(profile), Some(ws)) = (&self.profile, &mut self.last_window_state) {
                ws.sidebar_collapsed = self.sidebar_collapsed;
                crate::save_window_state_for_profile(&profile.root, ws);
            }
            self.window_state_dirty = false;
            self.last_window_save = Some(std::time::Instant::now());
        }
    }

    fn sync_preview_texture(&mut self, ctx: &egui::Context) {
        if self.running {
            let latest = self
                .bot_telemetry
                .as_ref()
                .and_then(|arc| arc.lock().ok())
                .and_then(|t| {
                    if t.preview_seq != self.preview_seq {
                        t.preview_rgba.clone().map(|rgba| (t.preview_seq, rgba))
                    } else {
                        None
                    }
                });
            if let Some((seq, (w, h, bytes))) = latest {
                let color_img =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &bytes);
                self.preview_texture = Some(ctx.load_texture(
                    "emu_preview",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ));
                self.preview_seq = seq;
            }
        } else if self.preview_dirty {
            if let Some((w, h, bytes)) = &self.idle_preview_rgba {
                let color_img =
                    egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], bytes);
                self.preview_texture = Some(ctx.load_texture(
                    "emu_preview",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.preview_dirty = false;
        }
    }

    fn dashboard_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.sync_preview_texture(ctx);

        let profile_name = self
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let profile_display = if profile_name.is_empty() {
            xbemod_common::tr("common.none").to_string()
        } else {
            profile_name.clone()
        };
        let emulator = self.config.general.emulator.clone();
        let bg_mode = self.config.general.background_mode.clone();
        let input_mode = self.config.general.input_mode;
        let inst = self.emu.instance.clone();
        let running = self.running;
        let paused = self.paused;

        let (telemetry, live_vr, live_th, live_cc_positions, live_st_boosts, live_cc_golds) = match self.bot_telemetry.as_ref().and_then(|arc| arc.lock().ok()) {
            Some(t) => (
                Some((t.active_account, t.account_index, t.account_total, t.adb_serial.clone(), t.step_label.clone())),
                t.village_report.clone(),
                t.town_hall_level,
                t.account_cc_positions.clone(),
                t.account_super_troop_boosts.clone(),
                t.account_cc_golds.clone(),
            ),
            None => (None, None, None, std::collections::BTreeMap::new(), std::collections::BTreeMap::new(), std::collections::BTreeMap::new()),
        };
        for (slot, pos) in live_cc_positions {
            if self.config.general.account_cc_pos(slot) != Some(pos) {
                self.config.general.set_account_cc_pos(slot, Some(pos));
            }
        }
        for (slot, map) in live_st_boosts {
            for (troop, exp) in map {
                if self.config.general.super_troop_boost_expiry(slot, &troop) != Some(exp) {
                    self.config.general.set_super_troop_boost_expiry(slot, &troop, Some(exp));
                }
            }
        }
        for (slot, gold) in live_cc_golds {
            if self.config.general.account_cc_gold(slot) != Some(gold) {
                self.config.general.set_account_cc_gold(slot, Some(gold));
            }
        }
        if let Some((Some(slot), _, _, _, _)) = &telemetry {
            self.last_active_account = Some(*slot);
            self.last_run_was_single_account = false;
        } else if running && self.config.general.switch_accounts.is_empty() {
            if let Some(slot) = self.config.general.start_account {
                self.last_active_account = Some(slot);
                self.last_run_was_single_account = false;
            } else if self.last_active_account.is_none() {
                self.last_run_was_single_account = true;
            }
        }
        if let Some(vr) = live_vr {
            self.last_village_report = Some(vr);
        }
        if let Some(th) = live_th.filter(|&v| (1..=19).contains(&v)) {
            if let Some((Some(slot), _, _, _, _)) = &telemetry {
                if self.config.general.account_th(*slot) != Some(th) {
                    self.config.general.set_account_th(*slot, th);
                }
            }
            if self.config.general.switch_accounts.len() <= 1
                && self.config.upgrade.town_hall_level != th
            {
                self.config.upgrade.town_hall_level = th;
                self.config.upgrade.walls.max_level =
                    xbemod_core::village::townhall::max_wall_for_th(th);
            }
        }
        let vr = self.last_village_report.clone();

        let account_kpi = if let Some((Some(slot), idx, total, _, _)) = &telemetry {
            format!("{} ({}/{})", self.config.general.account_label(*slot), idx + 1, total)
        } else if self.config.general.switch_accounts.len() > 1 {
            xbemod_common::tr_fmt(
                "dashboard.slots_ready",
                &[("count", &self.config.general.switch_accounts.len().to_string())],
            )
        } else {
            xbemod_common::tr("dashboard.single_account").to_string()
        };

        let step_kpi = if running && paused {
            xbemod_common::tr("common.paused").to_string()
        } else if let Some((_, _, _, _, ref step)) = telemetry {
            if step.is_empty() {
                xbemod_common::tr("common.running").to_string()
            } else {
                step.clone()
            }
        } else {
            xbemod_common::tr("common.idle").to_string()
        };

        let adb_endpoint = telemetry
            .as_ref()
            .map(|t| t.3.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.emu
                    .detected
                    .as_ref()
                    .map(|d| d.adb_serial.clone())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                if self.idle_adb_serial.is_empty() {
                    None
                } else {
                    Some(self.idle_adb_serial.clone())
                }
            })
            .unwrap_or_else(|| xbemod_common::tr("dashboard.connect_on_start").to_string());

        let capture_desc = if bg_mode.eq_ignore_ascii_case("SharedFolder") {
            let custom = self
                .config
                .general
                .shared_folder_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| xbemod_common::tr("common.auto").to_string());
            xbemod_common::tr_fmt("dashboard.capture_shared", &[("path", &custom)])
        } else {
            xbemod_common::tr("dashboard.capture_adb").to_string()
        };

        let touch_desc = match input_mode {
            xbemod_common::InputMode::Minitouch => xbemod_common::tr("dashboard.touch_minitouch"),
            xbemod_common::InputMode::LegacyAdb => xbemod_common::tr("dashboard.touch_legacy_adb"),
        };

        let rotation_desc = if self.config.general.switch_accounts.len() <= 1 {
            xbemod_common::tr("common.disabled").to_string()
        } else {
            let list: Vec<String> = self
                .config
                .general
                .switch_accounts
                .iter()
                .map(|a| self.config.general.account_label(*a))
                .collect();
            let start_flag = match self.config.general.start_account {
                Some(acc) => self.config.general.account_label(acc),
                None => xbemod_common::tr("dashboard.current_slot").to_string(),
            };
            let start_note = xbemod_common::tr_fmt("dashboard.rotation_start", &[("target", &start_flag)]);
            if list.len() > 4 {
                let mid = (list.len() + 1) / 2;
                let row1 = list[..mid].join(" -> ");
                let row2 = list[mid..].join(" -> ");
                format!("{} ->\n{}  ({})", row1, row2, start_note)
            } else {
                format!("{}\n({})", list.join(" -> "), start_note)
            }
        };

        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            // Top KPI strip (4 -> 2 -> 1)
            let state_label = if running && paused {
                xbemod_common::tr("common.paused")
            } else if running {
                xbemod_common::tr("common.running")
            } else {
                xbemod_common::tr("common.idle")
            };
            let state_accent = if running && paused {
                WARNING
            } else if running {
                SUCCESS
            } else {
                TEXT_MUTED
            };
            widgets::responsive_kpi_strip(
                ui,
                180.0,
                &[4, 2, 1],
                &[
                    widgets::KpiItem {
                        icon: icons::USER,
                        label: xbemod_common::tr("dashboard.kpi_profile_instance"),
                        value: format!("{} (#{})", profile_display, inst),
                        accent: ACCENT_HOVER,
                    },
                    widgets::KpiItem {
                        icon: icons::ARROWS_CLOCKWISE,
                        label: xbemod_common::tr("dashboard.kpi_account_rotation"),
                        value: account_kpi.clone(),
                        accent: INFO,
                    },
                    widgets::KpiItem {
                        icon: icons::CLOCK,
                        label: xbemod_common::tr("dashboard.kpi_current_step"),
                        value: step_kpi.clone(),
                        accent: WARNING,
                    },
                    widgets::KpiItem {
                        icon: icons::ROBOT,
                        label: xbemod_common::tr("dashboard.kpi_bot_state"),
                        value: state_label.to_string(),
                        accent: state_accent,
                    },
                ],
            );

            ui.add_space(10.0);

            let fmt_res = |val: Option<u64>| -> String {
                match val {
                    Some(v) => xbemod_core::attack::report::format_res_short(v),
                    None => "-".to_string(),
                }
            };
            let current_account_txt = if let Some(slot) = self.last_active_account {
                self.config.general.account_label(slot)
            } else if self.last_run_was_single_account {
                xbemod_common::tr("common.single").to_string()
            } else {
                "-".to_string()
            };
            let builders_txt = match &vr {
                Some(r) if r.total_builders > 0 => format!("{}/{}", r.free_builders, r.total_builders),
                _ => "-".to_string(),
            };
            // Resource KPI strip (6 -> 3 -> 2 -> 1)
            widgets::responsive_kpi_strip(
                ui,
                115.0,
                &[6, 3, 2, 1],
                &[
                    widgets::KpiItem {
                        icon: icons::USER,
                        label: xbemod_common::tr("dashboard.kpi_current_account"),
                        value: current_account_txt,
                        accent: INFO,
                    },
                    widgets::KpiItem {
                        icon: icons::HAMMER,
                        label: xbemod_common::tr("dashboard.kpi_builders_free"),
                        value: builders_txt,
                        accent: TEXT_PRIMARY,
                    },
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("dashboard.kpi_gold"),
                        value: fmt_res(vr.as_ref().map(|r| r.gold)),
                        accent: WARNING,
                    },
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("dashboard.kpi_elixir"),
                        value: fmt_res(vr.as_ref().map(|r| r.elixir)),
                        accent: ACCENT_HOVER,
                    },
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("dashboard.kpi_dark_elixir"),
                        value: fmt_res(vr.as_ref().map(|r| r.dark)),
                        accent: INFO,
                    },
                    widgets::KpiItem {
                        icon: icons::SPARKLE,
                        label: xbemod_common::tr("dashboard.kpi_gems"),
                        value: fmt_res(vr.as_ref().map(|r| r.gems)),
                        accent: SUCCESS,
                    },
                ],
            );

            ui.add_space(6.0);

            // Responsive 2-column -> 1-column main cards (matches top 4-col KPI strip: 4*180 + 3*gap = 366*2 + gap)
            widgets::responsive_columns_2_or_1(
                ui,
                self,
                366.0,
                |s, ui| {
                    s.card_with_icon(
                        ui,
                        icons::CPU,
                        xbemod_common::tr("dashboard.card_transport_title"),
                        Some(xbemod_common::tr("dashboard.card_transport_sub")),
                        |s, ui| {
                            let status = s.emu.status.clone();
                            let upgrade_on = s.config.upgrade.enabled;
                            let active_slot = telemetry.as_ref().and_then(|t| t.0);
                            let th = live_th
                                .or_else(|| active_slot.and_then(|sl| s.config.general.account_th(sl)))
                                .or_else(|| {
                                    if s.config.general.switch_accounts.len() > 1 {
                                        s.config
                                            .general
                                            .start_account
                                            .and_then(|sl| s.config.general.account_th(sl))
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or_else(|| {
                                    if s.config.general.switch_accounts.len() <= 1 {
                                        s.config.upgrade.town_hall_level
                                    } else {
                                        0
                                    }
                                });
                            let th_desc = if th > 0 {
                                let max_w = xbemod_core::village::townhall::max_wall_for_th(th);
                                if max_w > 0 {
                                    xbemod_common::tr_fmt(
                                        "dashboard.th_with_wall",
                                        &[("th", &th.to_string()), ("max_wall", &max_w.to_string())],
                                    )
                                } else {
                                    xbemod_common::tr_fmt("dashboard.th_only", &[("th", &th.to_string())])
                                }
                            } else {
                                xbemod_common::tr("dashboard.th_auto_detect").to_string()
                            };
                            egui::Grid::new("dash_transport_grid")
                                .num_columns(2)
                                .spacing([18.0, 6.0])
                                .show(ui, |ui| {
                                    widgets::kv_row(ui, xbemod_common::tr("dashboard.row_emulator"), &format!("{} #{}", emulator, inst));
                                    widgets::kv_row(ui, xbemod_common::tr("dashboard.row_adb_endpoint"), &adb_endpoint);
                                    widgets::kv_row(ui, xbemod_common::tr("dashboard.row_capture_path"), &capture_desc);
                                    widgets::kv_row(ui, xbemod_common::tr("dashboard.row_touch_click"), touch_desc);
                                    let _ = &rotation_desc;
                                    if s.config.general.switch_accounts.is_empty() {
                                        ui.label(
                                            RichText::new(xbemod_common::tr("dashboard.row_multi_account"))
                                                .color(TEXT_MUTED),
                                        );
                                        ui.label(
                                            RichText::new(xbemod_common::tr("common.disabled"))
                                                .color(TEXT_SECONDARY),
                                        );
                                        ui.end_row();
                                    } else {
                                        let accounts = s.config.general.switch_accounts.clone();
                                        let chip_label = |gen: &xbemod_common::GeneralConfig, slot: u32| -> String {
                                            let lbl = gen.account_label(slot);
                                            if let Some(name) = lbl.strip_suffix(&format!(" (Slot #{})", slot)) {
                                                format!("#{} {}", slot, name)
                                            } else {
                                                format!("#{}", slot)
                                            }
                                        };

                                        // Row 1: Start from selector + account count (compact, matches chip height)
                                        ui.label(
                                            RichText::new(xbemod_common::tr("dashboard.start_from").trim_end_matches(':'))
                                                .color(TEXT_MUTED),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 2.0);
                                            let cur_start_lbl = match s.config.general.start_account {
                                                Some(slot) => chip_label(&s.config.general, slot),
                                                None => xbemod_common::tr("dashboard.current_slot").to_string(),
                                            };
                                            ui.scope(|ui| {
                                                ui.spacing_mut().interact_size.y = 20.0;
                                                ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                                                ui.style_mut().text_styles.insert(
                                                    egui::TextStyle::Button,
                                                    egui::FontId::proportional(11.0),
                                                );
                                                ui.add_enabled_ui(!s.running, |ui| {
                                                    egui::ComboBox::from_id_source("dash_start_account")
                                                        .selected_text(cur_start_lbl)
                                                        .width(135.0)
                                                        .show_ui(ui, |ui| {
                                                            ui.selectable_value(
                                                                &mut s.config.general.start_account,
                                                                None,
                                                                xbemod_common::tr("dashboard.current_slot"),
                                                            );
                                                            for &slot in &accounts {
                                                                let lbl = chip_label(&s.config.general, slot);
                                                                ui.selectable_value(
                                                                    &mut s.config.general.start_account,
                                                                    Some(slot),
                                                                    lbl,
                                                                );
                                                            }
                                                        });
                                                });
                                            });
                                            ui.label(RichText::new("•").size(11.0).color(TEXT_MUTED));
                                            ui.label(
                                                RichText::new(xbemod_common::tr_fmt(
                                                    "dashboard.accounts_count",
                                                    &[("count", &accounts.len().to_string())],
                                                ))
                                                .size(11.0)
                                                .color(TEXT_SECONDARY),
                                            );
                                        });
                                        ui.end_row();

                                        // Row 2: Multi-Account chip list (width-measured rows so Grid height is exact & never overflows)
                                        ui.label(
                                            RichText::new(xbemod_common::tr("dashboard.row_multi_account"))
                                                .size(11.5)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                            ui.spacing_mut().interact_size.y = 20.0;
                                            ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                                            let max_row_w = ui.available_width().max(150.0);
                                            let mut rows: Vec<Vec<u32>> = Vec::new();
                                            let mut cur_row: Vec<u32> = Vec::new();
                                            let mut cur_w = 0.0_f32;
                                            let chip_font = egui::FontId::proportional(11.0);
                                            for &slot in &accounts {
                                                let short_lbl = chip_label(&s.config.general, slot);
                                                let is_active = s.running && active_slot == Some(slot);
                                                let is_start = s.config.general.start_account == Some(slot);
                                                let is_last_active = !s.running && s.last_active_account == Some(slot) && !is_start;
                                                let prefix = if is_active {
                                                    "▶ "
                                                } else if is_last_active {
                                                    "■ "
                                                } else {
                                                    ""
                                                };
                                                let txt = format!("{}{}", prefix, short_lbl);
                                                let txt_w = ui.fonts(|f| {
                                                    f.layout_no_wrap(txt, chip_font.clone(), TEXT_SECONDARY)
                                                        .size()
                                                        .x
                                                });
                                                let chip_w = txt_w + 14.0;
                                                let needed = if cur_row.is_empty() { chip_w } else { cur_w + 4.0 + chip_w };
                                                if !cur_row.is_empty() && needed > max_row_w {
                                                    rows.push(std::mem::take(&mut cur_row));
                                                    cur_w = chip_w;
                                                } else {
                                                    cur_w = needed;
                                                }
                                                cur_row.push(slot);
                                            }
                                            if !cur_row.is_empty() {
                                                rows.push(cur_row);
                                            }
                                            for chunk in rows {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                                    for slot in chunk {
                                                        let full_lbl = s.config.general.account_label(slot);
                                                        let short_lbl = chip_label(&s.config.general, slot);
                                                        let is_active = s.running && active_slot == Some(slot);
                                                        let is_start = s.config.general.start_account == Some(slot);
                                                        let is_last_active = !s.running && s.last_active_account == Some(slot) && !is_start;
                                                        let (fill, stroke, text_col, prefix) = if is_active {
                                                            (
                                                                egui::Color32::from_rgba_unmultiplied(46, 204, 113, 40),
                                                                Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 204, 113)),
                                                                egui::Color32::from_rgb(130, 240, 175),
                                                                "▶ ",
                                                            )
                                                        } else if is_start {
                                                            (
                                                                egui::Color32::from_rgba_unmultiplied(88, 166, 255, 38),
                                                                Stroke::new(1.0_f32, egui::Color32::from_rgb(88, 166, 255)),
                                                                egui::Color32::from_rgb(160, 208, 255),
                                                                "",
                                                            )
                                                        } else if is_last_active {
                                                            (
                                                                egui::Color32::from_rgba_unmultiplied(251, 191, 36, 30),
                                                                Stroke::new(1.0_f32, WARNING),
                                                                egui::Color32::from_rgb(253, 224, 130),
                                                                "■ ",
                                                            )
                                                        } else {
                                                            (
                                                                BG_INPUT,
                                                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                                                                TEXT_SECONDARY,
                                                                "",
                                                            )
                                                        };
                                                        let chip_txt = RichText::new(format!("{}{}", prefix, short_lbl))
                                                            .size(11.0)
                                                            .color(text_col);
                                                        let chip_btn = egui::Button::new(chip_txt)
                                                            .fill(fill)
                                                            .stroke(stroke)
                                                            .rounding(Rounding::same(5.0))
                                                            .min_size(egui::vec2(0.0, 20.0));
                                                        let tip = if s.running {
                                                            full_lbl
                                                        } else if is_last_active {
                                                            xbemod_common::tr_fmt(
                                                                "dashboard.chip_last_active_hint",
                                                                &[("label", &full_lbl)],
                                                            )
                                                        } else if is_start && s.last_active_account == Some(slot) {
                                                            xbemod_common::tr_fmt(
                                                                "dashboard.chip_start_last_active_hint",
                                                                &[("label", &full_lbl)],
                                                            )
                                                        } else {
                                                            xbemod_common::tr_fmt(
                                                                "dashboard.chip_click_hint",
                                                                &[("label", &full_lbl)],
                                                            )
                                                        };
                                                        let resp = ui
                                                            .add_enabled(!s.running, chip_btn)
                                                            .on_hover_text(tip);
                                                        if resp.clicked() {
                                                            s.config.general.start_account = Some(slot);
                                                        }
                                                    }
                                                });
                                            }
                                        });
                                        ui.end_row();
                                    }
                                    widgets::kv_row(ui, xbemod_common::tr("dashboard.row_town_hall"), &th_desc);
                                    widgets::kv_row(
                                        ui,
                                        xbemod_common::tr("dashboard.row_auto_upgrade"),
                                        if upgrade_on {
                                            xbemod_common::tr("common.enabled")
                                        } else {
                                            xbemod_common::tr("common.disabled")
                                        },
                                    );
                                    widgets::kv_row(
                                        ui,
                                        xbemod_common::tr("dashboard.row_status"),
                                        if status.is_empty() {
                                            xbemod_common::tr("common.ready")
                                        } else {
                                            &status
                                        },
                                    );
                                });
                        },
                    );
                },
                |s, ui| {
                    s.card_with_icon(
                        ui,
                        icons::MONITOR,
                        xbemod_common::tr("dashboard.card_preview_title"),
                        Some(xbemod_common::tr("dashboard.card_preview_sub")),
                        |s, ui| {
                            let avail_w = ui.available_width().min(360.0);
                            let preview_h = avail_w * (225.0 / 320.0);
                            if let Some(tex) = &s.preview_texture {
                                ui.add(
                                    egui::Image::new((tex.id(), egui::vec2(avail_w, preview_h)))
                                        .rounding(Rounding::same(6.0)),
                                );
                            } else {
                                egui::Frame::none()
                                    .fill(BG_INPUT)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .rounding(Rounding::same(6.0))
                                    .show(ui, |ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(avail_w, preview_h),
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(xbemod_common::tr("dashboard.preview_empty"))
                                                        .color(TEXT_MUTED),
                                                );
                                            },
                                        );
                                    });
                            }

                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(
                                        !s.running,
                                        egui::Button::new(format!(
                                            "{}  {}",
                                            icons::SCAN,
                                            xbemod_common::tr("dashboard.btn_snapshot")
                                        )),
                                    )
                                    .on_hover_text(xbemod_common::tr("dashboard.btn_snapshot_hint"))
                                    .clicked()
                                {
                                    s.refresh_idle_preview();
                                }

                                let vis_label = if s.emu_hidden {
                                    format!("{}  {}", icons::EYE, xbemod_common::tr("header.show_emu"))
                                } else {
                                    format!("{}  {}", icons::EYE_SLASH, xbemod_common::tr("header.hide_emu"))
                                };
                                if ui.button(vis_label).clicked() {
                                    s.toggle_emulator_visibility();
                                }

                                if ui
                                    .button(format!("{}  {}", icons::WRENCH, xbemod_common::tr("dashboard.btn_emulator")))
                                    .clicked()
                                {
                                    s.active_tab = NAV_EMULATOR;
                                }
                                if ui
                                    .button(format!("{}  {}", icons::TERMINAL_WINDOW, xbemod_common::tr("dashboard.btn_logs")))
                                    .clicked()
                                {
                                    s.active_tab = NAV_LOGS;
                                }
                                if ui
                                    .button(format!("{}  {}", icons::COINS, xbemod_common::tr("dashboard.btn_report")))
                                    .clicked()
                                {
                                    s.active_tab = NAV_ATTACK_REPORT;
                                }
                            });
                        },
                    );
                },
            );
        });
    }

    fn fmt_compact_res(v: u64) -> String {
        if v >= 1_000_000 {
            format!("{:.2}M", v as f64 / 1_000_000.0)
        } else if v >= 10_000 {
            format!("{}K", v / 1_000)
        } else if v >= 1_000 {
            format!("{:.1}K", v as f64 / 1_000.0)
        } else {
            v.to_string()
        }
    }

    fn fmt_epoch_ago(epoch_opt: Option<u64>) -> String {
        let Some(ts) = epoch_opt else {
            return "-".to_string();
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let diff = now.saturating_sub(ts);
        if diff < 15 {
            xbemod_common::tr("common.just_now").to_string()
        } else if diff < 60 {
            xbemod_common::tr_fmt("common.secs_ago", &[("s", &diff.to_string())])
        } else if diff < 3600 {
            xbemod_common::tr_fmt("common.mins_ago", &[("m", &(diff / 60).to_string())])
        } else {
            xbemod_common::tr_fmt(
                "common.hours_mins_ago",
                &[
                    ("h", &(diff / 3600).to_string()),
                    ("m", &((diff % 3600) / 60).to_string()),
                ],
            )
        }
    }

    fn accounts_status_tab(&mut self, ui: &mut egui::Ui) {
        let mut active_slot_live: Option<u32> = None;
        if let Some((accs, active)) = self
            .bot_telemetry
            .as_ref()
            .and_then(|arc| arc.lock().ok())
            .map(|t| (t.accounts.clone(), t.active_account))
        {
            if !accs.is_empty() {
                self.last_accounts_snapshot = accs;
            }
            active_slot_live = active;
        }

        let rows: Vec<xbemod_core::AccountRuntimeSnapshot> = if !self.last_accounts_snapshot.is_empty() {
            self.last_accounts_snapshot.clone()
        } else if !self.config.general.switch_accounts.is_empty() {
            self.config
                .general
                .switch_accounts
                .iter()
                .map(|&slot| xbemod_core::AccountRuntimeSnapshot {
                    slot,
                    town_hall_level: self.config.general.account_th(slot),
                    ..Default::default()
                })
                .collect()
        } else {
            let s = self.config.general.start_account.unwrap_or(1);
            vec![xbemod_core::AccountRuntimeSnapshot {
                slot: s,
                town_hall_level: self.config.general.account_th(s),
                ..Default::default()
            }]
        };

        let total_accounts = rows.len();
        let excluded_count = rows.iter().filter(|r| r.is_excluded).count();
        let active_count = total_accounts.saturating_sub(excluded_count);

        let sum_gain_g: u64 = rows.iter().map(|r| r.gain_gold).sum();
        let sum_gain_e: u64 = rows.iter().map(|r| r.gain_elixir).sum();
        let sum_gain_d: u64 = rows.iter().map(|r| r.gain_dark).sum();
        let sum_spent_g: u64 = rows.iter().map(|r| r.spent_gold).sum();
        let sum_spent_e: u64 = rows.iter().map(|r| r.spent_elixir).sum();
        let sum_spent_d: u64 = rows.iter().map(|r| r.spent_dark).sum();
        let sum_upg: u32 = rows.iter().map(|r| r.upgrades_started).sum();
        let sum_donated: u64 = rows.iter().map(|r| r.donated_items).sum();
        let sum_cap_battles: u32 = rows.iter().map(|r| r.capital.battles_done).sum();
        let sum_cap_miners: u32 = rows.iter().map(|r| r.capital.total_miners_deployed).sum();
        let sum_cap_frosts: u32 = rows.iter().map(|r| r.capital.total_frosts_cast).sum();
        let sum_cap_gold_gain: u64 = rows.iter().map(|r| r.capital.cc_gold_gain).sum();
        let sum_cap_gold_bal: u64 = rows.iter().filter_map(|r| r.capital.cc_gold).sum();
        let sum_cap_medal_bal: u64 = rows.iter().filter_map(|r| r.capital.cc_medal).sum();
        let cap_reported_accounts: usize = rows
            .iter()
            .filter(|r| r.capital.last_raid_epoch_secs.is_some() || r.capital.cc_gold.is_some())
            .count();

        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            let page_w = ui.available_width();
            ui.set_max_width(page_w);

            let draw_kpi = |ui: &mut egui::Ui, icon: &str, title: &str, value: &str, sub: &str, col: egui::Color32| {
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon).size(13.5).color(col));
                            ui.add(
                                egui::Label::new(RichText::new(title).size(11.5).color(TEXT_MUTED))
                                    .truncate(),
                            );
                        });
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(RichText::new(value).size(15.5).strong().color(col))
                                .truncate(),
                        )
                        .on_hover_text(value);
                        ui.add(
                            egui::Label::new(RichText::new(sub).size(11.0).color(TEXT_SECONDARY))
                                .truncate(),
                        );
                    });
            };

            // KPI summary: 2 rows x 2 equal columns following GUI width
            ui.columns(2, |cols| {
                draw_kpi(
                    &mut cols[0],
                    icons::USER,
                    xbemod_common::tr("accounts.kpi_rotation"),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_rotation_val",
                        &[
                            ("active", &active_count.to_string()),
                            ("excluded", &excluded_count.to_string()),
                        ],
                    ),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_rotation_sub",
                        &[("total", &total_accounts.to_string())],
                    ),
                    if excluded_count > 0 { WARNING } else { SUCCESS },
                );
                draw_kpi(
                    &mut cols[1],
                    icons::COINS,
                    xbemod_common::tr("accounts.kpi_gain"),
                    &format!(
                        "{} / {} / {}",
                        Self::fmt_compact_res(sum_gain_g),
                        Self::fmt_compact_res(sum_gain_e),
                        Self::fmt_compact_res(sum_gain_d)
                    ),
                    xbemod_common::tr("accounts.kpi_gain_sub"),
                    SUCCESS,
                );
            });
            ui.add_space(8.0);
            ui.columns(2, |cols| {
                draw_kpi(
                    &mut cols[0],
                    icons::HAMMER,
                    xbemod_common::tr("accounts.kpi_spent"),
                    &format!(
                        "{} / {} / {}",
                        Self::fmt_compact_res(sum_spent_g),
                        Self::fmt_compact_res(sum_spent_e),
                        Self::fmt_compact_res(sum_spent_d)
                    ),
                    &xbemod_common::tr_fmt("accounts.kpi_spent_sub", &[("count", &sum_upg.to_string())]),
                    ACCENT,
                );
                draw_kpi(
                    &mut cols[1],
                    icons::HEART,
                    xbemod_common::tr("accounts.kpi_donated"),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_donated_val",
                        &[("count", &sum_donated.to_string())],
                    ),
                    xbemod_common::tr("accounts.kpi_donated_sub"),
                    TEXT_PRIMARY,
                );
            });
            ui.add_space(8.0);
            ui.columns(2, |cols| {
                draw_kpi(
                    &mut cols[0],
                    icons::SWORD,
                    xbemod_common::tr("accounts.kpi_cap_raid"),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_cap_raid_val",
                        &[("count", &sum_cap_battles.to_string())],
                    ),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_cap_raid_sub",
                        &[
                            ("accts", &cap_reported_accounts.to_string()),
                            ("miners", &sum_cap_miners.to_string()),
                            ("frost", &sum_cap_frosts.to_string()),
                        ],
                    ),
                    if sum_cap_battles > 0 { SUCCESS } else { TEXT_PRIMARY },
                );
                draw_kpi(
                    &mut cols[1],
                    icons::COINS,
                    xbemod_common::tr("accounts.kpi_cap_gold"),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_cap_gold_val",
                        &[("gain", &Self::fmt_compact_res(sum_cap_gold_gain))],
                    ),
                    &xbemod_common::tr_fmt(
                        "accounts.kpi_cap_gold_sub",
                        &[
                            ("gold", &Self::fmt_compact_res(sum_cap_gold_bal)),
                            ("medal", &Self::fmt_compact_res(sum_cap_medal_bal)),
                        ],
                    ),
                    if sum_cap_gold_gain > 0 { ACCENT } else { TEXT_PRIMARY },
                );
            });

            ui.add_space(10.0);

            let s = &mut *self;
            egui::Frame::none()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(Margin::symmetric(16.0, 14.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let has_acct_stats = s
                        .bot_telemetry
                        .as_ref()
                        .and_then(|arc| arc.lock().ok())
                        .map(|t| !t.accounts.is_empty())
                        .unwrap_or(false);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons::USER).size(16.0).color(ACCENT_HOVER));
                        ui.label(
                            RichText::new(xbemod_common::tr("accounts.card_live_title"))
                                .size(15.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        if has_acct_stats {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let btn = egui::Button::new(
                                    RichText::new(format!(
                                        "{}  {}",
                                        icons::TRASH,
                                        xbemod_common::tr("accounts.reset_stats")
                                    ))
                                    .size(11.5)
                                    .color(if s.running { TEXT_MUTED } else { DANGER }),
                                );
                                if ui
                                    .add_enabled(!s.running, btn)
                                    .on_hover_text(xbemod_common::tr("accounts.reset_stats_tip"))
                                    .clicked()
                                {
                                    s.bot_telemetry = None;
                                    s.last_telemetry_key = None;
                                }
                            });
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(xbemod_common::tr("accounts.card_live_sub"))
                                .size(11.5)
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, BORDER_SUBTLE));
                    ui.add_space(8.0);
                    let tbl_max_w = ui.available_width();
                    ui.set_max_width(tbl_max_w);
                    egui::ScrollArea::horizontal()
                        .id_source("accounts_status_table_scroll")
                        .max_width(tbl_max_w)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("accounts_status_table")
                                .num_columns(12)
                                .striped(true)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for h in [
                                        xbemod_common::tr("accounts.col_account"),
                                        xbemod_common::tr("accounts.col_th"),
                                        xbemod_common::tr("accounts.col_status"),
                                        xbemod_common::tr("accounts.col_gold"),
                                        xbemod_common::tr("accounts.col_elixir"),
                                        xbemod_common::tr("accounts.col_dark"),
                                        xbemod_common::tr("accounts.col_gems"),
                                        xbemod_common::tr("accounts.col_builders"),
                                        xbemod_common::tr("accounts.col_gain"),
                                        xbemod_common::tr("accounts.col_spent"),
                                        xbemod_common::tr("accounts.col_donated_seen"),
                                        xbemod_common::tr("accounts.col_cg_score"),
                                    ] {
                                        ui.label(RichText::new(h).size(11.5).strong().color(TEXT_MUTED));
                                    }
                                    ui.end_row();

                                    for row in &rows {
                                        let label = s.config.general.account_label(row.slot);
                                        let is_current = s.running && active_slot_live == Some(row.slot);

                                        // Account
                                        let acc_color = if is_current {
                                            SUCCESS
                                        } else if row.is_excluded {
                                            DANGER
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        ui.label(RichText::new(&label).strong().color(acc_color));

                                        // TH
                                        let th_str = row
                                            .town_hall_level
                                            .map(|v| format!("TH{}", v))
                                            .unwrap_or_else(|| "-".to_string());
                                        ui.label(RichText::new(th_str).color(TEXT_SECONDARY));

                                        // Compact single-line status pill (painted directly so it never inflates row height)
                                        let (st_txt, st_col, st_tip) = if row.is_excluded {
                                            let reason = row
                                                .exclude_reason
                                                .as_deref()
                                                .unwrap_or_else(|| xbemod_common::tr("accounts.status_excluded_default"));
                                            (
                                                xbemod_common::tr("accounts.status_excluded"),
                                                DANGER,
                                                xbemod_common::tr_fmt("accounts.status_excluded_tip", &[("reason", reason)]),
                                            )
                                        } else if is_current {
                                            (
                                                xbemod_common::tr("accounts.status_current"),
                                                SUCCESS,
                                                xbemod_common::tr("accounts.status_current_tip").to_string(),
                                            )
                                        } else if s.running {
                                            (
                                                xbemod_common::tr("accounts.status_active"),
                                                ACCENT,
                                                xbemod_common::tr("accounts.status_active_tip").to_string(),
                                            )
                                        } else {
                                            (
                                                xbemod_common::tr("accounts.status_idle"),
                                                TEXT_MUTED,
                                                xbemod_common::tr("accounts.status_idle_tip").to_string(),
                                            )
                                        };
                                        let font_id = egui::FontId::proportional(11.0);
                                        let galley = ui.painter().layout_no_wrap(st_txt.to_string(), font_id, st_col);
                                        let pad_x = 7.0_f32;
                                        let pad_y = 2.0_f32;
                                        let pill_size = egui::vec2(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);
                                        let (pill_rect, pill_resp) = ui.allocate_exact_size(pill_size, egui::Sense::hover());
                                        if ui.is_rect_visible(pill_rect) {
                                            ui.painter().rect(
                                                pill_rect,
                                                Rounding::same(5.0),
                                                st_col.linear_multiply(0.16),
                                                Stroke::new(1.0_f32, st_col.linear_multiply(0.45)),
                                            );
                                            let text_pos = egui::pos2(
                                                pill_rect.left() + pad_x,
                                                pill_rect.center().y - galley.size().y * 0.5,
                                            );
                                            ui.painter().galley(text_pos, galley, st_col);
                                        }
                                        pill_resp.on_hover_text(st_tip);

                                        // Resources & Builders
                                        if let Some(ref vr) = row.village_report {
                                            ui.label(Self::fmt_compact_res(vr.gold))
                                                .on_hover_text(format!("Gold: {}", vr.gold));
                                            ui.label(Self::fmt_compact_res(vr.elixir))
                                                .on_hover_text(format!("Elixir: {}", vr.elixir));
                                            ui.label(Self::fmt_compact_res(vr.dark))
                                                .on_hover_text(format!("Dark Elixir: {}", vr.dark));
                                            ui.label(vr.gems.to_string())
                                                .on_hover_text(format!("Gems: {}", vr.gems));
                                            let b_col = if vr.free_builders > 0 { SUCCESS } else { TEXT_SECONDARY };
                                            ui.label(
                                                RichText::new(format!("{}/{}", vr.free_builders, vr.total_builders))
                                                    .color(b_col),
                                            );
                                        } else {
                                            for _ in 0..5 {
                                                ui.label(RichText::new("-").color(TEXT_MUTED));
                                            }
                                        }

                                        // Gain (G/E/D)
                                        let gain_txt = if row.attacks > 0 {
                                            format!(
                                                "+{}/{}/{}",
                                                Self::fmt_compact_res(row.gain_gold),
                                                Self::fmt_compact_res(row.gain_elixir),
                                                Self::fmt_compact_res(row.gain_dark)
                                            )
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(gain_txt).color(if row.attacks > 0 { SUCCESS } else { TEXT_MUTED }))
                                            .on_hover_text(xbemod_common::tr_fmt(
                                                "accounts.tip_gain",
                                                &[
                                                    ("attacks", &row.attacks.to_string()),
                                                    ("wins", &row.wins.to_string()),
                                                    ("gold", &row.gain_gold.to_string()),
                                                    ("elixir", &row.gain_elixir.to_string()),
                                                    ("dark", &row.gain_dark.to_string()),
                                                ],
                                            ));

                                        // Spent (G/E/D)
                                        let spent_txt = if row.upgrades_started > 0 {
                                            format!(
                                                "-{}/{}/{}",
                                                Self::fmt_compact_res(row.spent_gold),
                                                Self::fmt_compact_res(row.spent_elixir),
                                                Self::fmt_compact_res(row.spent_dark)
                                            )
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(spent_txt).color(if row.upgrades_started > 0 { ACCENT } else { TEXT_MUTED }))
                                            .on_hover_text(xbemod_common::tr_fmt(
                                                "accounts.tip_spent",
                                                &[
                                                    ("upgrades", &row.upgrades_started.to_string()),
                                                    ("gold", &row.spent_gold.to_string()),
                                                    ("elixir", &row.spent_elixir.to_string()),
                                                    ("dark", &row.spent_dark.to_string()),
                                                ],
                                            ));

                                        // Donated / Last Seen
                                        let ago = Self::fmt_epoch_ago(row.last_seen_epoch_secs);
                                        ui.label(
                                            RichText::new(format!("{} | {}", row.donated_items, ago))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .on_hover_text(xbemod_common::tr_fmt(
                                            "accounts.tip_donated",
                                            &[
                                                ("items", &row.donated_items.to_string()),
                                                ("ago", &ago),
                                            ],
                                        ));

                                        // CG Score
                                        let (cg_txt, cg_col) = match (row.clan_games.last_score, row.clan_games.score_limit) {
                                            (Some(sc), Some(lim)) => {
                                                let col = if lim > 0 && sc >= lim {
                                                    SUCCESS
                                                } else if sc >= 4000 {
                                                    WARNING
                                                } else {
                                                    TEXT_SECONDARY
                                                };
                                                (format!("{} / {}", sc, lim), col)
                                            }
                                            (Some(sc), None) => (sc.to_string(), TEXT_SECONDARY),
                                            _ => ("-".to_string(), TEXT_MUTED),
                                        };
                                        let cg_resp = ui.label(RichText::new(cg_txt).color(cg_col));
                                        if let Some(st) = row.clan_games.last_status.as_deref() {
                                            cg_resp.on_hover_text(st);
                                        }

                                        ui.end_row();
                                    }
                                });
                        });
                });

            ui.add_space(10.0);

            self.card_with_icon(
                ui,
                icons::SWORD,
                xbemod_common::tr("accounts.card_capital_title"),
                Some(xbemod_common::tr("accounts.card_capital_sub")),
                |s, ui| {
                    let tbl_max_w = ui.available_width();
                    ui.set_max_width(tbl_max_w);
                    egui::ScrollArea::horizontal()
                        .id_source("accounts_capital_table_scroll")
                        .max_width(tbl_max_w)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("accounts_capital_table")
                                .num_columns(11)
                                .striped(true)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for h in [
                                        xbemod_common::tr("accounts.col_account"),
                                        xbemod_common::tr("accounts.col_th"),
                                        xbemod_common::tr("accounts.col_status"),
                                        xbemod_common::tr("accounts.col_battles"),
                                        xbemod_common::tr("accounts.col_remain"),
                                        xbemod_common::tr("accounts.col_cc_gold"),
                                        xbemod_common::tr("accounts.col_cc_gain"),
                                        xbemod_common::tr("accounts.col_medals"),
                                        xbemod_common::tr("accounts.col_trophies"),
                                        xbemod_common::tr("accounts.col_miners_frost"),
                                        xbemod_common::tr("accounts.col_last_raid"),
                                    ] {
                                        ui.label(RichText::new(h).size(11.5).strong().color(TEXT_MUTED));
                                    }
                                    ui.end_row();

                                    for row in &rows {
                                        let cap = &row.capital;
                                        let label = s.config.general.account_label(row.slot);
                                        let is_current = s.running && active_slot_live == Some(row.slot);
                                        let acc_color = if is_current {
                                            SUCCESS
                                        } else if cap.last_status.as_deref() == Some("NoMiner") {
                                            DANGER
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        ui.label(RichText::new(&label).strong().color(acc_color));

                                        let th_str = row
                                            .town_hall_level
                                            .map(|v| format!("TH{}", v))
                                            .unwrap_or_else(|| "-".to_string());
                                        ui.label(RichText::new(th_str).color(TEXT_SECONDARY));

                                        let (st_txt, st_col, st_tip) = match cap.last_status.as_deref() {
                                            Some("Raiding") => ("Raiding", SUCCESS, xbemod_common::tr("accounts.cap_raiding_tip").to_string()),
                                            Some("Done") => ("Done", SUCCESS, xbemod_common::tr("accounts.cap_done_tip").to_string()),
                                            Some("OK") => ("OK", ACCENT, xbemod_common::tr("accounts.cap_ok_tip").to_string()),
                                            Some("NeedsStart") => ("NeedsStart", WARNING, xbemod_common::tr("accounts.cap_needs_start_tip").to_string()),
                                            Some("NoMiner") => ("NoMiner", DANGER, xbemod_common::tr("accounts.cap_no_miner_tip").to_string()),
                                            Some("NotReady") => ("NotReady", TEXT_MUTED, xbemod_common::tr("accounts.cap_not_ready_tip").to_string()),
                                            Some("SwitchFail") => ("SwitchFail", WARNING, xbemod_common::tr("accounts.cap_switch_fail_tip").to_string()),
                                            Some(other) => (other, TEXT_SECONDARY, xbemod_common::tr_fmt("accounts.cap_other_tip", &[("status", other)])),
                                            None => ("-", TEXT_MUTED, xbemod_common::tr("accounts.cap_none_tip").to_string()),
                                        };
                                        let font_id = egui::FontId::proportional(11.0);
                                        let galley = ui.painter().layout_no_wrap(st_txt.to_string(), font_id, st_col);
                                        let pad_x = 7.0_f32;
                                        let pad_y = 2.0_f32;
                                        let pill_size = egui::vec2(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);
                                        let (rect, resp) = ui.allocate_exact_size(pill_size, egui::Sense::hover());
                                        ui.painter().rect_filled(
                                            rect,
                                            Rounding::same(6.0),
                                            egui::Color32::from_rgba_unmultiplied(st_col.r(), st_col.g(), st_col.b(), 30),
                                        );
                                        ui.painter().rect_stroke(
                                            rect,
                                            Rounding::same(6.0),
                                            Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(st_col.r(), st_col.g(), st_col.b(), 95)),
                                        );
                                        ui.painter().galley(rect.min + egui::vec2(pad_x, pad_y), galley, st_col);
                                        resp.on_hover_text(st_tip);

                                        // Battles
                                        ui.label(
                                            RichText::new(cap.battles_done.to_string())
                                                .color(if cap.battles_done > 0 { SUCCESS } else { TEXT_MUTED }),
                                        );

                                        // Remain
                                        let rem_str = cap
                                            .remain_attacks
                                            .map(|v| format!("{}/6", v))
                                            .unwrap_or_else(|| "-".to_string());
                                        ui.label(
                                            RichText::new(rem_str).color(match cap.remain_attacks {
                                                Some(0) => TEXT_MUTED,
                                                Some(_) => ACCENT,
                                                None => TEXT_MUTED,
                                            }),
                                        );

                                        // CC Gold balance
                                        let cg_str = cap
                                            .cc_gold
                                            .map(Self::fmt_compact_res)
                                            .unwrap_or_else(|| "-".to_string());
                                        let cg_lbl = ui.label(RichText::new(cg_str).color(if cap.cc_gold.is_some() { TEXT_PRIMARY } else { TEXT_MUTED }));
                                        if let Some(v) = cap.cc_gold {
                                            cg_lbl.on_hover_text(format!("CC Gold: {}", v));
                                        }

                                        // CC Gold gain
                                        let gain_str = if cap.cc_gold_gain > 0 {
                                            format!("+{}", Self::fmt_compact_res(cap.cc_gold_gain))
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(gain_str).color(if cap.cc_gold_gain > 0 { SUCCESS } else { TEXT_MUTED }))
                                            .on_hover_text(xbemod_common::tr_fmt(
                                                "accounts.tip_cc_gain",
                                                &[("val", &cap.cc_gold_gain.to_string())],
                                            ));

                                        // Medals
                                        let md_str = cap
                                            .cc_medal
                                            .map(Self::fmt_compact_res)
                                            .unwrap_or_else(|| "-".to_string());
                                        let md_lbl = ui.label(RichText::new(md_str).color(if cap.cc_medal.is_some() { TEXT_PRIMARY } else { TEXT_MUTED }));
                                        if let Some(v) = cap.cc_medal {
                                            md_lbl.on_hover_text(xbemod_common::tr_fmt(
                                                "accounts.tip_cc_medals",
                                                &[("val", &v.to_string())],
                                            ));
                                        }

                                        // Trophies
                                        let tr_str = cap
                                            .cc_trophy
                                            .map(Self::fmt_compact_res)
                                            .unwrap_or_else(|| "-".to_string());
                                        let tr_lbl = ui.label(RichText::new(tr_str).color(if cap.cc_trophy.is_some() { TEXT_PRIMARY } else { TEXT_MUTED }));
                                        if let Some(v) = cap.cc_trophy {
                                            tr_lbl.on_hover_text(xbemod_common::tr_fmt(
                                                "accounts.tip_cc_trophies",
                                                &[("val", &v.to_string())],
                                            ));
                                        }

                                        // Miners / Frost
                                        let units_str = if cap.battles_done > 0 {
                                            format!("{} / {}", cap.total_miners_deployed, cap.total_frosts_cast)
                                        } else {
                                            "-".to_string()
                                        };
                                        ui.label(RichText::new(units_str).color(if cap.battles_done > 0 { TEXT_SECONDARY } else { TEXT_MUTED }));

                                        // Last Raid
                                        let last_str = Self::fmt_epoch_ago(cap.last_raid_epoch_secs);
                                        ui.label(RichText::new(&last_str).color(TEXT_SECONDARY));

                                        ui.end_row();
                                    }
                                });
                        });
                },
            );
        });
    }
    fn attack_report_tab(&mut self, ui: &mut egui::Ui) {
        if let Some((rep, secs)) = self
            .bot_telemetry
            .as_ref()
            .and_then(|arc| arc.lock().ok())
            .map(|t| (t.attack_report.clone(), t.session_elapsed_secs))
        {
            if rep.total_attacks > 0 || self.last_attack_report.is_none() {
                self.last_attack_report = Some(rep);
            }
            self.last_session_elapsed_secs = secs;
        }

        let rep = self.last_attack_report.clone().unwrap_or_default();
        let elapsed = self.last_session_elapsed_secs;
        let (rg, re, rd) = rep.hourly_rates(elapsed);
        let losses = rep.total_attacks.saturating_sub(rep.total_wins);

        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            widgets::responsive_kpi_strip(
                ui,
                180.0,
                &[4, 2, 1],
                &[
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("attack_report.kpi_gold"),
                        value: format!(
                            "+{} ({}/h)",
                            xbemod_core::attack::report::format_res_short(rep.total_gold),
                            xbemod_core::attack::report::format_res_short(rg)
                        ),
                        accent: WARNING,
                    },
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("attack_report.kpi_elixir"),
                        value: format!(
                            "+{} ({}/h)",
                            xbemod_core::attack::report::format_res_short(rep.total_elixir),
                            xbemod_core::attack::report::format_res_short(re)
                        ),
                        accent: ACCENT_HOVER,
                    },
                    widgets::KpiItem {
                        icon: icons::COINS,
                        label: xbemod_common::tr("attack_report.kpi_dark"),
                        value: format!(
                            "+{} ({}/h)",
                            xbemod_core::attack::report::format_res_short(rep.total_dark),
                            xbemod_core::attack::report::format_res_short(rd)
                        ),
                        accent: INFO,
                    },
                    widgets::KpiItem {
                        icon: icons::SWORD,
                        label: xbemod_common::tr("attack_report.kpi_raids"),
                        value: xbemod_common::tr_fmt(
                            "attack_report.kpi_raids_val",
                            &[
                                ("atk", &rep.total_attacks.to_string()),
                                ("wins", &rep.total_wins.to_string()),
                                ("losses", &losses.to_string()),
                                ("stars", &format!("{:.1}", rep.avg_stars())),
                                ("pct", &format!("{:.0}", rep.avg_pct())),
                            ],
                        ),
                        accent: SUCCESS,
                    },
                ],
            );

            ui.add_space(10.0);

            self.card_with_icon(
            ui,
            icons::COINS,
            xbemod_common::tr("attack_report.card_title"),
            Some(xbemod_common::tr("attack_report.card_sub")),
            |s, ui| {
                if rep.total_attacks == 0 {
                    let msg = if s.running {
                        xbemod_common::tr_fmt(
                            "attack_report.empty_running",
                            &[("elapsed", &xbemod_core::attack::report::format_duration_hms(elapsed))],
                        )
                    } else {
                        xbemod_common::tr("attack_report.empty_idle").to_string()
                    };
                    ui.label(RichText::new(msg).color(TEXT_MUTED));
                    return;
                }

                let (ag, ae, ad) = rep.avg_loot();
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr_fmt(
                            "attack_report.summary_line",
                            &[
                                ("elapsed", &xbemod_core::attack::report::format_duration_hms(elapsed)),
                                ("searches", &rep.total_searches.to_string()),
                                ("gold", &xbemod_core::attack::report::format_res_k(ag)),
                                ("elixir", &xbemod_core::attack::report::format_res_k(ae)),
                                ("dark", &ad.to_string()),
                            ],
                        ))
                        .color(TEXT_SECONDARY),
                    );
                    if rep.total_bonus_gold > 0 || rep.total_bonus_elixir > 0 || rep.total_bonus_dark > 0 {
                        ui.separator();
                        ui.label(
                            RichText::new(xbemod_common::tr_fmt(
                                "attack_report.win_bonus",
                                &[
                                    ("gold", &xbemod_core::attack::report::format_res_short(rep.total_bonus_gold)),
                                    ("elixir", &xbemod_core::attack::report::format_res_short(rep.total_bonus_elixir)),
                                    ("dark", &xbemod_core::attack::report::format_res_short(rep.total_bonus_dark)),
                                ],
                            ))
                            .color(SUCCESS),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("attack_report.filter_account"))
                            .color(TEXT_MUTED),
                    );
                    if ui
                        .selectable_label(s.attack_report_filter_account.is_none(), xbemod_common::tr("common.all"))
                        .clicked()
                    {
                        s.attack_report_filter_account = None;
                    }
                    for (ac, st) in &rep.per_account {
                        let label = format!(
                            "#{} ({}atk: +{}G/+{}E/+{}D)",
                            ac,
                            st.attacks,
                            xbemod_core::attack::report::format_res_short(st.gold),
                            xbemod_core::attack::report::format_res_short(st.elixir),
                            xbemod_core::attack::report::format_res_short(st.dark),
                        );
                        if ui.selectable_label(s.attack_report_filter_account == Some(*ac), label).clicked() {
                            s.attack_report_filter_account = Some(*ac);
                        }
                    }
                    if !s.running && ui.button(xbemod_common::tr("attack_report.clear_view")).clicked() {
                        s.last_attack_report = None;
                        s.last_session_elapsed_secs = 0;
                        s.attack_report_filter_account = None;
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .max_height(ui.available_height().max(260.0))
                    .show(ui, |ui| {
                        egui::Grid::new("attack_report_full_table")
                            .striped(true)
                            .spacing([14.0, 5.0])
                            .show(ui, |ui| {
                                for h in ["#", "AC", "TIME", "DUR", "SRC", "MD", "GOLD", "ELIX", "DE", "S", "%", "RES", "END", "B.GOLD", "B.ELIX", "B.DE"] {
                                    ui.label(RichText::new(h).small().strong().color(TEXT_SECONDARY));
                                }
                                ui.end_row();
                                for e in rep
                                    .entries
                                    .iter()
                                    .rev()
                                    .filter(|e| s.attack_report_filter_account.map_or(true, |ac| e.account == Some(ac)))
                                {
                                    let ac = e.account.map(|a| a.to_string()).unwrap_or_else(|| "-".to_string());
                                    let pct = e.destruction_pct.map(|p| format!("{}%", p)).unwrap_or_else(|| "-".to_string());
                                    let (res_txt, res_col) = match e.won {
                                        Some(true) => (xbemod_common::tr("attack_report.res_win"), SUCCESS),
                                        Some(false) => (xbemod_common::tr("attack_report.res_lose"), DANGER),
                                        None => ("-", TEXT_MUTED),
                                    };
                                    let bg = if e.bonus_loot.ok { xbemod_core::attack::report::format_res_k(e.bonus_loot.gold) } else { "-".to_string() };
                                    let be = if e.bonus_loot.ok { xbemod_core::attack::report::format_res_k(e.bonus_loot.elixir) } else { "-".to_string() };
                                    let bd = if e.bonus_loot.ok { e.bonus_loot.dark.to_string() } else { "-".to_string() };
                                    ui.label(RichText::new(e.index.to_string()).monospace().small());
                                    ui.label(RichText::new(ac).monospace().small());
                                    ui.label(RichText::new(&e.time_hhmm).monospace().small());
                                    ui.label(RichText::new(format!("{}s", e.duration_secs)).monospace().small());
                                    ui.label(RichText::new(e.searches.to_string()).monospace().small());
                                    ui.label(RichText::new(&e.strategy).monospace().small());
                                    ui.label(RichText::new(xbemod_core::attack::report::format_res_k(e.gained_loot.gold)).monospace().small().color(WARNING));
                                    ui.label(RichText::new(xbemod_core::attack::report::format_res_k(e.gained_loot.elixir)).monospace().small().color(ACCENT_HOVER));
                                    ui.label(RichText::new(e.gained_loot.dark.to_string()).monospace().small().color(INFO));
                                    ui.label(RichText::new(e.stars.to_string()).monospace().small());
                                    ui.label(RichText::new(pct).monospace().small());
                                    ui.label(RichText::new(res_txt).monospace().small().color(res_col));
                                    ui.label(RichText::new(&e.end_reason).monospace().small().color(TEXT_SECONDARY));
                                    ui.label(RichText::new(bg).monospace().small().color(SUCCESS));
                                    ui.label(RichText::new(be).monospace().small().color(SUCCESS));
                                    ui.label(RichText::new(bd).monospace().small().color(SUCCESS));
                                    ui.end_row();
                                }
                            });
                    });
            },
        );
        });
    }

    fn village_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(Margin { right: 6.0, ..Default::default() })
                .show(ui, |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        widgets::responsive_columns_2_or_1(
                            ui,
                            self,
                            366.0,
                            |s, ui| {
                                s.card_village_collection(ui);
                                s.card_village_obstacles(ui);
                                s.card_village_timers(ui);
                            },
                            |s, ui| {
                                s.card_village_daily_challenges(ui);
                                s.card_village_super_troop(ui);
                                s.card_village_trader(ui);
                            },
                        );
                    });
                });
        });
    }

    fn card_village_collection(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::COINS,
            xbemod_common::tr("village.collection_title"),
            Some(xbemod_common::tr("village.collection_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.collect_enabled,
                    xbemod_common::tr("village.collect_resources"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.collect_gembox,
                    xbemod_common::tr("village.collect_gembox"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.collect_treasury,
                    xbemod_common::tr("village.collect_treasury"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clear_tombstones,
                    xbemod_common::tr("village.clear_tombstones"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.collect_loot_cart,
                    xbemod_common::tr("village.collect_loot_cart"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clan_capital_gold,
                    xbemod_common::tr("village.clan_capital_forge"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.achievements,
                    xbemod_common::tr("village.claim_achievements"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.free_magic_items,
                    xbemod_common::tr("village.free_magic_items"),
                );
                if s.config.village.free_magic_items {
                    ui.indent("free_magic_sell_indent", |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.free_magic_sell_when_full,
                            xbemod_common::tr("village.free_magic_sell_when_full"),
                        );
                    });
                }
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.sell_magic_items,
                    xbemod_common::tr("village.sell_magic_items"),
                );
                if s.config.village.sell_magic_items {
                    ui.indent("sell_magic_items_indent", |ui| {
                        ui.label(
                            egui::RichText::new(xbemod_common::tr("village.sell_magic_items_hint"))
                                .size(11.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(2.0);
                        egui::Grid::new("sell_magic_items_grid")
                            .num_columns(3)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                for (idx, (stem, label)) in
                                    xbemod_core::village::magic_items::MAGIC_ITEM_CATALOG
                                        .iter()
                                        .enumerate()
                                {
                                    let mut checked = s
                                        .config
                                        .village
                                        .sell_magic_items_list
                                        .iter()
                                        .any(|v| v == *stem);
                                    if ui.checkbox(&mut checked, *label).changed() {
                                        if checked {
                                            if !s
                                                .config
                                                .village
                                                .sell_magic_items_list
                                                .iter()
                                                .any(|v| v == *stem)
                                            {
                                                s.config
                                                    .village
                                                    .sell_magic_items_list
                                                    .push((*stem).to_string());
                                            }
                                        } else {
                                            s.config
                                                .village
                                                .sell_magic_items_list
                                                .retain(|v| v != *stem);
                                        }
                                    }
                                    if (idx + 1) % 3 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                }
            },
        );
    }

    fn card_village_obstacles(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::TREE,
            xbemod_common::tr("village.obstacles_title"),
            Some(xbemod_common::tr("village.obstacles_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clear_obstacles,
                    xbemod_common::tr("village.clear_obstacles"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clear_obstacles_event,
                    xbemod_common::tr("village.clear_obstacles_event"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clear_obstacles_stone,
                    xbemod_common::tr("village.clear_obstacles_stone"),
                );
            },
        );
    }

    fn card_village_daily_challenges(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::CHECK_CIRCLE,
            xbemod_common::tr("village.daily_challenges_title"),
            Some(xbemod_common::tr("village.daily_challenges_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.daily_bonus,
                    xbemod_common::tr("village.daily_bonus"),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.village.daily_bonus, |ui| {
                    ui.indent("daily_bonus_opts", |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.daily_bonus_sell_when_full,
                            xbemod_common::tr("village.daily_bonus_sell"),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(xbemod_common::tr("village.reward_priority_label"))
                                .color(TEXT_SECONDARY),
                        );
                        const DAILY_REWARD_SUGGESTIONS: &[&str] = &[
                            "Book of Everything",
                            "Book of Heroes",
                            "Book of Building",
                            "Book of Fighting",
                            "Book of Spells",
                            "Rune of Dark Elixir",
                            "Rune of Gold",
                            "Rune of Elixir",
                            "Rune of Builder Gold",
                            "Rune of Builder Elixir",
                            "Shovel of Obstacles",
                            "Builder Potion",
                            "Research Potion",
                            "Pet Potion",
                            "Wall Ring",
                            "Chest",
                            "Clock Tower Potion",
                            "Resource Potion",
                            "Hero Potion",
                            "Power Potion",
                            "Super Potion",
                            "Training Potion",
                            "Dark Elixir",
                            "Capital Gold",
                            "Gold",
                            "Elixir",
                            "Builder Gold",
                            "Builder Elixir",
                        ];
                        widgets::string_list_editor(
                            ui,
                            "daily_bonus_reward_priority",
                            &mut s.config.village.daily_bonus_reward_priority,
                            &mut s.list_drafts,
                            xbemod_common::tr("village.reward_name_hint"),
                            DAILY_REWARD_SUGGESTIONS,
                        );
                    });
                });
            },
        );
    }

    fn card_village_super_troop(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::LIGHTNING,
            xbemod_common::tr("village.super_troop_title"),
            Some(xbemod_common::tr("village.super_troop_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.boost_super_troop,
                    xbemod_common::tr("village.boost_super_troop"),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.village.boost_super_troop, |ui| {
                    ui.indent("boost_super_troop_cfg", |ui| {
                        {
                            use xbemod_common::config::SuperTroopBoostPriority;
                            let mut cur_prio = s.config.village.effective_super_troop_priority();
                            let prio_label = |p: SuperTroopBoostPriority| -> &str {
                                match p {
                                    SuperTroopBoostPriority::DarkElixirFirst => {
                                        xbemod_common::tr("village.boost_super_troop_prio_de_first")
                                    }
                                    SuperTroopBoostPriority::PotionFirst => {
                                        xbemod_common::tr("village.boost_super_troop_prio_potion_first")
                                    }
                                }
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(xbemod_common::tr("village.boost_super_troop_priority"))
                                        .color(TEXT_SECONDARY),
                                );
                                egui::ComboBox::from_id_source("boost_super_troop_priority")
                                    .selected_text(prio_label(cur_prio))
                                    .width(205.0)
                                    .show_ui(ui, |ui| {
                                        for opt in [
                                            SuperTroopBoostPriority::DarkElixirFirst,
                                            SuperTroopBoostPriority::PotionFirst,
                                        ] {
                                            ui.selectable_value(&mut cur_prio, opt, prio_label(opt));
                                        }
                                    });
                            });
                            if cur_prio != s.config.village.effective_super_troop_priority() {
                                s.config.village.boost_super_troop_priority = Some(cur_prio);
                                s.config.village.boost_super_troop_use_potion =
                                    cur_prio == SuperTroopBoostPriority::PotionFirst;
                            }
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(xbemod_common::tr("village.boost_super_troop_label"))
                                .color(TEXT_SECONDARY),
                        );
                        if s.config.village.boost_super_troop_list.len() > 1 {
                            s.config.village.boost_super_troop_list.truncate(1);
                        }
                        let mut selected = s
                            .config
                            .village
                            .boost_super_troop_list
                            .first()
                            .cloned()
                            .unwrap_or_default();
                        let display_txt = if selected.is_empty() {
                            xbemod_common::tr("village.boost_super_troop_empty").to_string()
                        } else {
                            selected.clone()
                        };
                        ui.horizontal_wrapped(|ui| {
                            egui::ComboBox::from_id_source("boost_super_troop_combo")
                                .selected_text(display_txt)
                                .width(180.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut selected,
                                        String::new(),
                                        xbemod_common::tr("village.boost_super_troop_empty"),
                                    );
                                    for &name in xbemod_core::village::super_troop::SUPER_TROOP_NAMES {
                                        ui.selectable_value(&mut selected, name.to_string(), name);
                                    }
                                });
                            if !selected.is_empty()
                                && ui
                                    .button(RichText::new(xbemod_common::tr("common.clear")).color(DANGER))
                                    .clicked()
                            {
                                selected.clear();
                            }
                        });
                        if selected.is_empty() {
                            s.config.village.boost_super_troop_list.clear();
                        } else {
                            s.config.village.boost_super_troop_list = vec![selected];
                        }
                    });
                });
            },
        );
    }

    fn card_village_timers(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::CLOCK,
            xbemod_common::tr("village.timers_title"),
            Some(xbemod_common::tr("village.timers_sub")),
            |s, ui| {
                egui::Grid::new("village_intervals_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("village.cycle_interval"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.village.cycle_interval_secs)
                                .range(5..=600)
                                .suffix(" s"),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("village.collect_interval"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.village.collect_interval_secs)
                                .range(30..=3600)
                                .suffix(" s"),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("village.upgrade_check_interval"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.village.upgrade_interval_secs)
                                .range(30..=3600)
                                .suffix(" s"),
                        );
                        ui.end_row();
                    });
            },
        );
    }

    fn card_village_trader(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SPARKLE,
            xbemod_common::tr("village.trader_title"),
            Some(xbemod_common::tr("village.trader_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.trader_enabled,
                    xbemod_common::tr("village.trader_enable"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.trader_buy_raid,
                    xbemod_common::tr("village.trader_buy_raid"),
                );
                let buy_enabled = s.config.village.trader_buy_raid;
                ui.add_space(4.0);
                ui.add_enabled_ui(buy_enabled, |ui| {
                    ui.indent("trader_buy_opts", |ui| {
                        egui::Grid::new("trader_items_grid")
                            .num_columns(2)
                            .spacing([16.0, 4.0])
                            .show(ui, |ui| {
                                ui.checkbox(
                                    &mut s.config.village.trader_buy_starry_ore,
                                    xbemod_common::tr("village.trader_buy_starry"),
                                );
                                ui.checkbox(
                                    &mut s.config.village.trader_buy_glowy_ore,
                                    xbemod_common::tr("village.trader_buy_glowy"),
                                );
                                ui.end_row();

                                ui.checkbox(
                                    &mut s.config.village.trader_buy_shiny_ore,
                                    xbemod_common::tr("village.trader_buy_shiny"),
                                );
                                ui.checkbox(
                                    &mut s.config.village.trader_buy_research_pot,
                                    xbemod_common::tr("village.trader_buy_research"),
                                );
                                ui.end_row();

                                ui.checkbox(
                                    &mut s.config.village.trader_buy_builder_gold,
                                    xbemod_common::tr("village.trader_buy_builder_gold"),
                                );
                                ui.checkbox(
                                    &mut s.config.village.trader_buy_builder_elixir,
                                    xbemod_common::tr("village.trader_buy_builder_elixir"),
                                );
                                ui.end_row();

                                ui.checkbox(
                                    &mut s.config.village.trader_buy_clock_tower_pot,
                                    xbemod_common::tr("village.trader_buy_clock_tower"),
                                );
                                ui.checkbox(
                                    &mut s.config.village.trader_buy_hero_pot,
                                    xbemod_common::tr("village.trader_buy_hero_pot"),
                                );
                                ui.end_row();

                                ui.checkbox(
                                    &mut s.config.village.trader_buy_power_pot,
                                    xbemod_common::tr("village.trader_buy_power_pot"),
                                );
                                ui.label("");
                                ui.end_row();
                            });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(xbemod_common::tr("village.trader_min_save"))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add(
                                egui::DragValue::new(
                                    &mut s.config.village.trader_min_save_medals,
                                )
                                .range(0..=5000)
                                .speed(50.0),
                            );
                            ui.label(
                                RichText::new(xbemod_common::tr("village.trader_save_hint"))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                });
            },
        );
    }

    fn builder_base_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(Margin { right: 6.0, ..Default::default() })
                .show(ui, |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        widgets::responsive_columns_2_or_1(
                            ui,
                            self,
                            366.0,
                            |s, ui| {
                                s.card_bb_routine(ui);
                                s.card_bb_attack(ui);
                            },
                            |s, ui| {
                                s.card_bb_upgrade(ui);
                            },
                        );
                    });
                });
        });
    }

    fn card_bb_routine(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::COMPASS,
            xbemod_common::tr("village.bb_routine_title"),
            Some(xbemod_common::tr("village.bb_routine_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.builder_base_enabled,
                    xbemod_common::tr("village.bb_enable"),
                )
                .on_hover_text(xbemod_common::tr("village.bb_enable_tip"));
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.village.builder_base_enabled, |ui| {
                    ui.indent("bb_routine_opts", |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.builder_base_collect,
                            xbemod_common::tr("village.bb_collect"),
                        )
                        .on_hover_text(xbemod_common::tr("village.bb_collect_tip"));
                        ui.add_space(4.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.scheduler.clock_tower,
                            xbemod_common::tr("village.bb_clock_tower"),
                        )
                        .on_hover_text(xbemod_common::tr("village.bb_clock_tower_tip"));
                        ui.add_space(4.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.bb_clear_obstacles,
                            xbemod_common::tr("village.bb_clear_obstacles"),
                        )
                        .on_hover_text(xbemod_common::tr("village.bb_clear_obstacles_tip"));
                        ui.add_space(4.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.bb_clear_obstacles_stone,
                            xbemod_common::tr("village.bb_clear_obstacles_stone"),
                        )
                        .on_hover_text(xbemod_common::tr("village.bb_clear_obstacles_stone_tip"));
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                egui::Grid::new("builder_base_intervals_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("village.bb_visit_interval"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(
                                &mut s.config.village.builder_base_interval_secs,
                            )
                            .range(60..=86400)
                            .suffix(" s"),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("village.bb_clock_interval"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(
                                &mut s.config.scheduler.clock_tower_interval_hours,
                            )
                            .range(1..=24)
                            .suffix(" h"),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(xbemod_common::tr("village.bb_visit_multi_hint"))
                        .small()
                        .color(TEXT_MUTED),
                );
            },
        );
    }

    fn card_bb_attack(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SWORD,
            xbemod_common::tr("village.bb_attack_title"),
            Some(xbemod_common::tr("village.bb_attack_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.builder_base_attack,
                    xbemod_common::tr("village.bb_attack"),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.village.builder_base_attack, |ui| {
                    ui.indent("bb_atk_opts", |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.builder_base_attack_only_star_bonus,
                            xbemod_common::tr("village.bb_attack_star_bonus"),
                        );
                        ui.add_space(6.0);
                        egui::Grid::new("bb_attack_opts_grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(xbemod_common::tr("village.bb_attacks_per_cycle"))
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add(
                                    egui::DragValue::new(
                                        &mut s.config.village.max_attack_bb,
                                    )
                                    .range(1..=10),
                                );
                                ui.end_row();
                            });
                    });
                });
            },
        );
    }

    fn card_bb_upgrade(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::HAMMER,
            xbemod_common::tr("village.bb_upgrade_title"),
            Some(xbemod_common::tr("village.bb_upgrade_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.builder_base_upgrade,
                    xbemod_common::tr("village.bb_upgrade"),
                );
                ui.add_space(4.0);

                ui.add_enabled_ui(s.config.village.builder_base_upgrade, |ui| {
                    ui.indent("bb_upgrade_master_opts", |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.bb_buildings.enabled,
                            xbemod_common::tr("village.bb_bld_enable"),
                        );
                        ui.add_space(2.0);
                        ui.add_enabled_ui(s.config.village.bb_buildings.enabled, |ui| {
                            ui.indent("bb_bld_opts", |ui| {
                                widgets::toggle_switch(
                                    ui,
                                    &mut s.config.village.bb_buildings.upgrade_any,
                                    xbemod_common::tr("village.bb_bld_upgrade_any"),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(xbemod_common::tr("village.bb_bld_priority_label"))
                                        .small()
                                        .color(TEXT_SECONDARY),
                                );
                                const BB_BUILDINGS_PRESETS: &[&str] = &[
                                    "Builder Hall",
                                    "Star Laboratory",
                                    "Clock Tower",
                                    "Builder Barracks",
                                    "Reinforcement Camp",
                                    "B.O.B Control",
                                    "O.T.T.O's Outpost",
                                    "Healing Hut",
                                    "Battle Machine",
                                    "Battle Copter",
                                    "Gem Mine",
                                    "Gold Mine",
                                    "Elixir Collector",
                                    "Gold Storage",
                                    "Elixir Storage",
                                    "Mega Tesla",
                                    "Lava Launcher",
                                    "Roaster",
                                    "Giant Cannon",
                                    "Multi Mortar",
                                    "Crusher",
                                    "Air Bombs",
                                    "X-Bow",
                                    "Guard Post",
                                    "Firecrackers",
                                    "Hidden Tesla",
                                    "Double Cannon",
                                    "Archer Tower",
                                    "Cannon",
                                ];
                                widgets::string_list_editor(
                                    ui,
                                    "bb_buildings_priority",
                                    &mut s.config.village.bb_buildings.priority,
                                    &mut s.list_drafts,
                                    xbemod_common::tr("village.bb_bld_hint"),
                                    BB_BUILDINGS_PRESETS,
                                );
                            });
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(4.0);

                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.bb_lab.enabled,
                            xbemod_common::tr("village.bb_lab_enable"),
                        );
                        ui.add_space(2.0);
                        ui.add_enabled_ui(s.config.village.bb_lab.enabled, |ui| {
                            ui.indent("bb_lab_opts", |ui| {
                                widgets::toggle_switch(
                                    ui,
                                    &mut s.config.village.bb_lab.upgrade_any,
                                    xbemod_common::tr("village.bb_lab_upgrade_any"),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(xbemod_common::tr("village.bb_lab_priority_label"))
                                        .small()
                                        .color(TEXT_SECONDARY),
                                );
                                const BB_LAB_PRESETS: &[&str] = &[
                                    "Raged Barbarian",
                                    "Sneaky Archer",
                                    "Boxer Giant",
                                    "Beta Minion",
                                    "Bomber",
                                    "Baby Dragon",
                                    "Cannon Cart",
                                    "Night Witch",
                                    "Drop Ship",
                                    "Power P.E.K.K.A",
                                    "Hog Glider",
                                    "Electrofire Wizard",
                                ];
                                widgets::string_list_editor(
                                    ui,
                                    "bb_lab_priority",
                                    &mut s.config.village.bb_lab.priority,
                                    &mut s.list_drafts,
                                    xbemod_common::tr("village.bb_lab_hint"),
                                    BB_LAB_PRESETS,
                                );
                            });
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(4.0);

                        widgets::toggle_switch(
                            ui,
                            &mut s.config.village.wallbb_enabled,
                            xbemod_common::tr("village.bb_wall_upgrade"),
                        );
                        ui.add_space(6.0);
                        ui.add_enabled_ui(s.config.village.wallbb_enabled, |ui| {
                            ui.indent("bb_wall_opts", |ui| {
                                egui::Grid::new("bb_walls_resources_grid")
                                    .num_columns(2)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        widgets::toggle_switch(
                                            ui,
                                            &mut s.config.village.wallbb_use_gold,
                                            xbemod_common::tr("village.bb_use_gold"),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(xbemod_common::tr("village.bb_min_gold"))
                                                    .color(TEXT_SECONDARY),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut s.config.village.wallbb_min_gold)
                                                    .speed(50_000.0)
                                                    .range(0..=20_000_000),
                                            );
                                        });
                                        ui.end_row();

                                        widgets::toggle_switch(
                                            ui,
                                            &mut s.config.village.wallbb_use_elixir,
                                            xbemod_common::tr("village.bb_use_elixir"),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(xbemod_common::tr("village.bb_min_elixir"))
                                                    .color(TEXT_SECONDARY),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut s.config.village.wallbb_min_elixir)
                                                    .speed(50_000.0)
                                                    .range(0..=20_000_000),
                                            );
                                        });
                                        ui.end_row();
                                    });
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(xbemod_common::tr("village.bb_wall_hint"))
                                            .small()
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
                });
            },
        );
    }
    fn clan_games_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(Margin { right: 6.0, ..Default::default() })
                .show(ui, |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        widgets::responsive_columns_2_or_1(
                            ui,
                            self,
                            366.0,
                            |s, ui| {
                                s.card_cg_core(ui);
                                s.card_cg_reward_priority(ui);
                            },
                            |s, ui| {
                                s.card_cg_challenges(ui);
                            },
                        );
                    });
                });
        });
    }

    fn card_cg_core(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SPARKLE,
            xbemod_common::tr("cg.title"),
            Some(xbemod_common::tr("cg.sub")),
            |s, ui| {
                let cg = &mut s.config.village.clan_games_config;
                cg.normalize_reward_priority();

                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.clan_games,
                    xbemod_common::tr("cg.enable"),
                );

                ui.add_space(6.0);
                egui::Grid::new("cg_core_settings_grid")
                    .num_columns(2)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("cg.stop_score"))
                                .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(xbemod_common::tr("cg.stop_score_tip"));
                        ui.add(
                            egui::DragValue::new(&mut cg.stop_before_purge_score)
                                .range(
                                    xbemod_common::CG_STOP_SCORE_MIN
                                        ..=xbemod_common::CG_STOP_SCORE_MAX,
                                )
                                .speed(50.0),
                        )
                        .on_hover_text(xbemod_common::tr("cg.stop_score_tip"));
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("cg.purge_until_days"))
                                .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(xbemod_common::tr("cg.purge_until_tip"));
                        ui.add(egui::DragValue::new(&mut cg.purge_until_days).range(0..=6))
                            .on_hover_text(xbemod_common::tr("cg.purge_until_tip"));
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("cg.purge_max_mv_attacks"))
                                .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(xbemod_common::tr("cg.purge_max_mv_attacks_tip"));
                        ui.add(
                            egui::DragValue::new(&mut cg.purge_only_max_mv_attacks)
                                .range(1..=10),
                        )
                        .on_hover_text(xbemod_common::tr("cg.purge_max_mv_attacks_tip"));
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("cg.normal_full_storage"))
                                .color(TEXT_SECONDARY),
                        );
                        let normal_lbl = match cg.normal_tier_full_storage {
                            xbemod_common::CgFullStorageAction::TakeGems => {
                                xbemod_common::tr("cg.full_take_gems")
                            }
                            xbemod_common::CgFullStorageAction::SkipAndPickOther => {
                                xbemod_common::tr("cg.full_skip_other")
                            }
                        };
                        egui::ComboBox::from_id_source("cg_normal_full_storage")
                            .selected_text(normal_lbl)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut cg.normal_tier_full_storage,
                                    xbemod_common::CgFullStorageAction::TakeGems,
                                    xbemod_common::tr("cg.full_take_gems"),
                                );
                                ui.selectable_value(
                                    &mut cg.normal_tier_full_storage,
                                    xbemod_common::CgFullStorageAction::SkipAndPickOther,
                                    xbemod_common::tr("cg.full_skip_other"),
                                );
                            });
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("cg.bonus_full_storage"))
                                .color(TEXT_SECONDARY),
                        );
                        let bonus_lbl = match cg.bonus_tier_full_storage {
                            xbemod_common::CgFullStorageAction::TakeGems => {
                                xbemod_common::tr("cg.full_take_gems")
                            }
                            xbemod_common::CgFullStorageAction::SkipAndPickOther => {
                                xbemod_common::tr("cg.full_skip_other")
                            }
                        };
                        egui::ComboBox::from_id_source("cg_bonus_full_storage")
                            .selected_text(bonus_lbl)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut cg.bonus_tier_full_storage,
                                    xbemod_common::CgFullStorageAction::TakeGems,
                                    xbemod_common::tr("cg.full_take_gems"),
                                );
                                ui.selectable_value(
                                    &mut cg.bonus_tier_full_storage,
                                    xbemod_common::CgFullStorageAction::SkipAndPickOther,
                                    xbemod_common::tr("cg.full_skip_other"),
                                );
                            });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("cg.challenge_mode"))
                            .color(TEXT_SECONDARY),
                    );
                    let mode_lbl = match cg.challenge_mode {
                        xbemod_common::clan_games::CgChallengeMode::All => {
                            xbemod_common::tr("cg.mode_all")
                        }
                        xbemod_common::clan_games::CgChallengeMode::MvOnly => {
                            xbemod_common::tr("cg.mode_mv_only")
                        }
                        xbemod_common::clan_games::CgChallengeMode::BbOnly => {
                            xbemod_common::tr("cg.mode_bb_only")
                        }
                    };
                    egui::ComboBox::from_id_source("cg_challenge_mode")
                        .selected_text(mode_lbl)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut cg.challenge_mode,
                                xbemod_common::clan_games::CgChallengeMode::All,
                                xbemod_common::tr("cg.mode_all"),
                            );
                            ui.selectable_value(
                                &mut cg.challenge_mode,
                                xbemod_common::clan_games::CgChallengeMode::MvOnly,
                                xbemod_common::tr("cg.mode_mv_only"),
                            );
                            ui.selectable_value(
                                &mut cg.challenge_mode,
                                xbemod_common::clan_games::CgChallengeMode::BbOnly,
                                xbemod_common::tr("cg.mode_bb_only"),
                            );
                        });
                });
                ui.add_space(3.0);
                widgets::toggle_switch(ui, &mut cg.auto_purge, xbemod_common::tr("cg.auto_purge"));
                ui.add_space(3.0);
                widgets::toggle_switch(
                    ui,
                    &mut cg.force_switch_if_no_event,
                    xbemod_common::tr("cg.force_switch"),
                );
                ui.add_space(3.0);
                widgets::toggle_switch(
                    ui,
                    &mut cg.auto_claim_reward,
                    xbemod_common::tr("cg.auto_claim"),
                );
            },
        );
    }

    fn card_cg_reward_priority(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::COINS,
            xbemod_common::tr("cg.reward_priority_title"),
            Some(xbemod_common::tr("cg.reward_priority_sub")),
            |s, ui| {
                let cg = &mut s.config.village.clan_games_config;
                cg.normalize_reward_priority();
                let mut swap: Option<(usize, usize)> = None;
                let len = cg.reward_priority.len();
                for (idx, item) in cg.reward_priority.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}.", idx + 1))
                                .small()
                                .color(TEXT_MUTED),
                        );
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("▲").small())
                            .on_hover_text(xbemod_common::tr("cg.move_up"))
                            .clicked()
                        {
                            swap = Some((idx, idx - 1));
                        }
                        if ui
                            .add_enabled(idx + 1 < len, egui::Button::new("▼").small())
                            .on_hover_text(xbemod_common::tr("cg.move_down"))
                            .clicked()
                        {
                            swap = Some((idx, idx + 1));
                        }
                        ui.label(
                            RichText::new(xbemod_common::tr(item.i18n_key()))
                                .color(TEXT_SECONDARY),
                        );
                    });
                }
                if let Some((a, b)) = swap {
                    cg.reward_priority.swap(a, b);
                }
            },
        );
    }

    fn card_cg_challenges(&mut self, ui: &mut egui::Ui) {
        let total_challenges = xbemod_common::CLAN_GAMES_CHALLENGES.len();
        let enabled_count = xbemod_common::CLAN_GAMES_CHALLENGES
            .iter()
            .filter(|c| self.config.village.clan_games_config.is_challenge_enabled(c.id))
            .count();
        let ch_header = format!(
            "{} ({})",
            xbemod_common::tr("cg.challenges_title"),
            xbemod_common::tr_fmt(
                "cg.challenges_selected",
                &[
                    ("count", &enabled_count.to_string()),
                    ("total", &total_challenges.to_string()),
                ],
            )
        );
        self.card_with_icon(
            ui,
            icons::CHECK_CIRCLE,
            &ch_header,
            None,
            |s, ui| {
                let cg = &mut s.config.village.clan_games_config;
                if enabled_count == 0 {
                    ui.label(
                        RichText::new(xbemod_common::tr("cg.empty_hint"))
                            .small()
                            .color(WARNING),
                    );
                    ui.add_space(4.0);
                }

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(icons::MAGNIFYING_GLASS)
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut s.cg_challenge_search)
                            .desired_width(240.0)
                            .hint_text(xbemod_common::tr("cg.search_placeholder")),
                    );
                    if !s.cg_challenge_search.is_empty() && ui.small_button("×").clicked() {
                        s.cg_challenge_search.clear();
                    }
                });
                ui.add_space(4.0);

                let query = s.cg_challenge_search.trim().to_lowercase();
                for cat in xbemod_common::CgCategory::ALL {
                    let items: Vec<&'static xbemod_common::CgChallengeDef> =
                        xbemod_common::CLAN_GAMES_CHALLENGES
                            .iter()
                            .filter(|c| c.category == cat)
                            .filter(|c| {
                                query.is_empty()
                                    || c.name.to_lowercase().contains(&query)
                                    || c.id.to_lowercase().contains(&query)
                                    || c.description.to_lowercase().contains(&query)
                            })
                            .collect();
                    if items.is_empty() {
                        continue;
                    }
                    let cat_all_total = xbemod_common::CLAN_GAMES_CHALLENGES
                        .iter()
                        .filter(|c| c.category == cat)
                        .count();
                    let cat_all_enabled = xbemod_common::CLAN_GAMES_CHALLENGES
                        .iter()
                        .filter(|c| c.category == cat && cg.is_challenge_enabled(c.id))
                        .count();
                    let cat_hdr = format!(
                        "{} ({}/{})",
                        xbemod_common::tr(cat.i18n_key()),
                        cat_all_enabled,
                        cat_all_total
                    );
                    egui::CollapsingHeader::new(RichText::new(cat_hdr).color(TEXT_SECONDARY))
                        .id_source(("cg_cat", cat as u8))
                        .default_open(!query.is_empty())
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .small_button(xbemod_common::tr("cg.select_all"))
                                    .clicked()
                                {
                                    for c in &items {
                                        cg.set_challenge_enabled(c.id, true);
                                    }
                                }
                                if ui
                                    .small_button(xbemod_common::tr("cg.clear_all"))
                                    .clicked()
                                {
                                    for c in &items {
                                        cg.set_challenge_enabled(c.id, false);
                                    }
                                }
                            });
                            ui.add_space(2.0);
                            let cols = if ui.available_width() >= 680.0 {
                                3
                            } else if ui.available_width() >= 440.0 {
                                2
                            } else {
                                1
                            };
                            egui::Grid::new(("cg_cat_grid", cat as u8))
                                .num_columns(cols)
                                .spacing([14.0, 4.0])
                                .show(ui, |ui| {
                                    for (i, c) in items.iter().enumerate() {
                                        let mut checked = cg.is_challenge_enabled(c.id);
                                        let mut lbl = format!("{} (TH{})", c.name, c.min_th);
                                        if c.shared_mv_bb {
                                            lbl.push_str(&format!(
                                                " [{}]",
                                                xbemod_common::tr("cg.shared_badge")
                                            ));
                                        } else if c.is_bb {
                                            lbl.push_str(&format!(
                                                " [{}]",
                                                xbemod_common::tr("cg.bb_badge")
                                            ));
                                        }
                                        let resp = ui
                                            .checkbox(&mut checked, lbl)
                                            .on_hover_text(format!(
                                                "{}\nID: {}",
                                                c.description, c.id
                                            ));
                                        if resp.changed() {
                                            cg.set_challenge_enabled(c.id, checked);
                                        }
                                        if (i + 1) % cols == 0 {
                                            ui.end_row();
                                        }
                                    }
                                    if items.len() % cols != 0 {
                                        ui.end_row();
                                    }
                                });
                        });
                }
            },
        );
    }
    fn vision_tab(&mut self, ui: &mut egui::Ui) {
        if self.running {
            ui.horizontal(|ui| {
                widgets::status_badge(ui, "LOCKED", WARNING);
                ui.label(
                    RichText::new("Stop bot to run manual vision diagnostics.")
                        .color(TEXT_MUTED),
                );
            });
            ui.add_space(6.0);
        } else if self.vision_pending {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new("Running vision task in background (GUI stays responsive)...")
                        .color(ACCENT),
                );
            });
            ui.add_space(6.0);
        }
        // Sticky Debug Bar + Category Filter (tetap terlihat di atas saat ScrollArea di-scroll)
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                let dbg = xbemod_common::debug_flags();
                let img_on = dbg.is_image();
                let px_on = dbg.is_pixel();
                let ocr_on = dbg.is_ocr();
                let clk_on = dbg.is_click();
                let active_cnt = [img_on, px_on, ocr_on, clk_on]
                    .into_iter()
                    .filter(|&b| b)
                    .count();

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icons::BUG).color(if active_cnt > 0 { WARNING } else { ACCENT }));
                    if widgets::subtab_pill(ui, "", "Image", img_on).clicked() {
                        dbg.set_image(!img_on);
                    }
                    if widgets::subtab_pill(ui, "", "Pixel", px_on).clicked() {
                        dbg.set_pixel(!px_on);
                    }
                    if widgets::subtab_pill(ui, "", "OCR", ocr_on).clicked() {
                        dbg.set_ocr(!ocr_on);
                    }
                    if widgets::subtab_pill(ui, "", "Click", clk_on).clicked() {
                        dbg.set_click(!clk_on);
                    }
                    ui.separator();
                    if widgets::subtab_pill(ui, "", "All", img_on && px_on && ocr_on && clk_on).clicked() {
                        dbg.set_all(true);
                    }
                    if widgets::subtab_pill(ui, "", "Off", !dbg.any()).clicked() {
                        dbg.set_all(false);
                    }
                    if active_cnt > 0 {
                        ui.label(
                            RichText::new(format!("{} active", active_cnt))
                                .size(11.5)
                                .strong()
                                .color(WARNING),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("OCR:").size(11.5).color(TEXT_MUTED));
                    if ui
                        .button(format!("{} Open", icons::FOLDER_OPEN))
                        .on_hover_text("Buka Logs/ocr_debug")
                        .clicked()
                    {
                        self.open_logs_subdir(Some("ocr_debug"));
                    }
                    if ui
                        .button(RichText::new(format!("{} Clear", icons::TRASH)).color(DANGER))
                        .on_hover_text("Hapus isi Logs/ocr_debug")
                        .clicked()
                    {
                        self.clear_logs_subdir("ocr_debug", "OCR Debug");
                    }
                    ui.separator();
                    ui.label(RichText::new("Image:").size(11.5).color(TEXT_MUTED));
                    if ui
                        .button(format!("{} Open", icons::FOLDER_OPEN))
                        .on_hover_text("Buka Logs/image_debug")
                        .clicked()
                    {
                        self.open_logs_subdir(Some("image_debug"));
                    }
                    if ui
                        .button(RichText::new(format!("{} Clear", icons::TRASH)).color(DANGER))
                        .on_hover_text("Hapus isi Logs/image_debug")
                        .clicked()
                    {
                        self.clear_logs_subdir("image_debug", "Image Debug");
                    }
                    ui.separator();
                    if ui
                        .button(format!("{} Logs/", icons::FOLDER_OPEN))
                        .on_hover_text("Buka folder Logs/")
                        .clicked()
                    {
                        self.open_logs_subdir(None);
                    }
                });


                if img_on || ocr_on {
                    ui.add_space(3.0);
                    let mut notes = Vec::new();
                    if img_on {
                        notes.push("Image -> Logs/image_debug/<tmpl>/ + *_crops/");
                    }
                    if ocr_on {
                        notes.push("OCR -> Logs/ocr_debug/<font>/<seq>_<STATUS>_<text>/");
                    }
                    ui.label(RichText::new(notes.join("  |  ")).size(11.0).color(ACCENT));
                }
            });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Section:").color(TEXT_MUTED));
            for (idx, label) in [
                (0usize, "All"),
                (9, xbemod_common::tr("vision_lab.section_pill")),
                (1, "Screen"),
                (2, "Village"),
                (3, "Builder Base"),
                (4, "Attack"),
                (5, "Upgrade"),
                (6, "Donate"),
                (7, "Clan Capital"),
                (8, "Clan Games"),
            ] {
                if widgets::subtab_pill(ui, "", label, self.vision_category == idx).clicked() {
                    self.vision_category = idx;
                }
            }
        });
        ui.add_space(8.0);

        let cat = self.vision_category;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if cat == 0 || cat == 9 {
                let lab_busy = self.running || self.vision_pending;
                let mut lab_action = None;
                self.card_with_icon(
                    ui,
                    icons::WRENCH,
                    xbemod_common::tr("vision_lab.title"),
                    Some(xbemod_common::tr("vision_lab.subtitle")),
                    |s, ui| {
                        lab_action = s.vision_lab.ui(ui, lab_busy);
                    },
                );
                if let Some(act) = lab_action {
                    self.dispatch_vision_lab_action(act);
                }
            }

            if cat == 0 || cat == 1 {
            self.card_with_icon(
                ui,
                icons::MONITOR,
                "Screen Detection (screen.rs)",
                Some("Detect active page, check pixel collisions, and test dismiss"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(format!("{}  Detect Screen", icons::SCAN)).clicked() {
                                s.spawn_vision_task(
                                    VisionTarget::Screen,
                                    false,
                                    false,
                                    "Running Detect Screen...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let (step, kind, matches) =
                                            xbemod_core::inspect_screen(&img, &b.screen_cfg);
                                        let base = if step == xbemod_core::ScreenStep::MainScreen {
                                            format!("MAIN SCREEN ({:?})", kind)
                                        } else if step == xbemod_core::ScreenStep::Unknown {
                                            "UNKNOWN (not MainScreen & no Obstacle matched)".to_string()
                                        } else {
                                            format!("OBSTACLE: {:?}", step)
                                        };
                                        let msg = if matches.len() > 1 {
                                            format!("{} | COLLISION matches={:?}", base, matches)
                                        } else {
                                            base
                                        };
                                        Ok(VisionTaskResult::ok(VisionTarget::Screen, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Dismiss Page", icons::CHECK)).clicked() {
                                s.spawn_vision_task(
                                    VisionTarget::Screen,
                                    false,
                                    false,
                                    "Running Dismiss Page...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let (step, _, _) =
                                            xbemod_core::inspect_screen(&img, &b.screen_cfg);
                                        let acted = xbemod_core::dismiss_screen_step_with_image(
                                            &*b.emulator,
                                            step,
                                            Some(&img),
                                            &b.screen_cfg,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Screen,
                                            format!("Screen: {:?} -> dismiss acted={}", step, acted),
                                        ))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Main Storage", icons::COINS))
                                .clicked()
                            {
                                s.spawn_vision_task(
                                    VisionTarget::Screen,
                                    false,
                                    false,
                                    "Running Test Main Storage...",
                                    |mut b| async move {
                                        let msg = xbemod_core::village::report::inspect_main_storage(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &xbemod_core::village::report::VillageConfig::default(),
                                            &b.screen_cfg,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Screen, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Village Report", icons::HOUSE))
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Village Report...");
                                s.spawn_vision_task(
                                    VisionTarget::Screen,
                                    true,
                                    false,
                                    "Running Test Village Report...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_village_report(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Screen, msg))
                                    },
                                );
                            }

                            ui.separator();
                            ui.add(
                                egui::DragValue::new(&mut s.vision_switch_account_slot)
                                    .range(1..=16)
                                    .prefix("Slot #"),
                            );
                            let slot = s.vision_switch_account_slot.clamp(1, 16);
                            if ui
                                .button(format!("{}  Test Switch Account", icons::USER))
                                .clicked()
                            {
                                s.add_log(
                                    "INFO",
                                    &format!("VisionTester: running Test Switch Account -> Slot #{}...", slot),
                                );
                                s.spawn_vision_task(
                                    VisionTarget::Screen,
                                    true,
                                    false,
                                    &format!("Switching to Slot #{}...", slot),
                                    move |mut b| async move {
                                        xbemod_core::village::switch_account(&mut b, slot).await?;
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Screen,
                                            format!("Switch Account -> Slot #{} OK", slot),
                                        ))
                                    },
                                );
                            }
                        });
                    });

                    if !s.vision_screen_status.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_screen_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 2 {
            self.card_with_icon(
                ui,
                icons::EYE,
                "Village Size / Stone / Tree & Actions",
                Some("Template, calibration, zoom diagnostics, collect & achievements testers"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                    ui.label(RichText::new("Calibration & Zoom").size(11.0).strong().color(TEXT_SECONDARY));
                    ui.horizontal_wrapped(|ui| {
                        let scope = if s.vision_all_sceneries {
                            xbemod_core::village::scenery::ScanScope::AllSceneries
                        } else {
                            xbemod_core::village::scenery::ScanScope::HomeVillage
                        };
                        if ui.button(format!("{}  Get Village Size", icons::SCAN)).clicked() {
                            s.add_log("INFO", &format!("VisionTester: running Get Village Size ({:?})...", scope));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Get Village Size...",
                                move |mut b| async move {
                                    b.emulator.take_screenshot(&b.screenshot_path).await?;
                                    let img = b.capture.capture(None).await?;
                                    let vs = xbemod_core::village::size::get_village_size_with_scope(&img, scope);
                                    let tag = xbemod_core::village::scenery::format_scenery_tag(&vs.scenery);
                                    let issues = xbemod_core::village::objects::check_scenery_calibration(&vs.scenery);
                                    let warn_txt = if issues.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" | TEMPLATE CHECK: {}", issues.join("; "))
                                    };
                                    let text = format!(
                                        "size={:.2} zoom={:.3} scenery={} stone=({},{}) ref={:?} tree=({},{}){}",
                                        vs.size, vs.zoom, tag, vs.stone.x, vs.stone.y, vs.stone.reference, vs.tree.x, vs.tree.y, warn_txt
                                    );
                                    let has_warn = !issues.is_empty();
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: if has_warn { "WARN" } else { "INFO" },
                                        log: Some(format!("VisionTester [Get Village Size]: {}", text)),
                                        status: text,
                                        scenery: Some(vs.scenery),
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        if ui.button(format!("{}  Find Stone", icons::CROSSHAIR)).clicked() {
                            s.add_log("INFO", &format!("VisionTester: running Find Stone ({:?})...", scope));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Find Stone...",
                                move |mut b| async move {
                                    b.emulator.take_screenshot(&b.screenshot_path).await?;
                                    let img = b.capture.capture(None).await?;
                                    let st = xbemod_core::village::objects::find_stone_with_scope(&img, scope);
                                    let tag = xbemod_core::village::scenery::format_scenery_tag(&st.scenery);
                                    let issues = xbemod_core::village::objects::check_scenery_calibration(&st.scenery);
                                    let warn_txt = if issues.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" | TEMPLATE CHECK: {}", issues.join("; "))
                                    };
                                    let text = format!(
                                        "scenery={} at ({},{}) conf={:.3} ref={:?}{}",
                                        tag, st.x, st.y, st.confidence, st.reference, warn_txt
                                    );
                                    let has_warn = !issues.is_empty();
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: if has_warn { "WARN" } else { "INFO" },
                                        log: Some(format!("VisionTester [Find Stone]: {}", text)),
                                        status: text,
                                        scenery: Some(st.scenery),
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        ui.checkbox(&mut s.vision_all_sceneries, "All sceneries (58)");
                        if ui.button(format!("{}  Audit Templates", icons::CHECK)).clicked() {
                            let rep = xbemod_core::village::objects::audit_scenery_templates();
                            let cal_n = xbemod_core::village::scenery::VILLAGE_REF_SIZE
                                .iter()
                                .filter(|r| r.calibrated_1080)
                                .count();
                            let total_n = xbemod_core::village::scenery::VILLAGE_REF_SIZE.len();
                            for e in &rep.errors {
                                s.add_log("ERROR", &format!("TemplateAudit: {}", e));
                            }
                            for w in &rep.warnings {
                                s.add_log("WARN", &format!("TemplateAudit: {}", w));
                            }
                            let summary = format!(
                                "Audit: {}/{} calibrated_1080=true | errors={} warnings={}{}",
                                cal_n,
                                total_n,
                                rep.errors.len(),
                                rep.warnings.len(),
                                if rep.errors.is_empty() && rep.warnings.is_empty() {
                                    "".to_string()
                                } else {
                                    " (lihat tab Logs untuk detail)".to_string()
                                }
                            );
                            s.add_log(if rep.errors.is_empty() { "INFO" } else { "ERROR" }, &summary);
                            s.vision_status = summary;
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Scenery:").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.vision_scenery)
                                .desired_width(80.0)
                                .hint_text("code"),
                        );
                        if ui.button(format!("{}  Find Tree", icons::TREE)).clicked() {
                            let code = s.vision_scenery.trim().to_uppercase();
                            s.vision_scenery = code.clone();
                            s.add_log("INFO", &format!("VisionTester: running Find Tree ({})...", code));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Find Tree...",
                                move |mut b| async move {
                                    b.emulator.take_screenshot(&b.screenshot_path).await?;
                                    let img = b.capture.capture(None).await?;
                                    let tr = xbemod_core::village::objects::find_tree(&img, &code);
                                    let tag = xbemod_core::village::scenery::format_scenery_tag(&code);
                                    let issues = xbemod_core::village::objects::check_scenery_calibration(&code);
                                    let warn_txt = if issues.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" | TEMPLATE CHECK: {}", issues.join("; "))
                                    };
                                    let text = format!(
                                        "scenery={} tree at ({},{}) conf={:.3}{}",
                                        tag, tr.x, tr.y, tr.confidence, warn_txt
                                    );
                                    let has_warn = !issues.is_empty();
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: if has_warn { "WARN" } else { "INFO" },
                                        log: Some(format!("VisionTester [Find Tree]: {}", text)),
                                        status: text,
                                        scenery: None,
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        ui.separator();
                        if ui.button(format!("{}  Zoom Out", icons::MAGNIFYING_GLASS)).clicked() {
                            s.add_log("INFO", "VisionTester: running Zoom Out (coarse)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Zoom Out (coarse)...",
                                |b| async move {
                                    let msg = b
                                        .emulator
                                        .zoom_out(false)
                                        .await
                                        .map(|_| "zoom_out(coarse): ok".to_string())
                                        .unwrap_or_else(|e| format!("zoom_out error: {}", e));
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: "INFO",
                                        log: Some(format!("VisionTester [Zoom Out]: {}", msg)),
                                        status: msg,
                                        scenery: None,
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        if ui.button("Zoom Out (Fine)").clicked() {
                            s.add_log("INFO", "VisionTester: running Zoom Out (fine)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Zoom Out (fine)...",
                                |b| async move {
                                    let msg = b
                                        .emulator
                                        .zoom_out(true)
                                        .await
                                        .map(|_| "zoom_out(fine): ok".to_string())
                                        .unwrap_or_else(|e| format!("zoom_out(fine) error: {}", e));
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: "INFO",
                                        log: Some(format!("VisionTester [Zoom Out Fine]: {}", msg)),
                                        status: msg,
                                        scenery: None,
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        if ui.button(format!("{}  Zoom In", icons::MAGNIFYING_GLASS)).clicked() {
                            s.add_log("INFO", "VisionTester: running Zoom In (coarse)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Zoom In...",
                                |b| async move {
                                    let msg = b
                                        .emulator
                                        .zoom_in(false)
                                        .await
                                        .map(|_| "zoom_in: ok".to_string())
                                        .unwrap_or_else(|e| format!("zoom_in error: {}", e));
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: "INFO",
                                        log: Some(format!("VisionTester [Zoom In]: {}", msg)),
                                        status: msg,
                                        scenery: None,
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        if ui.button(format!("{}  Test Converge", icons::CROSSHAIR)).clicked() {
                            s.add_log("INFO", "VisionTester: running Test Converge (6, tol=25, zoom=0.9..1.2)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Test Converge...",
                                |mut b| async move {
                                    let res = xbemod_core::village::view::converge_view_keep_stage(
                                        &mut b, 6, 25, 0.9, 1.2, false,
                                    )
                                    .await?;
                                    let txt = format!(
                                        "converge -> ok={} scenery={} zoom={:.3} centered={} delta=({},{}) iters={} reason={}",
                                        res.success,
                                        res.scenery,
                                        res.zoom,
                                        res.centered,
                                        res.delta.0,
                                        res.delta.1,
                                        res.iterations,
                                        res.reason
                                    );
                                    Ok(VisionTaskResult {
                                        target: VisionTarget::Village,
                                        level: "INFO",
                                        log: Some(format!("VisionTester [Test Converge]: {}", txt)),
                                        status: txt,
                                        scenery: Some(res.scenery),
                                        detected_th: None,
                                    })
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Detect Own TH", icons::HOUSE))
                            .on_hover_text(
                                "Deteksi level Town Hall sendiri dari MainScreen pakai template assets/templates/townhall/TH_*.png",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Detect Own TH...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Detect Own TH...",
                                |mut b| async move {
                                    let outcome = xbemod_core::vision_test::test_detect_own_th_with_probe(&mut b).await?;
                                    match outcome.best {
                                        Some(hit) => {
                                            let max_w = xbemod_core::village::townhall::max_wall_for_th(hit.level);
                                            let msg = format!(
                                                "Own TH -> TH{} (conf={:.2}, tmpl={}, pos=({},{}), max_wall={}) | saved Logs/village_crops/own_th_overlay.png",
                                                hit.level,
                                                hit.confidence,
                                                hit.template_name,
                                                hit.center.0,
                                                hit.center.1,
                                                max_w
                                            );
                                            Ok(VisionTaskResult {
                                                target: VisionTarget::Village,
                                                level: "INFO",
                                                log: Some(format!("VisionTester [Detect Own TH]: {}", msg)),
                                                status: msg,
                                                scenery: None,
                                                detected_th: Some((hit.level, max_w)),
                                            })
                                        }
                                        None => {
                                            let msg = if let Some(nm) = outcome.near_miss {
                                                format!(
                                                    "Own TH tidak terdeteksi (near-miss: {} conf={:.2}@({},{}), {} tmpl) | saved Logs/village_crops/own_th_overlay.png",
                                                    nm.template_name,
                                                    nm.confidence,
                                                    nm.center.0,
                                                    nm.center.1,
                                                    outcome.template_count
                                                )
                                            } else {
                                                format!(
                                                    "Own TH tidak terdeteksi ({} tmpl; pastikan MainScreen Normal & template assets/templates/townhall/TH_*.png tersedia)",
                                                    outcome.template_count
                                                )
                                            };
                                            Ok(VisionTaskResult {
                                                target: VisionTarget::Village,
                                                level: "INFO",
                                                log: Some(format!("VisionTester [Detect Own TH]: {}", msg)),
                                                status: msg,
                                                scenery: None,
                                                detected_th: None,
                                            })
                                        }
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(RichText::new("Clan Castle & Super Troop").size(11.0).strong().color(TEXT_SECONDARY));
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(format!("{}  Locate CC", icons::HOUSE))
                            .on_hover_text(
                                "Converge -> locate CC -> tap adjusted center (x-15, y+15) -> save Logs/village_crops/locate_cc_overlay.png & cc_modal_raw.png",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Locate CC...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Locate CC...",
                                |mut b| async move {
                                    let msg = xbemod_core::vision_test::test_tap_clan_castle_modal(&mut b).await?;
                                    Ok(VisionTaskResult::ok(VisionTarget::Village, msg))
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Test Collect Treasury", icons::COINS))
                            .on_hover_text(
                                "Converge -> locate CC -> tap CC -> wait 1s -> click treasury_btn (435,560,425,77) -> wait 1s -> random click collect_btn (475,495,150,60) -> click_away",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Test Collect Treasury...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Collect Treasury...",
                                |mut b| async move {
                                    let msg = xbemod_core::vision_test::test_collect_treasury(&mut b).await?;
                                    Ok(VisionTaskResult::ok(VisionTarget::Village, msg))
                                },
                            );
                        }
                        if ui
                            .button("Open Barrel")
                            .on_hover_text(
                                "Zoom-out & converge -> find barrel.png in (50,100,300,200) -> tap -> verify BoostSupertroopWindow",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Open Barrel (Super Troop)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Open Barrel...",
                                |mut b| async move {
                                    let msg = xbemod_core::vision_test::test_open_super_troop_barrel(&mut b).await?;
                                    Ok(VisionTaskResult::ok(VisionTarget::Village, msg))
                                },
                            );
                        }
                        if ui
                            .button("Activate Boost Super Troop")
                            .on_hover_text(
                                "Requires BoostSupertroopWindow open: scan selected troop(s), tap, choose Potion/DE in UpgradeWindow, verify pixel (525,565), confirm",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Activate Boost Super Troop...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Scanning Super Troops...",
                                |mut b| async move {
                                    let msg = xbemod_core::vision_test::test_scan_super_troops(&mut b).await?;
                                    Ok(VisionTaskResult::ok(VisionTarget::Village, msg))
                                },
                            );
                        }
                        if ui
                            .button("Army Overview Boost")
                            .on_hover_text(
                                "Requires ArmyOverviewWindow open: find activate.png in (470,290,545,45), tap, verify px(820,180)==#EB1115, match potion/DE in (325,500,420,90), tap payment ROI & save army_st_after_pay.png",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Army Overview Boost (Super Troop)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Testing Army Overview Boost...",
                                |mut b| async move {
                                    let msg = xbemod_core::vision_test::test_army_overview_super_troop(&mut b).await?;
                                    Ok(VisionTaskResult::ok(VisionTarget::Village, msg))
                                },
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    let village_dry_run = s.vision_village_dry_run;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Collect & Daily Actions").size(11.0).strong().color(TEXT_SECONDARY));
                        ui.checkbox(&mut s.vision_village_dry_run, "Dry-run (no tap / claim)");
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(format!("{}  Collect Resources", icons::COINS))
                            .on_hover_text(
                                "Dry-run: hanya scan gold/elixir/dark & simpan Logs/village_crops/collect_overlay.png tanpa tap",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Collect Resources ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Collect Resources...",
                                move |mut b| async move {
                                    match xbemod_core::village::collect_resources_with_mode(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Collect Resources]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("collect error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button("Test Tombstones")
                            .on_hover_text(
                                "Scan tombstone*.png inside village_diamond (respects dry-run checkbox) -> tap highest-confidence match once",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Test Tombstones ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Test Tombstones...",
                                move |mut b| async move {
                                    match xbemod_core::village::tombstones::clear_tombstones_with_mode(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Tombstones]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("tombstones error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button("Test LootCart")
                            .on_hover_text(
                                "Scan lootcart*.png in (20,160,210,175) (respects dry-run) -> tap -> wait 1s -> find collect_lootcart.png in (400,560,300,100) -> tap",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Test LootCart ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Test LootCart...",
                                move |mut b| async move {
                                    match xbemod_core::village::loot_cart::collect_loot_cart_with_mode(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [LootCart]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("loot_cart error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button("Test Sell Magic Items")
                            .on_hover_text(
                                "Open MagicItemWindow from MainScreen (865,690,55,55) -> scan selected items in (95,265,900,350) -> verify red Sell btn (235,565,210,45) -> sell if not dry-run",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!(
                                    "VisionTester: running Test Sell Magic Items ({})...",
                                    mode_lbl
                                ),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Test Sell Magic Items...",
                                move |mut b| async move {
                                    match xbemod_core::village::magic_items::sell_magic_items_with_mode(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [SellMagicItems]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("magic_items error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Claim Achievements", icons::SPARKLE))
                            .on_hover_text(
                                "Dry-run: buka modal Profile -> tab My Profile, scan badge & tombol Claim tanpa klik Claim & simpan Logs/village_crops/achievements_overlay.png (berhenti di My Profile)",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Claim Achievements ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Claim Achievements...",
                                move |mut b| async move {
                                    if village_dry_run {
                                        match xbemod_core::village::achievements::claim_achievements_dry_run(&mut b).await {
                                            Ok(msg) => Ok(VisionTaskResult {
                                                target: VisionTarget::Village,
                                                level: "INFO",
                                                log: Some(format!(
                                                    "VisionTester [Claim Achievements]: {}",
                                                    msg
                                                )),
                                                status: msg,
                                                scenery: None,
                                                detected_th: None,
                                            }),
                                            Err(e) => Ok(VisionTaskResult::err(
                                                VisionTarget::Village,
                                                format!("achievements dry-run error: {}", e),
                                            )),
                                        }
                                    } else {
                                        match xbemod_core::village::achievements::claim_achievements(&mut b).await {
                                            Ok(n) => {
                                                let msg = format!("achievements: {} claimed", n);
                                                Ok(VisionTaskResult {
                                                    target: VisionTarget::Village,
                                                    level: "INFO",
                                                    log: Some(format!(
                                                        "VisionTester [Claim Achievements]: {}",
                                                        msg
                                                    )),
                                                    status: msg,
                                                    scenery: None,
                                                    detected_th: None,
                                                })
                                            }
                                            Err(e) => Ok(VisionTaskResult::err(
                                                VisionTarget::Village,
                                                format!("achievements error: {}", e),
                                            )),
                                        }
                                    }
                                },
                            );
                        }
                        let gembox_mx = s.vision_gembox_margin_x;
                        let gembox_my = s.vision_gembox_margin_y;
                        if ui
                            .button(format!("{}  Collect Gembox", icons::SPARKLE))
                            .on_hover_text(
                                "Normal MainScreen -> converge -> collect resources -> scan gembox*.png di diamond +/- (X,Y) -> tap -> tunggu 1s -> scan & tap elixir_remove_gembox.png di (420,560,240,100). Dry-run: no tap + simpan Logs/village_crops/gembox_overlay.png",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!(
                                    "VisionTester: running Collect Gembox ({}, margin={}x{}px)...",
                                    mode_lbl, gembox_mx, gembox_my
                                ),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Collect Gembox...",
                                move |mut b| async move {
                                    match xbemod_core::village::gembox::collect_gembox_with_options(
                                        &mut b,
                                        gembox_mx,
                                        gembox_my,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok((_removed, msg)) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Collect Gembox]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("gembox error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        ui.label(RichText::new("Gembox X:").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.vision_gembox_margin_x)
                                .range(0..=200)
                                .suffix(" px"),
                        );
                        ui.label(RichText::new("Y:").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.vision_gembox_margin_y)
                                .range(0..=200)
                                .suffix(" px"),
                        );
                        if ui
                            .button(format!("{}  Daily Bonus", icons::SCAN))
                            .on_hover_text(
                                "Dry-run: scan badge (p3/p4), check_mark, badge_info, claim & chest + overlay. Live: klaim semua reward, buka chest (5x + ChestPageCollect), OCR popup 'Choose Your Reward!', cek storage_full.png (2s), lalu tutup window.",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Daily Bonus ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                true,
                                false,
                                "Running Daily Bonus...",
                                move |mut b| async move {
                                    match xbemod_core::village::daily_bonus::check_daily_bonus_with_options(
                                        &mut b,
                                        village_dry_run,
                                        true,
                                    )
                                    .await
                                    {
                                        Ok((_triggered, msg)) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Daily Bonus]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("daily_bonus error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Reward Choice OCR", icons::SCAN))
                            .on_hover_text(
                                "Buka popup 'Choose Your Reward!' secara manual lalu klik ini untuk dump crop OCR kiri (215,195,290,33) & kanan (565,195,290,33) + glyph ke Logs/village_crops/daily_reward_glyphs/ dan overlay crosshair X (910,105).",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: running Reward Choice OCR dump...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                true,
                                false,
                                "Running Reward Choice OCR...",
                                move |mut b| async move {
                                    match xbemod_core::village::daily_bonus::test_dump_reward_choice_ocr_manual(
                                        &mut b,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Reward Choice OCR]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("reward_choice_ocr error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Storage Full / Sell", icons::COINS))
                            .on_hover_text(
                                "Buka popup Storage Full secara manual lalu klik ini untuk cek storage_full.png (560,120,120,120) & sell_for_gems.png (400,470,270,130). Jika Dry-run OFF & 'Sell when Storage Full' OFF: hanya sebutkan coord tombol Sell. Jika keduanya ON: klik tombol Sell.",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Storage Full / Sell ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                true,
                                false,
                                "Checking Storage Full / Sell...",
                                move |mut b| async move {
                                    match xbemod_core::village::daily_bonus::test_storage_full_sell_manual(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Storage Full / Sell]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("storage_full_sell error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Magic Items & Forge").size(11.0).strong().color(TEXT_SECONDARY));
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(format!("{}  Open Trader", icons::SPARKLE))
                            .on_hover_text("MainScreen(Normal) -> converge (skip bila sudah) -> scan collect/trader/trader.png di ROI barrel (50,100,300,200) -> tap (+1s) -> verify TraderWindow (1015,110=#DE2125, 46,561=#F336EB, trader_window.png di 445,60,60,60). Dry-run: hanya overlay trader_icon_overlay.png.")
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log("INFO", &format!("VisionTester: running Open Trader ({})...", mode_lbl));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Opening Trader Window...",
                                move |mut b| async move {
                                    match xbemod_core::vision_test::test_open_trader_window(&mut b, village_dry_run).await {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [Open Trader]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("open_trader error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Trader Free Items", icons::SPARKLE))
                            .on_hover_text("Ensure TraderWindow -> verify/switch gems_tab (#9CCF1B in 45,160,130,250) -> scan & dedup free_item.png (300,350,700,60) -> skip sold-out (#AC5B0D at y-46) -> tap actionable in LIVE mode (+700ms per item). Saves trader_free_overlay.png.")
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log("INFO", &format!("VisionTester: running Trader Free Items ({})...", mode_lbl));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Testing Trader Free Items...",
                                move |mut b| async move {
                                    match xbemod_core::vision_test::test_trader_free_items(&mut b, village_dry_run).await {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [Trader Free Items]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("trader_free_items error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Trader Raid Scan", icons::SPARKLE))
                            .on_hover_text("Ensure TraderWindow -> switch raid_tab (#9CCF1B) -> save p0 raw/overlay + scan starry/glowy/shiny_ore & research_pot in (280,200,730,200) -> in LIVE mode scroll down 4x (513,663->513,400) & save p4 raw/overlay. No purchase taps.")
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log("INFO", &format!("VisionTester: running Trader Raid Scan ({})...", mode_lbl));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Scanning Trader Raid Tab...",
                                move |mut b| async move {
                                    match xbemod_core::vision_test::test_trader_raid_scan(&mut b, village_dry_run).await {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [Trader Raid Scan]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("trader_raid_scan error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        let save_id = egui::Id::new("vision_trader_min_save");
                        let mut vt_min_save = ui.data(|d| d.get_temp::<u64>(save_id).unwrap_or(1000));
                        ui.label(RichText::new("save:").size(11.0).color(TEXT_SECONDARY));
                        ui.add(egui::DragValue::new(&mut vt_min_save).speed(50.0).range(0..=5000));
                        ui.data_mut(|d| d.insert_temp(save_id, vt_min_save));
                        if ui
                            .button(format!("{}  Trader Raid Buy", icons::SPARKLE))
                            .on_hover_text("Ensure TraderWindow + raid_tab -> OCR Raid Medals (coc-trader at 75,669,90,20) -> buy starry/glowy/shiny_ore on P0 then scroll 4x for research_pot on P4. Confirms #85CD2B at (510,490) -> tap (445,425,185,75). Stops when medal < save + 350.")
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log("INFO", &format!("VisionTester: running Trader Raid Buy ({}, min_save={})...", mode_lbl, vt_min_save));
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Buying Trader Raid Items...",
                                move |mut b| async move {
                                    match xbemod_core::vision_test::test_trader_raid_buy(&mut b, village_dry_run, vt_min_save).await {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [Trader Raid Buy]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("trader_raid_buy error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Free Magic Box", icons::SPARKLE))
                            .on_hover_text(
                                "Normal MainScreen -> scan free_magic_box.png -> cek badge #CB1D36 -> tap box -> sort use_free_magic.png by x desc -> tap item paling kanan (x-26,y,90,90) -> scan use_free_magic_confirm.png di (635,545,200,70). Dry-run: skip final click + click_away + simpan overlay.",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Free Magic Box ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Free Magic Box...",
                                move |mut b| async move {
                                    match xbemod_core::village::free_magic_items::collect_free_magic_items_with_mode(
                                        &mut b,
                                        village_dry_run,
                                    )
                                    .await
                                    {
                                        Ok((_used, msg)) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [Free Magic Box]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("free_magic_box error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Clan Capital Gold", icons::COINS))
                            .on_hover_text(
                                "Normal MainScreen -> converge -> collapse_news.png (+1s) -> tap cc_gold.png -> tunggu ForgeWindow (500ms) -> scan cc_gold_collect.png di (100,385,850,60) -> tap rect(x-65,y-10,135,55) (+500ms) -> baca OCR (365,553,200,22) + dump glyph -> click_away (+500ms). Dry-run: skip klik collect.",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!("VisionTester: running Clan Capital Gold ({})...", mode_lbl),
                            );
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                true,
                                false,
                                "Running Clan Capital Gold...",
                                move |mut b| async move {
                                    match xbemod_core::village::clan_capital::collect_clan_capital_gold_with_options(
                                        &mut b,
                                        village_dry_run,
                                        true,
                                    )
                                    .await
                                    {
                                        Ok((_collected, msg)) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Clan Capital Gold]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("clan_capital_gold error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        if ui
                            .button(format!("{}  Read CC Gold OCR", icons::SCAN))
                            .on_hover_text(
                                "Buka popup Forge secara manual lalu klik tombol ini untuk baca OCR kapasitas CC Gold di (365,553,200,22) & dump glyph ke Logs/village_crops/cc_gold_glyphs/.",
                            )
                            .clicked()
                        {
                            s.add_log("INFO", "VisionTester: reading CC Gold OCR (manual Forge)...");
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                true,
                                false,
                                "Reading CC Gold OCR...",
                                move |mut b| async move {
                                    match xbemod_core::village::clan_capital::test_read_cc_gold_ocr_manual(&mut b).await {
                                        Ok(msg) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!("VisionTester [CC Gold OCR]: {}", msg)),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("cc_gold_ocr error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Obstacles").size(11.0).strong().color(TEXT_SECONDARY));
                    ui.horizontal_wrapped(|ui| {
                        let obs_normal = s.vision_obs_normal;
                        let obs_event = s.vision_obs_event;
                        let obs_stone = s.vision_obs_stone;
                        let obs_mx = s.vision_gembox_margin_x;
                        let obs_my = s.vision_gembox_margin_y;
                        let obs_conf = s.vision_obs_min_conf;
                        if ui
                            .button(format!("{}  Clear Obstacles", icons::TREE))
                            .on_hover_text(
                                "Normal MainScreen -> converge -> collect resources -> scan obstacles/{normal,event,stone} di outer diamond +/- (X,Y) -> proteksi Chat/Shop -> cek stash_button dulu (cancel) -> tap elix/gold_remove_obstacles di (350,560,370,100). Dry-run: no tap + simpan Logs/village_crops/obstacles_overlay.png.",
                            )
                            .clicked()
                        {
                            let mode_lbl = if village_dry_run { "dry-run" } else { "live" };
                            s.add_log(
                                "INFO",
                                &format!(
                                    "VisionTester: running Clear Obstacles ({}, normal={} event={} stone={}, conf={:.2}, margin={}x{}px)...",
                                    mode_lbl, obs_normal, obs_event, obs_stone, obs_conf, obs_mx, obs_my
                                ),
                            );
                            let opts = xbemod_core::village::obstacles::ObstacleClearOptions {
                                clear_normal: obs_normal,
                                clear_event: obs_event,
                                clear_stone: obs_stone,
                                margin_x: obs_mx,
                                margin_y: obs_my,
                                min_conf: obs_conf,
                                dry_run: village_dry_run,
                                force_overlay: true,
                            };
                            s.spawn_vision_task(
                                VisionTarget::Village,
                                false,
                                false,
                                "Running Clear Obstacles...",
                                move |mut b| async move {
                                    match xbemod_core::village::obstacles::clear_obstacles_with_options(
                                        &mut b,
                                        opts,
                                    )
                                    .await
                                    {
                                        Ok((_removed, msg)) => Ok(VisionTaskResult {
                                            target: VisionTarget::Village,
                                            level: "INFO",
                                            log: Some(format!(
                                                "VisionTester [Clear Obstacles]: {}",
                                                msg
                                            )),
                                            status: msg,
                                            scenery: None,
                                            detected_th: None,
                                        }),
                                        Err(e) => Ok(VisionTaskResult::err(
                                            VisionTarget::Village,
                                            format!("obstacles error: {}", e),
                                        )),
                                    }
                                },
                            );
                        }
                        ui.checkbox(&mut s.vision_obs_normal, "Normal");
                        ui.checkbox(&mut s.vision_obs_event, "Event");
                        ui.checkbox(&mut s.vision_obs_stone, "Stone");
                        ui.label(RichText::new("Conf:").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.vision_obs_min_conf)
                                .range(0.70..=0.99)
                                .speed(0.01)
                                .fixed_decimals(2),
                        );
                    });
                    });
                    if !s.vision_status.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 3 {
            self.card_with_icon(
                ui,
                icons::COMPASS,
                "Builder Base (builderbase)",
                Some("Test boat switch (Main <-> Builder Base), BB collect/Elixir Cart/Clock Tower, dan Master Builder / Star Lab upgrade (overlay di Logs/builderbase_crops)"),
                |s, ui| {
                    let collect_tap = s.vision_builderbase_collect_tap;
                    let bb_obs_stone = s.vision_builderbase_obstacles_stone;
                    let bb_dry_run = s.vision_builderbase_upgrade_dry_run;
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Boat & BB Status", icons::SCAN))
                                .on_hover_text("Deteksi MainKind dan posisi Boat (boat_to_builder / boat_to_main)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Boat & BB Status...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    false,
                                    false,
                                    "Running Test Boat & BB Status...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_boat_detect(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Switch Roundtrip", icons::COMPASS))
                                .on_hover_text("Switch Main Village -> Builder Base (responsive wait 5s + retry) lalu balik ke Main Village")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Switch Roundtrip...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    false,
                                    false,
                                    "Running Builder Base Switch Roundtrip...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_switch_roundtrip(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test BB Collect Scan", icons::COINS))
                                .on_hover_text("Scan diamond BB (BL/BH), bb_gold, bb_elixir, bb_gems, elixir_cart, & clock_tower")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Collect Scan...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    false,
                                    false,
                                    "Running Test BB Collect Scan...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_collect_scan(&mut b, collect_tap).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }
                            ui.checkbox(
                                &mut s.vision_builderbase_collect_tap,
                                "Execute collect taps",
                            );

                            if ui
                                .button(format!("{}  Test BB Obstacles", icons::HAMMER))
                                .on_hover_text("Scan BL/BH BB obstacles & remove_button (shovel-safe; ikut checkbox Dry Run; overlay di Logs/builderbase_crops/bb_obstacles_overlay.png)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Obstacles...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    !bb_dry_run,
                                    false,
                                    "Running Test BB Obstacles...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_obstacles_scan(&mut b, bb_dry_run, bb_obs_stone).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }
                            ui.checkbox(
                                &mut s.vision_builderbase_obstacles_stone,
                                "Include stone",
                            );

                            if ui
                                .button(format!("{}  Test BB Upgrade", icons::HAMMER))
                                .on_hover_text("Baca HUD BB & scan/uji Master Builder + Star Lab")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Upgrade...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    true,
                                    false,
                                    "Running Test BB Upgrade...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_upgrade_scan(&mut b, bb_dry_run).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test BB Upgrade Wall", icons::HAMMER))
                                .on_hover_text("Jalankan khusus BB Wall Upgrade (2-pass max 8 scroll, pakai setting Walls profil)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Upgrade Wall...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    true,
                                    false,
                                    "Running Test BB Upgrade Wall...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_wall_upgrade(&mut b, bb_dry_run).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }
                            ui.checkbox(
                                &mut s.vision_builderbase_upgrade_dry_run,
                                "Dry-run BB upgrade",
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test BB Main & Stars", icons::SCAN))
                                .on_hover_text("Deteksi MainScreen(Builder), VillageReportBB (BG/BE/GEM/Builders), & Star Bonus")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Main & Stars...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    true,
                                    false,
                                    "Running Test BB Main & Stars...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_main_status_and_stars(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test BB Attack -> Find Now", icons::SWORD))
                                .on_hover_text("Klik tombol Battle BB lalu verifikasi halaman StartAttackWindow (Find Now!) tanpa memulai search")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Attack -> Find Now...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    false,
                                    false,
                                    "Running Test BB Attack -> Find Now...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_attack_open_find_now(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test BB Attack (1 Loop)", icons::SWORD))
                                .on_hover_text("Jalankan 1 loop penuh Builder Base Attack: klik Attack -> Find Now -> deploy -> 2-star surrender -> kembali ke MainScreen(Builder)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test BB Attack (1 Loop)...");
                                s.spawn_vision_task(
                                    VisionTarget::BuilderBase,
                                    false,
                                    false,
                                    "Running Test BB Attack (1 Loop)...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builderbase_attack_full_loop(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::BuilderBase, msg))
                                    },
                                );
                            }
                        });
                    });
                    if s.vision_pending {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            if widgets::cta_button(ui, icons::STOP, "Stop Vision Test", DANGER_SOLID).clicked() {
                                s.stop_vision_test();
                            }
                        });
                    }
                    if !s.vision_builderbase_status.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_builderbase_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 4 {
            self.card_with_icon(
                ui,
                icons::SWORD,
                "Attack & Search Calibration",
                Some("Test loot OCR & AttackBar detection on AttackPage (saves overlays to Logs/attack_crops)"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(format!("{}  Test Enemy Loot OCR", icons::COINS)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Enemy Loot OCR...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    false,
                                    "Running Test Enemy Loot OCR...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let ocr = b.auto_upgrade_ocr.borrow();
                                        let loot = xbemod_core::attack::read_enemy_loot(
                                            &img,
                                            &ocr,
                                            &b.attack_roi,
                                            true,
                                        );
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Attack,
                                            format!(
                                                "Enemy Loot -> G:{} E:{} D:{} (ok={}) | saved Logs/attack_crops/enemy_loot_overlay.png",
                                                loot.gold, loot.elixir, loot.dark, loot.ok
                                            ),
                                        ))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Scan AttackBar", icons::SCAN)).clicked() {
                                s.add_log("INFO", "VisionTester: running Scan AttackBar...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    true,
                                    "Running Scan AttackBar...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let ocr = b.auto_upgrade_ocr.borrow();
                                        let bar = xbemod_core::attack::scan_attack_bar(
                                            &img,
                                            &ocr,
                                            &b.attack_roi,
                                            &b.attack_assets,
                                            true,
                                        );
                                        let desc: Vec<String> = bar
                                            .slots
                                            .iter()
                                            .map(|sl| format!("[{}] {}x{}", sl.slot_index, sl.name, sl.amount))
                                            .collect();
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Attack,
                                            format!(
                                                "AttackBar ({} slots): {} | saved Logs/attack_crops/attack_bar_overlay.png",
                                                bar.slots.len(),
                                                if desc.is_empty() { "<empty>".into() } else { desc.join(", ") }
                                            ),
                                        ))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Battle EBO", icons::EYE)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Battle EBO...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    false,
                                    "Running Test Battle EBO...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let ocr = b.auto_upgrade_ocr.borrow();
                                        let snap = xbemod_core::attack::inspect_battle_ebo(
                                            &img,
                                            &ocr,
                                            &b.attack_roi,
                                            true,
                                        );
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Attack,
                                            format!(
                                                "EBO -> pct={:?} raw={:?} | stars={} {:?} | storage_full={} {:?} ({}) | saved Logs/attack_crops/ebo_overlay.png",
                                                snap.damage_pct,
                                                snap.damage_raw,
                                                snap.stars,
                                                snap.star_hits,
                                                snap.storage_full,
                                                snap.storage_hits,
                                                snap.storage_debug,
                                            ),
                                        ))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test SmartFarm Plan", icons::SCAN)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test SmartFarm Plan...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    false,
                                    "Running Test SmartFarm Plan...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let rep = xbemod_core::attack::inspect_smartfarm_plan(
                                            &img,
                                            &b.attack_roi,
                                            true,
                                        );
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Attack,
                                            format!(
                                                "{} | saved Logs/attack_crops/smartfarm_debug.png",
                                                rep.format_summary()
                                            ),
                                        ))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test CSV Preview", icons::CROSSHAIR))
                                .on_hover_text(
                                    "Dry-run preview CSV attack vectors (attack.csv_file or CSV/attack/xbebenkMod-EdragLoon.csv) -> Logs/attack_crops/csv_preview_overlay.png",
                                )
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test CSV Preview...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    false,
                                    false,
                                    "Running Test CSV Preview...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_csv_attack_preview(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Attack, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test CSV Execute", icons::SCAN))
                                .on_hover_text(
                                    "LIVE TAP: scan AttackBar on current battle screen and execute CSV attack (attack.csv_file or CSV/attack/xbebenkMod-EdragLoon.csv) until ReturnHome",
                                )
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test CSV Execute (LIVE)...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    true,
                                    "Running Test CSV Execute...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_csv_attack_execute(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Attack, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Enemy Base Size", icons::CROSSHAIR)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Enemy Base Size (AllSceneries)...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    false,
                                    false,
                                    "Running Test Enemy Base Size...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let msg = xbemod_core::village::size::inspect_enemy_base_size(&img);
                                        Ok(VisionTaskResult::ok(VisionTarget::Attack, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test ReturnHome Loot", icons::COINS)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test ReturnHome Loot (Gain + Bonus)...");
                                s.spawn_vision_task(
                                    VisionTarget::Attack,
                                    true,
                                    false,
                                    "Running Test ReturnHome Loot...",
                                    |mut b| async move {
                                        if !b.screenshot_path.as_os_str().is_empty() {
                                            b.emulator.take_screenshot(&b.screenshot_path).await?;
                                        }
                                        let img = b.capture.capture(None).await?;
                                        let ocr = b.auto_upgrade_ocr.borrow();
                                        let rh = xbemod_core::attack::read_return_home_loot(
                                            &img,
                                            &ocr,
                                            &b.attack_roi,
                                            true,
                                            true,
                                        );
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Attack,
                                            format!(
                                                "ReturnHome -> Gain(G={} E={} D={}) | Bonus(G={} E={} D={}) | saved Logs/attack_crops/return_home_overlay.png",
                                                rh.gain.gold,
                                                rh.gain.elixir,
                                                rh.gain.dark,
                                                rh.bonus.gold,
                                                rh.bonus.elixir,
                                                rh.bonus.dark,
                                            ),
                                        ))
                                    },
                                );
                            }
                        });
                    });
                    if !s.vision_attack_status.is_empty() {
                        ui.add_space(8.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_attack_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 5 {
            self.card_with_icon(
                ui,
                icons::HAMMER,
                "Upgrade Menu & Auto-Upgrade (test-upgrades)",
                Some("OCR reader, drawer inspect, Lab Potion & full-loop auto-upgrade runner"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.label(RichText::new("Inspect & Tools").size(11.0).strong().color(TEXT_SECONDARY));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Read Upgrade Menu", icons::SCAN))
                                .clicked()
                            {
                                s.spawn_vision_task(
                                    VisionTarget::Upgrade,
                                    false,
                                    false,
                                    "Running Read Upgrade Menu...",
                                    |mut b| async move {
                                        let corner = std::path::PathBuf::from("assets")
                                            .join("templates")
                                            .join("upgrade")
                                            .join("corner.png");
                                        let font = std::path::PathBuf::from("assets")
                                            .join("ocr_symbols")
                                            .join("coc-upgrademenu-name");
                                        let rows = xbemod_core::vision_test::read_upgrade_menu(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &corner,
                                            &font,
                                            "coc-upgrademenu-name",
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(
                                            VisionTarget::Upgrade,
                                            format!("{} rows", rows.len()),
                                        ))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test BuilderMenu Entry (HV/BB)", icons::HAMMER))
                                .on_hover_text(
                                    "Tes flow ketat: 1) Wajib MainScreen (auto HV/BB) -> 2) Tap tombol Builder -> 3) Poll is_builder_menu (2.5s) & lapor diff pixel",
                                )
                                .clicked()
                            {
                                s.spawn_vision_task(
                                    VisionTarget::Upgrade,
                                    true,
                                    false,
                                    "Testing BuilderMenu Entry Flow (HV/BB)...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_builder_menu_entry_flow(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Upgrade, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Inspect Drawer Tab & HUD", icons::EYE))
                                .on_hover_text(
                                    "Deteksi Tab aktif (Buildings/Lab/Blacksmith/PetHouse), stok HUD kiri, progress bar, & kartu di drawer",
                                )
                                .clicked()
                            {
                                s.spawn_vision_task(
                                    VisionTarget::Upgrade,
                                    true,
                                    false,
                                    "Inspecting Upgrade Drawer Tab & HUD...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::inspect_upgrade_drawer_tab(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Upgrade, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Lab Potion", icons::SPARKLE))
                                .on_hover_text("BuilderMenu -> tab Laboratory -> cek active_bar & least_upgrade_time > 1d -> MagicItemWindow -> dialogs/research_potion_img.png -> Use -> Confirm. Dry-run: stop sebelum klik confirm + overlay lab_potion_tab_overlay.png.")
                                .clicked()
                            {
                                let upg_dry_run = s.vision_upgrade_dry_run;
                                let mode_lbl = if upg_dry_run { "dry-run" } else { "live" };
                                s.add_log("INFO", &format!("VisionTester: running Lab Potion ({})...", mode_lbl));
                                s.spawn_vision_task(
                                    VisionTarget::Upgrade,
                                    false,
                                    false,
                                    "Running Lab Potion...",
                                    move |mut b| async move {
                                        match xbemod_core::vision_test::test_lab_potion(&mut b, upg_dry_run).await {
                                            Ok(msg) => Ok(VisionTaskResult {
                                                target: VisionTarget::Upgrade,
                                                level: "INFO",
                                                log: Some(format!("VisionTester [Lab Potion]: {}", msg)),
                                                status: msg,
                                                scenery: None,
                                                detected_th: None,
                                            }),
                                            Err(e) => Ok(VisionTaskResult::err(
                                                VisionTarget::Upgrade,
                                                format!("lab_potion error: {}", e),
                                            )),
                                        }
                                    },
                                );
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Auto-Upgrade Actions").size(11.0).strong().color(TEXT_SECONDARY));
                        ui.horizontal_wrapped(|ui| {

                            if widgets::cta_button(
                                ui,
                                icons::HAMMER,
                                "Test Auto-Upgrade (Full Loop)",
                                ACCENT,
                            )
                            .on_hover_text(
                                "Jalankan full loop run_auto_upgrade (non-blocking, pakai config profil saat ini)",
                            )
                            .clicked()
                            {
                                s.start_test_auto_upgrade();
                            }

                            if widgets::cta_button(
                                ui,
                                icons::SHIELD,
                                "Test Upgrade Wall",
                                ACCENT,
                            )
                            .on_hover_text(
                                "Jalankan khusus run_wall_upgrade (2-pass Builder Menu -> cost termurah -> upgrade_more/add_wall, pakai config profil saat ini)",
                            )
                            .clicked()
                            {
                                s.start_test_wall_upgrade();
                            }

                            ui.checkbox(
                                &mut s.vision_upgrade_dry_run,
                                "Dry-run (stop sebelum klik Upgrade)",
                            );
                        });
                    });
                    if !s.vision_upgrade_status.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_upgrade_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 6 {
            self.card_with_icon(
                ui,
                icons::SHIELD,
                "Clan Chat & Donate Window (donate)",
                Some("Test chat_new_badge on MainScreen or DonateWindow anchor + relative troop/spell offsets"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(format!("{}  Test Chat Badge", icons::SCAN)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Chat Badge...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Chat Badge...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_chat_badge(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Donate Window", icons::USER)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Donate Window...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Donate Window...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_donate_window(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                            &b.donate_roi,
                                            b.config.advanced.template_confidence,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Chat Scroll Btns", icons::ARROWS_CLOCKWISE)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Chat Scroll Btns...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Chat Scroll Btns...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_chat_scroll_buttons(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                            &b.donate_roi,
                                            b.config.advanced.template_confidence,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Request Button", icons::CHECK)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Request Button...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Request Button...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_request_button(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                            &b.donate_roi,
                                            b.config.advanced.template_confidence,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Request CC", icons::MAGNIFYING_GLASS)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Request CC...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Request CC...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_request_cc(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Req Flow (Dry)", icons::FLASK)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Req Flow (Dry)...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Req Flow (Dry)...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_request_cc_execute(&mut b, true).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Req Flow (Live)", icons::PLAY)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Req Flow (Live)...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Req Flow (Live)...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_request_cc_execute(&mut b, false).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Donate Button", icons::CROSSHAIR)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Donate Button...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Donate Button...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_donate_button(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                            &b.donate_roi,
                                            b.config.advanced.template_confidence,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if ui.button(format!("{}  Test Donate Cards", icons::SCAN)).clicked() {
                                s.add_log("INFO", "VisionTester: running Test Donate Cards...");
                                s.spawn_vision_task(
                                    VisionTarget::Donate,
                                    false,
                                    false,
                                    "Running Test Donate Cards...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_donate_cards(
                                            &*b.emulator,
                                            &mut *b.capture,
                                            &b.screenshot_path,
                                            &b.screen_cfg,
                                            &b.donate_roi,
                                            b.config.advanced.template_confidence,
                                        )
                                        .await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Donate, msg))
                                    },
                                );
                            }

                            if widgets::cta_button(
                                ui,
                                icons::SHIELD,
                                "Test Donate (Full Loop)",
                                ACCENT,
                            )
                            .on_hover_text(
                                "Jalankan full loop Donate (open_clan_chat -> opsional Request -> run_donate_cc_in_open_chat -> close_clan_chat)",
                            )
                            .clicked()
                            {
                                s.start_test_donate_full();
                            }

                            ui.checkbox(
                                &mut s.vision_donate_include_request,
                                "Include Request CC",
                            );
                        });
                    });
                    if !s.vision_donate_status.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_donate_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );
            }
            if cat == 0 || cat == 7 {
            self.card_with_icon(
                ui,
                icons::COMPASS,
                "Clan Capital (capital)",
                Some("Test switch Home Village <-> Clan Capital Map via Airship (converge -> pan kiri-bawah -> airship.png -> ClanCapital), overlay di Logs/capital_crops"),
                |s, ui| {
                    let pan_first = s.vision_capital_pan_before_scan;
                    let raid_dry_run = s.vision_capital_raid_dry_run;
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Capital Status & Airship", icons::SCAN))
                                .on_hover_text("Deteksi MainKind / ClanCapital (cc_medal.png), airship.png di (120,520,310,240), & return_home.png")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Capital Status & Airship...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Running Test Capital Status & Airship...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_status_and_airship(&mut b, pan_first).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                            ui.checkbox(
                                &mut s.vision_capital_pan_before_scan,
                                "Converge + pan before scan",
                            );

                            if ui
                                .button(format!("{}  Test Switch -> Capital Map", icons::COMPASS))
                                .on_hover_text("Converge -> pan kiri-bawah -> tap airship.png -> tunggu 2-6s sampai ScreenStep::ClanCapital")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Switch -> Capital Map...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Switching to Clan Capital Map...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_switch_to_map(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Switch Roundtrip", icons::COMPASS))
                                .on_hover_text("Switch Home Village -> Clan Capital Map lalu Return Home kembali ke MainKind::Normal")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Capital Switch Roundtrip...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Running Capital Switch Roundtrip...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_switch_roundtrip(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Enter Raid Map", icons::SWORD))
                                .on_hover_text("Scan start_raid.png vs raid_map.png di (960,645,95,95). Aman: jika start_raid.png match, TIDAK diklik. Jika raid_map.png match & dry-run off, masuk CapitalRaidMap & simpan raid_map_raw.png")
                                .clicked()
                            {
                                let mode_lbl = if raid_dry_run { "dry-run" } else { "LIVE" };
                                s.add_log("INFO", &format!("VisionTester: running Test Enter Raid Map ({})...", mode_lbl));
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Testing Enter Raid Map...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_start_raid_btn(&mut b, raid_dry_run).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                            ui.checkbox(
                                &mut s.vision_capital_raid_dry_run,
                                "Dry-run Enter Raid",
                            );

                            if ui
                                .button(format!("{}  Test Raid Map Roundtrip", icons::COMPASS))
                                .on_hover_text("Dari ClanCapital: masuk CapitalRaidMap via raid_map.png lalu balik via return_to_capital.png")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Raid Map Roundtrip...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Running Raid Map Roundtrip...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_raid_map_roundtrip(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Scan Districts (%)", icons::SCAN))
                                .on_hover_text("Di CapitalRaidMap: OCR RemainAtk (985,603,20,24), scan percent.png (160,160,700,520) urut y descending, & OCR % (x-50,y-10,43,18)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Scan Districts (%)...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Scanning Raid Districts (%)...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_scan_districts(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Enter -> AttackNow", icons::SWORD))
                                .on_hover_text("Dari CapitalRaidMap: cek RemainAtk -> tap district terbawah -> attack_1.png -> verify close_attacknow.png & super_miner.png -> scan attack_2.png (berhenti sebelum klik attack_2)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Enter -> AttackNow...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Entering district up to AttackNow...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_enter_attack_now(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Capital Report", icons::COINS))
                                .on_hover_text("Di ClanCapital Map: OCR cc_gold (900,26,105,20), cc_medal (900,88,105,20), & cc_trophy (90,109,60,22)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Capital Report...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Reading Clan Capital Report...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_report(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Capital Attack Screen", icons::SCAN))
                                .on_hover_text("Inspeksi AttackPageCapital / ReturnMapCapital, scan capital/attack_bar (SuperMiner & FrostSpell), kandidat titik deploy, healthbar, & prediksi Frost (read-only)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Capital Attack Screen...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Inspecting Capital Attack screen...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_attack_screen_inspect(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Run 1 Capital Battle", icons::SWORD))
                                .on_hover_text("LIVE: jalankan 1 serangan Super Miner + Frost tracking (dari AttackPageCapital langsung atau dari CapitalRaidMap via attack_2) lalu ReturnMapCapital")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Run 1 Capital Battle...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Running 1 Clan Capital battle...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_run_single_battle(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Capital Scenery", icons::SCAN))
                                .on_hover_text("Ukur pillar_693_543.png & stone_649_97.png, jarak/zoom, delta center, & diamond dinamis Capital")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Capital Scenery...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Measuring Capital Scenery...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_scenery(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Frost Density", icons::SCAN))
                                .on_hover_text("Read-only (scout/battle): scan brown building density vs active frost glow & save Logs/capital_crops/frost_density_overlay.png")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Frost Density...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Scanning Frost Density...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_frost_density(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test Deploy Plan", icons::CROSSHAIR))
                                .on_hover_text("Read-only (requires AttackPageCapital with attack bar): center camera, draw diamond + center + 16 pizza-slice rays + numbered candidates color-coded by source, save Logs/capital_crops/deploy_plan_raw.png & deploy_plan_overlay.png (NO troop tap)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Deploy Plan...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    false,
                                    false,
                                    "Planning Capital Deploy...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_deploy_plan(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Capital Auto-Upgrade (Contribute)").size(11.0).strong().color(TEXT_SECONDARY));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Open Builder Menu", icons::HAMMER))
                                .on_hover_text("Di ClanCapital Map (step 2-6): baca CapitalReport -> tap builder -> verify menu -> tap baris teratas -> dismiss LeftChatPopup/Gatcha -> tap upgrade_button.png (+1s) -> verify UpgradeWindow (950,77=#DF2125, 143,660=#A70CD3) -> scan cc_gold_upgrade.png di (770,630,175,60) -> tap random ROI.")
                                .clicked()
                            {
                                let mode_lbl = if raid_dry_run { "dry-run" } else { "LIVE" };
                                s.add_log("INFO", &format!("VisionTester: running Test Open Builder Menu ({})...", mode_lbl));
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Opening Capital Builder Menu...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_open_builder_menu(&mut b, raid_dry_run).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test Capital Districts", icons::MAP_PIN))
                                .on_hover_text("Scan 8 template district di map-name/*.png dalam ROI (209,274,664,447). Live: masuk district #1 -> buka builder -> OCR semua baris + cek exclude -> pulang ke ClanCapital (tanpa belanja gold).")
                                .clicked()
                            {
                                let mode_lbl = if raid_dry_run { "dry-run" } else { "LIVE" };
                                s.add_log("INFO", &format!("VisionTester: running Test Capital Districts ({})...", mode_lbl));
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Scanning Capital Districts...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_districts_scan(&mut b, raid_dry_run).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test Builder Menu OCR", icons::CROSSHAIR))
                                .on_hover_text("Read-only OCR untuk semua baris di popup Capital Builder Menu yang sedang terbuka (tanpa tap apa pun) + cek 14 keyword exclude.")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Builder Menu OCR (read-only)...");
                                s.spawn_vision_task(
                                    VisionTarget::Capital,
                                    true,
                                    false,
                                    "Reading Capital Builder Menu OCR...",
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_capital_builder_menu_ocr(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::Capital, msg))
                                    },
                                );
                            }
                        });
                    });
                    if s.vision_pending {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            if widgets::cta_button(ui, icons::STOP, "Stop Vision Test", DANGER_SOLID).clicked() {
                                s.stop_vision_test();
                            }
                        });
                    }
                    if !s.vision_capital_status.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_capital_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
            if cat == 0 || cat == 8 {
            self.card_with_icon(
                ui,
                icons::SPARKLE,
                "Clan Games (clan_games/)",
                Some("Converge -> caravan.png (200,0,250,180) -> ClanGamesWindow (320,695 & 1030,695 = #4F86C6, ROI 95,295,75,75)"),
                |s, ui| {
                    ui.add_enabled_ui(!s.running && !s.vision_pending, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(format!("{}  Test Open Clan Games Window", icons::SCAN))
                                .on_hover_text("Converge, match caravan.png in (200,0,250,180), tap, delay 1s, wait up to 3s for ClanGamesWindow")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Open Clan Games Window...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    "Opening Clan Games window...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_open_window(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }

                            if ui
                                .button(format!("{}  Test CG Score OCR (coc-ms)", icons::SCAN))
                                .on_hover_text("Crop score ROI (69,660,185,20) and test OCR with coc-ms & coc-Builders (raw + white mask)")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test CG Score OCR...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    "Reading Clan Games score OCR...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_score_ocr(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test FindChallenges", icons::CROSSHAIR))
                                .on_hover_text("Scan all PNGs in assets/templates/clan_games/challenges/ inside (370,165,620,330) preserving horizontal & vertical duplicates")
                                .clicked()
                            {
                                let probe = s.vision_cg_probe_start;
                                s.add_log("INFO", "VisionTester: running Test FindChallenges...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    if probe { "Scanning challenges & probing start_btn..." } else { "Scanning Clan Games challenges..." },
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_find_challenges(&mut b, probe).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            ui.checkbox(&mut s.vision_cg_probe_start, "Probe start_btn");
                            if ui
                                .button(format!("{}  CG Status & Capture", icons::MONITOR))
                                .on_hover_text("Print schedule/template counts and save a 1080x760 capture to Logs/cg_capture_*.png")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running CG Status & Capture...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    "Checking Clan Games status & capturing...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_status(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(format!("{}  Test Event Time (87,580,127,37)", icons::SCAN))
                                .on_hover_text("Crop remaining event time ROI (87,580,127,37), inspect RGB histogram, and test coc-cgremain OCR if present")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Event Time...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    "Capturing Clan Games event time...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_event_time(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test Start 1 Challenge", icons::CROSSHAIR))
                                .on_hover_text("Tap first matched challenge tile, find start_btn, click it, and save cg_after_start_raw.png")
                                .clicked()
                            {
                                s.add_log("INFO", "VisionTester: running Test Start 1 Challenge...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    "Starting 1 Clan Games challenge...",
                                    |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_start_first(&mut b).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            if ui
                                .button(format!("{}  Test Active Slot", icons::SCAN))
                                .on_hover_text("Scan active_slot1_rect (370,165,120,155), disambiguate shared MV/BB via multiplayer.png/builder.png, verify enabled setting, and optionally trash if disabled")
                                .clicked()
                            {
                                let auto_trash = s.vision_cg_auto_trash;
                                s.add_log("INFO", "VisionTester: running Test Active Slot...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    if auto_trash { "Checking active slot (auto-trash if disabled)..." } else { "Checking active slot (dry-run)..." },
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_active_slot(&mut b, auto_trash).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            ui.checkbox(&mut s.vision_cg_auto_trash, "Auto-trash if disabled");
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(format!("{}  Test Challenge Progress", icons::SCAN))
                                .on_hover_text("Detect bottom-right Challenge Progress popup (InProgress / Completed / NotVisible) inside (705,435,375,185) and save overlay to Logs/cg_crops/cg_progress_overlay.png")
                                .clicked()
                            {
                                let tap_new = s.vision_cg_tap_new_challenge;
                                s.add_log("INFO", "VisionTester: running Test Challenge Progress...");
                                s.spawn_vision_task(
                                    VisionTarget::ClanGames,
                                    false,
                                    false,
                                    if tap_new { "Checking Challenge Progress (tap New Challenge if Completed)..." } else { "Checking Challenge Progress popup (dry-run)..." },
                                    move |mut b| async move {
                                        let msg = xbemod_core::vision_test::test_clan_games_challenge_progress(&mut b, tap_new).await?;
                                        Ok(VisionTaskResult::ok(VisionTarget::ClanGames, msg))
                                    },
                                );
                            }
                            ui.checkbox(&mut s.vision_cg_tap_new_challenge, "Tap New Challenge");
                        });
                    });
                    if s.vision_pending {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            if widgets::cta_button(ui, icons::STOP, "Stop Vision Test", DANGER_SOLID).clicked() {
                                s.stop_vision_test();
                            }
                        });
                    }
                    if !s.vision_clan_games_status.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.vision_clan_games_status)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                },
            );

            }
        });
    }

    fn logs_tab(&mut self, ui: &mut egui::Ui) {
        egui::Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(8.0))
            .inner_margin(Margin::symmetric(11.0, 7.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("logs.level"))
                            .color(TEXT_MUTED),
                    );
                    let all_on = self.log_show_info
                        && self.log_show_warn
                        && self.log_show_error
                        && self.log_show_debug;
                    let none_on = !self.log_show_info
                        && !self.log_show_warn
                        && !self.log_show_error
                        && !self.log_show_debug;
                    if widgets::subtab_pill(ui, "", xbemod_common::tr("common.all"), all_on).clicked() {
                        self.log_show_info = true;
                        self.log_show_warn = true;
                        self.log_show_error = true;
                        self.set_debug_log_enabled(true);
                    }
                    if widgets::subtab_pill(ui, "", xbemod_common::tr("common.none"), none_on).clicked() {
                        self.log_show_info = false;
                        self.log_show_warn = false;
                        self.log_show_error = false;
                        self.set_debug_log_enabled(false);
                    }
                    if widgets::subtab_pill(ui, "", "INFO", self.log_show_info).clicked() {
                        self.log_show_info = !self.log_show_info;
                    }
                    if widgets::subtab_pill(ui, "", "WARN", self.log_show_warn).clicked() {
                        self.log_show_warn = !self.log_show_warn;
                    }
                    if widgets::subtab_pill(ui, "", "ERROR", self.log_show_error).clicked() {
                        self.log_show_error = !self.log_show_error;
                    }
                    if widgets::subtab_pill(ui, "", "DEBUG", self.log_show_debug).clicked() {
                        let next = !self.log_show_debug;
                        self.set_debug_log_enabled(next);
                    }
                    ui.separator();
                    if widgets::subtab_pill(ui, "", xbemod_common::tr("logs.wrap"), self.log_wrap).clicked() {
                        self.log_wrap = !self.log_wrap;
                    }
                    if widgets::subtab_pill(
                        ui,
                        "",
                        xbemod_common::tr("logs.auto_scroll"),
                        self.log_auto_scroll,
                    )
                    .clicked()
                    {
                        self.log_auto_scroll = !self.log_auto_scroll;
                        if self.log_auto_scroll {
                            self.last_log_seq = u64::MAX;
                        }
                    }
                    ui.add(
                        egui::DragValue::new(&mut self.log_font_size)
                            .range(8.0..=22.0)
                            .speed(0.25)
                            .max_decimals(1)
                            .suffix("px"),
                    )
                    .on_hover_text(xbemod_common::tr("logs.zoom_tip"));
                    ui.separator();
                    ui.label(RichText::new(icons::MAGNIFYING_GLASS).color(TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.log_filter)
                            .desired_width(180.0)
                            .hint_text(xbemod_common::tr("logs.search_hint")),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                RichText::new(format!(
                                    "{}  {}",
                                    icons::TRASH,
                                    xbemod_common::tr("common.clear")
                                ))
                                .color(DANGER),
                            )
                            .clicked()
                        {
                            self.log_buffer.lock().unwrap().clear();
                            self.last_log_max_offset = 0.0;
                        }
                        if ui
                            .button(format!("{}  {}", icons::COPY, xbemod_common::tr("logs.copy_all")))
                            .clicked()
                        {
                            let text = self.filtered_log_lines().join("\n");
                            ui.ctx().output_mut(|o| o.copied_text = text);
                        }
                    });
                });
            });

        ui.add_space(6.0);

        let (show_info, show_warn, show_error, show_debug, wrap) = (
            self.log_show_info,
            self.log_show_warn,
            self.log_show_error,
            self.log_show_debug,
            self.log_wrap,
        );
        let text_filter = self.log_filter.to_lowercase();
        let buf_arc = Arc::clone(&self.log_buffer);
        let buffer = buf_arc.lock().unwrap();
        let mut next_hovered: Option<usize> = None;

        let seq = global_log_seq();
        let has_new_logs = seq != self.last_log_seq;
        let hovered_log_box = ui.rect_contains_pointer(ui.available_rect_before_wrap());
        let ctrl_held = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if hovered_log_box && ctrl_held {
            let raw_y = ui.input(|i| i.raw_scroll_delta.y);
            if raw_y.abs() > 0.1 {
                let step = if raw_y > 0.0 { 0.5 } else { -0.5 };
                self.log_font_size = (self.log_font_size + step).clamp(8.0, 22.0);
            }
        }
        if ctrl_held && ui.input(|i| i.key_pressed(egui::Key::Num0)) {
            self.log_font_size = 12.0;
        }
        let log_font_size = self.log_font_size;
        let meta_font_size = (log_font_size - 0.5).max(8.0);
        let user_scrolled_up = hovered_log_box
            && !ctrl_held
            && ui.input(|i| i.raw_scroll_delta.y > 0.0 || i.smooth_scroll_delta.y > 0.0);
        let force_scroll = self.log_auto_scroll && has_new_logs && !user_scrolled_up;

        let frame_resp = egui::Frame::none()
            .fill(BG_INPUT)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin::same(10.0))
            .show(ui, |ui| {
                egui::ScrollArea::new([!wrap, true])
                    .auto_shrink([false, false])
                    .stick_to_bottom(self.log_auto_scroll)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                        ui.spacing_mut().interact_size.y = (log_font_size + 1.0).max(12.0);
                        let wrap_mode = if wrap {
                            egui::TextWrapMode::Wrap
                        } else {
                            egui::TextWrapMode::Extend
                        };
                        let mut shown = 0usize;
                        for e in buffer.iter() {
                            let lvl_ok = match e.level.as_str() {
                                "INFO" => show_info,
                                "WARN" => show_warn,
                                "ERROR" => show_error,
                                "DEBUG" | "TRACE" => show_debug,
                                _ => true,
                            };
                            if !lvl_ok {
                                continue;
                            }
                            if !text_filter.is_empty()
                                && !e.message.to_lowercase().contains(&text_filter)
                                && !e.level.to_lowercase().contains(&text_filter)
                            {
                                continue;
                            }

                            let is_hovered = self.hovered_log_row == Some(shown);
                            let row_bg = if is_hovered {
                                BG_CONTROL
                            } else if shown % 2 == 1 {
                                BG_CARD.linear_multiply(0.55)
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let lvl_color = match e.level.as_str() {
                                "ERROR" => DANGER,
                                "WARN" => WARNING,
                                "INFO" => INFO,
                                _ => TEXT_MUTED,
                            };
                            let msg_color = match e.level.as_str() {
                                "ERROR" => DANGER,
                                "WARN" => WARNING,
                                "DEBUG" | "TRACE" => TEXT_SECONDARY,
                                _ => TEXT_PRIMARY,
                            };

                            let row_resp = egui::Frame::none()
                                .fill(row_bg)
                                .rounding(Rounding::same(3.0))
                                .inner_margin(Margin::symmetric(6.0, 0.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&e.time)
                                                .size(meta_font_size)
                                                .monospace()
                                                .color(TEXT_MUTED),
                                        );
                                        ui.label(
                                            RichText::new(format!("{:<5}", e.level))
                                                .size(meta_font_size)
                                                .monospace()
                                                .color(lvl_color),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                build_colored_log_job(e.message.trim_end(), msg_color, log_font_size),
                                            )
                                            .wrap_mode(wrap_mode),
                                        );
                                    });
                                })
                                .response;

                            if ui.rect_contains_pointer(row_resp.rect) {
                                next_hovered = Some(shown);
                            }
                            shown += 1;
                        }
                        if shown == 0 {
                            ui.label(
                                RichText::new(xbemod_common::tr("logs.empty"))
                                    .italics()
                                    .color(TEXT_MUTED),
                            );
                        }
                        if force_scroll {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                        }
                    })
            });
        let scroll_out = frame_resp.inner;
        let max_offset = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        if user_scrolled_up {
            self.log_auto_scroll = false;
        } else if !force_scroll && max_offset > 1.0 {
            if scroll_out.state.offset.y < self.last_log_max_offset - 12.0
                && scroll_out.state.offset.y < max_offset - 12.0
            {
                self.log_auto_scroll = false;
            } else if !self.log_auto_scroll && scroll_out.state.offset.y >= max_offset - 4.0 {
                self.log_auto_scroll = true;
            }
        }
        self.last_log_seq = seq;
        self.last_log_max_offset = max_offset;
        self.hovered_log_row = next_hovered;
    }

    fn filtered_log_lines(&self) -> Vec<String> {
        let text_filter = self.log_filter.to_lowercase();
        let buffer = self.log_buffer.lock().unwrap();
        buffer
            .iter()
            .filter(|e| {
                let lvl_ok = match e.level.as_str() {
                    "INFO" => self.log_show_info,
                    "WARN" => self.log_show_warn,
                    "ERROR" => self.log_show_error,
                    "DEBUG" | "TRACE" => self.log_show_debug,
                    _ => true,
                };
                lvl_ok
                    && (text_filter.is_empty()
                        || e.message.to_lowercase().contains(&text_filter)
                        || e.level.to_lowercase().contains(&text_filter))
            })
            .map(|e| format!("[{}] {:<5} {}", e.time, e.level, e.message))
            .collect()
    }

    fn emu_paths(&self) -> Option<MuMuPaths> {
        let cfg = &self.config.general;
        if xbemod_emulator::is_bluestacks_emulator(&cfg.emulator) {
            return xbemod_emulator::detect_bluestacks_paths(&cfg.install_dir, &cfg.adb_path)
                .map(|b| b.as_mumu_paths())
                .ok();
        }
        detect_mumu_paths(&cfg.install_dir, &cfg.adb_path).ok()
    }

    fn emu_index(&self) -> Option<u32> {
        self.emu.instance.trim().parse::<u32>().ok()
    }

    fn toggle_pause_bot(&mut self) {
        if !self.running {
            return;
        }
        if let Some(c) = &self.bot_control {
            self.paused = !self.paused;
            *c.lock().unwrap() = if self.paused {
                RunState::Paused
            } else {
                RunState::Running
            };
            let (msg, badge) = if self.paused {
                ("Bot paused.", "Bot is Paused")
            } else {
                ("Bot resumed.", "Bot is Running")
            };
            self.add_log("INFO", msg);
            self.emu.status = msg.to_string();
            self.set_config_status(badge, false);
        }
    }

    pub(crate) fn open_adb_shell(&mut self) {
        let is_bs5 = xbemod_emulator::is_bluestacks_emulator(&self.config.general.emulator);
        let mut adb_path: PathBuf = if let Some(paths) = self.emu_paths() {
            paths.adb
        } else {
            let custom = self.config.general.adb_path.trim();
            if !custom.is_empty() && std::path::Path::new(custom).exists() {
                PathBuf::from(custom)
            } else {
                let msg = xbemod_common::tr("settings.adb.no_adb").to_string();
                self.add_log("ERROR", &msg);
                self.adb_shell_status = msg;
                return;
            }
        };

        let mut serial = self
            .bot_telemetry
            .as_ref()
            .and_then(|arc| arc.lock().ok())
            .map(|t| t.adb_serial.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();

        if serial.is_empty() {
            if is_bs5 {
                let bs_paths = match xbemod_emulator::bluestacks::detect_bluestacks_paths(
                    &self.config.general.install_dir,
                    &self.config.general.adb_path,
                ) {
                    Ok(p) => p,
                    Err(e) => {
                        let msg = format!("BlueStacks5 path detect failed: {}", e);
                        self.add_log("ERROR", &msg);
                        self.adb_shell_status = msg;
                        return;
                    }
                };
                adb_path = bs_paths.adb.clone();
                let target = &self.config.general.instance;
                match self.rt.block_on(xbemod_emulator::bluestacks::detect_bluestacks_settings(&bs_paths, target)) {
                    Ok((_, inst, s)) => {
                        if s.adb_serial.is_empty() {
                            let msg = format!(
                                "BlueStacks5 '{}' (adb_port={}) is not running (state={:?}); refusing to guess another instance",
                                inst.key, inst.adb_port, s.state
                            );
                            self.add_log("ERROR", &msg);
                            self.adb_shell_status = msg;
                            return;
                        }
                        serial = s.adb_serial.clone();
                        self.idle_adb_serial = serial.clone();
                        self.emu.detected = Some(s);
                    }
                    Err(e) => {
                        let msg = format!("BlueStacks5 detect failed for instance '{}': {}", target, e);
                        self.add_log("ERROR", &msg);
                        self.adb_shell_status = msg;
                        return;
                    }
                }
            } else if let (Some(paths), Some(idx)) = (self.emu_paths(), self.emu_index()) {
                match self.rt.block_on(detect_settings(&paths, idx)) {
                    Ok(s) => {
                        if !s.adb_serial.is_empty() {
                            serial = s.adb_serial.clone();
                            self.idle_adb_serial = serial.clone();
                        }
                        self.emu.detected = Some(s);
                    }
                    Err(e) => {
                        self.add_log("ERROR", &format!("detect_settings(instance={}) failed: {}", idx, e));
                    }
                }
            }
        }

        if serial.is_empty() {
            serial = self
                .emu
                .detected
                .as_ref()
                .map(|d| d.adb_serial.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    if self.idle_adb_serial.is_empty() {
                        None
                    } else {
                        Some(self.idle_adb_serial.clone())
                    }
                })
                .unwrap_or_default();
        }

        let port = xbemod_emulator::adb_server_port_for(adb_path.as_os_str());

        #[cfg(windows)]
        let spawn_res = {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            let mut cmd = std::process::Command::new("cmd.exe");
            cmd.creation_flags(CREATE_NEW_CONSOLE)
                .env("ANDROID_ADB_SERVER_PORT", &port)
                .env("XBEMOD_ADB", &adb_path);
            if serial.is_empty() {
                cmd.raw_arg(format!(
                    "/K title xbeMod ADB Shell - port {} && \"%XBEMOD_ADB%\" devices",
                    port
                ));
            } else {
                cmd.env("XBEMOD_SERIAL", &serial);
                cmd.raw_arg(format!(
                    "/K title xbeMod ADB Shell - {} @ port {} & \"%XBEMOD_ADB%\" disconnect %XBEMOD_SERIAL% >nul 2>&1 & (\"%XBEMOD_ADB%\" connect %XBEMOD_SERIAL% && \"%XBEMOD_ADB%\" -s %XBEMOD_SERIAL% wait-for-device && \"%XBEMOD_ADB%\" -s %XBEMOD_SERIAL% shell) || \"%XBEMOD_ADB%\" devices",
                    serial, port
                ));
            }
            cmd.spawn()
        };

        #[cfg(not(windows))]
        let spawn_res: std::io::Result<std::process::Child> = Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            xbemod_common::tr("settings.adb.windows_only"),
        ));

        match spawn_res {
            Ok(_) => {
                let msg = if serial.is_empty() {
                    xbemod_common::tr_fmt(
                        "settings.adb.console_no_serial",
                        &[("port", &port.to_string())],
                    )
                } else {
                    xbemod_common::tr_fmt(
                        "settings.adb.shell_opened",
                        &[("serial", &serial), ("port", &port.to_string())],
                    )
                };
                self.add_log("INFO", &msg);
                self.adb_shell_status = msg;
            }
            Err(e) => {
                let msg = xbemod_common::tr_fmt(
                    "settings.adb.shell_open_err",
                    &[("err", &e.to_string())],
                );
                self.add_log("ERROR", &msg);
                self.adb_shell_status = msg;
            }
        }
    }

    pub(crate) fn set_show_touches(&mut self, enable: bool) {
        let is_bs5 = xbemod_emulator::is_bluestacks_emulator(&self.config.general.emulator);
        let mut adb_path: PathBuf = if let Some(paths) = self.emu_paths() {
            paths.adb
        } else {
            let custom = self.config.general.adb_path.trim();
            if !custom.is_empty() && std::path::Path::new(custom).exists() {
                PathBuf::from(custom)
            } else {
                let msg = xbemod_common::tr("settings.adb.no_adb").to_string();
                self.add_log("ERROR", &msg);
                self.adb_shell_status = msg;
                return;
            }
        };

        let mut serial = self
            .bot_telemetry
            .as_ref()
            .and_then(|arc| arc.lock().ok())
            .map(|t| t.adb_serial.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();

        if serial.is_empty() {
            if is_bs5 {
                let bs_paths = match xbemod_emulator::bluestacks::detect_bluestacks_paths(
                    &self.config.general.install_dir,
                    &self.config.general.adb_path,
                ) {
                    Ok(p) => p,
                    Err(e) => {
                        let msg = format!("BlueStacks5 path detect failed: {}", e);
                        self.add_log("ERROR", &msg);
                        self.adb_shell_status = msg;
                        return;
                    }
                };
                adb_path = bs_paths.adb.clone();
                let target = &self.config.general.instance;
                match self.rt.block_on(xbemod_emulator::bluestacks::detect_bluestacks_settings(&bs_paths, target)) {
                    Ok((_, inst, s)) => {
                        if s.adb_serial.is_empty() {
                            let msg = format!(
                                "BlueStacks5 '{}' (adb_port={}) is not running (state={:?}); refusing to guess another instance",
                                inst.key, inst.adb_port, s.state
                            );
                            self.add_log("ERROR", &msg);
                            self.adb_shell_status = msg;
                            return;
                        }
                        serial = s.adb_serial.clone();
                        self.idle_adb_serial = serial.clone();
                        self.emu.detected = Some(s);
                    }
                    Err(e) => {
                        let msg = format!("BlueStacks5 detect failed for instance '{}': {}", target, e);
                        self.add_log("ERROR", &msg);
                        self.adb_shell_status = msg;
                        return;
                    }
                }
            } else if let (Some(paths), Some(idx)) = (self.emu_paths(), self.emu_index()) {
                match self.rt.block_on(detect_settings(&paths, idx)) {
                    Ok(s) => {
                        if !s.adb_serial.is_empty() {
                            serial = s.adb_serial.clone();
                            self.idle_adb_serial = serial.clone();
                        }
                        self.emu.detected = Some(s);
                    }
                    Err(e) => {
                        self.add_log("ERROR", &format!("detect_settings(instance={}) failed: {}", idx, e));
                    }
                }
            }
        }

        if serial.is_empty() {
            serial = self
                .emu
                .detected
                .as_ref()
                .map(|d| d.adb_serial.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    if self.idle_adb_serial.is_empty() {
                        None
                    } else {
                        Some(self.idle_adb_serial.clone())
                    }
                })
                .unwrap_or_default();
        }

        if serial.is_empty() {
            let msg = xbemod_common::tr("settings.adb.touches_no_serial").to_string();
            self.add_log("WARN", &msg);
            self.adb_shell_status = msg;
            return;
        }

        let val = if enable { "1" } else { "0" };
        let port = xbemod_emulator::adb_server_port_for(adb_path.as_os_str());
        tracing::info!(
            "ADB touches: serial={} port={} show_touches={}",
            serial,
            port,
            val
        );

        let mut cmd = std::process::Command::new(&adb_path);
        cmd.env("ANDROID_ADB_SERVER_PORT", &port).args([
            "-s",
            &serial,
            "shell",
            "settings",
            "put",
            "system",
            "show_touches",
            val,
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match cmd.output() {
            Ok(out) if out.status.success() => {
                let msg = xbemod_common::tr_fmt(
                    "settings.adb.touches_ok",
                    &[("val", val), ("serial", &serial), ("port", &port.to_string())],
                );
                tracing::info!("ADB touches OK: {}", msg);
                self.add_log("INFO", &msg);
                self.adb_shell_status = msg;
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let detail = if !stderr.is_empty() {
                    stderr
                } else if !stdout.is_empty() {
                    stdout
                } else {
                    format!("exit={:?}", out.status.code())
                };
                let msg = xbemod_common::tr_fmt(
                    "settings.adb.touches_err",
                    &[("val", val), ("serial", &serial), ("err", &detail)],
                );
                tracing::warn!("ADB touches FAIL: {}", msg);
                self.add_log("ERROR", &msg);
                self.adb_shell_status = msg;
            }
            Err(e) => {
                let msg = xbemod_common::tr_fmt(
                    "settings.adb.touches_err",
                    &[("val", val), ("serial", &serial), ("err", &e.to_string())],
                );
                tracing::warn!("ADB touches ERR: {}", msg);
                self.add_log("ERROR", &msg);
                self.adb_shell_status = msg;
            }
        }
    }

    pub(crate) fn open_prefs_folder(&mut self) {
        let dir_str = self.prefs_dir_input.trim();
        if dir_str.is_empty() {
            self.prefs_status = xbemod_common::tr("status.prefs_empty").to_string();
            self.prefs_status_err = true;
            return;
        }
        let path = PathBuf::from(dir_str);
        if let Err(e) = std::fs::create_dir_all(&path) {
            self.prefs_status = xbemod_common::tr_fmt(
                "status.prefs_mkdir_err",
                &[("err", &e.to_string())],
            );
            self.prefs_status_err = true;
            return;
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer.exe").arg(&path).spawn();
        }
    }

    pub(crate) fn start_shared_prefs_op(&mut self, is_push: bool) {
        if self.prefs_pending || self.running {
            return;
        }
        let dir_str = self.prefs_dir_input.trim().to_string();
        if dir_str.is_empty() {
            self.prefs_status = xbemod_common::tr("status.prefs_empty").to_string();
            self.prefs_status_err = true;
            return;
        }
        let Some(paths) = self.emu_paths() else {
            self.prefs_status = xbemod_common::tr("status.prefs_no_emu").to_string();
            self.prefs_status_err = true;
            return;
        };
        let Some(idx) = self.emu_index() else {
            self.prefs_status = xbemod_common::tr("status.prefs_invalid_idx").to_string();
            self.prefs_status_err = true;
            return;
        };

        let pkg = self.config.general.package_name.clone();
        let relaunch = self.prefs_relaunch;
        let dir = PathBuf::from(dir_str);
        let (tx, rx) = std::sync::mpsc::channel();
        self.prefs_rx = Some(rx);
        self.prefs_pending = true;
        self.prefs_status_err = false;
        self.prefs_status = if is_push {
            xbemod_common::tr_fmt("status.prefs_pushing", &[("idx", &idx.to_string())])
        } else {
            xbemod_common::tr_fmt("status.prefs_pulling", &[("idx", &idx.to_string())])
        };

        std::thread::spawn(move || {
            let rt = match tokio::runtime::Runtime::new() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(Err(format!("Tokio runtime error: {}", e)));
                    return;
                }
            };
            let res: Result<String, String> = rt.block_on(async move {
                let serial = xbemod_emulator::detect::get_adb_serial(&paths, idx)
                    .await
                    .ok_or_else(|| {
                        xbemod_common::tr_fmt("status.prefs_no_serial", &[("idx", &idx.to_string())])
                    })?;
                if is_push {
                    let count = xbemod_emulator::push_shared_prefs(
                        &paths.adb,
                        &serial,
                        &pkg,
                        &dir,
                        relaunch,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    let suffix = if relaunch {
                        xbemod_common::tr("status.prefs_push_relaunch")
                    } else {
                        ""
                    };
                    Ok(xbemod_common::tr_fmt(
                        "status.prefs_push_ok",
                        &[
                            ("count", &count.to_string()),
                            ("idx", &idx.to_string()),
                            ("serial", &serial),
                            ("suffix", suffix),
                        ],
                    ))
                } else {
                    let count = xbemod_emulator::pull_shared_prefs(
                        &paths.adb,
                        &serial,
                        &pkg,
                        &dir,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    Ok(xbemod_common::tr_fmt(
                        "status.prefs_pull_ok",
                        &[
                            ("count", &count.to_string()),
                            ("idx", &idx.to_string()),
                            ("serial", &serial),
                            ("dir", &dir.display().to_string()),
                        ],
                    ))
                }
            });
            let _ = tx.send(res);
        });
    }

    fn sync_emulator_visibility(&mut self) {
        if xbemod_emulator::is_bluestacks_emulator(&self.config.general.emulator) {
            self.emu_hidden = false;
            return;
        }
        let Some(paths) = self.emu_paths() else {
            return;
        };
        let Some(idx) = self.emu_index() else {
            return;
        };
        if let Ok(Some(visible)) = self
            .rt
            .block_on(xbemod_emulator::is_window_visible(&paths, idx))
        {
            self.emu_hidden = !visible;
        } else {
            self.emu_hidden = false;
        }
    }

    fn toggle_emulator_visibility(&mut self) {
        let Some(paths) = self.emu_paths() else {
            self.emu.status = xbemod_common::tr("status.emu_no_paths").to_string();
            return;
        };
        let Some(idx) = self.emu_index() else {
            self.emu.status = xbemod_common::tr("status.emu_invalid_idx").to_string();
            return;
        };
        let target_visible = self.emu_hidden;
        match self
            .rt
            .block_on(xbemod_emulator::set_window_visible(&paths, idx, target_visible))
        {
            Ok(()) => {
                self.emu_hidden = !target_visible;
                let msg = if self.emu_hidden {
                    xbemod_common::tr_fmt("status.emu_hidden", &[("idx", &idx.to_string())])
                } else {
                    xbemod_common::tr_fmt("status.emu_shown", &[("idx", &idx.to_string())])
                };
                self.add_log("INFO", &msg);
                self.emu.status = msg;
            }
            Err(e) => {
                let msg = xbemod_common::tr_fmt("status.emu_vis_err", &[("err", &e.to_string())]);
                self.add_log("ERROR", &msg);
                self.emu.status = msg;
            }
        }
    }

    fn refresh_idle_preview(&mut self) {
        if self.running {
            return;
        }
        match self.make_action_bot() {
            Ok(mut b) => {
                let res = self.rt.block_on(async {
                    if !b.screenshot_path.as_os_str().is_empty() {
                        let _ = b.emulator.take_screenshot(&b.screenshot_path).await;
                    }
                    let img = b.capture.capture(None).await?;
                    b.update_preview_from_image(&img);
                    let serial = b.emulator.serial().to_string();
                    let snap = b.telemetry.lock().unwrap().preview_rgba.clone();
                    Ok::<(String, Option<(u32, u32, Vec<u8>)>), anyhow::Error>((serial, snap))
                });
                match res {
                    Ok((serial, Some((w, h, rgba)))) => {
                        self.idle_adb_serial = serial;
                        self.idle_preview_rgba = Some((w, h, rgba));
                        self.preview_dirty = true;
                        self.emu.status = xbemod_common::tr("status.preview_updated").to_string();
                    }
                    Ok((_, None)) => {
                        self.emu.status = xbemod_common::tr("status.preview_empty").to_string();
                    }
                    Err(e) => {
                        self.cached_vision_session = None;
                        self.emu.status = xbemod_common::tr_fmt(
                            "status.preview_err_ready",
                            &[("err", &e.to_string())],
                        );
                    }
                }
            }
            Err(e) => {
                self.cached_vision_session = None;
                self.emu.status = xbemod_common::tr_fmt("status.preview_err", &[("err", &e.to_string())]);
            }
        }
    }

    fn start_test_auto_upgrade(&mut self) {
        self.start_test_upgrade_impl(false);
    }

    fn start_test_wall_upgrade(&mut self) {
        self.start_test_upgrade_impl(true);
    }

    fn start_test_upgrade_impl(&mut self, wall_only: bool) {
        if self.running {
            return;
        }
        let test_name = if wall_only { "Wall Upgrade" } else { "Auto-Upgrade" };
        let profile = match self.build_runtime_profile() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("Cannot start {} test: {}", test_name, e);
                self.add_log("ERROR", &msg);
                self.vision_upgrade_status = msg.clone();
                self.set_config_status(msg, true);
                return;
            }
        };
        let sess_cfg = self.session_config_from_gui();
        let dry_run = self.vision_upgrade_dry_run;

        let run_key = (
            profile.name.clone(),
            sess_cfg.emulator.clone(),
            sess_cfg.instance.clone(),
        );
        let seed_accounts: Vec<xbemod_core::bot::AccountRuntimeSnapshot> =
            if self.last_telemetry_key.as_ref() == Some(&run_key) {
                self.bot_telemetry
                    .as_ref()
                    .and_then(|arc| arc.lock().ok())
                    .map(|t| {
                        t.accounts
                            .iter()
                            .cloned()
                            .map(|mut a| {
                                a.is_excluded = false;
                                a.exclude_reason = None;
                                a
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let mut initial_telemetry = BotTelemetry::default();
        initial_telemetry.accounts = seed_accounts.clone();
        let control = Arc::new(Mutex::new(RunState::Running));
        let telemetry = Arc::new(Mutex::new(initial_telemetry));
        self.bot_control = Some(control.clone());
        self.bot_telemetry = Some(telemetry.clone());
        self.last_telemetry_key = Some(run_key);
        self.paused = false;

        let (tx, rx) = std::sync::mpsc::channel();
        self.emu.rx = Some(rx);
        self.emu.pending = true;
        let mode_lbl = if dry_run { "DRY-RUN" } else { "LIVE" };
        self.emu.status = format!("{} test ({}) starting...", test_name, mode_lbl);
        self.vision_upgrade_status = format!("Running {} ({})...", test_name, mode_lbl);
        self.set_config_status(format!("{} Test ({})", test_name, mode_lbl), false);
        self.running = true;
        self.stopping = false;

        let tx_prog = tx.clone();
        std::thread::spawn(move || {
            let msg = (|| -> anyhow::Result<String> {
                let rt = tokio::runtime::Runtime::new()?;
                rt.block_on(async move {
                    async fn wait_until_stopped(ctrl: Arc<Mutex<RunState>>) {
                        loop {
                            let stopped = ctrl
                                .lock()
                                .map(|g| *g == RunState::Stopped)
                                .unwrap_or(true);
                            if stopped {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        }
                    }

                    let session = tokio::select! {
                        res = connect_mumu_session_with_progress(&sess_cfg, |step| {
                            let _ = tx_prog.send(format!("PROGRESS:{}", step));
                        }) => res?,
                        _ = wait_until_stopped(Arc::clone(&control)) => {
                            return Ok("Bot stopped.".to_string());
                        }
                    };

                    if control
                        .lock()
                        .map(|g| *g == RunState::Stopped)
                        .unwrap_or(true)
                    {
                        return Ok("Bot stopped.".to_string());
                    }

                    let _ = tx_prog.send(format!(
                        "PROGRESS:{} test ({}) running...",
                        test_name, mode_lbl
                    ));
                    let mut bot = Bot::new(profile, session.emulator, session.capture);
                    bot.control = Arc::clone(&control);
                    bot.telemetry = telemetry;
                    if !seed_accounts.is_empty() {
                        bot.seed_account_snapshots(seed_accounts);
                    }
                    bot.package = session.package;
                    bot.screenshot_path = session.screenshot_path;
                    bot.screen_cfg = CoCScreenConfig::default();
                    init_bot_assets(&mut bot)?;

                    let ctrl_grace = Arc::clone(&control);
                    let res = tokio::select! {
                        res = async {
                            if wall_only {
                                xbemod_core::vision_test::test_wall_upgrade_full(&mut bot, dry_run).await
                            } else {
                                xbemod_core::vision_test::test_auto_upgrade_full(&mut bot, dry_run).await
                            }
                        } => Some(res),
                        _ = async move {
                            wait_until_stopped(ctrl_grace).await;
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        } => {
                            tracing::warn!(
                                "{} test did not finish within 2s after Stop; task cancelled.",
                                test_name
                            );
                            None
                        }
                    };
                    match res {
                        Some(Ok(summary)) => Ok(format!("VISION_UPGRADE:{}", summary)),
                        Some(Err(e)) => Err(e),
                        None => Ok("Bot stopped.".to_string()),
                    }
                })
            })();
            let _ = tx.send(match msg {
                Ok(s) => s,
                Err(e) => format!("Error: {}", e),
            });
        });
    }

    fn start_test_donate_full(&mut self) {
        if self.running {
            return;
        }
        let profile = match self.build_runtime_profile() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("Cannot start Donate test: {}", e);
                self.add_log("ERROR", &msg);
                self.vision_donate_status = msg.clone();
                self.set_config_status(msg, true);
                return;
            }
        };
        let sess_cfg = self.session_config_from_gui();
        let sess_key = VisionSessionKey::from_cfg(&sess_cfg);
        let cached_ep = self.matching_vision_cache(&sess_cfg);
        let include_request = self.vision_donate_include_request;

        let run_key = (
            profile.name.clone(),
            sess_cfg.emulator.clone(),
            sess_cfg.instance.clone(),
        );
        let seed_accounts: Vec<xbemod_core::bot::AccountRuntimeSnapshot> =
            if self.last_telemetry_key.as_ref() == Some(&run_key) {
                self.bot_telemetry
                    .as_ref()
                    .and_then(|arc| arc.lock().ok())
                    .map(|t| {
                        t.accounts
                            .iter()
                            .cloned()
                            .map(|mut a| {
                                a.is_excluded = false;
                                a.exclude_reason = None;
                                a
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let mut initial_telemetry = BotTelemetry::default();
        initial_telemetry.accounts = seed_accounts.clone();
        let control = Arc::new(Mutex::new(RunState::Running));
        let telemetry = Arc::new(Mutex::new(initial_telemetry));
        self.bot_control = Some(control.clone());
        self.bot_telemetry = Some(telemetry.clone());
        self.last_telemetry_key = Some(run_key);
        self.paused = false;

        let (tx, rx) = std::sync::mpsc::channel();
        self.emu.rx = Some(rx);
        self.emu.pending = true;
        let mode_lbl = if include_request { "Req+Donate" } else { "Donate" };
        self.emu.status = format!("Donate test ({}) starting...", mode_lbl);
        self.vision_donate_status = format!("Running Donate full loop ({})...", mode_lbl);
        self.set_config_status(format!("Donate Full Loop ({})", mode_lbl), false);
        self.running = true;
        self.stopping = false;

        let tx_prog = tx.clone();
        std::thread::spawn(move || {
            let msg = (|| -> anyhow::Result<String> {
                let rt = tokio::runtime::Runtime::new()?;
                rt.block_on(async move {
                    async fn wait_until_stopped(ctrl: Arc<Mutex<RunState>>) {
                        loop {
                            let stopped = ctrl
                                .lock()
                                .map(|g| *g == RunState::Stopped)
                                .unwrap_or(true);
                            if stopped {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        }
                    }

                    let (session, new_ep) = match cached_ep {
                        Some(ep) => (build_cached_session(&ep, &sess_cfg), None),
                        None => {
                            let s = tokio::select! {
                                res = connect_mumu_session_with_progress(&sess_cfg, |step| {
                                    let _ = tx_prog.send(format!("PROGRESS:{}", step));
                                }) => res?,
                                _ = wait_until_stopped(Arc::clone(&control)) => {
                                    return Ok("Bot stopped.".to_string());
                                }
                            };
                            let ep = CachedEmulatorEndpoint::from_session(&s, &sess_cfg).ok();
                            (s, ep)
                        }
                    };

                    if control
                        .lock()
                        .map(|g| *g == RunState::Stopped)
                        .unwrap_or(true)
                    {
                        return Ok("Bot stopped.".to_string());
                    }

                    let _ = tx_prog.send(format!(
                        "PROGRESS:Donate full loop ({}) running...",
                        mode_lbl
                    ));
                    let mut bot = Bot::new(profile, session.emulator, session.capture);
                    bot.control = Arc::clone(&control);
                    bot.telemetry = telemetry;
                    if !seed_accounts.is_empty() {
                        bot.seed_account_snapshots(seed_accounts);
                    }
                    bot.package = session.package;
                    bot.screenshot_path = session.screenshot_path;
                    bot.screen_cfg = CoCScreenConfig::default();
                    init_bot_assets(&mut bot)?;

                    let ctrl_grace = Arc::clone(&control);
                    let res = tokio::select! {
                        res = xbemod_core::vision_test::test_donate_full(&mut bot, include_request) => Some(res),
                        _ = async move {
                            wait_until_stopped(ctrl_grace).await;
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        } => {
                            tracing::warn!(
                                "Donate full loop test did not finish within 2s after Stop; task cancelled."
                            );
                            None
                        }
                    };
                    let _ = (sess_key, new_ep);
                    match res {
                        Some(Ok(summary)) => Ok(format!("VISION_DONATE:{}", summary)),
                        Some(Err(e)) => Err(e),
                        None => Ok("Bot stopped.".to_string()),
                    }
                })
            })();
            let _ = tx.send(match msg {
                Ok(s) => s,
                Err(e) => format!("Error: {}", e),
            });
        });
    }

    fn start_bot(&mut self) {
        self.auto_start_deadline = None;
        if self.running {
            return;
        }
        let profile = match self.build_runtime_profile() {
            Ok(p) => p,
            Err(e) => {
                let msg = xbemod_common::tr_fmt("status.cannot_start_bot", &[("err", &e.to_string())]);
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
                return;
            }
        };
        let sess_cfg = self.session_config_from_gui();
        let emu_lock = match xbemod_common::try_acquire_emulator_lock(
            &self.profiles_dir,
            &sess_cfg.emulator,
            &sess_cfg.instance,
        ) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                let msg = xbemod_common::tr_fmt(
                    "status.emulator_in_use_msg",
                    &[
                        ("emulator", &sess_cfg.emulator),
                        ("instance", &sess_cfg.instance),
                    ],
                );
                self.add_log("ERROR", &msg);
                self.set_config_status(msg.clone(), true);
                self.lock_alert_modal = Some(LockAlertModal {
                    title: xbemod_common::tr("status.emulator_in_use_title").to_string(),
                    message: msg,
                    show_open_emulator_btn: true,
                });
                return;
            }
            Err(e) => {
                let msg = xbemod_common::tr_fmt("status.emulator_lock_err", &[("err", &e.to_string())]);
                self.add_log("ERROR", &msg);
                self.set_config_status(msg, true);
                return;
            }
        };

        let run_key = (
            profile.name.clone(),
            sess_cfg.emulator.clone(),
            sess_cfg.instance.clone(),
        );
        let seed_accounts: Vec<xbemod_core::bot::AccountRuntimeSnapshot> =
            if self.last_telemetry_key.as_ref() == Some(&run_key) {
                self.bot_telemetry
                    .as_ref()
                    .and_then(|arc| arc.lock().ok())
                    .map(|t| {
                        t.accounts
                            .iter()
                            .cloned()
                            .map(|mut a| {
                                a.is_excluded = false;
                                a.exclude_reason = None;
                                a
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
        let mut initial_telemetry = BotTelemetry::default();
        initial_telemetry.accounts = seed_accounts.clone();
        let control = Arc::new(Mutex::new(RunState::Running));
        let telemetry = Arc::new(Mutex::new(initial_telemetry));
        self.bot_control = Some(control.clone());
        self.bot_telemetry = Some(telemetry.clone());
        self.last_telemetry_key = Some(run_key);
        self.last_attack_report = None;
        self.last_village_report = None;
        self.last_session_elapsed_secs = 0;
        self.last_active_account = None;
        self.last_run_was_single_account = false;
        self.paused = false;

        let (tx, rx) = std::sync::mpsc::channel();
        self.emu.rx = Some(rx);
        self.emu.pending = true;
        let starting_msg = xbemod_common::tr("status.starting_bot");
        self.emu.status = starting_msg.to_string();
        self.set_config_status(starting_msg, false);
        self.running = true;
        self.stopping = false;

        let tx_prog = tx.clone();
        std::thread::spawn(move || {
            let _emu_lock = emu_lock;
            let msg = (|| -> anyhow::Result<String> {
                let rt = tokio::runtime::Runtime::new()?;
                rt.block_on(async move {
                    async fn wait_until_stopped(ctrl: Arc<Mutex<RunState>>) {
                        loop {
                            let stopped = ctrl
                                .lock()
                                .map(|g| *g == RunState::Stopped)
                                .unwrap_or(true);
                            if stopped {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        }
                    }

                    let session = tokio::select! {
                        res = connect_mumu_session_with_progress(&sess_cfg, |step| {
                            let _ = tx_prog.send(format!("PROGRESS:{}", step));
                        }) => res?,
                        _ = wait_until_stopped(Arc::clone(&control)) => {
                            return Ok("Bot stopped.".to_string());
                        }
                    };

                    if control
                        .lock()
                        .map(|g| *g == RunState::Stopped)
                        .unwrap_or(true)
                    {
                        return Ok("Bot stopped.".to_string());
                    }

                    let _ = tx_prog.send("PROGRESS:Bot running.".to_string());
                    let mut bot = Bot::new(profile, session.emulator, session.capture);
                    bot.control = Arc::clone(&control);
                    bot.telemetry = telemetry;
                    if !seed_accounts.is_empty() {
                        bot.seed_account_snapshots(seed_accounts);
                    }
                    bot.package = session.package;
                    bot.screenshot_path = session.screenshot_path;
                    bot.screen_cfg = CoCScreenConfig::default();
                    init_bot_assets(&mut bot)?;

                    let ctrl_grace = Arc::clone(&control);
                    tokio::select! {
                        res = bot.run() => {
                            res?;
                        }
                        _ = async move {
                            wait_until_stopped(ctrl_grace).await;
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        } => {
                            tracing::warn!(
                                "Bot did not finish within 2s after Stop (likely waiting on ADB/emulator); task cancelled."
                            );
                        }
                    }
                    Ok("Bot stopped.".to_string())
                })
            })();
            let _ = tx.send(match msg {
                Ok(s) => s,
                Err(e) => format!("Error: {}", e),
            });
        });
    }

    fn stop_bot(&mut self) {
        if let Some(c) = &self.bot_control {
            *c.lock().unwrap() = RunState::Stopped;
        }
        self.stopping = true;
        self.paused = false;
        self.emu.status = xbemod_common::tr("status.stopping_bot").to_string();
        self.set_config_status(xbemod_common::tr("header.status_stopping"), false);
        self.add_log("INFO", "Stop requested (waiting for active step to exit)...");
    }

    fn stop_vision_test(&mut self) {
        if let Some(c) = &self.vision_control {
            *c.lock().unwrap() = RunState::Stopped;
        }
        self.add_log("INFO", "VisionTester: Stop requested...");
    }

    fn emu_detect(&mut self, paths: &MuMuPaths) {
        let Some(idx) = self.emu_index() else {
            self.emu.status = xbemod_common::tr("status.emu_invalid_idx").to_string();
            return;
        };
        match self.rt.block_on(detect_settings(paths, idx)) {
            Ok(s) => {
                self.emu.res_w = s.resolution_width;
                self.emu.res_h = s.resolution_height;
                self.emu.res_dpi = s.resolution_dpi;
                self.emu.density = s.resolution_dpi;
                self.emu.renderer = s.renderer.as_str().to_string();
                if !s.name.is_empty() {
                    self.emu.new_name = s.name.clone();
                }
                self.emu.window = if s.state == xbemod_emulator::EmulatorState::Running {
                    self.rt.block_on(get_window_rect(paths, idx)).unwrap_or(None)
                } else {
                    None
                };
                self.emu.status = xbemod_common::tr_fmt(
                    "status.emu_detected",
                    &[
                        ("idx", &idx.to_string()),
                        ("state", &format!("{:?}", s.state)),
                    ],
                );
                self.emu.detected = Some(s);
            }
            Err(e) => {
                self.emu.status = xbemod_common::tr_fmt("status.emu_detect_err", &[("err", &e.to_string())]);
            }
        }
    }

    pub(crate) fn trigger_discord_test(&mut self) {
        if self.notify_test_pending {
            return;
        }
        let cfg = self.config.notify.clone();
        let ctx = xbemod_core::notify::NotifyContext::new(
            self.config.general.profile_name.clone(),
            self.config.general.emulator.clone(),
            self.config.general.instance.clone(),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        self.notify_test_pending = true;
        self.notify_test_err = false;
        self.notify_test_status = xbemod_common::tr("settings.notify.sending_test").to_string();
        self.notify_test_rx = Some(rx);
        std::thread::Builder::new()
            .name("discord-test".to_string())
            .spawn(move || {
                let res = xbemod_core::notify::send_test_discord(&cfg, &ctx)
                    .map(|_| xbemod_common::tr("settings.notify.test_sent").to_string())
                    .map_err(|e| format!("{e}"));
                let _ = tx.send(res);
            })
            .ok();
    }

    fn poll_bg_messages(&mut self) {
        if let Some(prx) = self.prefs_rx.take() {
            match prx.try_recv() {
                Ok(Ok(msg)) => {
                    self.prefs_pending = false;
                    self.prefs_status_err = false;
                    self.prefs_status = msg.clone();
                    self.add_log("INFO", &format!("shared_prefs: {}", msg));
                }
                Ok(Err(err)) => {
                    self.prefs_pending = false;
                    self.prefs_status_err = true;
                    self.prefs_status = err.clone();
                    self.add_log("ERROR", &format!("shared_prefs: {}", err));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.prefs_rx = Some(prx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.prefs_pending = false;
                }
            }
        }

        if let Some(nrx) = self.notify_test_rx.take() {
            match nrx.try_recv() {
                Ok(Ok(msg)) => {
                    self.notify_test_pending = false;
                    self.notify_test_err = false;
                    self.notify_test_status = msg.clone();
                    self.add_log("INFO", &format!("Discord test: {}", msg));
                }
                Ok(Err(err)) => {
                    self.notify_test_pending = false;
                    self.notify_test_err = true;
                    self.notify_test_status = err.clone();
                    self.add_log("ERROR", &format!("Discord test: {}", err));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.notify_test_rx = Some(nrx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.notify_test_pending = false;
                }
            }
        }

        if let Some(vrx) = self.vision_rx.take() {
            match vrx.try_recv() {
                Ok(outcome) => {
                    self.vision_pending = false;
                    self.vision_control = None;
                    if outcome.invalidate_cache {
                        self.cached_vision_session = None;
                    } else if let Some(entry) = outcome.new_cache {
                        self.cached_vision_session = Some(entry);
                    }
                    let res = outcome.result;
                    if let Some(code) = res.scenery {
                        if !code.is_empty() && code != "DS_FALLBACK" {
                            self.vision_scenery = code;
                        }
                    }
                    if let Some((th, max_w)) = res.detected_th {
                        if self.config.general.switch_accounts.len() <= 1 {
                            self.config.upgrade.town_hall_level = th;
                            self.config.upgrade.walls.max_level = max_w;
                        }
                    }
                    if let Some(log_msg) = &res.log {
                        self.add_log(res.level, log_msg);
                    }
                    self.apply_vision_status(res.target, res.status);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.vision_rx = Some(vrx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.vision_pending = false;
                    self.vision_control = None;
                }
            }
        }

        let Some(rx) = self.emu.rx.take() else {
            return;
        };
        let mut keep = true;
        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    if let Some(step) = msg.strip_prefix("PROGRESS:") {
                        self.emu.status = step.to_string();
                        if self.running {
                            if step == "Bot running." {
                                let running_lbl = xbemod_common::tr("header.status_running");
                                self.emu.status = running_lbl.to_string();
                                self.set_config_status(running_lbl, false);
                                self.sync_emulator_visibility();
                            } else {
                                self.set_config_status(step, false);
                            }
                        }
                    } else if let Some(summary) = msg.strip_prefix("VISION_UPGRADE:") {
                        if let Some(arc) = &self.bot_telemetry {
                            if let Ok(t) = arc.lock() {
                                if t.village_report.is_some() {
                                    self.last_village_report = t.village_report.clone();
                                }
                            }
                        }
                        self.running = false;
                        self.stopping = false;
                        self.paused = false;
                        self.bot_control = None;
                        self.bot_telemetry = None;
                        self.preview_seq = 0;
                        self.vision_upgrade_status = summary.to_string();
                        self.add_log("INFO", &format!("VisionTester: {}", summary));
                        self.set_config_status(summary.to_string(), false);
                        self.emu.status = summary.to_string();
                        self.emu.pending = false;
                        keep = false;
                        break;
                    } else if let Some(summary) = msg.strip_prefix("VISION_DONATE:") {
                        self.running = false;
                        self.stopping = false;
                        self.paused = false;
                        self.bot_control = None;
                        self.bot_telemetry = None;
                        self.preview_seq = 0;
                        self.vision_donate_status = summary.to_string();
                        self.add_log("INFO", &format!("VisionTester: {}", summary));
                        self.set_config_status(summary.to_string(), false);
                        self.emu.status = summary.to_string();
                        self.emu.pending = false;
                        keep = false;
                        break;
                    } else {
                        if msg == "Bot stopped." || msg.starts_with("Error") {
                            if self.vision_upgrade_status.starts_with("Running Auto-Upgrade") {
                                self.vision_upgrade_status = msg.clone();
                            }
                            if self.vision_donate_status.starts_with("Running Donate") {
                                self.vision_donate_status = msg.clone();
                            }
                        }
                        if msg == "Bot stopped." || msg.starts_with("Error") {
                            if let Some(arc) = &self.bot_telemetry {
                                if let Ok(t) = arc.lock() {
                                    if let Some(slot) = t.active_account {
                                        self.last_active_account = Some(slot);
                                        self.last_run_was_single_account = false;
                                    } else if self.config.general.switch_accounts.is_empty() {
                                        if let Some(slot) = self.config.general.start_account {
                                            self.last_active_account = Some(slot);
                                            self.last_run_was_single_account = false;
                                        } else if self.last_active_account.is_none() {
                                            self.last_run_was_single_account = true;
                                        }
                                    }
                                    if t.attack_report.total_attacks > 0 {
                                        self.last_attack_report = Some(t.attack_report.clone());
                                        self.last_session_elapsed_secs = t.session_elapsed_secs;
                                    }
                                    if t.village_report.is_some() {
                                        self.last_village_report = t.village_report.clone();
                                    }
                                }
                            }
                            self.sync_start_account_from_last_active();
                            self.running = false;
                            self.stopping = false;
                            self.paused = false;
                            self.bot_control = None;
                            self.preview_seq = 0;
                        }
                        let display_msg = if msg == "Bot stopped." {
                            xbemod_common::tr("status.bot_stopped").to_string()
                        } else {
                            msg.clone()
                        };
                        if msg.starts_with("Error") {
                            self.add_log("ERROR", &msg);
                            self.set_config_status(msg.clone(), true);
                        } else {
                            self.add_log("INFO", &msg);
                            if msg == "Bot stopped." {
                                self.set_config_status(display_msg.clone(), false);
                            }
                        }
                        self.emu.status = display_msg;
                        self.emu.pending = false;
                        keep = false;
                        break;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    self.stopping = false;
                    self.paused = false;
                    if let Some(arc) = &self.bot_telemetry {
                        if let Ok(t) = arc.lock() {
                            if let Some(slot) = t.active_account {
                                self.last_active_account = Some(slot);
                                self.last_run_was_single_account = false;
                            } else if self.config.general.switch_accounts.is_empty() {
                                if let Some(slot) = self.config.general.start_account {
                                    self.last_active_account = Some(slot);
                                    self.last_run_was_single_account = false;
                                } else if self.last_active_account.is_none() {
                                    self.last_run_was_single_account = true;
                                }
                            }
                            if t.attack_report.total_attacks > 0 {
                                self.last_attack_report = Some(t.attack_report.clone());
                                self.last_session_elapsed_secs = t.session_elapsed_secs;
                            }
                            if t.village_report.is_some() {
                                self.last_village_report = t.village_report.clone();
                            }
                        }
                    }
                    self.sync_start_account_from_last_active();
                    self.bot_control = None;
                    self.preview_seq = 0;
                    self.emu.status = xbemod_common::tr("status.bg_ended").to_string();
                    self.emu.pending = false;
                    keep = false;
                    break;
                }
            }
        }
        if keep {
            self.emu.rx = Some(rx);
        }
    }

    pub(crate) fn emulator_tab(&mut self, ui: &mut egui::Ui) {
        let Some(paths) = self.emu_paths() else {
            ui.label(
                RichText::new(xbemod_common::tr("emulator.no_paths")).color(WARNING),
            );
            return;
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(xbemod_common::tr("emulator.instance")).color(TEXT_SECONDARY),
            );
            let resp = ui.add_enabled(
                !self.running,
                egui::TextEdit::singleline(&mut self.emu.instance).desired_width(70.0),
            );
            if resp.changed() {
                self.sync_instance_to_config();
            }
            if ui
                .button(format!(
                    "{}  {}",
                    icons::ARROWS_CLOCKWISE,
                    xbemod_common::tr("emulator.detect_refresh")
                ))
                .clicked()
            {
                self.emu_detect(&paths);
            }
        });

        if let Some(s) = &self.emu.detected {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(BG_INPUT)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(8.0))
                .inner_margin(Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    egui::Grid::new("emu_detected_grid")
                        .num_columns(2)
                        .spacing([18.0, 5.0])
                        .show(ui, |ui| {
                            widgets::kv_row(
                                ui,
                                xbemod_common::tr("emulator.row_name"),
                                if s.name.is_empty() {
                                    xbemod_common::tr("emulator.unknown")
                                } else {
                                    &s.name
                                },
                            );
                            ui.label(
                                RichText::new(xbemod_common::tr("emulator.row_state"))
                                    .color(TEXT_MUTED),
                            );
                            let st_color = match s.state {
                                xbemod_emulator::EmulatorState::Running => SUCCESS,
                                xbemod_emulator::EmulatorState::Stopped => TEXT_MUTED,
                                _ => WARNING,
                            };
                            widgets::status_badge(ui, &format!("{:?}", s.state), st_color);
                            ui.end_row();
                            widgets::kv_row(ui, xbemod_common::tr("emulator.row_version"), &s.version);
                            widgets::kv_row(
                                ui,
                                xbemod_common::tr("emulator.row_renderer"),
                                &format!("{:?} ({})", s.renderer, s.renderer.as_str()),
                            );
                            widgets::kv_row(
                                ui,
                                xbemod_common::tr("emulator.row_resolution"),
                                &xbemod_common::tr_fmt(
                                    "emulator.res_fmt",
                                    &[
                                        ("w", &s.resolution_width.to_string()),
                                        ("h", &s.resolution_height.to_string()),
                                        ("dpi", &s.resolution_dpi.to_string()),
                                        ("mode", &s.resolution_mode.to_string()),
                                    ],
                                ),
                            );
                            let win_text = match self.emu.window {
                                Some((x, y, w, h)) => xbemod_common::tr_fmt(
                                    "emulator.win_fmt",
                                    &[
                                        ("x", &x.to_string()),
                                        ("y", &y.to_string()),
                                        ("w", &w.to_string()),
                                        ("h", &h.to_string()),
                                    ],
                                ),
                                None => xbemod_common::tr("emulator.not_available").to_string(),
                            };
                            widgets::kv_row(ui, xbemod_common::tr("emulator.row_window"), &win_text);
                            let shared_text = s
                                .shared_folder
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| xbemod_common::tr("emulator.none_angle").into());
                            widgets::kv_row(
                                ui,
                                xbemod_common::tr("emulator.row_shared_folder"),
                                &shared_text,
                            );
                            widgets::kv_row(
                                ui,
                                xbemod_common::tr("emulator.row_adb_serial"),
                                if s.adb_serial.is_empty() {
                                    xbemod_common::tr("emulator.not_running")
                                } else {
                                    &s.adb_serial
                                },
                            );
                        });
                });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);

        ui.add_enabled_ui(!self.running, |ui| {
        egui::Grid::new("emu_controls_grid")
            .num_columns(2)
            .spacing([16.0, 10.0])
            .show(ui, |ui| {
                ui.label(
                    RichText::new(xbemod_common::tr("emulator.lbl_resolution"))
                        .color(TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.emu.res_w).prefix("W: "));
                    ui.add(egui::DragValue::new(&mut self.emu.res_h).prefix("H: "));
                    ui.add(egui::DragValue::new(&mut self.emu.res_dpi).prefix("DPI: "));
                    if ui
                        .button(format!("{}  {}", icons::CHECK, xbemod_common::tr("emulator.apply")))
                        .clicked()
                    {
                        if let Some(idx) = self.emu_index() {
                            let (w, h, d) = (self.emu.res_w, self.emu.res_h, self.emu.res_dpi);
                            self.emu.status =
                                match self.rt.block_on(set_resolution(&paths, idx, w, h, d)) {
                                    Ok(()) => xbemod_common::tr_fmt(
                                        "emulator.status_res_set",
                                        &[
                                            ("w", &w.to_string()),
                                            ("h", &h.to_string()),
                                            ("dpi", &d.to_string()),
                                        ],
                                    ),
                                    Err(e) => xbemod_common::tr_fmt(
                                        "emulator.status_err",
                                        &[("err", &e.to_string())],
                                    ),
                                };
                        }
                    }
                });
                ui.end_row();

                ui.label(
                    RichText::new(xbemod_common::tr("emulator.lbl_renderer"))
                        .color(TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    egui::ComboBox::new("emu_renderer", "")
                        .selected_text(&self.emu.renderer)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.emu.renderer,
                                "vk".to_string(),
                                "Vulkan (vk)",
                            );
                            ui.selectable_value(
                                &mut self.emu.renderer,
                                "dx".to_string(),
                                "DirectX (dx)",
                            );
                        });
                    if ui
                        .button(format!("{}  {}", icons::CHECK, xbemod_common::tr("emulator.apply")))
                        .clicked()
                    {
                        if let Some(idx) = self.emu_index() {
                            let mode = if self.emu.renderer == "dx" {
                                RendererMode::Dx
                            } else {
                                RendererMode::Vk
                            };
                            self.emu.status = match self.rt.block_on(set_renderer(&paths, idx, mode))
                            {
                                Ok(()) => xbemod_common::tr_fmt(
                                    "emulator.status_renderer_set",
                                    &[("mode", mode.as_str())],
                                ),
                                Err(e) => xbemod_common::tr_fmt(
                                    "emulator.status_err",
                                    &[("err", &e.to_string())],
                                ),
                            };
                        }
                    }
                });
                ui.end_row();

                ui.label(
                    RichText::new(xbemod_common::tr("emulator.lbl_density")).color(TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.emu.density).prefix("DPI: "));
                    if ui
                        .button(format!("{}  {}", icons::CHECK, xbemod_common::tr("emulator.apply")))
                        .clicked()
                    {
                        if let Some(idx) = self.emu_index() {
                            let d = self.emu.density;
                            self.emu.status = match self
                                .rt
                                .block_on(xbemod_emulator::set_density(&paths, idx, d))
                            {
                                Ok(()) => xbemod_common::tr_fmt(
                                    "emulator.status_density_set",
                                    &[("dpi", &d.to_string())],
                                ),
                                Err(e) => xbemod_common::tr_fmt(
                                    "emulator.status_err",
                                    &[("err", &e.to_string())],
                                ),
                            };
                        }
                    }
                });
                ui.end_row();

                ui.label(
                    RichText::new(xbemod_common::tr("emulator.lbl_instance_name"))
                        .color(TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.emu.new_name)
                            .desired_width(180.0)
                            .hint_text(xbemod_common::tr("emulator.new_name_hint")),
                    );
                    if ui.button(xbemod_common::tr("emulator.rename")).clicked() {
                        if let Some(idx) = self.emu_index() {
                            let name = self.emu.new_name.clone();
                            self.emu.status = match self
                                .rt
                                .block_on(xbemod_emulator::rename_instance(&paths, idx, &name))
                            {
                                Ok(()) => xbemod_common::tr_fmt(
                                    "emulator.status_renamed",
                                    &[("name", &name)],
                                ),
                                Err(e) => xbemod_common::tr_fmt(
                                    "emulator.status_err",
                                    &[("err", &e.to_string())],
                                ),
                            };
                        }
                    }
                });
                ui.end_row();

                ui.label(
                    RichText::new(xbemod_common::tr("emulator.lbl_window_rect"))
                        .color(TEXT_SECONDARY),
                );
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.emu.win_x).prefix("X: "));
                    ui.add(egui::DragValue::new(&mut self.emu.win_y).prefix("Y: "));
                    ui.add(egui::DragValue::new(&mut self.emu.win_w).prefix("W: "));
                    ui.add(egui::DragValue::new(&mut self.emu.win_h).prefix("H: "));
                    if ui
                        .button(format!("{}  {}", icons::CHECK, xbemod_common::tr("emulator.apply")))
                        .clicked()
                    {
                        if let Some(idx) = self.emu_index() {
                            let (x, y, w, h) = (
                                self.emu.win_x,
                                self.emu.win_y,
                                self.emu.win_w,
                                self.emu.win_h,
                            );
                            self.emu.status =
                                match self.rt.block_on(set_window(&paths, idx, x, y, w, h)) {
                                    Ok(()) => xbemod_common::tr_fmt(
                                        "emulator.status_window_set",
                                        &[
                                            ("x", &x.to_string()),
                                            ("y", &y.to_string()),
                                            ("w", &w.to_string()),
                                            ("h", &h.to_string()),
                                        ],
                                    ),
                                    Err(e) => xbemod_common::tr_fmt(
                                        "emulator.status_err",
                                        &[("err", &e.to_string())],
                                    ),
                                };
                        }
                    }
                });
                ui.end_row();
            });
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.running, |ui| {
            if widgets::cta_button(ui, icons::PLAY, xbemod_common::tr("emulator.btn_launch"), SUCCESS_SOLID).clicked() {
                if let Some(idx) = self.emu_index() {
                    let auto = self.config.general.auto_launch;
                    let paths2 = paths.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let rt = match tokio::runtime::Runtime::new() {
                            Ok(rt) => rt,
                            Err(e) => {
                                let _ = tx.send(xbemod_common::tr_fmt(
                                    "emulator.status_runtime_err",
                                    &[("err", &e.to_string())],
                                ));
                                return;
                            }
                        };
                        let msg = match rt.block_on(launch_mumu(&paths2, idx, auto)) {
                            Ok(info) => xbemod_common::tr_fmt(
                                "emulator.status_launched",
                                &[
                                    ("idx", &info.index.to_string()),
                                    ("serial", &info.serial),
                                ],
                            ),
                            Err(e) => xbemod_common::tr_fmt(
                                "emulator.status_err",
                                &[("err", &e.to_string())],
                            ),
                        };
                        let _ = tx.send(msg);
                    });
                    self.emu.rx = Some(rx);
                    self.emu.pending = true;
                    self.emu.status = xbemod_common::tr("emulator.status_launching").to_string();
                }
            }
            if widgets::cta_button(ui, icons::STOP, xbemod_common::tr("emulator.btn_stop"), DANGER_SOLID).clicked() {
                if let Some(idx) = self.emu_index() {
                    self.emu.status = match self.rt.block_on(stop_instance(&paths, idx)) {
                        Ok(()) => {
                            self.emu_hidden = false;
                            xbemod_common::tr_fmt(
                                "emulator.status_stopped",
                                &[("idx", &idx.to_string())],
                            )
                        }
                        Err(e) => xbemod_common::tr_fmt(
                            "emulator.status_err",
                            &[("err", &e.to_string())],
                        ),
                    };
                }
            }
            });
            if ui
                .button(format!(
                    "{}  {}",
                    icons::MONITOR,
                    xbemod_common::tr("emulator.btn_read_window")
                ))
                .clicked()
            {
                if let Some(idx) = self.emu_index() {
                    self.emu.window = self
                        .rt
                        .block_on(get_window_rect(&paths, idx))
                        .unwrap_or(None);
                    self.sync_emulator_visibility();
                }
            }
            if ui
                .button(format!(
                    "{}  {}",
                    icons::EYE_SLASH,
                    xbemod_common::tr("emulator.btn_hide_window")
                ))
                .clicked()
            {
                if let Some(idx) = self.emu_index() {
                    self.emu.status = match self
                        .rt
                        .block_on(xbemod_emulator::hide_window(&paths, idx))
                    {
                        Ok(()) => {
                            self.emu_hidden = true;
                            xbemod_common::tr_fmt(
                                "emulator.status_hidden",
                                &[("idx", &idx.to_string())],
                            )
                        }
                        Err(e) => xbemod_common::tr_fmt(
                            "emulator.status_err",
                            &[("err", &e.to_string())],
                        ),
                    };
                }
            }
            if ui
                .button(format!(
                    "{}  {}",
                    icons::EYE,
                    xbemod_common::tr("emulator.btn_show_window")
                ))
                .clicked()
            {
                if let Some(idx) = self.emu_index() {
                    self.emu.status = match self
                        .rt
                        .block_on(xbemod_emulator::show_window(&paths, idx))
                    {
                        Ok(()) => {
                            self.emu_hidden = false;
                            xbemod_common::tr_fmt(
                                "emulator.status_shown",
                                &[("idx", &idx.to_string())],
                            )
                        }
                        Err(e) => xbemod_common::tr_fmt(
                            "emulator.status_err",
                            &[("err", &e.to_string())],
                        ),
                    };
                }
            }
        });

        if !self.emu.status.is_empty() {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(BG_INPUT)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(6.0))
                .inner_margin(Margin::symmetric(10.0, 6.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(&self.emu.status).monospace().color(TEXT_SECONDARY));
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_common::InputMode;

    fn make_test_app(profiles_dir: PathBuf, profile: Option<Profile>) -> ConfigApp {
        let config = profile
            .as_ref()
            .map(|p| p.config.clone())
            .unwrap_or_default();
        xbemod_common::set_current_language(config.general.language);
        let mut emu = EmulatorTabState::default();
        if let Some(p) = &profile {
            emu.instance = p.config.general.instance.clone();
        }
        ConfigApp {
            profile,
            config,
            active_tab: NAV_DASHBOARD,
            running: false,
            stopping: false,
            paused: false,
            emu_hidden: false,
            log_buffer: global_log_buffer(),
            show_window: true,
            tray: None,
            emu,
            bot_control: None,
            sidebar_collapsed: false,
            log_collapsed: false,
            log_filter: String::new(),
            log_show_info: true,
            log_show_warn: true,
            log_show_error: true,
            log_show_debug: false,
            log_wrap: true,
            log_auto_scroll: true,
            log_font_size: 12.0,
            last_log_seq: 0,
            last_log_max_offset: 0.0,
            hovered_log_row: None,
            vision_status: String::new(),
            vision_village_dry_run: true,
            vision_switch_account_slot: 1,
            vision_gembox_margin_x: xbemod_core::village::gembox::DEFAULT_GEMBOX_MARGIN_X,
            vision_gembox_margin_y: xbemod_core::village::gembox::DEFAULT_GEMBOX_MARGIN_Y,
            vision_obs_normal: true,
            vision_obs_event: false,
            vision_obs_stone: false,
            vision_obs_min_conf: xbemod_core::village::obstacles::OBSTACLE_MIN_CONF,
            vision_builderbase_status: String::new(),
            vision_builderbase_collect_tap: false,
            vision_builderbase_obstacles_stone: false,
            vision_builderbase_upgrade_dry_run: true,
            vision_capital_status: String::new(),
            vision_clan_games_status: String::new(),
            vision_cg_probe_start: false,
            vision_cg_auto_trash: false,
            vision_cg_tap_new_challenge: false,
            vision_capital_pan_before_scan: true,
            vision_capital_raid_dry_run: true,
            vision_screen_status: String::new(),
            vision_lab: crate::vision_lab_ui::VisionLabState::default(),
            vision_attack_status: String::new(),
            vision_upgrade_status: String::new(),
            vision_upgrade_dry_run: false,
            vision_donate_include_request: false,
            vision_donate_status: String::new(),
            vision_scenery: String::new(),
            vision_all_sceneries: true,
            vision_category: 0,
            vision_pending: false,
            vision_control: None,
            vision_rx: None,
            cached_vision_session: None,
            profiles_dir,
            new_profile_name: String::new(),
            config_status: String::new(),
            config_status_err: false,
            adb_shell_status: String::new(),
            prefs_dir_input: String::new(),
            prefs_relaunch: true,
            prefs_pending: false,
            prefs_status: String::new(),
            prefs_status_err: false,
            prefs_rx: None,
            notify_test_pending: false,
            notify_test_status: String::new(),
            notify_test_err: false,
            notify_test_rx: None,
            last_window_state: None,
            last_window_save: None,
            window_state_dirty: false,
            list_drafts: HashMap::new(),
            bot_telemetry: None,
            last_telemetry_key: None,
            preview_texture: None,
            preview_seq: 0,
            idle_preview_rgba: None,
            idle_adb_serial: String::new(),
            preview_dirty: false,
            last_attack_report: None,
            last_accounts_snapshot: Vec::new(),
            last_village_report: None,
            last_session_elapsed_secs: 0,
            last_active_account: None,
            last_run_was_single_account: false,
            attack_report_filter_account: None,
            profile_lock: None,
            lock_alert_modal: None,
            cg_challenge_search: String::new(),
            last_window_title: String::new(),
            update_checker: crate::update_check::UpdateCheckerState::new(),
            auto_start_deadline: None,
            rt: tokio::runtime::Runtime::new().unwrap(),
        }
    }

    #[test]
    fn format_window_title_formats_profile_emulator_instance() {
        assert_eq!(
            format_window_title("Akun1", "MuMu", "2"),
            concat!("Akun1 - MuMu - 2 | xbeMod v", env!("CARGO_PKG_VERSION"), " - CoC")
        );
        assert_eq!(
            format_window_title("", "BlueStacks5", ""),
            concat!("xbemod - BlueStacks5 - 0 | xbeMod v", env!("CARGO_PKG_VERSION"), " - CoC")
        );
    }

    #[test]
    fn runtime_profile_and_save_persist_gui_edits() {
        let dir = std::env::temp_dir().join(format!("xbemod_gui_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profile = Profile::load(dir.join("TestVillage")).unwrap();
        let mut app = make_test_app(dir.clone(), Some(profile));

        app.emu.instance = "999".to_string();
        app.config.general.input_mode = InputMode::LegacyAdb;
        app.config.general.background_mode = "Adb".to_string();
        app.config.attack.strategy = "CSV".to_string();
        app.config.search.filters.min_gold = 250_000;
        app.config.upgrade.stay_at_th_level = 14;
        app.config.general.set_account_name(5, "Donator");
        app.config.upgrade.ignored_upgrades.push("Mortar".to_string());
        app.config.donate.request_troops.push("Yeti".to_string());

        // Runtime profile & session config must reflect unsaved GUI edits immediately.
        let rt_profile = app.build_runtime_profile().unwrap();
        assert_eq!(rt_profile.config.general.instance, "999");
        assert_eq!(rt_profile.config.general.input_mode, InputMode::LegacyAdb);
        assert_eq!(rt_profile.config.attack.strategy, "CSV");
        assert_eq!(rt_profile.config.search.filters.min_gold, 250_000);

        let sess = app.session_config_from_gui();
        assert_eq!(sess.instance, "999");
        assert!(!sess.use_shared_folder_capture);
        assert!(sess.skip_disk_screenshot);

        // Save must persist to disk and reload identically.
        app.save_current_profile().unwrap();
        let reloaded = Profile::load(dir.join("TestVillage")).unwrap();
        assert_eq!(reloaded.config.general.instance, "999");
        assert_eq!(reloaded.config.general.input_mode, InputMode::LegacyAdb);
        assert_eq!(reloaded.config.attack.strategy, "CSV");
        assert_eq!(reloaded.config.search.filters.min_gold, 250_000);
        assert_eq!(reloaded.config.general.account_name(5), Some("Donator"));
        assert_eq!(reloaded.config.upgrade.stay_at_th_level, 14);
        assert!(reloaded.config.upgrade.ignored_upgrades.iter().any(|x| x == "Mortar"));
        assert!(reloaded
            .config
            .donate
            .request_troops
            .iter()
            .any(|x| x == "Yeti"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_profile_writes_config_toml() {
        let dir =
            std::env::temp_dir().join(format!("xbemod_gui_create_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut app = make_test_app(dir.clone(), None);

        app.create_profile("VillageTwo").unwrap();
        assert_eq!(app.config.general.profile_name, "VillageTwo");
        assert!(dir.join("VillageTwo").join("config.toml").exists());
        assert_eq!(app.profile_names(), vec!["VillageTwo".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

const SAWERIA_URL: &str = "https://saweria.co/xbebenk";
const PAYPAL_URL: &str = "https://www.paypal.com/ncp/payment/Z774L28DTKM5E";
const GITHUB_REPO_URL: &str = "https://github.com/xbebenk/xbemod-rust";
const GITHUB_ISSUES_URL: &str = "https://github.com/xbebenk/xbemod-rust/issues";

impl ConfigApp {
    fn about_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            widgets::responsive_columns_2_or_1(
                ui,
                self,
                366.0,
                |s, ui| {
                    let studio_sub = xbemod_common::tr_fmt(
                        "about.studio_sub",
                        &[("version", env!("CARGO_PKG_VERSION"))],
                    );
                    s.card_with_icon(
                        ui,
                        icons::ROBOT,
                        xbemod_common::tr("about.studio_title"),
                        Some(studio_sub.as_str()),
                        |s, ui| {
                            ui.label(
                                RichText::new(xbemod_common::tr("about.studio_desc"))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            {
                                use crate::update_check::UpdateCheckStatus;
                                let mut check_clicked = false;
                                let mut open_url: Option<String> = None;
                                let mut notes: Option<String> = None;
                                let is_checking = matches!(
                                    s.update_checker.status,
                                    UpdateCheckStatus::Checking
                                );
                                ui.horizontal_wrapped(|ui| {
                                    match &s.update_checker.status {
                                        UpdateCheckStatus::Idle => {}
                                        UpdateCheckStatus::Checking => {
                                            ui.spinner();
                                            ui.label(
                                                RichText::new(xbemod_common::tr("about.update_checking"))
                                                    .color(TEXT_SECONDARY),
                                            );
                                        }
                                        UpdateCheckStatus::UpToDate(tag) => {
                                            let txt = xbemod_common::tr_fmt(
                                                "about.update_up_to_date",
                                                &[("version", tag)],
                                            );
                                            widgets::status_badge(ui, &txt, SUCCESS);
                                        }
                                        UpdateCheckStatus::Available(info) => {
                                            let txt = xbemod_common::tr_fmt(
                                                "about.update_available",
                                                &[("version", &info.tag_name)],
                                            );
                                            widgets::status_badge(ui, &txt, ACCENT_HOVER);
                                            if ui
                                                .button(format!(
                                                    "{}  {}",
                                                    icons::GLOBE,
                                                    xbemod_common::tr("about.update_open_btn")
                                                ))
                                                .clicked()
                                            {
                                                open_url = Some(info.html_url.clone());
                                            }
                                            if !info.body.is_empty() {
                                                notes = Some(info.body.clone());
                                            }
                                        }
                                        UpdateCheckStatus::Error(err) => {
                                            ui.label(
                                                RichText::new(xbemod_common::tr("about.update_error"))
                                                    .small()
                                                    .color(TEXT_MUTED),
                                            )
                                            .on_hover_text(err);
                                        }
                                    }
                                    if ui
                                        .add_enabled(
                                            !is_checking,
                                            egui::Button::new(format!(
                                                "{}  {}",
                                                icons::ARROWS_CLOCKWISE,
                                                xbemod_common::tr("about.update_check_btn")
                                            )),
                                        )
                                        .clicked()
                                    {
                                        check_clicked = true;
                                    }
                                });
                                if let Some(body) = notes {
                                    ui.add_space(4.0);
                                    egui::CollapsingHeader::new(
                                        RichText::new(xbemod_common::tr("about.update_notes"))
                                            .small()
                                            .color(TEXT_SECONDARY),
                                    )
                                    .id_source("about_release_notes")
                                    .default_open(false)
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(body).small().color(TEXT_SECONDARY));
                                    });
                                }
                                if let Some(url) = open_url {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                                }
                                if check_clicked {
                                    s.update_checker.start_check(ui.ctx());
                                }
                            }
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(xbemod_common::tr("about.what_works"))
                                    .size(12.5)
                                    .strong()
                                    .color(SUCCESS),
                            );
                            ui.add_space(4.0);
                            for (title, desc) in [
                                (xbemod_common::tr("about.feat1_title"), xbemod_common::tr("about.feat1_desc")),
                                (xbemod_common::tr("about.feat2_title"), xbemod_common::tr("about.feat2_desc")),
                                (xbemod_common::tr("about.feat3_title"), xbemod_common::tr("about.feat3_desc")),
                                (xbemod_common::tr("about.feat4_title"), xbemod_common::tr("about.feat4_desc")),
                                (xbemod_common::tr("about.feat5_title"), xbemod_common::tr("about.feat5_desc")),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(icons::CHECK_CIRCLE).size(13.0).color(SUCCESS));
                                    ui.label(RichText::new(title).strong().color(TEXT_PRIMARY));
                                    ui.label(RichText::new(format!("— {}", desc)).color(TEXT_SECONDARY));
                                });
                                ui.add_space(3.0);
                            }
                        },
                    );

                    s.card_with_icon(
                        ui,
                        icons::ROCKET_LAUNCH,
                        xbemod_common::tr("about.roadmap_title"),
                        Some(xbemod_common::tr("about.roadmap_sub")),
                        |_s, ui| {
                            for item in [
                                xbemod_common::tr("about.road1"),
                                xbemod_common::tr("about.road2"),
                                xbemod_common::tr("about.road3"),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("•").size(13.0).strong().color(ACCENT_HOVER));
                                    ui.label(RichText::new(item).color(TEXT_SECONDARY));
                                });
                                ui.add_space(3.0);
                            }
                        },
                    );
                },
                |s, ui| {
                    s.card_with_icon(
                        ui,
                        icons::HEART,
                        xbemod_common::tr("about.support_title"),
                        Some(xbemod_common::tr("about.support_sub")),
                        |_s, ui| {
                            ui.label(
                                RichText::new(xbemod_common::tr("about.support_desc"))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                let pay_btn = egui::Button::new(
                                    RichText::new(format!("{}  {}", icons::GLOBE, xbemod_common::tr("about.paypal_btn")))
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(ACCENT)
                                .rounding(Rounding::same(8.0))
                                .min_size(egui::vec2(0.0, 34.0));
                                if ui.add(pay_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(PAYPAL_URL));
                                }
                                if ui.button(format!("{} {}", icons::COPY, xbemod_common::tr("common.copy"))).clicked() {
                                    ui.ctx().copy_text(PAYPAL_URL.to_string());
                                }
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let saw_btn = egui::Button::new(
                                    RichText::new(format!("{}  {}", icons::COFFEE, xbemod_common::tr("about.saweria_btn")))
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(SUCCESS_SOLID)
                                .rounding(Rounding::same(8.0))
                                .min_size(egui::vec2(0.0, 34.0));
                                if ui.add(saw_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(SAWERIA_URL));
                                }
                                if ui.button(format!("{} {}", icons::COPY, xbemod_common::tr("common.copy"))).clicked() {
                                    ui.ctx().copy_text(SAWERIA_URL.to_string());
                                }
                            });
                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(format!("{}  {}", icons::GLOBE, xbemod_common::tr("about.github_repo"))).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(GITHUB_REPO_URL));
                                }
                                if ui.button(format!("{}  {}", icons::WARNING, xbemod_common::tr("about.report_issue"))).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(GITHUB_ISSUES_URL));
                                }
                            });
                        },
                    );

                    s.card_with_icon(
                        ui,
                        icons::WARNING,
                        xbemod_common::tr("about.issues_title"),
                        Some(xbemod_common::tr("about.issues_sub")),
                        |_s, ui| {
                            for (issue, fix) in [
                                (xbemod_common::tr("about.issue1_title"), xbemod_common::tr("about.issue1_desc")),
                                (xbemod_common::tr("about.issue2_title"), xbemod_common::tr("about.issue2_desc")),
                                (xbemod_common::tr("about.issue3_title"), xbemod_common::tr("about.issue3_desc")),
                                (xbemod_common::tr("about.issue4_title"), xbemod_common::tr("about.issue4_desc")),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(issue).strong().color(WARNING));
                                    ui.label(RichText::new(format!("— {}", fix)).color(TEXT_SECONDARY));
                                });
                                ui.add_space(4.0);
                            }
                        },
                    );
                },
            );
        });
    }
}
