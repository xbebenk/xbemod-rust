//! Launch, boot-wait, ADB connect/verify, and shutdown for a MuMu instance.

use crate::detect::{get_adb_serial, list_mumu_instances};
use crate::mumu_adb::MuMuAdbControl;
use crate::{EmulatorInfo, EmulatorState, MuMuPaths};
use anyhow::{anyhow, Result};
use std::time::Duration;
use tokio::process::Command;

/// Ensure the instance is running (auto-launch if allowed), wait for boot,
/// connect ADB, verify Android boot completion, and return ready-to-use info.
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
        .ok_or_else(|| {
            anyhow!(
                "instance index {} not found (valid: {})",
                index,
                valid.join(", ")
            )
        })?;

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

    // Resolve the ADB serial for the running instance (with brief retry right after boot).
    let serial = wait_for_adb_serial(paths, index, Duration::from_secs(150)).await?;
    let port: u16 = serial
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    info.serial = serial;
    info.adb_port = port;
    info.is_running = true;
    info.state = EmulatorState::Running;

    if port > 0 {
        adb_connect(paths, port).await?;
    }
    adb_wait_for_device(paths, &info.serial).await?;
    verify_adb_ready(paths, &info.serial, Duration::from_secs(90)).await?;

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
            output
                .status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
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
            if let Some(info) = instances
                .into_iter()
                .find(|i| i.index == index && i.is_running)
            {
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

/// Wait until `index` reports non-running (Stopped) after shutdown.
pub async fn wait_for_stopped(
    paths: &MuMuPaths,
    index: u32,
    timeout: Duration,
) -> Result<()> {
    let interval = Duration::from_secs(1);
    let start = tokio::time::Instant::now();

    loop {
        if let Ok(instances) = list_mumu_instances(paths).await {
            let fully_stopped = instances
                .into_iter()
                .find(|i| i.index == index)
                .map(|i| i.state == EmulatorState::Stopped)
                .unwrap_or(true);
            if fully_stopped {
                return Ok(());
            }
        }
        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "timed out waiting for instance {} to stop ({}s)",
                index,
                timeout.as_secs()
            ));
        }
        tokio::time::sleep(interval).await;
    }
}

async fn wait_for_adb_serial(
    paths: &MuMuPaths,
    index: u32,
    timeout: Duration,
) -> Result<String> {
    let start = tokio::time::Instant::now();
    loop {
        if let Some(serial) = get_adb_serial(paths, index).await {
            if !serial.trim().is_empty() {
                return Ok(serial);
            }
        }
        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "could not determine adb serial for instance {} within {}s",
                index,
                timeout.as_secs()
            ));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn adb_connect(paths: &MuMuPaths, port: u16) -> Result<()> {
    let target = format!("127.0.0.1:{}", port);
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        crate::adb_command(&paths.adb)
            .arg("connect")
            .arg(&target)
            .output(),
    )
    .await
    .map_err(|_| anyhow!("adb connect {} timed out (15s)", target))?
    .map_err(|e| anyhow!("adb connect failed: {}", e))?;
    if !output.status.success() {
        tracing::warn!(
            "adb connect {} returned non-zero: stderr={:?} stdout={:?}",
            target,
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        );
    }
    Ok(())
}

async fn adb_wait_for_device(paths: &MuMuPaths, serial: &str) -> Result<()> {
    let fut = crate::adb_command(&paths.adb)
        .arg("-s")
        .arg(serial)
        .arg("wait-for-device")
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), fut)
        .await
        .map_err(|_| anyhow!("timed out waiting for adb device {} (60s)", serial))?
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

/// Verify ADB can execute commands on `serial` and Android finished booting.
pub async fn verify_adb_ready(
    paths: &MuMuPaths,
    serial: &str,
    timeout: Duration,
) -> Result<()> {
    let start = tokio::time::Instant::now();
    let mut last_err = String::new();

    loop {
        let state_out = tokio::time::timeout(
            Duration::from_secs(5),
            crate::adb_command(&paths.adb)
                .arg("-s")
                .arg(serial)
                .arg("get-state")
                .output(),
        )
        .await;

        let is_device = match state_out {
            Ok(Ok(out)) => {
                let st = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if out.status.success() && st == "device" {
                    true
                } else {
                    last_err = format!(
                        "adb get-state={:?} stderr={:?}",
                        st,
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                    false
                }
            }
            Ok(Err(e)) => {
                last_err = format!("adb get-state error: {}", e);
                false
            }
            Err(_) => {
                last_err = "adb get-state timed out (5s)".to_string();
                false
            }
        };

        if is_device {
            let boot_out = tokio::time::timeout(
                Duration::from_secs(5),
                crate::adb_command(&paths.adb)
                    .arg("-s")
                    .arg(serial)
                    .arg("shell")
                    .arg("getprop sys.boot_completed")
                    .output(),
            )
            .await;
            match boot_out {
                Ok(Ok(out)) if out.status.success() => {
                    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if val == "1" {
                        let pm_out = tokio::time::timeout(
                            Duration::from_secs(5),
                            crate::adb_command(&paths.adb)
                                .arg("-s")
                                .arg(serial)
                                .arg("shell")
                                .arg("pm path android")
                                .output(),
                        )
                        .await;
                        match pm_out {
                            Ok(Ok(pm)) => {
                                let pm_txt = String::from_utf8_lossy(&pm.stdout);
                                if pm.status.success() && pm_txt.contains("package:") {
                                    return Ok(());
                                }
                                last_err = format!("package manager not ready: {:?}", pm_txt.trim());
                            }
                            Ok(Err(e)) => {
                                last_err = format!("adb shell pm error: {}", e);
                            }
                            Err(_) => {
                                last_err = "adb shell pm timed out (5s)".to_string();
                            }
                        }
                    } else {
                        last_err = format!("sys.boot_completed={:?}", val);
                    }
                }
                Ok(Ok(out)) => {
                    last_err = format!(
                        "adb shell getprop failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                }
                Ok(Err(e)) => {
                    last_err = format!("adb shell error: {}", e);
                }
                Err(_) => {
                    last_err = "adb shell getprop timed out (5s)".to_string();
                }
            }
        } else if serial.contains(':') {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                crate::adb_command(&paths.adb)
                    .arg("connect")
                    .arg(serial)
                    .output(),
            )
            .await;
        }

        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "ADB device {} did not become ready within {}s ({})",
                serial,
                timeout.as_secs(),
                last_err
            ));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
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
            output
                .status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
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
            output
                .status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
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
            screen_size: (1080, 760),
            is_running: true,
            state: EmulatorState::Running,
        };
        let ctl = build_control(&paths, &info);
        assert_eq!(ctl.serial, "127.0.0.1:5555");
        assert_eq!(ctl.adb_path, paths.adb);
        assert_eq!(ctl.screen_size, (1080, 760));
    }
}


