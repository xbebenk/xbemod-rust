//! Minitouch-based touch injection via ADB.
//!
//! Minitouch is a small binary pushed to the Android device that replays a
//! script file of touch events. This is faster and more reliable than
//! `adb shell input` for multi-touch gestures like pinch/zoom.
//!
//! Usage:
//!   1. Push minitouch binary to /data/local/tmp/minitouch (+ chmod 755).
//!   2. Push the script file to /data/local/tmp/<name>.minitouch.
//!   3. Run: adb shell /data/local/tmp/minitouch -i -f <remote_script>.
//!
//! Script format (one command per line):
//!   r              — reset (release all touches)
//!   d <id> <x> <y> <pressure>  — touch down
//!   m <id> <x> <y> <pressure>  — move
//!   u <id>         — touch up
//!   c              — commit (flush batch)
//!   w <ms>         — wait milliseconds

use anyhow::{anyhow, Result};
use std::path::Path;
use tokio::process::Command;

/// Default on-device path for the minitouch binary.
pub const MINITOUCH_REMOTE_PATH: &str = "/data/local/tmp/minitouch";
/// Default on-device directory for script files.
pub const MINITOUCH_REMOTE_DIR: &str = "/data/local/tmp";

/// Push the minitouch binary to the device and chmod 755.
pub async fn push_binary(adb: &Path, serial: &str, local_bin: &Path) -> Result<()> {
    if !local_bin.exists() {
        return Err(anyhow!("minitouch binary not found at {}", local_bin.display()));
    }
    tracing::info!("minitouch: pushing {} -> {}", local_bin.display(), MINITOUCH_REMOTE_PATH);
    let push = Command::new(adb)
        .args(["-s", serial, "push", &local_bin.to_string_lossy(), MINITOUCH_REMOTE_PATH])
        .output()
        .await
        .map_err(|e| anyhow!("adb push minitouch failed: {}", e))?;
    if !push.status.success() {
        return Err(anyhow!("adb push minitouch failed: {}", String::from_utf8_lossy(&push.stderr)));
    }
    let chmod = Command::new(adb)
        .args(["-s", serial, "shell", "chmod", "755", MINITOUCH_REMOTE_PATH])
        .output()
        .await
        .map_err(|e| anyhow!("adb chmod minitouch failed: {}", e))?;
    if !chmod.status.success() {
        return Err(anyhow!("adb chmod minitouch failed: {}", String::from_utf8_lossy(&chmod.stderr)));
    }
    tracing::info!("minitouch: binary ready at {}", MINITOUCH_REMOTE_PATH);
    Ok(())
}

/// Push a script file to the device and run minitouch with `-i -f`.
///
/// `local_script` is the local path to the script file. `remote_name` is the
/// filename to use on-device (e.g. "ZoomOut.minitouch").
pub async fn run_script(
    adb: &Path,
    serial: &str,
    local_script: &Path,
    remote_name: &str,
) -> Result<()> {
    if !local_script.exists() {
        return Err(anyhow!("minitouch script not found at {}", local_script.display()));
    }
    let remote_path = format!("{}/{}", MINITOUCH_REMOTE_DIR, remote_name);
    tracing::info!("minitouch: pushing script {} -> {}", local_script.display(), remote_path);
    let push = Command::new(adb)
        .args(["-s", serial, "push", &local_script.to_string_lossy(), &remote_path])
        .output()
        .await
        .map_err(|e| anyhow!("adb push script failed: {}", e))?;
    if !push.status.success() {
        return Err(anyhow!("adb push script failed: {}", String::from_utf8_lossy(&push.stderr)));
    }

    tracing::info!("minitouch: running -i -f {}", remote_path);
    let output = Command::new(adb)
        .args(["-s", serial, "shell", MINITOUCH_REMOTE_PATH, "-i", "-f", &remote_path])
        .output()
        .await
        .map_err(|e| anyhow!("adb run minitouch failed: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.is_empty() {
        tracing::info!("minitouch stdout: {}", stdout.trim());
    }
    if !stderr.is_empty() {
        tracing::warn!("minitouch stderr: {}", stderr.trim());
    }
    if !output.status.success() {
        return Err(anyhow!("minitouch exited with {}", output.status));
    }
    tracing::info!("minitouch: script done");
    Ok(())
}