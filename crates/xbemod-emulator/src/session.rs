//! Unified MuMu session builder (launch, app foreground, shared folder, control & capture).

use crate::app::{ensure_app_foreground, DEFAULT_PACKAGE};
use crate::capture::AdbMemoryCapture;
use crate::detect::detect_mumu_paths;
use crate::launch::{build_control, launch_mumu};
use crate::minitouch::DEFAULT_LOCAL_MINITOUCH;
use crate::shared::{check_shared_folder, resolve_shared_folder};
use crate::{EmulatorControl, EmulatorInfo, MuMuPaths, TouchBackend};
use anyhow::Result;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use xbemod_common::{GeneralConfig, InputMode};
use xbemod_vision::{ScreenCapture, SharedFolderCapture};

/// Configuration needed to establish an emulator session.
#[derive(Debug, Clone)]
pub struct EmulatorSessionConfig {
    pub install_dir: String,
    pub adb_path: String,
    pub shared_folder_path: Option<PathBuf>,
    pub instance: String,
    pub package_name: String,
    pub auto_launch: bool,
    pub input_mode: InputMode,
    pub skip_disk_screenshot: bool,
    pub use_shared_folder_capture: bool,
    pub minitouch_bin: PathBuf,
}

impl From<&GeneralConfig> for EmulatorSessionConfig {
    fn from(cfg: &GeneralConfig) -> Self {
        Self {
            install_dir: cfg.install_dir.clone(),
            adb_path: cfg.adb_path.clone(),
            shared_folder_path: cfg.shared_folder_path.clone(),
            instance: cfg.instance.clone(),
            package_name: cfg.package_name.clone(),
            auto_launch: cfg.auto_launch,
            input_mode: cfg.input_mode,
            skip_disk_screenshot: true,
            use_shared_folder_capture: false,
            minitouch_bin: PathBuf::from(DEFAULT_LOCAL_MINITOUCH),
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
}

fn to_touch_backend(mode: InputMode) -> TouchBackend {
    match mode {
        InputMode::Minitouch => TouchBackend::Minitouch,
        InputMode::LegacyAdb => TouchBackend::LegacyAdb,
    }
}

/// Connect to a MuMu instance, ensure the game is foregrounded, and build control + capture.
pub async fn connect_mumu_session(cfg: &EmulatorSessionConfig) -> Result<EmulatorSession> {
    let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
    let index: u32 = cfg
        .instance
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid instance index '{}' (expected a number)", cfg.instance))?;

    let info = launch_mumu(&paths, index, cfg.auto_launch).await?;

    let package = if cfg.package_name.is_empty() {
        DEFAULT_PACKAGE.to_string()
    } else {
        cfg.package_name.clone()
    };
    ensure_app_foreground(&paths.adb, &info.serial, &package, Duration::from_secs(120)).await?;

    let shared = resolve_shared_folder(&paths, &cfg.shared_folder_path, &cfg.instance);
    check_shared_folder(&shared)?;
    let screenshot_path = shared.join("screenshot.png");

    let shared_serial = Arc::new(RwLock::new(info.serial.clone()));
    let emulator = build_control(&paths, &info)
        .with_touch_backend(to_touch_backend(cfg.input_mode), &cfg.minitouch_bin)
        .with_skip_disk_screenshot(cfg.skip_disk_screenshot)
        .with_instance(paths.clone(), index, cfg.auto_launch)
        .with_shared_serial(Arc::clone(&shared_serial));

    let capture: Box<dyn ScreenCapture> = if cfg.use_shared_folder_capture {
        Box::new(SharedFolderCapture::new(shared))
    } else {
        Box::new(AdbMemoryCapture::with_shared_serial(
            &paths.adb,
            shared_serial,
        ))
    };

    Ok(EmulatorSession {
        emulator: Box::new(emulator),
        capture,
        package,
        screenshot_path,
        info,
        paths,
    })
}