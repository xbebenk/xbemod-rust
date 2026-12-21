//! xbeMod - CoC main binary.
//!
//! Usage:
//!   xbemod list-instances
//!   xbemod doctor
//!   xbemod --profile MyVillage run
//!   xbemod --profile MyVillage gui
//!   xbemod --list-profiles

use anyhow::{anyhow, Result};
use num_format::{Locale, ToFormattedString};
use clap::{Args, Parser, Subcommand};
use std::future::Future;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing_appender::rolling;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};
use xbemod_common::{list_profiles, Profile};
use xbemod_core::village::collect_resources;
use xbemod_core::village::objects::{
    audit_scenery_templates, check_scenery_calibration, find_stone_with_scope,
    find_tree,
};
use xbemod_core::village::report::{run_village_report, VillageConfig};
use xbemod_core::village::scenery::{format_scenery_tag, ScanScope, VILLAGE_REF_SIZE};
use xbemod_core::village::size::get_village_size_with_scope;
use xbemod_core::village::view::converge_view;
use xbemod_core::{CoCScreenConfig, RunState};
use xbemod_emulator::{
    check_shared_folder, connect_mumu_session, detect_bluestacks_paths, detect_mumu_paths,
    detect_settings, get_window_rect, is_bluestacks_emulator, list_bluestacks_instances,
    list_mumu_instances, rename_instance, resolve_bluestacks_shared_folder,
    resolve_shared_folder, set_density, set_font_scale, set_renderer, set_resolution,
    set_window, stop_instance, EmulatorSessionConfig, EmulatorState, RendererMode,
};

use xbemod_vision::{SymbolOcr, Template, TemplateMatcher};
mod commands;
mod setup;

#[derive(Parser)]
#[command(name = "xbemod", about = "xbeMod Clash of Clans Bot", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Profile name to use.
    #[arg(long, short = 'p', default_value = "xbemod")]
    profile: String,

    /// Base path to Profiles directory.
    #[arg(long, default_value = "Profiles")]
    profiles_dir: PathBuf,

    /// Override emulator instance index (e.g. 0,1,3).
    #[arg(long)]
    instance: Option<String>,
}

