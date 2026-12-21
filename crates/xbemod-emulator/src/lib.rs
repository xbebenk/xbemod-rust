//! MuMu 12 & BlueStacks 5 emulator control via ADB, minitouch, shared folder, and WinAPI.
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
/// Isolated ADB server port used when falling back to BlueStacks `HD-Adb.exe`
/// so it never collides with MuMu's `adb.exe` on port 5039.
pub const BLUESTACKS_ADB_SERVER_PORT: &str = "5041";

/// Return the default ADB server port (`XBEMOD_ADB_SERVER_PORT`, else `ANDROID_ADB_SERVER_PORT`, else `5039`).
pub fn adb_server_port() -> String {
    env_adb_server_port().unwrap_or_else(|| DEFAULT_ADB_SERVER_PORT.to_string())
}

fn env_adb_server_port() -> Option<String> {
    std::env::var("XBEMOD_ADB_SERVER_PORT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("ANDROID_ADB_SERVER_PORT")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
}

fn default_port_for_adb_path(adb: &Path) -> &'static str {
    let file_lower = adb
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let full_lower = adb.to_string_lossy().to_ascii_lowercase();
    if file_lower == "hd-adb.exe" || full_lower.contains("bluestacks") {
        BLUESTACKS_ADB_SERVER_PORT
    } else {
        DEFAULT_ADB_SERVER_PORT
    }
}

/// Return the ADB server port for a specific `adb` binary path.
/// Honors `XBEMOD_ADB_SERVER_PORT` / `ANDROID_ADB_SERVER_PORT` if set; otherwise isolates
/// BlueStacks `HD-Adb.exe` on `5041` and uses `5039` for MuMu / shared Google SDK `adb.exe`.
pub fn adb_server_port_for(adb: &std::ffi::OsStr) -> String {
    env_adb_server_port().unwrap_or_else(|| default_port_for_adb_path(Path::new(adb)).to_string())
}

/// Locate a shared standard Google SDK `adb.exe` (when present) in explicit safe locations:
/// 1. `<CWD>/tools/adb/adb.exe`
/// 2. `<exe_dir>/tools/adb/adb.exe`
/// 3. `%LOCALAPPDATA%/Android/Sdk/platform-tools/adb.exe`
pub fn resolve_shared_adb_exe() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.push(PathBuf::from("tools").join("adb").join(exe_name));
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            candidates.push(dir.join("tools").join("adb").join(exe_name));
        }
    }
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local_app)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join(exe_name),
        );
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Build an async `tokio::process::Command` for `adb` bound to its isolated ADB server port.
pub fn adb_command(adb: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let adb_ref = adb.as_ref();
    let mut cmd = tokio::process::Command::new(adb_ref);
    cmd.kill_on_drop(true);
    cmd.env("ANDROID_ADB_SERVER_PORT", adb_server_port_for(adb_ref));
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

/// Build a sync `std::process::Command` for `adb` bound to its isolated ADB server port.
pub fn adb_std_command(adb: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let adb_ref = adb.as_ref();
    let mut cmd = std::process::Command::new(adb_ref);
    cmd.env("ANDROID_ADB_SERVER_PORT", adb_server_port_for(adb_ref));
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

    #[test]
    fn isolates_bluestacks_adb_server_port() {
        assert_eq!(
            default_port_for_adb_path(Path::new(r"C:\Program Files\BlueStacks_nxt\HD-Adb.exe")),
            BLUESTACKS_ADB_SERVER_PORT
        );
        assert_eq!(
            default_port_for_adb_path(Path::new(r"C:\Program Files\BlueStacks_nxt\adb.exe")),
            BLUESTACKS_ADB_SERVER_PORT
        );
        assert_eq!(
            default_port_for_adb_path(Path::new(r"C:\bot\tools\adb\adb.exe")),
            DEFAULT_ADB_SERVER_PORT
        );
        assert_eq!(
            default_port_for_adb_path(Path::new(r"C:\Program Files\Netease\MuMu\shell\adb.exe")),
            DEFAULT_ADB_SERVER_PORT
        );
    }
}


