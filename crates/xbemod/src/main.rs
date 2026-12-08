//! xbeMod - Clash of Clans bot main binary.
//!
//! Usage:
//!   xbemod list-instances
//!   xbemod doctor
//!   xbemod --profile MyVillage --headless run
//!   xbemod --profile MyVillage gui
//!   xbemod --list-profiles

use anyhow::{anyhow, Result};
use clap::{Args, Parser, Subcommand};
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing_appender::rolling;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};
use xbemod_common::{list_profiles, Profile};
use xbemod_core::{
    converge_view, get_village_size, minitouch_swipe, run_village_report, wait_main_screen, Bot, CoCScreenConfig,
    RunState, VillageConfig,
};
use xbemod_emulator::{
    build_control, check_shared_folder, detect_mumu_paths, detect_settings, ensure_app_foreground,
    get_window_rect, launch_mumu, list_mumu_instances, rename_instance, resolve_shared_folder,
    set_density, set_font_scale, set_renderer, set_resolution, set_window, stop_instance,
    EmulatorControl, EmulatorState, MuMuPaths, RendererMode,
};
use xbemod_core::auto_upgrade::{
    AutoUpgradeAssets, AutoUpgradeConfig, AutoUpgradeRoiConfig, UpgradeSession,
    check_resource_for_upgrade, close_builder_menu, do_upgrade, find_upgrade_rows, open_main_builder,
};
use xbemod_vision::{Image, ScreenCapture, SharedFolderCapture, SymbolOcr};

#[derive(Parser)]
#[command(name = "xbemod", about = "xbeMod Clash of Clans Bot", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Profile name to use.
    #[arg(long, short = 'p', default_value = "Default")]
    profile: String,

    /// Run headless (no GUI window).
    #[arg(long)]
    headless: bool,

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
    /// Set font scaling (dpi) — MuMu 12 ties font scale to density.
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
    /// Capture the main screen and locate the stone (scenery detection).
    #[command(name = "findstone")]
    FindStone,
    /// Capture the main screen and locate the tree for a given scenery code.
    #[command(name = "findtree")]
    FindTree {
        /// Scenery code from findstone (e.g. CS, DS, 9C).
        scenery: String,
    },
    /// Scan gold/elixir/dark templates and tap one collector per type.
    Collect,
    /// Read the builder upgrade menu using the clock icon as a Y anchor.
    #[command(name = "test-upgrades")]
    TestUpgrades,
    /// Test builder upgrade flow: open builder menu -> search upgrade -> click upgrade -> stop.
    #[command(name = "test-upgrade-flow")]
    TestUpgradeFlow,
}

