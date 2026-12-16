//! MuMu-first emulator control via ADB + shared folder + DXGI/WinAPI.
//!
//! Provides a unified EmulatorControl trait with MuMu-specific implementations,
//! plus instance detection, launch, ADB connect, and shared-folder checks.

mod app;
pub mod bluestacks;
pub mod capture;
pub mod detect;
pub mod launch;
mod minitouch;
pub mod mumu_adb;
pub mod session;
pub mod settings;
pub mod shared;
pub mod window;

pub use app::{pull_shared_prefs, push_shared_prefs, DEFAULT_PACKAGE};
pub use capture::{AdbCapture, AdbMemoryCapture};
pub use bluestacks::{
    detect_bluestacks_paths, is_bluestacks_emulator, list_bluestacks_instances,
    resolve_bluestacks_shared_folder, BlueStacksPaths,
};
pub use detect::{detect_mumu_paths, detect_running_mumu, list_mumu_instances};
pub use launch::{build_control, launch_mumu, set_window, stop_instance, verify_adb_ready, wait_for_stopped};
pub use mumu_adb::MuMuAdbControl;
pub use session::{
    build_cached_session, connect_mumu_session, connect_mumu_session_with_progress,
    display_matches, CachedEmulatorEndpoint, EmulatorSession, EmulatorSessionConfig,
    REQUIRED_SCREEN_DPI, REQUIRED_SCREEN_HEIGHT, REQUIRED_SCREEN_WIDTH,
};
pub use settings::{
    detect_settings, get_all_settings, get_setting, get_version, rename_instance, set_density,
    set_font_scale, set_renderer, set_resolution, set_settings, EmulatorSettings, RendererMode,
};
pub use shared::{check_shared_folder, resolve_shared_folder};
pub use window::{get_window_rect, hide_window, is_window_visible, set_window_visible, show_window, WindowRect};

/// Dedicated ADB server port used by `xbemod-rust` so its daemon never collides
/// with port 5037 used by other tools (e.g. MyBot.run or older adb binaries).
pub const DEFAULT_ADB_SERVER_PORT: &str = "5039";

/// Return the ADB server port (`XBEMOD_ADB_SERVER_PORT`, else `ANDROID_ADB_SERVER_PORT`, else `5039`).
pub fn adb_server_port() -> String {
    std::env::var("XBEMOD_ADB_SERVER_PORT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("ANDROID_ADB_SERVER_PORT")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_ADB_SERVER_PORT.to_string())
}

/// Build an async `tokio::process::Command` for `adb` bound to our isolated ADB server port.
pub fn adb_command(adb: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(adb);
    cmd.env("ANDROID_ADB_SERVER_PORT", adb_server_port());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

/// Build a sync `std::process::Command` for `adb` bound to our isolated ADB server port.
pub fn adb_std_command(adb: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(adb);
    cmd.env("ANDROID_ADB_SERVER_PORT", adb_server_port());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

use async_trait::async_trait;
use std::path::{Path, PathBuf};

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
    /// Execute raw touch script lines (e.g. multi-touch pinch or calibrated drag).
    async fn run_touch_script(&self, _script: &str) -> anyhow::Result<()> {
        anyhow::bail!("run_touch_script is not supported by this emulator backend")
    }
    /// Perform a two-finger pinch-in (zoom out) gesture (`fine = true` for smaller step).
    async fn zoom_out(&self, _fine: bool) -> anyhow::Result<()> {
        anyhow::bail!("zoom_out is not supported by this emulator backend")
    }
    /// Perform a two-finger pinch-out (zoom in) gesture (`fine = true` for smaller step).
    async fn zoom_in(&self, _fine: bool) -> anyhow::Result<()> {
        anyhow::bail!("zoom_in is not supported by this emulator backend")
    }
    /// Active device/emulator identifier (if applicable).
    fn serial(&self) -> &str {
        ""
    }
    /// Active emulator instance index (if applicable).
    fn instance_index(&self) -> Option<u32> {
        None
    }
    /// Detect detailed emulator settings for logging/diagnostics.
    async fn detect_info(&self) -> anyhow::Result<Option<EmulatorSettings>> {
        Ok(None)
    }
    /// Ensure emulator instance is running (relaunch if needed).
    async fn ensure_ready(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    /// Force relaunch of the emulator instance and reconnect.
    async fn relaunch(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    /// Ensure `package` is running in foreground; returns `true` if it had to launch/focus it.
    async fn ensure_app_running(&self, _package: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
    /// Force-stop and relaunch `package` (recover when the game process is alive but frozen).
    async fn restart_app(&self, _package: &str) -> anyhow::Result<()> {
        Ok(())
    }
    /// Best-effort cleanup of background emulator ad/store processes (e.g. `com.mumu.store`).
    async fn dismiss_emulator_ads(&self) -> anyhow::Result<bool> {
        Ok(false)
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
            screen_size: (1080, 760),
            is_running: true,
            state: EmulatorState::Running,
        };
        assert_eq!(info.screen_size, (1080, 760));
        assert!(info.is_running);
    }
}


