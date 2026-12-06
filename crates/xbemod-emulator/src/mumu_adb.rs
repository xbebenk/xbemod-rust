//! MuMu ADB-based control (primary implementation).
//!
//! Communicates with MuMu via `adb` executable: tap, swipe, screencap, keyevent.

use crate::{EmulatorControl, EmulatorInfo};
use async_trait::async_trait;
use std::path::{Path, PathBuf};

/// MuMu emulator controlled through ADB.
pub struct MuMuAdbControl {
    /// ADB device serial (e.g. "127.0.0.1:7555").
    pub serial: String,
    /// Path to adb executable.
    pub adb_path: PathBuf,
    /// Cached screen resolution.
    pub screen_size: (u32, u32),
}

impl MuMuAdbControl {
    pub fn new(serial: impl Into<String>, adb_path: impl Into<PathBuf>) -> Self {
        Self {
            serial: serial.into(),
            adb_path: adb_path.into(),
            screen_size: (860, 676),
        }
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

    /// Run an adb command (no shell) and return stdout.
    async fn adb_cmd(&self, args: &[&str]) -> anyhow::Result<String> {
        let mut cmd = tokio::process::Command::new(&self.adb_path);
        cmd.arg("-s").arg(&self.serial);
        for a in args {
            cmd.arg(a);
        }
        let output = cmd.output().await.map_err(|e| anyhow::anyhow!("adb failed: {}", e))?;
        if !output.status.success() {
            return Err(anyhow::anyhow!(
                "adb returned non-zero: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}

#[async_trait]
impl EmulatorControl for MuMuAdbControl {
    async fn tap(&self, x: i32, y: i32) -> anyhow::Result<()> {
        self.adb_shell(&format!("input tap {} {}", x, y)).await?;
        Ok(())
    }

    async fn swipe(
        &self,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u32,
    ) -> anyhow::Result<()> {
        self.adb_shell(&format!(
            "input swipe {} {} {} {} {}",
            x1, y1, x2, y2, duration_ms
        ))
        .await?;
        Ok(())
    }

    async fn type_text(&self, text: &str) -> anyhow::Result<()> {
        // adb input text does not support spaces well; use %s for spaces.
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
        // Heuristic: check if MuMu window is foreground via adb (not reliable cross-emulator).
        // For now return true; DXGI path can refine this.
        true
    }

    async fn take_screenshot(&self, save_path: &Path) -> anyhow::Result<PathBuf> {
        // Run: adb -s <serial> exec-out screencap -p > <save_path>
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

        // Write raw PNG bytes to file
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
        assert_eq!(ctl.screen_size, (860, 676));
    }
}
