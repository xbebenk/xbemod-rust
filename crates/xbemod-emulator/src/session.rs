//! Unified MuMu session builder with pre-flight checks (running state, resolution/DPI,
//! auto-reconfigure + restart, ADB readiness, shared folder, and game foreground).

use crate::app::{ensure_app_foreground, DEFAULT_PACKAGE};
use crate::bluestacks::{
    detect_bluestacks_paths, detect_bluestacks_settings, is_bluestacks_emulator,
    launch_bluestacks, resolve_bluestacks_shared_folder, set_bluestacks_display_name,
    set_bluestacks_resolution, stop_bluestacks_instance, wait_for_bluestacks_stopped,
    BlueStacksPaths,
};
use crate::capture::AdbMemoryCapture;
use crate::detect::detect_mumu_paths;
use crate::launch::{build_control, launch_mumu, stop_instance, wait_for_stopped};
use crate::minitouch::DEFAULT_LOCAL_MINITOUCH;
use crate::settings::{detect_settings, set_resolution, EmulatorSettings};
use crate::shared::{check_shared_folder, resolve_shared_folder};
use crate::{EmulatorControl, EmulatorInfo, EmulatorState, MuMuPaths, TouchBackend};
use anyhow::Result;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use xbemod_common::{GeneralConfig, InputMode};
use xbemod_vision::{ScreenCapture, SharedFolderCapture};

/// Required emulator screen width for xbeMod vision coordinates.
pub const REQUIRED_SCREEN_WIDTH: u32 = 1080;
/// Required emulator screen height for xbeMod vision coordinates.
pub const REQUIRED_SCREEN_HEIGHT: u32 = 760;
/// Required emulator display DPI for xbeMod vision coordinates.
pub const REQUIRED_SCREEN_DPI: u32 = 160;
/// Max full emulator restarts when ADB fails or stays offline during session connect.
const MAX_ADB_RESTART_RETRIES: usize = 3;

/// Configuration needed to establish an emulator session.
#[derive(Debug, Clone)]
pub struct EmulatorSessionConfig {
    pub emulator: String,
    pub install_dir: String,
    pub adb_path: String,
    pub shared_folder_path: Option<PathBuf>,
    pub instance: String,
    pub profile_name: String,
    pub package_name: String,
    pub auto_launch: bool,
    pub input_mode: InputMode,
    pub skip_disk_screenshot: bool,
    pub use_shared_folder_capture: bool,
    pub headless: bool,
    pub minitouch_bin: PathBuf,
    pub expected_width: u32,
    pub expected_height: u32,
    pub expected_dpi: u32,
    pub enforce_display_settings: bool,
}

impl From<&GeneralConfig> for EmulatorSessionConfig {
    fn from(cfg: &GeneralConfig) -> Self {
        Self {
            emulator: cfg.emulator.clone(),
            install_dir: cfg.install_dir.clone(),
            adb_path: cfg.adb_path.clone(),
            shared_folder_path: cfg.shared_folder_path.clone(),
            instance: cfg.instance.clone(),
            profile_name: cfg.profile_name.clone(),
            package_name: cfg.package_name.clone(),
            auto_launch: cfg.auto_launch,
            input_mode: cfg.input_mode,
            skip_disk_screenshot: true,
            use_shared_folder_capture: false,
            headless: false,
            minitouch_bin: PathBuf::from(DEFAULT_LOCAL_MINITOUCH),
            expected_width: REQUIRED_SCREEN_WIDTH,
            expected_height: REQUIRED_SCREEN_HEIGHT,
            expected_dpi: REQUIRED_SCREEN_DPI,
            enforce_display_settings: true,
        }
    }
}

/// Ready-to-use emulator control + capture handle.
pub struct EmulatorSession {
    pub emulator: Box<dyn EmulatorControl>,
    pub capture: Box<dyn ScreenCapture>,
    pub package: String,
    pub screenshot_path: PathBuf,
    pub info: EmulatorInfo,
    pub paths: MuMuPaths,
    pub bluestacks: Option<(BlueStacksPaths, String)>,
}