#[derive(Args)]
struct ConvergeArgs {
    /// Max iterations.
    #[arg(long, default_value_t = 6)]
    max_iters: usize,
    /// Centering tolerance in pixels.
    #[arg(long, default_value_t = 25)]
    tol: i32,
    /// Minimum acceptable zoom (below this = undershoot, rejected).
    #[arg(long, default_value_t = 0.9)]
    zmin: f32,
    /// Maximum acceptable zoom (above this = keep zooming out).
    #[arg(long, default_value_t = 1.2)]
    zmax: f32,
    /// Only compute and log, do not swipe/pinch.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the bot (headless by default unless --gui).
    Run {
        /// Open the GUI config window.
        #[arg(long)]
        gui: bool,
    },
    /// Open the GUI config window only.
    Gui,
    /// List available profiles.
    ListProfiles,
    /// List detected MuMu emulator instances.
    ListInstances,
    /// Detect and print all emulator settings for the configured instance.
    EmulatorInfo,
    /// Set the emulator resolution (width height dpi).
    SetResolution { width: u32, height: u32, dpi: u32 },
    /// Set the graphics renderer (vk or dx).
    SetRenderer { mode: String },
    /// Set the display density (dpi); also drives font scaling in MuMu 12.
    SetDensity { dpi: u32 },
    /// Set font scaling (dpi) â€” MuMu 12 ties font scale to density.
    SetFontScale { dpi: u32 },
    /// Rename the configured emulator instance.
    Rename { name: String },
    /// Position and resize the emulator window (x y width height).
    SetWindow { x: i32, y: i32, width: u32, height: u32 },
    /// Stop (shutdown) the configured emulator instance.
    Stop,
    /// Capture the main screen and print a village report (loot + builders).
    VillageReport {
        /// Override OCR invert (true = dark text on light).
        #[arg(long)]
        ocr_invert: Option<bool>,
        /// Override OCR min confidence.
        #[arg(long)]
        ocr_min: Option<f32>,
        /// Read only one field: gold, elixir, dark, gems, builders, all.
        #[arg(long)]
        only: Option<String>,
        /// Save per-region crop images for coordinate debugging.
        #[arg(long)]
        ocr_debug: bool,
    },
    /// Diagnose emulator install, adb, and shared folder.
    Doctor,
    /// Zoom out + center the village view until size is measured and stone is centered.
    Zoomout {
        #[command(flatten)]
        args: ConvergeArgs,
    },
    /// Center the village base (zoom to measurable, then center stone).
    #[command(name = "centerbase")]
    CenterBase {
        #[command(flatten)]
        args: ConvergeArgs,
    },
    /// Capture the main screen and measure the village size (zoom + scenery).
    #[command(name = "getvillagesize")]
    GetVillageSize,
    /// Capture the main screen and measure the village size across all sceneries.
    #[command(name = "getvillagesizeall")]
    GetVillageSizeAll,
    /// Capture the main screen and locate the stone (scenery detection).
    #[command(name = "findstone")]
    FindStone {
        /// Scan all 58 sceneries instead of HomeVillage only.
        #[arg(long)]
        all: bool,
    },
    /// Capture the main screen and locate the tree for a given scenery code.
    #[command(name = "findtree")]
    FindTree {
        /// Scenery code from findstone (e.g. CS, DS, 9C).
        scenery: String,
    },
    /// List all sceneries, 1080x760 calibration status, and validate stone/tree filenames.
    #[command(name = "list-sceneries")]
    ListSceneries {
        /// Show only calibrated_1080 = true sceneries.
        #[arg(long)]
        calibrated: bool,
        /// Show only calibrated_1080 = false sceneries.
        #[arg(long)]
        uncalibrated: bool,
    },
    /// Scan gold/elixir/dark templates and tap one collector per type.
    Collect,
    /// Read the builder upgrade menu using the clock icon as a Y anchor.
    #[command(name = "test-upgrades")]
    TestUpgrades,
    /// Test builder upgrade flow: open builder menu -> search upgrade -> click upgrade -> stop.
    #[command(name = "test-upgrade-flow")]
    TestUpgradeFlow,
    /// Detect all account splitters in the Switch Account screen.
    #[command(name = "test-account-detection")]
    TestAccountDetection,
    /// Switch to a Clash of Clans account (1-16).
    #[command(name = "switch-account")]
    SwitchAccount {
        /// Account number (1-16).
        account_number: u32,
    },
    /// Test reading enemy loot OCR on AttackPage (saves debug crops).
    #[command(name = "test-loot-ocr")]
    TestLootOcr,
    /// Scan the bottom attack bar on AttackPage (saves debug overlay).
    #[command(name = "test-attack-bar")]
    TestAttackBar,
    /// One-shot test for Clan Chat Request & Donate.
    #[command(name = "test-donate")]
    TestDonate(commands::TestDonateArgs),
    /// Pull Clash of Clans shared_prefs (*.xml) from MuMu via ADB + su.
    #[command(name = "pull-prefs")]
    PullPrefs {
        /// Output directory (default: Profiles/<profile>/shared_prefs).
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Push Clash of Clans shared_prefs (*.xml) to MuMu via ADB + su.
    #[command(name = "push-prefs")]
    PushPrefs {
        /// Source directory containing *.xml files (default: Profiles/<profile>/shared_prefs).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Do not relaunch Clash of Clans after pushing.
        #[arg(long)]
        no_launch: bool,
    },
}

/// Hanya membuat Tokio runtime untuk subcommand async agar GUI & perintah sync
/// tidak menanggung overhead spawn threadpool (serta bebas dari nested-runtime panic).
fn block_on_async<F: Future<Output = Result<()>>>(fut: F) -> Result<()> {
    tokio::runtime::Runtime::new()?.block_on(fut)
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Saat dijalankan sebagai binary standalone di PC lain (via shortcut/CMD dari folder mana pun),
    // pastikan path relatif Profiles/ & Logs/ selalu mengarah ke folder lokasi xbemod.exe.
    if !std::path::Path::new("Cargo.toml").exists() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                let _ = std::env::set_current_dir(exe_dir);
            }
        }
    }

    let is_gui = matches!(
        cli.command,
        None | Some(Commands::Gui) | Some(Commands::Run { gui: true })
    );
    let is_headless = matches!(cli.command, Some(Commands::Run { gui: false }));

    let mut gui_startup = if is_gui {
        Some(xbemod_common::resolve_or_auto_create_gui_profile(
            &cli.profiles_dir,
            &cli.profile,
        )?)
    } else {
        None
    };

    let mut headless_profile_lock = if is_headless {
        let prof_dir = cli.profiles_dir.join(&cli.profile);
        let lock = xbemod_common::try_acquire_profile_lock(&prof_dir)?
            .ok_or_else(|| {
                anyhow!(
                    "Profile '{}' sedang digunakan oleh instance lain. Gunakan profile lain (-p <nama>) atau tutup instance tersebut.",
                    cli.profile
                )
            })?;
        Some(lock)
    } else {
        None
    };

    let use_profile_logs = !matches!(
        cli.command,
        Some(Commands::ListProfiles | Commands::ListInstances)
    );
    let initial_logs_dir = if let Some(ref startup) = gui_startup {
        startup.profile.logs_path.clone()
    } else if use_profile_logs {
        cli.profiles_dir.join(&cli.profile).join("Logs")
    } else {
        PathBuf::from("Logs")
    };
    let _ = std::fs::create_dir_all(&initial_logs_dir);
    xbemod_common::set_logs_dir(&initial_logs_dir);

    struct SwitchableLogWriter(
        std::sync::Arc<std::sync::Mutex<rolling::RollingFileAppender>>,
    );
    struct LockedLogWriter<'a>(
        std::sync::MutexGuard<'a, rolling::RollingFileAppender>,
    );
    impl std::io::Write for LockedLogWriter<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SwitchableLogWriter {
        type Writer = LockedLogWriter<'a>;
        fn make_writer(&'a self) -> Self::Writer {
            LockedLogWriter(self.0.lock().unwrap_or_else(|e| e.into_inner()))
        }
    }

    let file_appender = std::sync::Arc::new(std::sync::Mutex::new(
        rolling::daily(&initial_logs_dir, "xbemod.log"),
    ));
    let writer_for_cb = std::sync::Arc::clone(&file_appender);
    xbemod_common::set_logs_dir_handler(Box::new(move |next_dir| {
        let _ = std::fs::create_dir_all(next_dir);
        let next_appender = rolling::daily(next_dir, "xbemod.log");
        if let Ok(mut guard) = writer_for_cb.lock() {
            *guard = next_appender;
        }
    }));
    let file_writer = SwitchableLogWriter(file_appender);
    let has_rust_log = std::env::var_os("RUST_LOG").is_some();
    let initial_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let (filter_layer, reload_handle) = tracing_subscriber::reload::Layer::new(initial_filter);
    if !has_rust_log {
        xbemod_gui::set_log_level_handler(Box::new(move |debug_on| {
            let spec = if debug_on {
                "info,xbemod=debug,xbemod_core=debug,xbemod_vision=debug,xbemod_emulator=debug"
            } else {
                "info"
            };
            if let Ok(next) = EnvFilter::try_new(spec) {
                let _ = reload_handle.reload(next);
            }
        }));
    }
    struct GuiLogVisitor(String);
    impl tracing::field::Visit for GuiLogVisitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.0 = format!("{:?}", value);
            } else if self.0.is_empty() {
                self.0 = format!("{}={:?}", field.name(), value);
            } else {
                self.0.push_str(&format!(" {}={:?}", field.name(), value));
            }
        }
    }

    struct GuiLogLayer;
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for GuiLogLayer {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut visitor = GuiLogVisitor(String::new());
            event.record(&mut visitor);
            if !visitor.0.is_empty() {
                let meta = event.metadata();
                let target = meta.target();
                let msg = if let Some(short) = target.strip_prefix("xbemod_") {
                    format!("[{}] {}", short, visitor.0)
                } else {
                    visitor.0
                };
                xbemod_gui::push_global_log(meta.level().as_str(), &msg);
            }
        }
    }

    #[derive(Clone, Copy)]
    struct LocalTimer;
    impl tracing_subscriber::fmt::time::FormatTime for LocalTimer {
        fn format_time(
            &self,
            w: &mut tracing_subscriber::fmt::format::Writer<'_>,
        ) -> std::fmt::Result {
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
                write!(
                    w,
                    "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
                    st.year, st.month, st.day, st.hour, st.minute, st.second, st.milliseconds
                )
            }
            #[cfg(not(windows))]
            {
                tracing_subscriber::fmt::time::SystemTime.format_time(w)
            }
        }
    }

    #[cfg(windows)]
    fn enable_windows_vt_ansi() {
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
        extern "system" {
            fn GetStdHandle(nStdHandle: u32) -> isize;
            fn GetConsoleMode(hConsoleHandle: isize, lpMode: *mut u32) -> i32;
            fn SetConsoleMode(hConsoleHandle: isize, dwMode: u32) -> i32;
        }
        unsafe {
            let h = GetStdHandle(STD_OUTPUT_HANDLE);
            if h != 0 && h != -1 {
                let mut mode = 0u32;
                if GetConsoleMode(h, &mut mode) != 0 {
                    let _ = SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
                }
            }
        }
    }

    #[cfg(windows)]
    enable_windows_vt_ansi();
    let use_ansi = io::stdout().is_terminal();

    fn format_local_now() -> String {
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
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
                st.year, st.month, st.day, st.hour, st.minute, st.second, st.milliseconds
            )
        }
        #[cfg(not(windows))]
        {
            String::new()
        }
    }

    fn colorize_console_msg(level: &str, msg: &str) -> String {
        const RESET: &str = "\x1b[0m";
        let base = match level {
            "ERROR" => "\x1b[91m",
            "WARN" => "\x1b[93m",
            "DEBUG" | "TRACE" => "\x1b[90m",
            _ => "",
        };
        const TOKENS: &[(&str, &str)] = &[
            ("[MISS]", "\x1b[1;91m"),
            ("match=false", "\x1b[1;91m"),
            ("-> false", "\x1b[1;91m"),
            ("OUT_OF_BOUNDS", "\x1b[1;91m"),
            ("OBSTACLE_STUCK", "\x1b[1;91m"),
            ("OBSTACLE:", "\x1b[1;91m"),
            ("UNKNOWN", "\x1b[1;91m"),
            ("[LOW]", "\x1b[1;93m"),
            ("[PROBE]", "\x1b[93m"),
            ("near-miss", "\x1b[93m"),
            ("COLLISION", "\x1b[1;93m"),
            ("[HIT]", "\x1b[1;92m"),
            ("[OK]", "\x1b[1;92m"),
            ("match=true", "\x1b[1;92m"),
            ("-> true", "\x1b[1;92m"),
            ("MAIN SCREEN", "\x1b[1;92m"),
            ("[IMAGE]", "\x1b[96m"),
            ("[OCR]", "\x1b[96m"),
            ("[PIXEL]", "\x1b[96m"),
            ("[CLICK-RECT]", "\x1b[96m"),
            ("[CLICK]", "\x1b[96m"),
            ("[SCREEN-TMPL]", "\x1b[96m"),
            ("(cached)", "\x1b[90m"),
        ];

        let mut out = String::with_capacity(msg.len() + 32);
        let mut rest = msg;
        while !rest.is_empty() {
            let mut best: Option<(usize, usize, &str)> = None;
            for &(pat, ansi) in TOKENS {
                if let Some(pos) = rest.find(pat) {
                    if best.map_or(true, |(bp, _, _)| pos < bp) {
                        best = Some((pos, pat.len(), ansi));
                    }
                }
            }
            match best {
                Some((pos, len, ansi)) => {
                    if pos > 0 {
                        if !base.is_empty() {
                            out.push_str(base);
                            out.push_str(&rest[..pos]);
                            out.push_str(RESET);
                        } else {
                            out.push_str(&rest[..pos]);
                        }
                    }
                    out.push_str(ansi);
                    out.push_str(&rest[pos..pos + len]);
                    out.push_str(RESET);
                    rest = &rest[pos + len..];
                }
                None => {
                    if !base.is_empty() {
                        out.push_str(base);
                        out.push_str(rest);
                        out.push_str(RESET);
                    } else {
                        out.push_str(rest);
                    }
                    break;
                }
            }
        }
        out
    }

    struct ConsoleColorLayer {
        use_ansi: bool,
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for ConsoleColorLayer {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut visitor = GuiLogVisitor(String::new());
            event.record(&mut visitor);
            let meta = event.metadata();
            let lvl = meta.level().as_str();
            let now = format_local_now();
            let target = meta.target();
            let msg = visitor.0.trim_end();

            if self.use_ansi {
                let lvl_colored = match lvl {
                    "ERROR" => "\x1b[1;91mERROR\x1b[0m",
                    "WARN" => "\x1b[1;93mWARN \x1b[0m",
                    "INFO" => "\x1b[92mINFO \x1b[0m",
                    "DEBUG" => "\x1b[94mDEBUG\x1b[0m",
                    "TRACE" => "\x1b[95mTRACE\x1b[0m",
                    _ => lvl,
                };
                let colored_msg = colorize_console_msg(lvl, msg);
                let mut out = io::stdout().lock();
                let _ = writeln!(out, "\x1b[90m{}\x1b[0m {} \x1b[90m{}:\x1b[0m {}", now, lvl_colored, target, colored_msg);
            } else {
                let mut out = io::stdout().lock();
                let _ = writeln!(out, "{} {:>5} {}: {}", now, lvl, target, msg);
            }
        }
    }

    tracing_subscriber::registry()
        .with(filter_layer)
        .with(ConsoleColorLayer { use_ansi })
        .with(
            fmt::layer()
                .with_timer(LocalTimer)
                .with_writer(file_writer)
                .with_ansi(false),
        )
        .with(GuiLogLayer)
        .init();

    let cleaned = xbemod_common::cleanup_default_logs();
    if cleaned.removed_files > 0 {
        tracing::info!(
            "Logs cleanup: removed {} old/debug file(s) ({:.2} MB freed)",
            cleaned.removed_files,
            cleaned.freed_bytes as f64 / (1024.0 * 1024.0)
        );
    }

    match cli.command.unwrap_or(Commands::Gui) {
        Commands::ListProfiles => {
            for p in &list_profiles(&cli.profiles_dir)? {
                println!("{}", p);
            }
            Ok(())
        }
        Commands::Gui => run_gui(gui_startup.take().expect("gui startup resolved")),
        Commands::Run { gui: true } => {
            run_gui(gui_startup.take().expect("gui startup resolved"))
        }
        Commands::Run { gui: false } => block_on_async(run_headless(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            headless_profile_lock.take().expect("headless lock resolved"),
        )),
        Commands::ListInstances => {
            block_on_async(list_instances(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::EmulatorInfo => {
            block_on_async(emulator_info(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::SetResolution { width, height, dpi } => {
            block_on_async(set_reso(cli.profile, cli.profiles_dir, cli.instance, width, height, dpi))
        }
        Commands::SetRenderer { mode } => {
            block_on_async(set_render(cli.profile, cli.profiles_dir, cli.instance, mode))
        }
        Commands::SetDensity { dpi } => {
            block_on_async(set_dpi(cli.profile, cli.profiles_dir, cli.instance, dpi, false))
        }
        Commands::SetFontScale { dpi } => {
            block_on_async(set_dpi(cli.profile, cli.profiles_dir, cli.instance, dpi, true))
        }
        Commands::Rename { name } => {
            block_on_async(rename(cli.profile, cli.profiles_dir, cli.instance, name))
        }
        Commands::SetWindow { x, y, width, height } => {
            block_on_async(set_win(cli.profile, cli.profiles_dir, cli.instance, x, y, width, height))
        }
        Commands::Stop => block_on_async(stop(cli.profile, cli.profiles_dir, cli.instance)),
        Commands::VillageReport {
            ocr_invert,
            ocr_min,
            only,
            ocr_debug,
        } => block_on_async(village_report(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            ocr_invert,
            ocr_min,
            only,
            ocr_debug,
        )),
        Commands::Doctor => block_on_async(doctor(cli.profile, cli.profiles_dir)),
        Commands::Zoomout { args } => block_on_async(run_converge_cmd(
            "zoomout",
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            args,
        )),
        Commands::CenterBase { args } => block_on_async(run_converge_cmd(
            "centerbase",
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            args,
        )),
        Commands::GetVillageSize => {
            block_on_async(get_village_size_cmd(cli.profile, cli.profiles_dir, cli.instance, ScanScope::HomeVillage))
        }
        Commands::GetVillageSizeAll => {
            block_on_async(get_village_size_cmd(cli.profile, cli.profiles_dir, cli.instance, ScanScope::AllSceneries))
        }
        Commands::FindStone { all } => {
            block_on_async(find_stone_cmd(cli.profile, cli.profiles_dir, cli.instance, all))
        }
        Commands::FindTree { scenery } => {
            block_on_async(find_tree_cmd(cli.profile, cli.profiles_dir, cli.instance, scenery))
        }
        Commands::ListSceneries { calibrated, uncalibrated } => {
            list_sceneries_cmd(calibrated, uncalibrated)
        }
        Commands::Collect => {
            block_on_async(collect_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::TestUpgrades => {
            block_on_async(commands::test_upgrades_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::TestUpgradeFlow => {
            block_on_async(commands::test_upgrade_flow_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::TestAccountDetection => {
            block_on_async(test_account_detection_cmd(
                cli.profile,
                cli.profiles_dir,
                cli.instance,
            ))
        }
        Commands::SwitchAccount { account_number } => block_on_async(switch_account_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            account_number,
        )),
        Commands::TestLootOcr => block_on_async(test_loot_ocr_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
        )),
        Commands::TestAttackBar => block_on_async(test_attack_bar_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
        )),
        Commands::TestDonate(args) => block_on_async(commands::test_donate_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            args,
        )),
        Commands::PullPrefs { dir } => block_on_async(pull_prefs_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            dir,
        )),
        Commands::PushPrefs { dir, no_launch } => block_on_async(push_prefs_cmd(
            cli.profile,
            cli.profiles_dir,
            cli.instance,
            dir,
            !no_launch,
        )),
    }
}

async fn pull_prefs_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    dir: Option<PathBuf>,
) -> Result<()> {
    let (profile, paths, index, _) =
        crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    let serial = xbemod_emulator::detect::get_adb_serial(&paths, index)
        .await
        .ok_or_else(|| anyhow!("Instance #{} belum running atau ADB serial tidak terbaca.", index))?;
    let dest = dir.unwrap_or_else(|| profile.root.join("shared_prefs"));
    let count = xbemod_emulator::pull_shared_prefs(
        &paths.adb,
        &serial,
        &profile.config.general.package_name,
        &dest,
    )
    .await?;
    println!("Pulled {} XML file(s) -> {}", count, dest.display());
    Ok(())
}

async fn push_prefs_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    dir: Option<PathBuf>,
    relaunch: bool,
) -> Result<()> {
    let (profile, paths, index, _) =
        crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    let serial = xbemod_emulator::detect::get_adb_serial(&paths, index)
        .await
        .ok_or_else(|| anyhow!("Instance #{} belum running atau ADB serial tidak terbaca.", index))?;
    let src = dir.unwrap_or_else(|| profile.root.join("shared_prefs"));
    let count = xbemod_emulator::push_shared_prefs(
        &paths.adb,
        &serial,
        &profile.config.general.package_name,
        &src,
        relaunch,
    )
    .await?;
    println!("Pushed {} XML file(s) from {} -> instance #{} ({})", count, src.display(), index, serial);
    Ok(())
}

async fn list_instances(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let cfg = &profile.config.general;
    if is_bluestacks_emulator(&cfg.emulator) {
        let bs_paths = detect_bluestacks_paths(&cfg.install_dir, &cfg.adb_path)?;
        let instances = list_bluestacks_instances(&bs_paths).await?;
        if instances.is_empty() {
            println!("No BlueStacks 5 instances detected.");
            return Ok(());
        }
        let shared = resolve_bluestacks_shared_folder(&bs_paths, &cfg.shared_folder_path);
        println!("{:<6} {:<32} {:<10} {:<16} {}", "INDEX", "NAME", "STATE", "SERIAL", "SHARED");
        for i in &instances {
            println!(
                "{:<6} {:<32} {:<10} {:<16} {}",
                i.index,
                i.name,
                format!("{:?}", i.state),
                i.serial,
                shared.display()
            );
        }
        return Ok(());
    }

    let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
    let instances = list_mumu_instances(&paths).await?;

    if instances.is_empty() {
        println!("No MuMu instances detected.");
        return Ok(());
    }

    println!(
        "{:<6} {:<32} {:<10} {:<16} {}",
        "INDEX", "NAME", "STATE", "SERIAL", "SHARED"
    );
    for i in &instances {
        let idx_str = i.index.to_string();
        let shared = resolve_shared_folder(&paths, &cfg.shared_folder_path, &idx_str);
        println!(
            "{:<6} {:<32} {:<10} {:<16} {}",
            i.index,
            i.name,
            format!("{:?}", i.state),
            i.serial,
            shared.display()
        );
    }

    if let Some(ov) = instance_override {
        println!("\n(instance override requested: {})", ov);
    }
    Ok(())
}

async fn set_reso(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    width: u32,
    height: u32,
    dpi: u32,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    set_resolution(&paths, index, width, height, dpi).await?;
    println!("Instance {} resolution set to {}x{} @ {} dpi.", index, width, height, dpi);
    Ok(())
}

async fn set_render(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    mode: String,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    let parsed = match mode.to_lowercase().as_str() {
        "vk" | "vulkan" => RendererMode::Vk,
        "dx" | "directx" => RendererMode::Dx,
        other => return Err(anyhow!("invalid renderer '{}' (use vk or dx)", other)),
    };
    set_renderer(&paths, index, parsed).await?;
    println!("Instance {} renderer set to {}.", index, parsed.as_str());
    Ok(())
}

async fn set_dpi(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    dpi: u32,
    font: bool,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    if font {
        set_font_scale(&paths, index, dpi).await?;
        println!(
            "Instance {} font scale set to {} dpi (font scale is tied to density in MuMu 12).",
            index, dpi
        );
    } else {
        set_density(&paths, index, dpi).await?;
        println!("Instance {} density set to {} dpi.", index, dpi);
    }
    Ok(())
}

async fn rename(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    name: String,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    rename_instance(&paths, index, &name).await?;
    println!("Instance {} renamed to '{}'.", index, name);
    Ok(())
}

async fn set_win(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    set_window(&paths, index, x, y, width, height).await?;
    println!("Instance {} window set to pos ({},{}) size {}x{}.", index, x, y, width, height);
    Ok(())
}

async fn emulator_info(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    let s = detect_settings(&paths, index).await?;
    let running = s.state == EmulatorState::Running;
    let win = if running {
        get_window_rect(&paths, index).await.unwrap_or(None)
    } else {
        None
    };

    println!("== xbeMod emulator info (instance {}) ==", index);
    println!("name:             {}", if s.name.is_empty() { "<unknown>" } else { &s.name });
    println!("state:            {:?}", s.state);
    println!("version:          {}", s.version);
    println!("renderer:         {:?} ({})", s.renderer, s.renderer.as_str());
    println!(
        "resolution:       {}x{} @ {} dpi (mode: {})",
        s.resolution_width, s.resolution_height, s.resolution_dpi, s.resolution_mode
    );
    if running {
        match win {
            Some((x, y, w, h)) => println!("window:           pos ({},{}) size {}x{}", x, y, w, h),
            None => println!("window:           <not available>"),
        }
    } else {
        println!("window:           <not available>");
    }
    println!(
        "shared folder:    {}",
        s.shared_folder
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<none>".into())
    );
    if running {
        println!(
            "adb serial:       {}",
            if s.adb_serial.is_empty() { "<not available>" } else { &s.adb_serial }
        );
    } else {
        println!("adb serial:       <skipped (instance not running)>");
    }
    Ok(())
}

async fn village_report(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    ocr_invert: Option<bool>,
    ocr_min: Option<f32>,
    only: Option<String>,
    ocr_debug: bool,
) -> Result<()> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let mut sess_cfg = EmulatorSessionConfig::from(&profile.config.general);
    if let Some(ov) = instance_override {
        sess_cfg.instance = ov;
    }
    let mut session = connect_mumu_session(&sess_cfg).await?;
    
    let mut ocr = SymbolOcr::new();
    ocr.min_confidence = ocr_min.unwrap_or(0.5);
    ocr.invert = ocr_invert.unwrap_or(false);
    let base = PathBuf::from("assets").join("ocr_symbols");
    ocr.load_font("coc-ms", &base.join("coc-ms"))?;
    ocr.load_font("coc-Builders", &base.join("coc-Builders"))?;

    let report = run_village_report(
        &*session.emulator,
        &mut *session.capture,
        &session.screenshot_path,
        &ocr,
        &VillageConfig::default(),
        &CoCScreenConfig::default(),
        only.as_deref(),
        ocr_debug,
    )
    .await?;

    println!(
        "Village report: [G] {} [E] {} [D] {} [GEM] {} builders {}/{} (ok={})",
        report.gold.to_formatted_string(&Locale::id),
        report.elixir.to_formatted_string(&Locale::id),
        report.dark.to_formatted_string(&Locale::id),
        report.gems.to_formatted_string(&Locale::id),
        report.free_builders,
        report.total_builders,
        report.ok
    );
    Ok(())
}

async fn stop(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let (_p, paths, index, _) = crate::setup::resolve_target(profile_name, profiles_dir, instance_override).await?;
    stop_instance(&paths, index).await?;
    println!("Instance {} stopped.", index);
    Ok(())
}

async fn doctor(profile_name: String, profiles_dir: PathBuf) -> Result<()> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let cfg = &profile.config.general;
    let mut failed = false;

    println!("== xbeMod doctor ==");
    match detect_mumu_paths(&cfg.install_dir, &cfg.adb_path) {
        Ok(paths) => {
            println!("[OK]   install_dir: {}", paths.install_dir.display());
            println!("[OK]   MuMuManager: {}", paths.mumu_manager.display());
            println!("[OK]   adb:         {}", paths.adb.display());

            match list_mumu_instances(&paths).await {
                Ok(list) => {
                    println!("[OK]   instances:   {} detected", list.len());
                    for i in &list {
                        println!(
                            "         - index {} ({}) state={:?} serial={}",
                            i.index, i.name, i.state, i.serial
                        );
                    }
                }
                Err(e) => {
                    failed = true;
                    println!("[FAIL] instances:   {}", e);
                }
            }

            let shared = resolve_shared_folder(&paths, &cfg.shared_folder_path, &cfg.instance);
            println!("       shared:      {}", shared.display());
            match check_shared_folder(&shared) {
                Ok(()) => println!("[OK]   shared folder writable"),
                Err(e) => {
                    failed = true;
                    println!("[FAIL] shared folder: {}", e);
                }
            }
        }
        Err(e) => {
            failed = true;
            println!("[FAIL] {}", e);
        }
    }

    if failed {
        return Err(anyhow!("doctor found problems"));
    }
    println!("== all checks passed ==");
    Ok(())
}

/// Run the bot headless.
async fn run_headless(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    _profile_lock: xbemod_common::InstanceLockGuard,
) -> Result<()> {
    let pre_prof = Profile::load(profiles_dir.join(&profile_name))?;
    let eff_emu = pre_prof.config.general.emulator.clone();
    let eff_inst = instance_override
        .clone()
        .unwrap_or_else(|| pre_prof.config.general.instance.clone());
    let _emu_lock = xbemod_common::try_acquire_emulator_lock(&profiles_dir, &eff_emu, &eff_inst)?
        .ok_or_else(|| {
            anyhow!(
                "Emulator {} instance {} sedang dijalankan oleh instance/profile lain! Gunakan --instance lain atau hentikan instance tersebut.",
                eff_emu,
                eff_inst
            )
        })?;

    tracing::info!("Starting headless bot for profile '{}'", profile_name);
    let mut bot = crate::setup::setup_bot(profile_name.clone(), profiles_dir.clone(), instance_override.clone()).await?;

    tracing::info!(
        "Instance {:?} running at {}",
        bot.emulator.instance_index(),
        bot.emulator.serial()
    );

    match bot.emulator.detect_info().await {
        Ok(Some(s)) => {
            tracing::info!(
                "Emulator settings: version={} renderer={:?} resolution={}x{}@{}dpi mode={} adb={}",
                s.version,
                s.renderer,
                s.resolution_width,
                s.resolution_height,
                s.resolution_dpi,
                s.resolution_mode,
                if s.adb_serial.is_empty() { "<none>" } else { &s.adb_serial }
            );
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("Could not detect emulator settings: {}", e),
    }

    tracing::info!("Game '{}' is running and in foreground", bot.package);

    let mumu_target = crate::setup::resolve_target(
        profile_name.clone(),
        profiles_dir.clone(),
        instance_override.clone(),
    )
    .await
    .ok()
    .and_then(|(p, paths, idx, _)| {
        (!xbemod_emulator::is_bluestacks_emulator(&p.config.general.emulator))
            .then_some((paths, idx))
    });

    let control = Arc::new(Mutex::new(RunState::Running));
    spawn_cli_commands(
        Arc::clone(&control),
        tokio::runtime::Handle::current(),
        mumu_target,
    );
    let ctrl_c_control = Arc::clone(&control);
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("Ctrl+C received, stopping bot...");
            if let Ok(mut state) = ctrl_c_control.lock() {
                *state = RunState::Stopped;
            }
        }
    });

    bot.control = control;
    bot.run().await?;

    Ok(())
}

