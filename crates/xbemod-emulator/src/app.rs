//! Android app (game) lifecycle helpers over ADB.
//!
//! Used to ensure the game is running and in the foreground before the bot
//! starts capturing the screen. All steps are logged verbosely so failures are
//! easy to localize.

use anyhow::{anyhow, Result};
use std::path::Path;
use std::time::Duration;

/// Default Clash of Clans package name.
pub const DEFAULT_PACKAGE: &str = "com.supercell.clashofclans";

/// Run `adb -s <serial> shell <cmd>` and return (exit_success, stdout, stderr)
/// without treating a non-zero exit as an error (pidof/grep use non-zero for
/// "not found").
async fn adb_shell_raw(adb: &Path, serial: &str, cmd: &str) -> Result<(bool, String, String)> {
    let output = crate::adb_command(adb)
        .arg("-s")
        .arg(serial)
        .arg("shell")
        .arg(cmd)
        .output()
        .await
        .map_err(|e| anyhow!("adb shell failed to spawn: {}", e))?;
    let ok = output.status.success();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Ok((ok, stdout, stderr))
}

/// Return the PID of `package` if it is running, else `None`.
pub async fn get_pid(adb: &Path, serial: &str, package: &str) -> Result<Option<u32>> {
    let (ok, stdout, stderr) = adb_shell_raw(adb, serial, &format!("pidof {}", package)).await?;
    let first = stdout.split_whitespace().next().unwrap_or("");
    match first.parse::<u32>().ok() {
        Some(pid) => {
            tracing::info!("pidof {} -> pid {}", package, pid);
            Ok(Some(pid))
        }
        None => {
            // pidof exits non-zero when the process is absent; that is not fatal.
            tracing::info!(
                "pidof {} -> not running (exit_ok={}, stderr={:?})",
                package,
                ok,
                stderr
            );
            Ok(None)
        }
    }
}

/// Whether `package` currently owns the resumed/focused activity (foreground).
pub async fn is_foreground(adb: &Path, serial: &str, package: &str) -> Result<bool> {
    let cmd = "dumpsys activity activities | grep -E 'ResumedActivity|topResumedActivity'";
    let (ok, stdout, stderr) = adb_shell_raw(adb, serial, cmd).await?;
    let fg = stdout.contains(package);
    tracing::info!(
        "foreground check for {} -> {} (exit_ok={}, match={:?}, stderr={:?})",
        package,
        fg,
        ok,
        stdout,
        stderr
    );
    Ok(fg)
}

/// Force-stop `package` via `am force-stop` (used to recover a frozen game process).
pub async fn force_stop_app(adb: &Path, serial: &str, package: &str) -> Result<()> {
    let cmd = format!("am force-stop {}", package);
    tracing::warn!("force-stopping app: {}", cmd);
    let (ok, stdout, stderr) = adb_shell_raw(adb, serial, &cmd).await?;
    if !ok {
        return Err(anyhow!(
            "am force-stop failed (stderr={:?} stdout={:?})",
            stderr,
            stdout
        ));
    }
    Ok(())
}

/// Launch `package` via the launcher intent (monkey).
pub async fn launch_app(adb: &Path, serial: &str, package: &str) -> Result<()> {
    let cmd = format!("monkey -p {} -c android.intent.category.LAUNCHER 1", package);
    tracing::info!("launching app: {}", cmd);
    let (ok, stdout, stderr) = adb_shell_raw(adb, serial, &cmd).await?;
    if !ok {
        return Err(anyhow!(
            "monkey launch failed (stderr={:?} stdout={:?})",
            stderr,
            stdout
        ));
    }
    if stdout.contains("No activities found") {
        return Err(anyhow!("no launcher activity found for package {}", package));
    }
    tracing::info!("launch command completed: {}", stdout);
    Ok(())
}

/// Ensure `package` is running and in the foreground, launching it if needed.
///
/// Waits up to `timeout` for the app to reach the foreground.
pub async fn ensure_app_foreground(
    adb: &Path,
    serial: &str,
    package: &str,
    timeout: Duration,
) -> Result<()> {
    let start = tokio::time::Instant::now();
    let interval = Duration::from_secs(2);

    loop {
        tracing::info!("checking pid for {}...", package);
        let pid = get_pid(adb, serial, package).await?;
        if pid.is_none() {
            tracing::info!("{} not running; launching...", package);
            launch_app(adb, serial, package).await?;
        } else {
            tracing::info!("{} has pid {}; checking foreground...", package, pid.unwrap());
            if is_foreground(adb, serial, package).await? {
                tracing::info!("{} is in foreground; ready.", package);
                return Ok(());
            }
            // Running but not focused (e.g. launcher on top): bring it forward.
            tracing::info!("{} is running but not foreground; bringing to front...", package);
            launch_app(adb, serial, package).await?;
        }

        if start.elapsed() >= timeout {
            return Err(anyhow!(
                "timed out waiting for {} to reach foreground ({}s)",
                package,
                timeout.as_secs()
            ));
        }
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_package_name() {
        assert_eq!(DEFAULT_PACKAGE, "com.supercell.clashofclans");
    }
}
