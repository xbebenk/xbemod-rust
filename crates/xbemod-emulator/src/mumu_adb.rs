//! MuMu ADB-based control (primary implementation).
//!
//! Communicates with MuMu via `adb` executable and persistent minitouch daemon.

use crate::minitouch::{MinitouchDaemon, DEFAULT_LOCAL_MINITOUCH};
use crate::{EmulatorControl, TouchBackend};
use async_trait::async_trait;
use std::path::{Path, PathBuf};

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
}

impl MuMuAdbControl {
    pub fn new(serial: impl Into<String>, adb_path: impl Into<PathBuf>) -> Self {
        let serial = serial.into();
        let adb_path = adb_path.into();
        let minitouch = MinitouchDaemon::new(&adb_path, &serial, DEFAULT_LOCAL_MINITOUCH);
        Self {
            serial,
            adb_path,
            screen_size: (1080, 760),
            touch_backend: TouchBackend::Minitouch,
            minitouch,
            skip_disk_screenshot:false,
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
        self.touch_backend = backend;
        self.minitouch = MinitouchDaemon::new(&self.adb_path, &self.serial, minitouch_bin);
        self
    }

    /// Run an adb shell command and return stdout.
    async fn adb_shell(&self, cmd: &str) -> anyhow::Result<String> {
        let output = tokio::process::Command::new(&self.adb_path)
            .arg("-s")
            .arg(&self.serial)
            .arg("shell")
            .arg(cmd)
            .output()
            .await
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
        match self.touch_backend {
            TouchBackend::Minitouch => self.minitouch.tap(x, y).await,
            TouchBackend::LegacyAdb => {
                self.adb_shell(&format!("input tap {} {}", x, y)).await?;
                Ok(())
            }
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
        match self.touch_backend {
            TouchBackend::Minitouch => self.minitouch.swipe(x1, y1, x2, y2, duration_ms).await,
            TouchBackend::LegacyAdb => {
                self.adb_shell(&format!(
                    "input swipe {} {} {} {} {}",
                    x1, y1, x2, y2, duration_ms
                ))
                .await?;
                Ok(())
            }
        }
    }

    async fn run_touch_script(&self, script: &str) -> anyhow::Result<()> {
        self.minitouch.send_script(script).await
    }

    async fn type_text(&self, text: &str) -> anyhow::Result<()> {
        let encoded = text.replace(' ', "%s");
        self.adb_shell(&format!("input text '{}'", encoded)).await?;
        Ok(())
    }

    async fn key_event(&self, keycode: i32) -> anyhow::Result<()> {
        self.adb_shell(&format!("input keyevent {}", keycode)).await?;
        Ok(())
    }

    fn get_screen_size(&self) -> (u32, u32) {
        self.screen_size
    }

    fn is_foreground(&self) -> bool {
        true
    }

    async fn take_screenshot(&self, save_path: &Path) -> anyhow::Result<PathBuf> {
        if self.skip_disk_screenshot {
            return Ok(save_path.to_path_buf());
        }

        let output = tokio::process::Command::new(&self.adb_path)
            .arg("-s")
            .arg(&self.serial)
            .arg("exec-out")
            .arg("screencap")
            .arg("-p")
            .output()
            .await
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