/// Hanya membuat Tokio runtime untuk subcommand async agar GUI & perintah sync
/// tidak menanggung overhead spawn threadpool (serta bebas dari nested-runtime panic).
fn block_on_async<F: Future<Output = Result<()>>>(fut: F) -> Result<()> {
    tokio::runtime::Runtime::new()?.block_on(fut)
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let file_appender = rolling::never("Logs", "xbemod.log");
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(io::stdout))
        .with(fmt::layer().with_writer(file_appender).with_ansi(false))
        .init();

    match cli.command {
        Commands::ListProfiles => {
            for p in &list_profiles(&cli.profiles_dir)? {
                println!("{}", p);
            }
            Ok(())
        }
        Commands::Gui => run_gui(cli.profile, cli.profiles_dir),
        Commands::Run { gui: true } => run_gui(cli.profile, cli.profiles_dir),
        Commands::Run { gui: false } => {
            block_on_async(run_headless(cli.profile, cli.profiles_dir, cli.instance))
        }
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
            block_on_async(get_village_size_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::FindStone => {
            block_on_async(find_stone_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::FindTree { scenery } => {
            block_on_async(find_tree_cmd(cli.profile, cli.profiles_dir, cli.instance, scenery))
        }
        Commands::Collect => {
            block_on_async(collect_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::TestUpgrades => {
            block_on_async(test_upgrades_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
        Commands::TestUpgradeFlow => {
            block_on_async(test_upgrade_flow_cmd(cli.profile, cli.profiles_dir, cli.instance))
        }
    }
}

/// Helper terpusat untuk load profile, deteksi path MuMu, dan parse instance index.
async fn resolve_target(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<(Profile, MuMuPaths, u32, String)> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let cfg = &profile.config.general;
    let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
    let instance_str = instance_override.unwrap_or_else(|| cfg.instance.clone());
    let index: u32 = instance_str
        .trim()
        .parse()
        .map_err(|_| anyhow!("invalid instance index '{}' (expected a number)", instance_str))?;
    Ok((profile, paths, index, instance_str))
}

/// Helper terpusat untuk memastikan game foreground + memvalidasi shared folder.
async fn prepare_app_and_shared(
    profile: &Profile,
    paths: &MuMuPaths,
    serial: &str,
    instance_str: &str,
) -> Result<(String, PathBuf, PathBuf)> {
    let cfg = &profile.config.general;
    let package = if cfg.package_name.is_empty() {
        xbemod_emulator::DEFAULT_PACKAGE.to_string()
    } else {
        cfg.package_name.clone()
    };
    ensure_app_foreground(&paths.adb, serial, &package, Duration::from_secs(120)).await?;

    let shared = resolve_shared_folder(paths, &cfg.shared_folder_path, instance_str);
    check_shared_folder(&shared)?;
    let screenshot_path = shared.join("screenshot.png");
    Ok((package, shared, screenshot_path))
}

async fn list_instances(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let cfg = &profile.config.general;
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
    set_window(&paths, index, x, y, width, height).await?;
    println!("Instance {} window set to pos ({},{}) size {}x{}.", index, x, y, width, height);
    Ok(())
}

async fn emulator_info(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
        println!("window:           <skipped (instance not running)>");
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
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (_package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info);
    let mut capture = SharedFolderCapture::new(shared);

    let mut ocr = SymbolOcr::new();
    ocr.min_confidence = ocr_min.unwrap_or(0.5);
    ocr.invert = ocr_invert.unwrap_or(true);
    let base = PathBuf::from("assets").join("ocr_symbols");
    ocr.load_font("coc-ms", &base.join("coc-ms"))?;
    ocr.load_font("coc-Builders", &base.join("coc-Builders"))?;

    let report = run_village_report(
        &emulator,
        &mut capture,
        &screenshot_path,
        &ocr,
        &VillageConfig::default(),
        &CoCScreenConfig::default(),
        only.as_deref(),
        ocr_debug,
    )
    .await?;

    println!(
        "Village report: [G]{} [E]{} [D]{} [GEM]{} builders {}/{} (ok={})",
        report.gold,
        report.elixir,
        report.dark,
        report.gems,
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
    let (_p, paths, index, _) = resolve_target(profile_name, profiles_dir, instance_override).await?;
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
) -> Result<()> {
    tracing::info!("Starting headless bot for profile '{}'", profile_name);
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;

    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    tracing::info!(
        "Instance {} ({}) running at {}",
        info.index,
        info.name,
        info.serial
    );

    // Detect and log all emulator settings before entering the bot loop.
    match detect_settings(&paths, index).await {
        Ok(s) => {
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
        Err(e) => tracing::warn!("Could not detect emulator settings: {}", e),
    }

    let (package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;
    tracing::info!("Shared folder OK: {}", shared.display());
    tracing::info!("Game '{}' is running and in foreground", package);

    let control = Arc::new(Mutex::new(RunState::Running));
    spawn_cli_commands(Arc::clone(&control));

    let emulator = build_control(&paths, &info);
    let mut capture = SharedFolderCapture::new(shared);

    tracing::info!("Waiting for main screen...");
    wait_main_screen(
        &emulator,
        &mut capture,
        &screenshot_path,
        &CoCScreenConfig::default(),
        Duration::from_secs(180),
    )
    .await?;

    let mut bot = Bot::new(profile, Box::new(emulator), Box::new(capture));
    bot.control = control;
    bot.adb_path = paths.adb;
    bot.serial = info.serial;
    bot.package = package;
    bot.screenshot_path = screenshot_path;
    bot.screen_cfg = CoCScreenConfig::default();
    bot.run().await?;

    Ok(())
}

/// Spawn a thread that reads interactive commands from stdin and applies them
/// to the shared bot control state.
fn spawn_cli_commands(control: Arc<Mutex<RunState>>) {
    println!("[cmd] interactive mode: type /help for commands (/pause, /resume, /stop, /status)");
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
fn run_gui(profile_name: String, profiles_dir: PathBuf) -> Result<()> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([800.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "xbeMod Config",
        native_options,
        Box::new(|cc| {
            Ok(Box::new(xbemod_gui::ConfigApp::new(cc, Some(profile)))
                as Box<dyn eframe::App>)
        }),
    )
    .map_err(|e| anyhow!("gui error: {}", e))?;
    Ok(())
}

/// Setup a Bot (launch/foreground app, shared folder, capture) for one-shot commands.
async fn setup_bot(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Bot> {
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info);
    let capture = SharedFolderCapture::new(shared);

    let mut bot = Bot::new(profile, Box::new(emulator), Box::new(capture));
    bot.adb_path = paths.adb;
    bot.serial = info.serial;
    bot.package = package;
    bot.screenshot_path = screenshot_path;
    bot.screen_cfg = CoCScreenConfig::default();
    bot.minitouch_path = PathBuf::from("tools").join("minitouch").join("minitouch");
    Ok(bot)
}

/// Shared handler untuk perintah `zoomout` dan `centerbase`.
async fn run_converge_cmd(
    label: &str,
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    args: ConvergeArgs,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;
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
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;
    xbemod_core::collect_resources(&mut bot).await?;
    Ok(())
}

/// Read the builder upgrade menu using corner icon as Y anchor.
async fn test_upgrades_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    // Load auto-upgrade assets & ROI config
    let assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));
    let roi = AutoUpgradeRoiConfig::default();

    // OCR engine for upgrade names
    let mut ocr = SymbolOcr::new();
    ocr.load_font(
        "coc-upgrademenu-name",
        Path::new("assets/ocr_symbols/coc-upgrademenu-name"),
    )?;
    ocr.load_font(
        "coc-upgrademenu-cost",
        Path::new("assets/ocr_symbols/coc-upgrademenu-cost"),
    )?;

    // Screenshot once
    bot.emulator.take_screenshot(&bot.screenshot_path).await?;
    let mut screen = bot.capture.capture(None).await?;

    // Run find_upgrade_rows
    let mut session = UpgradeSession::default();
    let config = AutoUpgradeConfig::default();
    let (candidates, _) = find_upgrade_rows(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &assets,
        &roi,
        &mut ocr,
        &mut session,
        &config,
        0, 0, 0, // gold, elixir, dark (dummy for scoring)
    )
    .await?;

    // Print results
    for c in &candidates {
        println!(
            "[baris] {} | {:?} | {} | {:?} | {:?}",
            c.name, c.resource, c.cost, c.score, c.category
        );
    }

    // Debug image with colored boxes
    let dbg_dir = Path::new("Logs").join("upgrade_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);

    // Re-run to get corners for debug draw (or we could return corners from find_upgrade_rows)
    // For now, let's save a simple debug image with candidate info
    for c in &candidates {
        // Draw corner anchor (green) - we don't have corner x,y in candidate, skip for now
        // Draw name crop (blue)
        let crop_y = (c.anchor_y + 8).max(0) as u32;
        let (ncx, _ncy, ncw, nch) = AutoUpgradeRoiConfig::default().name_crop;
        draw_rect(
            &mut screen,
            ncx,
            crop_y as i32,
            ncw,
            nch,
            (0, 0, 255),
        );

        // Draw cost crop (yellow) - at (925, anchor_y + 30, 118, 22)
        let cost_y = c.anchor_y + 30;
        draw_rect(
            &mut screen,
            925,
            cost_y,
            118,
            22,
            (255, 255, 0),
        );

        // Draw resource icon crop (magenta) - at (1040, anchor_y + 27, 30, 29)
        let icon_y = c.anchor_y + 27;
        draw_rect(
            &mut screen,
            1040,
            icon_y,
            30,
            29,
            (255, 0, 255),
        );
    }

    let out = dbg_dir.join("rows.png");
    if let Err(e) = screen.save(&out) {
        tracing::warn!("test_upgrades_cmd: gagal simpan {}: {}", out.display(), e);
    } else {
        tracing::info!("test_upgrades_cmd: debug disimpan ke {}", out.display());
    }

    Ok(())
}

async fn test_upgrade_flow_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let mut bot = setup_bot(profile_name, profiles_dir, instance_override).await?;

    // Pastikan bot dalam state Running (runner.rs cek is_bot_running)
    if let Ok(mut state) = bot.control.lock() {
        *state = xbemod_core::bot::RunState::Running;
    }

    // Aktifkan config auto-upgrade & isi TH level (>= 9 supaya Apprentice jalan)
    bot.auto_upgrade_config.enabled = true;
    bot.auto_upgrade_config.town_hall_level = 14; // sesuaikan TH akun tesmu
    // bot.auto_upgrade_config.test_mode = true; // buka komen ini kalau cuma mau tes klik tanpa beneran upgrade

    // Wait for main screen
    wait_main_screen(
        &*bot.emulator,
        &mut *bot.capture,
        &bot.screenshot_path,
        &bot.screen_cfg,
        Duration::from_secs(180),
    )
    .await?;

    {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        let base = PathBuf::from("assets").join("ocr_symbols");
        ocr.load_font("coc-ms", &base.join("coc-ms"))?;
        ocr.load_font("coc-Builders", &base.join("coc-Builders"))?;
        ocr.load_font("coc-upgrademenu-name", &base.join("coc-upgrademenu-name"))?;
        ocr.load_font("coc-upgrademenu-cost", &base.join("coc-upgrademenu-cost"))?;
        bot.auto_upgrade_assets =
        AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));
    }

    // Jalankan entry asli auto-upgrade dari runner.rs
    xbemod_core::auto_upgrade::run_auto_upgrade(&mut bot).await?;

    Ok(())
}

/// Draw a rectangle outline on an RGBA image (2px thick).
fn draw_rect(img: &mut Image, x: i32, y: i32, w: u32, h: u32, color: (u8, u8, u8)) {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 {
        return;
    }
    let mut px = *img.get_pixel(0, 0);
    px[0] = color.0;
    px[1] = color.1;
    px[2] = color.2;
    px[3] = 255;
    for t in 0..2 {
        for dx in 0..w {
            for yy in [y + t, y + h as i32 - 1 - t] {
                if yy >= 0 && (yy as u32) < ih {
                    let xx = x + dx as i32;
                    if xx >= 0 && (xx as u32) < iw {
                        img.put_pixel(xx as u32, yy as u32, px);
                    }
                }
            }
        }
        for dy in 0..h {
            for xx in [x + t, x + w as i32 - 1 - t] {
                if xx >= 0 && (xx as u32) < iw {
                    let yy = y + dy as i32;
                    if yy >= 0 && (yy as u32) < ih {
                        img.put_pixel(xx as u32, yy as u32, px);
                    }
                }
            }
        }
    }
}

/// Launch/foreground the configured instance and capture one fresh screenshot.
async fn capture_fresh_screen(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Image> {
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (_package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info);
    emulator.take_screenshot(&screenshot_path).await?;
    let mut capture = SharedFolderCapture::new(shared);
    Ok(capture.capture(None).await?)
}

/// Capture the main screen once and measure the village size.
async fn get_village_size_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let screen = capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let vs = get_village_size(&screen);
    if vs.scenery.is_empty() {
        println!("getvillagesize: no stone found (scenery unknown)");
        return Ok(());
    }
    println!(
        "village size: size={:.2} zoom={:.3} scenery={} stone={:?} tree={:?}",
        vs.size, vs.zoom, vs.scenery, vs.stone, vs.tree
    );
    Ok(())
}

/// Capture the main screen and locate the stone.
async fn find_stone_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<()> {
    let screen = capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let stone = xbemod_core::find_stone(&screen);
    if stone.scenery.is_empty() {
        println!("findstone: no stone found");
        return Ok(());
    }
    println!(
        "findstone: scenery={} at ({},{}) conf={:.3} template={}",
        stone.scenery, stone.x, stone.y, stone.confidence, stone.template
    );
    Ok(())
}

/// Capture the main screen and locate the tree for a given scenery code.
async fn find_tree_cmd(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
    scenery: String,
) -> Result<()> {
    let screen = capture_fresh_screen(profile_name, profiles_dir, instance_override).await?;
    let tree = xbemod_core::find_tree(&screen, &scenery);
    if tree.template.is_empty() {
        println!("findtree: no tree found for scenery '{}'", scenery);
        return Ok(());
    }
    println!(
        "findtree: scenery={} at ({},{}) conf={:.3}",
        scenery, tree.x, tree.y, tree.confidence
    );
    Ok(())
}