/// Lightweight cached endpoint metadata from a previously verified emulator session.
/// Lets callers rebuild an [`EmulatorSession`] without repeating emulator/ADB/foreground checks.
#[derive(Debug, Clone)]
pub struct CachedEmulatorEndpoint {
    pub paths: MuMuPaths,
    pub info: EmulatorInfo,
    pub index: u32,
    pub package: String,
    pub shared_folder: PathBuf,
    pub screenshot_path: PathBuf,
    pub bluestacks: Option<(BlueStacksPaths, String)>,
}

impl CachedEmulatorEndpoint {
    pub fn from_session(session: &EmulatorSession, cfg: &EmulatorSessionConfig) -> Result<Self> {
        if let Some((ref bs_paths, ref bs_key)) = session.bluestacks {
            let shared_folder =
                resolve_bluestacks_shared_folder(bs_paths, &cfg.shared_folder_path);
            return Ok(Self {
                paths: session.paths.clone(),
                info: session.info.clone(),
                index: session.info.index,
                package: session.package.clone(),
                shared_folder,
                screenshot_path: session.screenshot_path.clone(),
                bluestacks: Some((bs_paths.clone(), bs_key.clone())),
            });
        }
        let index: u32 = cfg
            .instance
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid instance index '{}' (expected a number)", cfg.instance))?;
        let shared_folder =
            resolve_shared_folder(&session.paths, &cfg.shared_folder_path, &cfg.instance);
        Ok(Self {
            paths: session.paths.clone(),
            info: session.info.clone(),
            index,
            package: session.package.clone(),
            shared_folder,
            screenshot_path: session.screenshot_path.clone(),
            bluestacks: None,
        })
    }
}

/// Build an [`EmulatorSession`] directly from cached endpoint metadata (no ADB/emulator calls).
pub fn build_cached_session(
    endpoint: &CachedEmulatorEndpoint,
    cfg: &EmulatorSessionConfig,
) -> EmulatorSession {
    let shared_serial = Arc::new(RwLock::new(endpoint.info.serial.clone()));
    let mut emulator = build_control(&endpoint.paths, &endpoint.info)
        .with_touch_backend(to_touch_backend(cfg.input_mode), &cfg.minitouch_bin)
        .with_skip_disk_screenshot(cfg.skip_disk_screenshot)
        .with_shared_serial(Arc::clone(&shared_serial));
    if let Some((ref bs_paths, ref bs_key)) = endpoint.bluestacks {
        emulator = emulator.with_bluestacks_instance(
            bs_paths.clone(),
            bs_key.clone(),
            cfg.auto_launch,
        );
    } else {
        emulator = emulator.with_instance(endpoint.paths.clone(), endpoint.index, cfg.auto_launch);
    }

    let capture: Box<dyn ScreenCapture> = if cfg.use_shared_folder_capture {
        Box::new(SharedFolderCapture::new(endpoint.shared_folder.clone()))
    } else {
        Box::new(AdbMemoryCapture::with_shared_serial(
            &endpoint.paths.adb,
            shared_serial,
        ))
    };

    EmulatorSession {
        emulator: Box::new(emulator),
        capture,
        package: endpoint.package.clone(),
        screenshot_path: endpoint.screenshot_path.clone(),
        info: endpoint.info.clone(),
        paths: endpoint.paths.clone(),
        bluestacks: endpoint.bluestacks.clone(),
    }
}

fn to_touch_backend(mode: InputMode) -> TouchBackend {
    match mode {
        InputMode::Minitouch => TouchBackend::Minitouch,
        InputMode::LegacyAdb => TouchBackend::LegacyAdb,
    }
}