/// Spawn a thread that reads interactive commands from stdin and applies them
/// to the shared bot control state.
fn spawn_cli_commands(
    control: Arc<Mutex<RunState>>,
    rt_handle: tokio::runtime::Handle,
    mumu_target: Option<(xbemod_emulator::MuMuPaths, u32)>,
) {
    println!("[cmd] interactive mode: type /help for commands (/pause, /resume, /stop, /show, /hide, /status)");
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut stdout = io::stdout();
        let mut line = String::new();

        loop {
            print!("xbemod> ");
            let _ = stdout.flush();
            line.clear();
            match stdin.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }

            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let cmd = trimmed.strip_prefix('/').unwrap_or(trimmed);
            match cmd {
                "start" | "resume" => {
                    if let Ok(mut state) = control.lock() {
                        *state = RunState::Running;
                    }
                    println!("[cmd] bot resumed");
                }
                "pause" => {
                    if let Ok(mut state) = control.lock() {
                        *state = RunState::Paused;
                    }
                    println!("[cmd] bot paused");
                }
                "stop" | "quit" => {
                    if let Ok(mut state) = control.lock() {
                        *state = RunState::Stopped;
                    }
                    println!("[cmd] bot stopping");
                }
                "show" => {
                    if let Some((ref paths, idx)) = mumu_target {
                        match rt_handle.block_on(xbemod_emulator::show_window(paths, idx)) {
                            Ok(()) => println!("[cmd] emulator instance {} shown", idx),
                            Err(e) => println!("[cmd] failed to show emulator: {}", e),
                        }
                    } else {
                        println!("[cmd] show/hide only supported on MuMu instances");
                    }
                }
                "hide" => {
                    if let Some((ref paths, idx)) = mumu_target {
                        match rt_handle.block_on(xbemod_emulator::hide_window(paths, idx)) {
                            Ok(()) => println!("[cmd] emulator instance {} hidden", idx),
                            Err(e) => println!("[cmd] failed to hide emulator: {}", e),
                        }
                    } else {
                        println!("[cmd] show/hide only supported on MuMu instances");
                    }
                }
                "status" => {
                    if let Ok(state) = control.lock() {
                        println!("[cmd] state = {:?}", *state);
                    }
                }
                "help" => {
                    println!("[cmd] available commands:");
                    println!("  /start, /resume  - resume the bot loop");
                    println!("  /pause           - pause actions (loop stays alive)");
                    println!("  /stop, /quit     - stop the bot and exit");
                    println!("  /show            - show MuMu emulator window");
                    println!("  /hide            - hide MuMu emulator window");
                    println!("  /status          - show current state");
                    println!("  /help            - show this help");
                }
                other => {
                    println!("[cmd] unknown command '/{}'; type /help", other);
                }
            }
        }
    });
}

