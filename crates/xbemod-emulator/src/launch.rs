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
        tracing::info!("MuMu instance {}: state={:?}, launching via MuMuManager...", index, info.state);
        launch_instance(paths, index).await?;
        info = wait_for_running(paths, index).await?;
    } else {
        tracing::info!("MuMu instance {}: already running", index);
    }

    // Resolve the ADB serial for the running instance (with brief retry right after boot).
    tracing::info!("MuMu instance {}: resolving ADB serial (timeout 150s)...", index);
    let serial = wait_for_adb_serial(paths, index, Duration::from_secs(150)).await?;
    let port: u16 = serial
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    tracing::info!("MuMu instance {}: resolved ADB serial={} (port={})", index, serial, port);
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

    let mut last_log_at: Option<tokio::time::Instant> = None;
    loop {
        let state_desc = match list_mumu_instances(paths).await {
            Ok(instances) => match instances.into_iter().find(|i| i.index == index) {
                Some(info) if info.is_running => {
                    tracing::info!(
                        "MuMu instance {}: running ({:.1}s)",
                        index,
                        start.elapsed().as_secs_f32()
                    );
                    return Ok(info);
                }
                Some(info) => format!("{:?}", info.state),
                None => "not listed".to_string(),
            },
            Err(e) => format!("query error: {}", e),
        };
        let elapsed = start.elapsed();
        if last_log_at.map(|t| t.elapsed() >= Duration::from_secs(10)).unwrap_or(true) {
            tracing::info!(
                "MuMu instance {}: waiting to boot (state={}, {}/{}s)",
                index,
                state_desc,
                elapsed.as_secs(),
                timeout.as_secs()
            );
            last_log_at = Some(tokio::time::Instant::now());
        }
        if elapsed >= timeout {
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
    let mut last_err_log: Option<tokio::time::Instant> = None;

    loop {
        match list_mumu_instances(paths).await {
            Ok(instances) => {
                let fully_stopped = instances
                    .into_iter()
                    .find(|i| i.index == index)
                    .map(|i| i.state == EmulatorState::Stopped)
                    .unwrap_or(true);
                if fully_stopped {
                    return Ok(());
                }
            }
            Err(e) => {
                if last_err_log.map(|t| t.elapsed() >= Duration::from_secs(10)).unwrap_or(true) {
                    tracing::warn!(
                        "MuMu instance {}: wait_for_stopped query failed ({}/{}s): {}",
                        index,
                        start.elapsed().as_secs(),
                        timeout.as_secs(),
                        e
                    );
                    last_err_log = Some(tokio::time::Instant::now());
                }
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
    let mut last_log_at: Option<tokio::time::Instant> = None;
    loop {
        if let Some(serial) = get_adb_serial(paths, index).await {
            if !serial.trim().is_empty() {
                return Ok(serial);
            }
        }
        let elapsed = start.elapsed();
        if last_log_at.map(|t| t.elapsed() >= Duration::from_secs(10)).unwrap_or(true) {
            tracing::info!(
                "MuMu instance {}: still waiting for ADB serial ({}/{}s)",
                index,
                elapsed.as_secs(),
                timeout.as_secs()
            );
            last_log_at = Some(tokio::time::Instant::now());
        }
        if elapsed >= timeout {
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
    tracing::info!("adb connect {} via {} (timeout 15s)...", target, paths.adb.display());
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
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        tracing::warn!(
            "adb connect {} returned non-zero: stderr={:?} stdout={:?}",
            target,
            stderr,
            stdout
        );
    } else {
        tracing::info!("adb connect {}: stdout={:?} stderr={:?}", target, stdout, stderr);
    }
    Ok(())
}

async fn adb_wait_for_device(paths: &MuMuPaths, serial: &str) -> Result<()> {
    tracing::info!("adb wait-for-device {} (timeout 60s)...", serial);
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
    tracing::info!("adb wait-for-device {}: online", serial);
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
    let mut last_logged = String::new();
    let mut last_log_at: Option<tokio::time::Instant> = None;
    tracing::info!(
        "Verifying ADB readiness for {} (timeout {}s)...",
        serial,
        timeout.as_secs()
    );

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
                                    tracing::info!(
                                        "ADB ready for {} ({:.1}s): sys.boot_completed=1, pm=ok",
                                        serial,
                                        start.elapsed().as_secs_f32()
                                    );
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
            let conn = tokio::time::timeout(
                Duration::from_secs(5),
                crate::adb_command(&paths.adb)
                    .arg("connect")
                    .arg(serial)
                    .output(),
            )
            .await;
            let conn_note = match conn {
                Ok(Ok(out)) => {
                    let msg = format!(
                        "{} {}",
                        String::from_utf8_lossy(&out.stdout).trim(),
                        String::from_utf8_lossy(&out.stderr).trim()
                    )
                    .trim()
                    .to_string();
                    if msg.is_empty() { "<empty>".to_string() } else { msg }
                }
                Ok(Err(e)) => format!("spawn error: {}", e),
                Err(_) => "timed out (5s)".to_string(),
            };
            last_err = format!("{} | reconnect={}", last_err, conn_note);
        }

        let elapsed = start.elapsed();
        let due = last_log_at
            .map(|t| t.elapsed() >= Duration::from_secs(10))
            .unwrap_or(true);
        if !last_err.is_empty() && (last_err != last_logged || due) {
            tracing::info!(
                "Waiting for ADB {} ({}/{}s): {}",
                serial,
                elapsed.as_secs(),
                timeout.as_secs(),
                last_err
            );
            last_logged = last_err.clone();
            last_log_at = Some(tokio::time::Instant::now());
        }

        if elapsed >= timeout {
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