/// Check whether detected MuMu settings match the expected display width, height, and DPI.
pub fn display_matches(settings: &EmulatorSettings, cfg: &EmulatorSessionConfig) -> bool {
    settings.resolution_width == cfg.expected_width
        && settings.resolution_height == cfg.expected_height
        && settings.resolution_dpi == cfg.expected_dpi
}

/// Connect to a MuMu instance with full pre-flight checks:
/// 1. Detect instance state & display settings (`1080x760 @ 160 dpi`).
/// 2. If running with mismatched resolution/DPI, stop -> reconfigure -> restart.
/// 3. If stopped, reconfigure (if needed) -> launch (when `auto_launch` is true).
/// 4. Verify ADB connection & Android boot completion.
/// 5. Verify shared folder and launch/foreground the game.
pub async fn connect_mumu_session(cfg: &EmulatorSessionConfig) -> Result<EmulatorSession> {
    connect_mumu_session_with_progress(cfg, |_| {}).await
}

/// Same as [`connect_mumu_session`], emitting human-readable step updates via `on_progress`.
async fn connect_bluestacks_session_with_progress(
    cfg: &EmulatorSessionConfig,
    on_progress: impl Fn(&str) + Send + Sync,
) -> Result<EmulatorSession> {
    let report = |msg: &str| {
        tracing::info!("{}", msg);
        on_progress(msg);
    };

    report("Detecting BlueStacks 5 paths & bluestacks.conf...");
    let bs_paths = detect_bluestacks_paths(&cfg.install_dir, &cfg.adb_path)?;
    tracing::info!(
        "BlueStacks5 paths: hd_player={}, adb={}, conf={}",
        bs_paths.hd_player.display(),
        bs_paths.adb.display(),
        bs_paths.conf_path.display()
    );
    let (adb_enabled, inst, settings) = detect_bluestacks_settings(&bs_paths, &cfg.instance).await?;
    tracing::info!(
        "BlueStacks5 '{}' detected: index={}, state={:?}, display={}x{}@{}dpi, adb_enabled={}, adb_port={}",
        inst.key,
        inst.index,
        settings.state,
        settings.resolution_width,
        settings.resolution_height,
        settings.resolution_dpi,
        adb_enabled,
        inst.adb_port
    );
    let was_running = settings.state == EmulatorState::Running;
    let display_ok = !cfg.enforce_display_settings || display_matches(&settings, cfg);

    if !was_running && !cfg.auto_launch {
        return Err(anyhow::anyhow!(
            "BlueStacks5 instance '{}' belum berjalan dan auto_launch dimatikan",
            inst.key
        ));
    }

    if !display_ok || !adb_enabled {
        if was_running {
            report(&format!(
                "BlueStacks5 config mismatch ({}x{}@{}dpi, adb={}); menghentikan '{}'...",
                settings.resolution_width,
                settings.resolution_height,
                settings.resolution_dpi,
                adb_enabled,
                inst.key
            ));
            stop_bluestacks_instance(&inst.key).await?;
            wait_for_bluestacks_stopped(&bs_paths, &inst.key, Duration::from_secs(45)).await?;
            tokio::time::sleep(Duration::from_millis(800)).await;
        } else {
            report(&format!(
                "Mengatur BlueStacks5 '{}' ke {}x{} @ {} dpi & enable ADB...",
                inst.key, cfg.expected_width, cfg.expected_height, cfg.expected_dpi
            ));
        }
        set_bluestacks_resolution(
            &bs_paths,
            &inst.key,
            cfg.expected_width,
            cfg.expected_height,
            cfg.expected_dpi,
        )?;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    if !cfg.profile_name.trim().is_empty() {
        let target_name = format_emulator_instance_name(&cfg.emulator, inst.index, &cfg.profile_name);
        if inst.display_name.trim() != target_name {
            if !was_running || !display_ok || !adb_enabled {
                report(&format!(
                    "Renaming BlueStacks5 '{}' -> '{}'...",
                    inst.key, target_name
                ));
                if let Err(e) = set_bluestacks_display_name(&bs_paths, &inst.key, &target_name) {
                    tracing::warn!("Failed to auto-rename BlueStacks5 '{}': {}", inst.key, e);
                }
            } else {
                tracing::debug!(
                    "BlueStacks5 '{}' is running; skipping auto-rename '{}' -> '{}' (applies on next start)",
                    inst.key,
                    inst.display_name,
                    target_name
                );
            }
        }
    }

    if was_running && display_ok && adb_enabled {
        report("BlueStacks 5 sudah berjalan; memverifikasi ADB...");
    } else {
        report(&format!("Menjalankan BlueStacks5 '{}' & menunggu ADB...", inst.key));
    }
    let (inst_after, mut info) = match launch_bluestacks(&bs_paths, &inst.key, cfg.auto_launch).await {
        Ok(ok) => ok,
        Err(first_err) if cfg.auto_launch => {
            let mut last_err = first_err;
            let mut recovered = None;
            for attempt in 1..=MAX_ADB_RESTART_RETRIES {
                report(&format!(
                    "ADB BlueStacks5 '{}' gagal ({}); restart emulator ({}/{})...",
                    inst.key, last_err, attempt, MAX_ADB_RESTART_RETRIES
                ));
                if let Err(e) = stop_bluestacks_instance(&inst.key).await {
                    tracing::warn!("Failed to stop BlueStacks5 '{}' (attempt {}): {}", inst.key, attempt, e);
                }
                if let Err(e) = wait_for_bluestacks_stopped(&bs_paths, &inst.key, Duration::from_secs(45)).await {
                    tracing::warn!("BlueStacks5 '{}' wait_for_stopped failed (attempt {}): {}", inst.key, attempt, e);
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
                match launch_bluestacks(&bs_paths, &inst.key, true).await {
                    Ok(ok) => {
                        report(&format!(
                            "BlueStacks5 '{}' pulih & ADB siap setelah restart ke-{}.",
                            inst.key, attempt
                        ));
                        recovered = Some(ok);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
            }
            recovered.ok_or_else(|| {
                anyhow::anyhow!(
                    "ADB tetap gagal setelah {}x restart BlueStacks5 '{}': {}",
                    MAX_ADB_RESTART_RETRIES,
                    inst.key,
                    last_err
                )
            })?
        }
        Err(e) => return Err(e),
    };

    if cfg.enforce_display_settings {
        info.screen_size = (cfg.expected_width, cfg.expected_height);
    } else if inst_after.width > 0 && inst_after.height > 0 {
        info.screen_size = (inst_after.width, inst_after.height);
    }

    let package = if cfg.package_name.is_empty() {
        DEFAULT_PACKAGE.to_string()
    } else {
        cfg.package_name.clone()
    };

    report(&format!("Memastikan '{}' berjalan di foreground...", package));
    ensure_app_foreground(&bs_paths.adb, &info.serial, &package, Duration::from_secs(120)).await?;

    let shared = resolve_bluestacks_shared_folder(&bs_paths, &cfg.shared_folder_path);
    if cfg.use_shared_folder_capture {
        report("Memeriksa BlueStacks shared folder...");
        check_shared_folder(&shared)?;
    }
    let screenshot_path = shared.join("screenshot.png");

    let endpoint = CachedEmulatorEndpoint {
        paths: bs_paths.as_mumu_paths(),
        info,
        index: inst_after.index,
        package,
        shared_folder: shared,
        screenshot_path,
        bluestacks: Some((bs_paths, inst_after.key)),
    };
    let session = build_cached_session(&endpoint, cfg);
    report("BlueStacks 5, ADB, and game ready.");
    Ok(session)
}

pub async fn connect_mumu_session_with_progress(
    cfg: &EmulatorSessionConfig,
    on_progress: impl Fn(&str) + Send + Sync,
) -> Result<EmulatorSession> {
    let use_bs5 = is_bluestacks_emulator(&cfg.emulator)
        || (!cfg.install_dir.trim().is_empty()
            && std::path::Path::new(cfg.install_dir.trim())
                .join("HD-Player.exe")
                .exists());
    if use_bs5 {
        return connect_bluestacks_session_with_progress(cfg, on_progress).await;
    }

    let report = |msg: &str| {
        tracing::info!("{}", msg);
        on_progress(msg);
    };

    report("Detecting MuMu paths & instance settings...");
    let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
    tracing::info!(
        "MuMu paths: manager={}, adb={}",
        paths.mumu_manager.display(),
        paths.adb.display()
    );
    let index: u32 = cfg
        .instance
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid instance index '{}' (expected a number)", cfg.instance))?;

    let settings = detect_settings(&paths, index).await?;
    tracing::info!(
        "MuMu instance {} detected: state={:?}, display={}x{}@{}dpi, adb_serial={:?}",
        index,
        settings.state,
        settings.resolution_width,
        settings.resolution_height,
        settings.resolution_dpi,
        settings.adb_serial
    );
    let was_running = settings.state == EmulatorState::Running;
    let was_active = settings.state != EmulatorState::Stopped;
    let display_ok = !cfg.enforce_display_settings || display_matches(&settings, cfg);

    if !was_active && !cfg.auto_launch {
        return Err(anyhow::anyhow!(
            "instance {} is not running and auto_launch is disabled",
            index
        ));
    }

    if !display_ok {
        if was_active {
            report(&format!(
                "Display mismatch ({}x{}@{}dpi != {}x{}@{}dpi); stopping instance {}...",
                settings.resolution_width,
                settings.resolution_height,
                settings.resolution_dpi,
                cfg.expected_width,
                cfg.expected_height,
                cfg.expected_dpi,
                index
            ));
            stop_instance(&paths, index).await?;
            wait_for_stopped(&paths, index, Duration::from_secs(60)).await?;
            tokio::time::sleep(Duration::from_millis(1000)).await;
        } else {
            report(&format!(
                "Configuring instance {} to {}x{} @ {} dpi before launch...",
                index, cfg.expected_width, cfg.expected_height, cfg.expected_dpi
            ));
        }

        set_resolution(
            &paths,
            index,
            cfg.expected_width,
            cfg.expected_height,
            cfg.expected_dpi,
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    if !cfg.profile_name.trim().is_empty() {
        let target_name = format_emulator_instance_name(&cfg.emulator, index, &cfg.profile_name);
        if settings.name.trim() != target_name {
            report(&format!(
                "Renaming MuMu instance {} -> '{}'...",
                index, target_name
            ));
            if let Err(e) = crate::settings::rename_instance(&paths, index, &target_name).await {
                tracing::warn!("Failed to auto-rename MuMu instance {}: {}", index, e);
            }
        }
    }

    if was_running && display_ok {
        report("Emulator already running with valid display; verifying ADB...");
    } else {
        report(&format!("Starting MuMu instance {} & waiting for ADB...", index));
    }
    let mut info = match launch_mumu(&paths, index, true).await {
        Ok(ok) => ok,
        Err(first_err) if cfg.auto_launch => {
            let mut last_err = first_err;
            let mut recovered = None;
            for attempt in 1..=MAX_ADB_RESTART_RETRIES {
                report(&format!(
                    "ADB MuMu instance {} gagal ({}); restart emulator ({}/{})...",
                    index, last_err, attempt, MAX_ADB_RESTART_RETRIES
                ));
                if let Err(e) = stop_instance(&paths, index).await {
                    tracing::warn!("Failed to stop MuMu instance {} (attempt {}): {}", index, attempt, e);
                }
                if let Err(e) = wait_for_stopped(&paths, index, Duration::from_secs(45)).await {
                    tracing::warn!("MuMu instance {} wait_for_stopped failed (attempt {}): {}", index, attempt, e);
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
                match launch_mumu(&paths, index, true).await {
                    Ok(ok) => {
                        report(&format!(
                            "MuMu instance {} pulih & ADB siap setelah restart ke-{}.",
                            index, attempt
                        ));
                        recovered = Some(ok);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
            }
            recovered.ok_or_else(|| {
                anyhow::anyhow!(
                    "ADB tetap gagal setelah {}x restart MuMu instance {}: {}",
                    MAX_ADB_RESTART_RETRIES,
                    index,
                    last_err
                )
            })?
        }
        Err(e) => return Err(e),
    };

    if cfg.headless {
        report("Headless mode: menyembunyikan window MuMu...");
        if let Err(e) = crate::window::hide_window(&paths, index).await {
            tracing::warn!("Headless mode: failed hide_window for instance {}: {}", index, e);
        }
    }

    if cfg.enforce_display_settings {
        info.screen_size = (cfg.expected_width, cfg.expected_height);
    } else if settings.resolution_width > 0 && settings.resolution_height > 0 {
        info.screen_size = (settings.resolution_width, settings.resolution_height);
    }

    let package = if cfg.package_name.is_empty() {
        DEFAULT_PACKAGE.to_string()
    } else {
        cfg.package_name.clone()
    };

    let _ = crate::app::kill_mumu_store(&paths.adb, &info.serial).await;

    report(&format!("Ensuring '{}' is running in foreground...", package));
    ensure_app_foreground(&paths.adb, &info.serial, &package, Duration::from_secs(120)).await?;

    report("Checking shared folder...");
    let shared = resolve_shared_folder(&paths, &cfg.shared_folder_path, &cfg.instance);
    check_shared_folder(&shared)?;
    let screenshot_path = shared.join("screenshot.png");

    let endpoint = CachedEmulatorEndpoint {
        paths,
        info,
        index,
        package,
        shared_folder: shared,
        screenshot_path,
        bluestacks: None,
    };
    let session = build_cached_session(&endpoint, cfg);
    report("Emulator, ADB, and game ready.");
    Ok(session)
}

/// Format canonical emulator instance name: `MuMu<idx>-<profile>` or `BS<idx>-<profile>`.
pub fn format_emulator_instance_name(
    emulator: &str,
    instance_index: u32,
    profile_name: &str,
) -> String {
    let prefix = if is_bluestacks_emulator(emulator) {
        "BS"
    } else {
        "MuMu"
    };
    let clean_prof: String = profile_name
        .trim()
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n'))
        .collect();
    if clean_prof.is_empty() {
        format!("{}{}", prefix, instance_index)
    } else {
        format!("{}{}-{}", prefix, instance_index, clean_prof)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_emulator_instance_name_matches_expected_format() {
        assert_eq!(
            format_emulator_instance_name("MuMu", 1, "xbemod2"),
            "MuMu1-xbemod2"
        );
        assert_eq!(
            format_emulator_instance_name("bs5", 1, "Akun2"),
            "BS1-Akun2"
        );
        assert_eq!(
            format_emulator_instance_name("BlueStacks5", 0, " "),
            "BS0"
        );
    }

    #[test]
    fn session_config_defaults_to_1080x760_160dpi() {
        let gen = GeneralConfig::default();
        let cfg = EmulatorSessionConfig::from(&gen);
        assert_eq!(cfg.expected_width, 1080);
        assert_eq!(cfg.expected_height, 760);
        assert_eq!(cfg.expected_dpi, 160);
        assert!(cfg.enforce_display_settings);
    }

    #[test]
    fn display_matches_checks_width_height_and_dpi() {
        let cfg = EmulatorSessionConfig::from(&GeneralConfig::default());
        let mut s = EmulatorSettings::default();
        s.resolution_width = 1080;
        s.resolution_height = 760;
        s.resolution_dpi = 160;
        assert!(display_matches(&s, &cfg));

        s.resolution_width = 860;
        assert!(!display_matches(&s, &cfg));

        s.resolution_width = 1080;
        s.resolution_dpi = 240;
        assert!(!display_matches(&s, &cfg));
    }
}