/// Run the GUI config window.
fn run_gui(startup: xbemod_common::GuiProfileStartup) -> Result<()> {
    let title = xbemod_gui::format_window_title(
        &startup.profile.name,
        &startup.profile.config.general.emulator,
        &startup.profile.config.general.instance,
    );
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1150.0, 900.0])
        .with_min_inner_size([560.0, 480.0]);
    if let Some(icon) = xbemod_gui::load_app_icon_data() {
        viewport = viewport.with_icon(icon);
    }
    if let Some(ws) = xbemod_gui::load_window_state_for_profile(&startup.profile.root) {
        viewport = viewport
            .with_position([ws.x, ws.y])
            .with_inner_size([ws.width, ws.height]);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        &title,
        native_options,
        Box::new(|cc| {
            Ok(Box::new(xbemod_gui::ConfigApp::new_with_startup(cc, startup))
                as Box<dyn eframe::App>)
        }),
    )
    .map_err(|e| anyhow!("gui error: {}", e))?;
    Ok(())
}

/// Shared handler untuk perintah `zoomout` dan `centerbase`.
async fn run_converge_cmd(
    label: &str,
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    args: ConvergeArgs,
) -> Result<()> {
    let mut bot = crate::setup::setup_bot(profile_name, profiles_dir, instance_override).await?;
    let res = converge_view(
        &mut bot,
        args.max_iters,
        args.tol,
        args.zmin,
        args.zmax,
        args.dry_run,
    )
    .await?;
    println!(
        "{} done: success={} scenery={} centered={} zoom={:.3} delta={:?} iters={} reason={}",
        label, res.success, res.scenery, res.centered, res.zoom, res.delta, res.iterations, res.reason
    );
    Ok(())
}

