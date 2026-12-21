//! MuMu ADB-based control (primary implementation).
//!
//! Communicates with MuMu via `adb` executable and persistent minitouch daemon.

use crate::bluestacks::{
    detect_bluestacks_settings, launch_bluestacks, stop_bluestacks_instance,
    wait_for_bluestacks_stopped, BlueStacksPaths,
};
use crate::minitouch::{MinitouchDaemon, DEFAULT_LOCAL_MINITOUCH};
use crate::{EmulatorControl, EmulatorSettings, MuMuPaths, TouchBackend};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

static EMBEDDED_ZOOM_OUT: &str = include_str!("../../../tools/minitouch/ZoomOut.MuMu.minitouch");
static EMBEDDED_ZOOM_OUT_FINE: &str = include_str!("../../../tools/minitouch/ZoomOutFine.MuMu.minitouch");

/// MuMu emulator controlled through ADB + minitouch daemon.
pub struct MuMuAdbControl {
    /// ADB device serial (e.g. "127.0.0.1:7555").
    pub serial: String,
    /// Path to adb executable.
    pub adb_path: PathBuf,
    /// Cached screen resolution.
    pub screen_size: (u32, u32),
    /// Active touch backend (`Minitouch` or `LegacyAdb`).
    pub touch_backend: TouchBackend,
    /// Persistent minitouch socket daemon client.
    pub minitouch: MinitouchDaemon,
    skip_disk_screenshot: bool,
    minitouch_bin: PathBuf,
    paths: Option<MuMuPaths>,
    instance_index: Option<u32>,
    bs_target: Option<(BlueStacksPaths, String)>,
    auto_launch: bool,
    shared_serial: Arc<RwLock<String>>,
    minitouch_fallback_legacy: AtomicBool,
}

impl MuMuAdbControl {
    pub fn new(serial: impl Into<String>, adb_path: impl Into<PathBuf>) -> Self {
        let serial = serial.into();
        let adb_path = adb_path.into();
        let minitouch_bin = PathBuf::from(DEFAULT_LOCAL_MINITOUCH);
        let minitouch = MinitouchDaemon::new(&adb_path, &serial, &minitouch_bin);
        let shared_serial = Arc::new(RwLock::new(serial.clone()));
        Self {
            serial,
            adb_path,
            screen_size: (1080, 760),
            touch_backend: TouchBackend::Minitouch,
            minitouch,
            skip_disk_screenshot: false,
            minitouch_bin,
            paths: None,
            instance_index: None,
            bs_target: None,
            auto_launch: true,
            shared_serial,
            minitouch_fallback_legacy: AtomicBool::new(false),
        }
    }

    pub fn with_skip_disk_screenshot(mut self, skip: bool) -> Self {
        self.skip_disk_screenshot = skip;
        self
    }

    /// Configure the touch backend and local minitouch binary path.
    pub fn with_touch_backend(
        mut self,
        backend: TouchBackend,
        minitouch_bin: impl Into<PathBuf>,
    ) -> Self {
        let bin = minitouch_bin.into();
        self.touch_backend = backend;
        self.minitouch = MinitouchDaemon::new(&self.adb_path, &self.serial, &bin)
            .with_rotate_90(self.bs_target.is_none());
        self.minitouch_bin = bin;
        self
    }

    /// Attach MuMu installation paths & instance index for health-check & relaunch.
    pub fn with_instance(
        mut self,
        paths: MuMuPaths,
        index: u32,
        auto_launch: bool,
    ) -> Self {
        self.paths = Some(paths);
        self.instance_index = Some(index);
        self.auto_launch = auto_launch;
        self.minitouch.set_rotate_90(true);
        self
    }

    /// Attach BlueStacks 5 installation paths & instance key for health-check & relaunch.
    pub fn with_bluestacks_instance(
        mut self,
        paths: BlueStacksPaths,
        instance_key: impl Into<String>,
        auto_launch: bool,
    ) -> Self {
        self.bs_target = Some((paths, instance_key.into()));
        self.auto_launch = auto_launch;
        self.minitouch.set_rotate_90(false);
        self
    }

    /// Share the active serial with capture backend so relaunches stay in sync.
    pub fn with_shared_serial(mut self, shared_serial: Arc<RwLock<String>>) -> Self {
        self.shared_serial = shared_serial;
        self
    }

