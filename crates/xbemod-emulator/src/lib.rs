//! MuMu-first emulator control via ADB + shared folder + DXGI/WinAPI.
//!
//! Provides a unified EmulatorControl trait with MuMu-specific implementations,
//! plus instance detection, launch, ADB connect, and shared-folder checks.

//#![warn(missing_docs)]

pub mod app;
pub mod capture;
pub mod detect;
pub mod launch;
pub mod minitouch;
pub mod mumu_adb;
pub mod settings;
pub mod shared;
pub mod window;

pub use app::{ensure_app_foreground, get_pid, is_foreground, launch_app, DEFAULT_PACKAGE};
pub use capture::{AdbCapture, AdbMemoryCapture};

pub use detect::{detect_mumu_paths, detect_running_mumu, list_mumu_instances};
pub use launch::{build_control, launch_mumu, set_window, stop_instance};
pub use minitouch::{push_binary, run_script, MINITOUCH_REMOTE_PATH};
pub use mumu_adb::MuMuAdbControl;
pub use settings::{
    detect_settings, get_all_settings, get_setting, get_version, rename_instance, set_density,
    set_font_scale, set_renderer, set_resolution, set_settings, EmulatorSettings, RendererMode,
};
pub use shared::{check_shared_folder, resolve_shared_folder};
pub use window::{get_window_rect, WindowRect};

use async_trait::async_trait;
use std::path::{Path, PathBuf};

pub use minitouch::{
    adjust_click_coordinates, build_drag_script, build_drag_script_with_delay, MinitouchCaps, MinitouchDaemon
};

/// Abstract emulator control interface.
#[async_trait]
pub trait EmulatorControl: Send + Sync {
    /// Tap at screen coordinates.
    async fn tap(&self, x: i32, y: i32) -> anyhow::Result<()>;
    /// Swipe from (x1,y1) to (x2,y2) over duration_ms.
    async fn swipe(&self, x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u32) -> anyhow::Result<()>;
    /// Type text into the focused field.
    async fn type_text(&self, text: &str) -> anyhow::Result<()>;
    /// Send an Android keyevent keycode.
    async fn key_event(&self, keycode: i32) -> anyhow::Result<()>;
    /// Get emulator screen resolution.
    fn get_screen_size(&self) -> (u32, u32);
    /// Whether the emulator window is in the foreground.
    fn is_foreground(&self) -> bool;
    /// Take a screenshot and save it to a file path. Returns the path saved.
    async fn take_screenshot(&self, save_path: &Path) -> anyhow::Result<PathBuf>;
    /// Execute raw minitouch script lines (e.g. multi-touch pinch or calibrated drag).
    async fn run_touch_script(&self, _script: &str) -> anyhow::Result<()> {
        anyhow::bail!("run_touch_script is not supported by this emulator backend")
    }
}

/// Touch injection backend for [`MuMuAdbControl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchBackend {
    /// Persistent minitouch socket daemon (`localabstract` + `adb forward`).
    #[default]
    Minitouch,
    /// Legacy `adb shell input tap/swipe`.
    LegacyAdb,
}

/// Runtime state of an emulator instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmulatorState {
    /// Instance is running.
    Running,
    /// Instance is stopped.
    Stopped,
    /// State could not be determined.
    #[default]
    Unknown,
}

/// Information about a detected emulator instance.
#[derive(Debug, Clone)]
pub struct EmulatorInfo {
    /// Instance index (vms index, e.g. 0,1,3).
    pub index: u32,
    /// Instance name (e.g. "MuMuPlayerGlobal-12.0-0").
    pub name: String,
    /// ADB device serial (e.g. "127.0.0.1:5555").
    pub serial: String,
    /// ADB host port for this instance.
    pub adb_port: u16,
    /// Cached screen resolution.
    pub screen_size: (u32, u32),
    /// Whether the instance is running.
    pub is_running: bool,
    /// Explicit runtime state.
    pub state: EmulatorState,
}

/// Resolved MuMu installation paths.
#[derive(Debug, Clone)]
pub struct MuMuPaths {
    /// Install root directory.
    pub install_dir: PathBuf,
    /// Path to MuMuManager.exe.
    pub mumu_manager: PathBuf,
    /// Path to adb.exe.
    pub adb: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emulator_info_default() {
        let info = EmulatorInfo {
            index: 0,
            name: "MuMuPlayerGlobal-12.0-0".to_string(),
            serial: "127.0.0.1:5555".to_string(),
            adb_port: 5555,
            screen_size: (860, 676),
            is_running: true,
            state: EmulatorState::Running,
        };
        assert_eq!(info.screen_size, (860, 676));
        assert!(info.is_running);
    }
}