/// Scan collect templates and tap one collector per type.
async fn collect_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = crate::setup::setup_bot(profile_name, profiles_dir, instance_override).await?;
    collect_resources(&mut bot).await?;
    Ok(())
}

/// Capture the main screen once and measure the village size.
async fn get_village_size_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    scope: ScanScope,
) -> Result<()> {
    let screen = crate::setup::capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let vs = get_village_size_with_scope(&screen, scope);
    if vs.scenery.is_empty() {
        println!("getvillagesize: no stone found (scenery unknown)");
        return Ok(());
    }
    println!(
        "village size: size={:.2} zoom={:.3} scenery={} diamond={:?} stone={:?} tree={:?}",
        vs.size,
        vs.zoom,
        format_scenery_tag(&vs.scenery),
        vs.diamond,
        vs.stone,
        vs.tree
    );
    for issue in check_scenery_calibration(&vs.scenery) {
        println!("  [TEMPLATE CHECK] {}", issue);
    }
    Ok(())
}

/// Capture the main screen and locate the stone.
async fn find_stone_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    all: bool,
) -> Result<()> {
    let screen = crate::setup::capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let scope = if all { ScanScope::AllSceneries } else { ScanScope::HomeVillage };
    let stone = find_stone_with_scope(&screen, scope);
    if stone.scenery.is_empty() {
        println!("findstone: no stone found");
        return Ok(());
    }
    println!(
        "findstone: scenery={} at ({},{}) conf={:.3} ref={:?} template={}",
        format_scenery_tag(&stone.scenery),
        stone.x,
        stone.y,
        stone.confidence,
        stone.reference,
        stone.template
    );
    for issue in check_scenery_calibration(&stone.scenery) {
        println!("  [TEMPLATE CHECK] {}", issue);
    }
    Ok(())
}

