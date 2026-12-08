//! Launch, boot-wait, and ADB connect for a MuMu instance.

use crate::detect::{get_adb_serial, list_mumu_instances};
use crate::mumu_adb::MuMuAdbControl;
use crate::{EmulatorInfo, EmulatorState, MuMuPaths};
use anyhow::{anyhow, Result};
use std::time::Duration;
use tokio::process::Command;

/// Ensure the instance is running (auto-launch if allowed), wait for boot,
/// connect ADB, and return ready-to-use instance info.
pub async fn launch_mumu(
    paths: &MuMuPaths,
    index: u32,
    auto_launch: bool,
) -> Result<EmulatorInfo> {
    let instances = list_mumu_instances(paths).await?;
    let valid: Vec<String> = instances.iter().map(|i| i.index.to_string()).collect();
    let mut info = instances
        .into_iter()
        .find(|i| i.index == index)
        .ok_or_else(|| anyhow!(
            "instance index {} not found (valid: {})",
            index,
            valid.join(", ")
        ))?;

    if info.state != EmulatorState::Running {
        if !auto_launch {
            return Err(anyhow!(
                "instance {} is not running and auto_launch is disabled",
                index
            ));
        }
        launch_instance(paths, index).await?;
        info = wait_for_running(paths, index).await?;
    }

    // Resolve the ADB serial for the running instance.
    let serial = get_adb_serial(paths, index)
        .await
        .ok_or_else(|| anyhow!("could not determine adb serial for instance {}", index))?;
    let port: u16 = serial.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(0);
    info.serial = serial;
    info.adb_port = port;
    info.is_running = true;
    info.state = EmulatorState::Running;

    adb_connect(paths, port).await?;
    adb_wait_for_device(paths, &info.serial.clone()).await?;

    Ok(info)
}

async fn launch_instance(paths: &MuMuPaths, index: u32) -> Result<()> {
    let output = Command::new(&paths.mumu_manager)
        .arg("control")
        .arg("-v")
        .arg(index.to_string())
        .arg("launch")
        .output()
        .await
        .map_err(|e| anyhow!("failed to launch instance {}: {}", index, e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager control launch failed for {} (exit {}): stderr={:?} stdout={:?}",
            index,
            output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

async fn wait_for_running(paths: &MuMuPaths, index: u32) -> Result<EmulatorInfo> {
    let timeout = Duration::from_secs(120);
    let interval = Duration::from_secs(2);
    let start = tokio::time::Instant::now();

    loop {
        if let Ok(instances) = list_mumu_instances(paths).await {
            if let Some(info) = instances.into_iter().find(|i| i.index == index && i.is_running) {
                return Ok(info);
            }
        }
        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "timed out waiting for instance {} to boot ({}s)",
                index,
                timeout.as_secs()
            ));
        }
        tokio::time::sleep(interval).await;
    }
}

async fn adb_connect(paths: &MuMuPaths, port: u16) -> Result<()> {
    let target = format!("127.0.0.1:{}", port);
    let _ = Command::new(&paths.adb)
        .arg("connect")
        .arg(&target)
        .output()
        .await
        .map_err(|e| anyhow!("adb connect failed: {}", e))?;
    Ok(())
}

async fn adb_wait_for_device(paths: &MuMuPaths, serial: &str) -> Result<()> {
    let output = Command::new(&paths.adb)
        .arg("-s")
        .arg(serial)
        .arg("wait-for-device")
        .output()
        .await
        .map_err(|e| anyhow!("adb wait-for-device failed: {}", e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "adb device {} not ready: {}",
            serial,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

/// Stop (shutdown) a MuMu instance via `MuMuManager control -v <index> shutdown`.
pub async fn stop_instance(paths: &MuMuPaths, index: u32) -> Result<()> {
    let output = Command::new(&paths.mumu_manager)
        .arg("control")
        .arg("-v")
        .arg(index.to_string())
        .arg("shutdown")
        .output()
        .await
        .map_err(|e| anyhow!("failed to stop instance {}: {}", index, e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager control shutdown failed for {} (exit {}): stderr={:?} stdout={:?}",
            index,
            output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

/// Position and resize the emulator window via
/// `MuMuManager control -v <index> layout_window`.
pub async fn set_window(
    paths: &MuMuPaths,
    index: u32,
    pos_x: i32,
    pos_y: i32,
    size_w: u32,
    size_h: u32,
) -> Result<()> {
    let output = Command::new(&paths.mumu_manager)
        .arg("control")
        .arg("-v")
        .arg(index.to_string())
        .arg("layout_window")
        .arg("--pos_x")
        .arg(pos_x.to_string())
        .arg("--pos_y")
        .arg(pos_y.to_string())
        .arg("--size_w")
        .arg(size_w.to_string())
        .arg("--size_h")
        .arg(size_h.to_string())
        .output()
        .await
        .map_err(|e| anyhow!("failed to layout window for {}: {}", index, e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager layout_window failed for {} (exit {}): stderr={:?} stdout={:?}",
            index,
            output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

/// Build an ADB control handle from resolved paths and instance info.
pub fn build_control(paths: &MuMuPaths, info: &EmulatorInfo) -> MuMuAdbControl {
    let mut ctl = MuMuAdbControl::new(&info.serial, &paths.adb);
    ctl.screen_size = info.screen_size;
    ctl
}

/// Build an ADB control handle with explicit touch backend & minitouch binary path.
pub fn build_control_with_backend(
    paths: &MuMuPaths,
    info: &EmulatorInfo,
    backend: crate::TouchBackend,
    minitouch_bin: impl Into<std::path::PathBuf>,
) -> MuMuAdbControl {
    build_control(paths, info).with_touch_backend(backend, minitouch_bin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_control_uses_info() {
        let paths = MuMuPaths {
            install_dir: std::path::PathBuf::from(r"C:\mumu"),
            mumu_manager: std::path::PathBuf::from(r"C:\mumu\nx_main\MuMuManager.exe"),
            adb: std::path::PathBuf::from(r"C:\mumu\shell\adb.exe"),
        };
        let info = EmulatorInfo {
            index: 0,
            name: "x".to_string(),
            serial: "127.0.0.1:5555".to_string(),
            adb_port: 5555,
            screen_size: (860, 676),
            is_running: true,
            state: EmulatorState::Running,
        };
        let ctl = build_control(&paths, &info);
        assert_eq!(ctl.serial, "127.0.0.1:5555");
        assert_eq!(ctl.adb_path, paths.adb);
    }
}