    /// Run an adb shell command and return stdout.
    async fn adb_shell(&self, cmd: &str) -> anyhow::Result<String> {
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            crate::adb_command(&self.adb_path)
                .arg("-s")
                .arg(&self.serial)
                .arg("shell")
                .arg(cmd)
                .output(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("adb shell timed out after 15s: {}", cmd))?
        .map_err(|e| anyhow::anyhow!("adb shell failed: {}", e))?;
        if !output.status.success() {
            return Err(anyhow::anyhow!(
                "adb shell returned non-zero: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}

#[async_trait]
impl EmulatorControl for MuMuAdbControl {
    async fn tap(&self, x: i32, y: i32) -> anyhow::Result<()> {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] tap ({}, {})", x, y);
        }
        let use_legacy = self.touch_backend == TouchBackend::LegacyAdb
            || self.minitouch_fallback_legacy.load(Ordering::Relaxed);
        if use_legacy {
            self.adb_shell(&format!("input tap {} {}", x, y)).await?;
            return Ok(());
        }
        match self.minitouch.tap(x, y).await {
            Ok(()) => Ok(()),
            Err(e) if self.bs_target.is_some() => {
                if !self.minitouch_fallback_legacy.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        "BlueStacks5 minitouch tidak tersedia ({}); otomatis fallback ke LegacyAdb",
                        e
                    );
                }
                self.adb_shell(&format!("input tap {} {}", x, y)).await?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    async fn swipe(
        &self,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u32,
    ) -> anyhow::Result<()> {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] swipe ({}, {}) -> ({}, {}) dur={}ms", x1, y1, x2, y2, duration_ms);
        }
        let use_legacy = self.touch_backend == TouchBackend::LegacyAdb
            || self.minitouch_fallback_legacy.load(Ordering::Relaxed);
        if use_legacy {
            self.adb_shell(&format!(
                "input swipe {} {} {} {} {}",
                x1, y1, x2, y2, duration_ms
            ))
            .await?;
            return Ok(());
        }
        match self.minitouch.swipe(x1, y1, x2, y2, duration_ms).await {
            Ok(()) => Ok(()),
            Err(e) if self.bs_target.is_some() => {
                if !self.minitouch_fallback_legacy.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        "BlueStacks5 minitouch tidak tersedia ({}); otomatis fallback ke LegacyAdb",
                        e
                    );
                }
                self.adb_shell(&format!(
                    "input swipe {} {} {} {} {}",
                    x1, y1, x2, y2, duration_ms
                ))
                .await?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    async fn run_touch_script(&self, script: &str) -> anyhow::Result<()> {
        self.minitouch.send_script(script).await
    }

    async fn zoom_out(&self, fine: bool) -> anyhow::Result<()> {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] zoom_out (fine={})", fine);
        }
        if self.bs_target.is_some() {
            return self.minitouch.pinch_zoom_out(fine).await;
        }
        let preset_name = if fine {
            "ZoomOutFine.MuMu.minitouch"
        } else {
            "ZoomOut.MuMu.minitouch"
        };
        let preset_path = Path::new("tools").join("minitouch").join(preset_name);
        let script = match std::fs::read_to_string(&preset_path) {
            Ok(s) => s,
            Err(e) => {
                tracing::debug!(
                    "zoom_out: preset {} tidak terbaca ({}), pakai preset embedded",
                    preset_path.display(),
                    e
                );
                if fine {
                    EMBEDDED_ZOOM_OUT_FINE.to_string()
                } else {
                    EMBEDDED_ZOOM_OUT.to_string()
                }
            }
        };
        self.minitouch.send_script(&script).await
    }

    async fn zoom_in(&self, fine: bool) -> anyhow::Result<()> {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] zoom_in (fine={})", fine);
        }
        self.minitouch.pinch_zoom_in(fine).await
    }

    async fn type_text(&self, text: &str) -> anyhow::Result<()> {
        let encoded = text.replace(' ', "%s");
        self.adb_shell(&format!("input text '{}'", encoded)).await?;
        Ok(())
    }

    async fn key_event(&self, keycode: i32) -> anyhow::Result<()> {
        if xbemod_common::debug_flags().is_click() {
            tracing::info!("[CLICK] key_event code={}", keycode);
        }
        self.adb_shell(&format!("input keyevent {}", keycode)).await?;
        Ok(())
    }

    fn get_screen_size(&self) -> (u32, u32) {
        self.screen_size
    }

    fn is_foreground(&self) -> bool {
        true
    }

    fn serial(&self) -> &str {
        &self.serial
    }

    fn instance_index(&self) -> Option<u32> {
        self.instance_index
    }

    async fn detect_info(&self) -> anyhow::Result<Option<EmulatorSettings>> {
        if let Some((bs_paths, key)) = &self.bs_target {
            let (_, _, settings) = detect_bluestacks_settings(bs_paths, key).await?;
            return Ok(Some(settings));
        }
        if let (Some(paths), Some(index)) = (&self.paths, self.instance_index) {
            Ok(Some(crate::detect_settings(paths, index).await?))
        } else {
            Ok(None)
        }
    }

    async fn ensure_ready(&mut self) -> anyhow::Result<()> {
        if let Some((bs_paths, key)) = self.bs_target.clone() {
            let emu_running = match detect_bluestacks_settings(&bs_paths, &key).await {
                Ok((_, _, s)) => s.state == crate::EmulatorState::Running,
                Err(_) => false,
            };
            if !emu_running {
                self.relaunch().await?;
            } else if !self.serial.is_empty() {
                let state_ok = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    crate::adb_command(&self.adb_path)
                        .args(["-s", &self.serial, "get-state"])
                        .output(),
                )
                .await
                .ok()
                .and_then(|r| r.ok())
                .map(|o| {
                    o.status.success()
                        && String::from_utf8_lossy(&o.stdout).trim() == "device"
                })
                .unwrap_or(false);
                if !state_ok {
                    tracing::warn!(
                        "BlueStacks5 ADB connection to {} lost on port {}; reconnecting...",
                        self.serial,
                        crate::adb_server_port_for(self.adb_path.as_os_str())
                    );
                    let compat = bs_paths.as_mumu_paths();
                    if let Err(e) = crate::verify_adb_ready(
                        &compat,
                        &self.serial,
                        std::time::Duration::from_secs(10),
                    )
                    .await
                    {
                        tracing::warn!("BlueStacks5 ADB reconnect failed ({}); relaunching...", e);
                        self.relaunch().await?;
                    }
                }
            }
            return Ok(());
        }
        if let (Some(paths), Some(index)) = (self.paths.clone(), self.instance_index) {
            let emu_running = match crate::detect_settings(&paths, index).await {
                Ok(s) => s.state == crate::EmulatorState::Running,
                Err(_) => false,
            };
            if !emu_running {
                self.relaunch().await?;
            } else if !self.serial.is_empty() {
                let state_ok = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    crate::adb_command(&self.adb_path)
                        .args(["-s", &self.serial, "get-state"])
                        .output(),
                )
                .await
                .ok()
                .and_then(|r| r.ok())
                .map(|o| {
                    o.status.success()
                        && String::from_utf8_lossy(&o.stdout).trim() == "device"
                })
                .unwrap_or(false);
                if !state_ok {
                    tracing::warn!(
                        "ADB connection to {} lost on port {}; reconnecting...",
                        self.serial,
                        crate::adb_server_port_for(self.adb_path.as_os_str())
                    );
                    if let Err(e) = crate::verify_adb_ready(
                        &paths,
                        &self.serial,
                        std::time::Duration::from_secs(10),
                    )
                    .await
                    {
                        tracing::warn!("ADB reconnect failed ({}); relaunching...", e);
                        self.relaunch().await?;
                    }
                }
            }
            if !self.serial.is_empty() {
                let _ = crate::app::kill_mumu_store(&self.adb_path, &self.serial).await;
            }
        }
        Ok(())
    }

    async fn relaunch(&mut self) -> anyhow::Result<()> {
        if let Some((bs_paths, key)) = self.bs_target.clone() {
            let currently_running = matches!(
                detect_bluestacks_settings(&bs_paths, &key).await,
                Ok((_, _, s)) if s.state == crate::EmulatorState::Running
            );
            if currently_running {
                tracing::warn!(
                    "BlueStacks5 '{}' masih running saat relaunch; shutting down dulu...",
                    key
                );
                let _ = stop_bluestacks_instance(&key).await;
                let _ = wait_for_bluestacks_stopped(
                    &bs_paths,
                    &key,
                    std::time::Duration::from_secs(30),
                )
                .await;
            }
            let (_, info) = launch_bluestacks(&bs_paths, &key, self.auto_launch).await?;
            self.serial = info.serial.clone();
            if let Ok(mut guard) = self.shared_serial.write() {
                *guard = info.serial.clone();
            }
            self.minitouch =
                MinitouchDaemon::new(&self.adb_path, &self.serial, &self.minitouch_bin)
                    .with_rotate_90(false);
            return Ok(());
        }
        if let (Some(paths), Some(index)) = (self.paths.clone(), self.instance_index) {
            let currently_running = matches!(
                crate::detect_settings(&paths, index).await,
                Ok(s) if s.state == crate::EmulatorState::Running
            );
            if currently_running {
                tracing::warn!(
                    "Emulator instance {} masih running saat relaunch (freeze?); shutting down dulu...",
                    index
                );
                if let Err(e) = crate::stop_instance(&paths, index).await {
                    tracing::warn!("stop_instance({}) gagal: {}", index, e);
                } else if let Err(e) =
                    crate::wait_for_stopped(&paths, index, std::time::Duration::from_secs(30)).await
                {
                    tracing::warn!("wait_for_stopped({}) timeout: {}", index, e);
                }
            } else {
                tracing::warn!(
                    "Emulator instance {} tidak aktif; mencoba launch ulang...",
                    index
                );
            }

            let info = crate::launch_mumu(&paths, index, self.auto_launch).await?;
            self.serial = info.serial.clone();
            if let Ok(mut guard) = self.shared_serial.write() {
                *guard = info.serial.clone();
            }
            self.minitouch =
                MinitouchDaemon::new(&self.adb_path, &self.serial, &self.minitouch_bin);
            let _ = crate::app::kill_mumu_store(&self.adb_path, &self.serial).await;
        }
        Ok(())
    }

    async fn ensure_app_running(&self, package: &str) -> anyhow::Result<bool> {
        if self.adb_path.as_os_str().is_empty() || self.serial.is_empty() || package.is_empty() {
            return Ok(false);
        }
        let pid = crate::app::get_pid(&self.adb_path, &self.serial, package).await?;
        let foreground = match pid {
            Some(_) => crate::app::is_foreground(&self.adb_path, &self.serial, package).await?,
            None => false,
        };
        if pid.is_some() && foreground {
            return Ok(false);
        }
        tracing::warn!(
            "Game not ready (pid={:?}, foreground={}); recovering...",
            pid,
            foreground
        );
        crate::app::launch_app(&self.adb_path, &self.serial, package).await?;
        Ok(true)
    }

    async fn restart_app(&self, package: &str) -> anyhow::Result<()> {
        if self.adb_path.as_os_str().is_empty() || self.serial.is_empty() || package.is_empty() {
            return Ok(());
        }
        crate::app::force_stop_app(&self.adb_path, &self.serial, package).await?;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        crate::app::launch_app(&self.adb_path, &self.serial, package).await?;
        Ok(())
    }

    async fn dismiss_emulator_ads(&self) -> anyhow::Result<bool> {
        if self.bs_target.is_some()
            || self.adb_path.as_os_str().is_empty()
            || self.serial.is_empty()
        {
            return Ok(false);
        }
        crate::app::kill_mumu_store(&self.adb_path, &self.serial).await
    }

    async fn take_screenshot(&self, save_path: &Path) -> anyhow::Result<PathBuf> {
        if self.skip_disk_screenshot {
            return Ok(save_path.to_path_buf());
        }

        let output = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            crate::adb_command(&self.adb_path)
                .arg("-s")
                .arg(&self.serial)
                .arg("exec-out")
                .arg("screencap")
                .arg("-p")
                .output(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("adb screencap timed out after 15s"))?
        .map_err(|e| anyhow::anyhow!("adb screencap failed: {}", e))?;

        if !output.status.success() {
            return Err(anyhow::anyhow!(
                "adb screencap returned non-zero: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }

        use std::fs::File;
        use std::io::Write;
        let mut file = File::create(save_path)
            .map_err(|e| anyhow::anyhow!("failed to create screenshot file: {}", e))?;
        file.write_all(&output.stdout)
            .map_err(|e| anyhow::anyhow!("failed to write screenshot: {}", e))?;
        tracing::info!("Screenshot disimpan ke: {}", save_path.display());

        Ok(save_path.to_path_buf())
    }
}

impl Drop for MuMuAdbControl {
    fn drop(&mut self) {
        // No persistent resources to clean up (ADB is stateless per command).
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mumu_adb_new() {
        let ctl = MuMuAdbControl::new("127.0.0.1:7555", "C:\\MuMu\\adb.exe");
        assert_eq!(ctl.serial, "127.0.0.1:7555");
        assert_eq!(ctl.screen_size, (1080, 760));
    }
}