/// Capture the main screen and locate the tree for a given scenery code.
async fn find_tree_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    scenery: String,
) -> Result<()> {
    let screen = crate::setup::capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let tree = find_tree(&screen, &scenery);
    if tree.template.is_empty() {
        println!("findtree: no tree found for {}", format_scenery_tag(&scenery));
        return Ok(());
    }
    println!(
        "findtree: scenery={} at ({},{}) conf={:.3}",
        format_scenery_tag(&scenery),
        tree.x,
        tree.y,
        tree.confidence
    );
    for issue in check_scenery_calibration(&scenery) {
        println!("  [TEMPLATE CHECK] {}", issue);
    }
    Ok(())
}

fn list_sceneries_cmd(only_cal: bool, only_uncal: bool) -> Result<()> {
    let report = audit_scenery_templates();
    let cal_count = VILLAGE_REF_SIZE.iter().filter(|r| r.calibrated_1080).count();
    println!(
        "== Sceneries ({} total: {} calibrated_1080=true, {} calibrated_1080=false) ==",
        VILLAGE_REF_SIZE.len(),
        cal_count,
        VILLAGE_REF_SIZE.len() - cal_count
    );
    println!(
        "{:<4} {:<22} {:<8} {:<8} {:<22} {:<28} {}",
        "CODE", "NAME", "CAL1080", "DIST", "DIAMOND(L,R,T,B)", "STONE_FILE", "TREE_FILE"
    );
    for r in VILLAGE_REF_SIZE {
        if only_cal && !r.calibrated_1080 {
            continue;
        }
        if only_uncal && r.calibrated_1080 {
            continue;
        }
        let sf = report
            .stone_hints
            .get(r.code)
            .and_then(|v| v.first())
            .map(|(_, f)| f.as_str())
            .unwrap_or("<MISSING>");
        let tf = report
            .tree_hints
            .get(r.code)
            .and_then(|v| v.first())
            .map(|(_, f)| f.as_str())
            .unwrap_or("<MISSING>");
        println!(
            "{:<4} {:<22} {:<8} {:<8.2} ({},{},{},{}) {:<28} {}",
            r.code,
            r.name,
            r.calibrated_1080,
            r.stone2tree_dist,
            r.diamond_left,
            r.diamond_right,
            r.diamond_top,
            r.diamond_bottom,
            sf,
            tf
        );
    }
    if !report.errors.is_empty() {
        println!("\n[ERRORS: {}]", report.errors.len());
        for e in &report.errors {
            println!("  ! {}", e);
        }
    }
    if !report.warnings.is_empty() {
        println!("\n[WARNINGS: {}]", report.warnings.len());
        for w in &report.warnings {
            println!("  ? {}", w);
        }
    }
    Ok(())
}

/// Test detection of all Switch Account splitters.
async fn test_account_detection_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    // Capture screenshot.
    let screen = crate::setup::capture_fresh_screen(
        profile_name,
        profiles_dir,
        instance_override,
    )
    .await?;

    // Load splitter template.
    let template_path =
        PathBuf::from("assets/templates/switchaccount/splitter.png");

    let template = Template::load(&template_path)?;

    // Create matcher.
    let matcher = TemplateMatcher::default();

    // ROI: x=860, y=420, width=50, height=270.
    let region = (860, 420, 910, 690);

    // Detect all splitters.
    let matches = matcher.find_all_region(
        &screen,
        &template,
        region,
    );

    println!("\n== Switch Account Detection ==");
    println!("Template: {}", template_path.display());
    println!("ROI: {:?}", region);
    println!("Total matches: {}", matches.len());

    for (i, m) in matches.iter().enumerate() {
        println!(
            "Match {:02}: x={} y={} confidence={:.4}",
            i + 1,
            m.x,
            m.y,
            m.confidence,
        );
    }

    Ok(())
}

/// Switch to a Clash of Clans account by number (1-16).
async fn switch_account_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    account_number: u32,
) -> Result<()> {
    // Reject invalid input before touching the emulator.
    anyhow::ensure!(
        (1..=16).contains(&account_number),
        "account number must be between 1 and 16 (got {})",
        account_number
    );

    let mut bot = crate::setup::setup_bot(profile_name, profiles_dir, instance_override).await?;
    xbemod_core::village::switch_account(&mut bot, account_number).await?;
    println!("Switched to account {}.", account_number);
    Ok(())
}

async fn test_loot_ocr_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = crate::setup::setup_bot(profile_name, profiles_dir, instance_override).await?;
    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    let screen = bot.capture.capture(None).await?;
    let ocr = bot.auto_upgrade_ocr.borrow();
    let loot = xbemod_core::attack::read_enemy_loot(&screen, &ocr, &bot.attack_roi, true);
    println!(
        "Enemy loot: [G] {} [E] {} [D] {} (ok={}) -> saved Logs/attack_crops/",
        loot.gold,
        loot.elixir,
        loot.dark,
        loot.ok
    );
    Ok(())
}

async fn test_attack_bar_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = crate::setup::setup_bot(profile_name, profiles_dir, instance_override).await?;
    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    let screen = bot.capture.capture(None).await?;
    let ocr = bot.auto_upgrade_ocr.borrow();
    let bar = xbemod_core::attack::scan_attack_bar(
        &screen,
        &ocr,
        &bot.attack_roi,
        &bot.attack_assets,
        true,
    );
    println!("AttackBar detected {} slot(s) -> saved Logs/attack_crops/attack_bar_overlay.png", bar.slots.len());
    for slot in &bar.slots {
        println!(
            "  [{}] {} ({:?}) x{} tap=({},{}) ocr=({},{})",
            slot.slot_index, slot.name, slot.kind, slot.amount, slot.tap_x, slot.tap_y, slot.ocr_x, slot.ocr_y
        );
    }
    Ok(())
}

