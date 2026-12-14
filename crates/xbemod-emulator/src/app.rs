//! Android app (game) lifecycle helpers over ADB.
//!
//! Used to ensure the game is running and in the foreground before the bot
//! starts capturing the screen. All steps are logged verbosely so failures are
//! easy to localize.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Default Clash of Clans package name.
pub const DEFAULT_PACKAGE: &str = "com.supercell.clashofclans";
/// MuMu Store background process that can spawn dynamic full-screen ad overlays.
pub const MUMU_STORE_PACKAGE: &str = "com.mumu.store";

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

/// Check whether `com.mumu.store` is running and terminate it (via `su`, falling back to `am force-stop`).
/// Returns `Ok(true)` if the process was running and stopped.
pub async fn kill_mumu_store(adb: &Path, serial: &str) -> Result<bool> {
    if adb.as_os_str().is_empty() || serial.is_empty() {
        return Ok(false);
    }
    let (_, pids, _) = adb_shell_raw(adb, serial, &format!("pidof {}", MUMU_STORE_PACKAGE)).await?;
    if pids.trim().is_empty() {
        return Ok(false);
    }

    tracing::warn!(
        "Detected {} running (pid={}); stopping to prevent ad popups...",
        MUMU_STORE_PACKAGE,
        pids.trim()
    );

    let su_script = format!(
        "am force-stop {pkg} >/dev/null 2>&1 || true\npids=$(pidof {pkg})\nif [ -n \"$pids\" ]; then kill -9 $pids >/dev/null 2>&1 || true; fi",
        pkg = MUMU_STORE_PACKAGE
    );
    if adb_su_script(adb, serial, &su_script).await.is_err() {
        let _ = adb_shell_raw(adb, serial, &format!("am force-stop {}", MUMU_STORE_PACKAGE)).await;
    }

    let (_, remaining, _) = adb_shell_raw(adb, serial, &format!("pidof {}", MUMU_STORE_PACKAGE)).await?;
    if remaining.trim().is_empty() {
        tracing::info!("{} stopped cleanly.", MUMU_STORE_PACKAGE);
        Ok(true)
    } else {
        tracing::warn!(
            "{} still running (pid={}); enable Root permission in MuMu settings if ads persist.",
            MUMU_STORE_PACKAGE,
            remaining.trim()
        );
        Ok(false)
    }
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

async fn ensure_adb_connected(adb: &Path, serial: &str) -> Result<()> {
    let conn = crate::adb_command(adb)
        .args(["connect", serial])
        .output()
        .await
        .map_err(|e| anyhow!("adb connect failed: {}", e))?;
    if !conn.status.success() {
        let stderr = String::from_utf8_lossy(&conn.stderr);
        let stdout = String::from_utf8_lossy(&conn.stdout);
        return Err(anyhow!("adb connect {} failed: {} {}", serial, stderr.trim(), stdout.trim()));
    }
    let wait = tokio::time::timeout(
        Duration::from_secs(15),
        crate::adb_command(adb)
            .args(["-s", serial, "wait-for-device"])
            .output(),
    )
    .await
    .map_err(|_| anyhow!("timed out waiting for ADB device {}", serial))?
    .map_err(|e| anyhow!("adb wait-for-device failed: {}", e))?;
    if !wait.status.success() {
        return Err(anyhow!(
            "adb wait-for-device failed: {}",
            String::from_utf8_lossy(&wait.stderr).trim()
        ));
    }
    Ok(())
}

async fn adb_su_script(adb: &Path, serial: &str, script: &str) -> Result<String> {
    let mut child = crate::adb_command(adb)
        .args(["-s", serial, "shell", "su"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow!("failed to spawn adb shell su: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        let payload = format!("{}\nexit\n", script.replace("\r\n", "\n"));
        stdin
            .write_all(payload.as_bytes())
            .await
            .map_err(|e| anyhow!("failed to write script to su stdin: {}", e))?;
    }

    let output = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
        .await
        .map_err(|_| anyhow!("adb su script timed out (30s)"))?
        .map_err(|e| anyhow!("adb su script failed: {}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(anyhow!(
            "root (su) command failed ({}): {} {}",
            output.status,
            stderr,
            stdout
        ));
    }
    Ok(stdout)
}

async fn check_su_ready(adb: &Path, serial: &str) -> Result<()> {
    let out = adb_su_script(adb, serial, "id").await?;
    if !out.contains("uid=0") {
        return Err(anyhow!(
            "Root (su) belum aktif di MuMu! Aktifkan 'Root permission' (dan 'Writable system disk' bila perlu) di MuMu Device Settings -> Other lalu restart instance. Output: {}",
            out
        ));
    }
    Ok(())
}

pub(crate) fn collect_xml_files(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Err(anyhow!("folder tidak ditemukan: {}", dir.display()));
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("xml") {
                    files.push(p);
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

fn collect_xml_files_in_stage(stage_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(stage_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_xml_files_in_stage(&p, out);
        } else if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("xml"))
                .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

/// Pull Clash of Clans `shared_prefs/*.xml` from the emulator into `dest_dir` via Root (`su`).
pub async fn pull_shared_prefs(
    adb: &Path,
    serial: &str,
    package: &str,
    dest_dir: &Path,
) -> Result<usize> {
    let pkg = if package.trim().is_empty() {
        DEFAULT_PACKAGE
    } else {
        package.trim()
    };
    ensure_adb_connected(adb, serial).await?;
    check_su_ready(adb, serial).await?;
    let _ = force_stop_app(adb, serial, pkg).await;
    tokio::time::sleep(Duration::from_millis(400)).await;

    let remote_tmp = "/sdcard/xbemod_prefs_pull";
    let script = format!(
        "set -e\n\
         PKG=\"/data/data/{pkg}\"\n\
         [ -d \"$PKG\" ] || PKG=\"/data/user/0/{pkg}\"\n\
         if [ ! -d \"$PKG/shared_prefs\" ]; then\n\
             echo \"ERR: $PKG/shared_prefs tidak ditemukan\" >&2\n\
             exit 2\n\
         fi\n\
         rm -rf {remote_tmp}\n\
         mkdir -p {remote_tmp}\n\
         COUNT=0\n\
         for f in \"$PKG/shared_prefs\"/*.xml; do\n\
             [ -f \"$f\" ] || continue\n\
             cp -f \"$f\" {remote_tmp}/\n\
             COUNT=$((COUNT + 1))\n\
         done\n\
         if [ \"$COUNT\" -eq 0 ]; then\n\
             echo \"ERR: tidak ada file .xml di $PKG/shared_prefs\" >&2\n\
             exit 3\n\
         fi\n\
         echo \"PULLED_COUNT=$COUNT\"\n",
        pkg = pkg,
        remote_tmp = remote_tmp
    );
    let _ = adb_su_script(adb, serial, &script).await?;

    let stage_dir = std::env::temp_dir().join(format!(
        "xbemod_prefs_pull_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&stage_dir);

    let pull_out = crate::adb_command(adb)
        .args(["-s", serial, "pull", remote_tmp])
        .arg(&stage_dir)
        .output()
        .await;
    let _ = adb_shell_raw(adb, serial, &format!("rm -rf {}", remote_tmp)).await;

    let pull_out = pull_out.map_err(|e| anyhow!("adb pull failed: {}", e))?;
    if !pull_out.status.success() {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(anyhow!(
            "adb pull shared_prefs failed: {} {}",
            String::from_utf8_lossy(&pull_out.stderr).trim(),
            String::from_utf8_lossy(&pull_out.stdout).trim()
        ));
    }

    let mut pulled_files = Vec::new();
    collect_xml_files_in_stage(&stage_dir, &mut pulled_files);
    pulled_files.sort();
    if pulled_files.is_empty() {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(anyhow!("adb pull selesai tapi tidak ada file .xml yang tersalin"));
    }

    std::fs::create_dir_all(dest_dir)?;
    let mut copied = 0usize;
    for src in &pulled_files {
        if let Some(name) = src.file_name() {
            std::fs::copy(src, dest_dir.join(name))?;
            copied += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&stage_dir);
    tracing::info!(
        "shared_prefs: pulled {} XML file(s) from {} -> {}",
        copied,
        serial,
        dest_dir.display()
    );
    Ok(copied)
}

/// Push local `*.xml` files from `src_dir` into Clash of Clans `shared_prefs/` on MuMu,
/// clearing stale `.bak`/`.xml` files, fixing UID ownership + permissions + SELinux context,
/// and optionally relaunching the game.
pub async fn push_shared_prefs(
    adb: &Path,
    serial: &str,
    package: &str,
    src_dir: &Path,
    relaunch: bool,
) -> Result<usize> {
    let pkg = if package.trim().is_empty() {
        DEFAULT_PACKAGE
    } else {
        package.trim()
    };
    let xml_files = collect_xml_files(src_dir)?;
    if xml_files.is_empty() {
        return Err(anyhow!(
            "tidak ada file .xml di folder {}",
            src_dir.display()
        ));
    }

    ensure_adb_connected(adb, serial).await?;
    check_su_ready(adb, serial).await?;

    let _ = force_stop_app(adb, serial, pkg).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let stage_dir = std::env::temp_dir().join(format!(
        "xbemod_prefs_push_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&stage_dir);
    std::fs::create_dir_all(&stage_dir)?;
    for src in &xml_files {
        if let Some(name) = src.file_name() {
            std::fs::copy(src, stage_dir.join(name))?;
        }
    }

    let remote_tmp = "/sdcard/xbemod_prefs_push";
    let _ = adb_shell_raw(adb, serial, &format!("rm -rf {}", remote_tmp)).await;

    let push_out = crate::adb_command(adb)
        .args(["-s", serial, "push"])
        .arg(&stage_dir)
        .arg(remote_tmp)
        .output()
        .await;
    let _ = std::fs::remove_dir_all(&stage_dir);

    let push_out = push_out.map_err(|e| anyhow!("adb push failed: {}", e))?;
    if !push_out.status.success() {
        let _ = adb_shell_raw(adb, serial, &format!("rm -rf {}", remote_tmp)).await;
        return Err(anyhow!(
            "adb push shared_prefs failed: {} {}",
            String::from_utf8_lossy(&push_out.stderr).trim(),
            String::from_utf8_lossy(&push_out.stdout).trim()
        ));
    }

    let script = format!(
        "set -e\n\
         PKG=\"/data/data/{pkg}\"\n\
         [ -d \"$PKG\" ] || PKG=\"/data/user/0/{pkg}\"\n\
         if [ ! -d \"$PKG\" ]; then\n\
             echo \"ERR: folder data $PKG belum ada (buka game minimal 1x dulu)\" >&2\n\
             rm -rf {remote_tmp}\n\
             exit 2\n\
         fi\n\
         am force-stop {pkg} || true\n\
         PID=$(pidof {pkg} || true)\n\
         if [ -n \"$PID\" ]; then\n\
             kill -9 $PID || true\n\
         fi\n\
         UID_GID=$(stat -c %u:%g \"$PKG\")\n\
         mkdir -p \"$PKG/shared_prefs\"\n\
         rm -rf \"$PKG/shared_prefs\"/*\n\
         find {remote_tmp} -type f -name \"*.xml\" -exec cp -f {{}} \"$PKG/shared_prefs/\" \\;\n\
         chown -R \"$UID_GID\" \"$PKG/shared_prefs\"\n\
         chmod 771 \"$PKG/shared_prefs\"\n\
         chmod 660 \"$PKG/shared_prefs\"/*.xml\n\
         restorecon -R \"$PKG/shared_prefs\" 2>/dev/null || true\n\
         rm -rf {remote_tmp}\n\
         echo \"PUSHED_OWNER=$UID_GID\"\n",
        pkg = pkg,
        remote_tmp = remote_tmp
    );
    let out = adb_su_script(adb, serial, &script).await?;
    tracing::info!(
        "shared_prefs: pushed {} XML file(s) from {} -> {} ({})",
        xml_files.len(),
        src_dir.display(),
        serial,
        out
    );

    if relaunch {
        launch_app(adb, serial, pkg).await?;
    }
    Ok(xml_files.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_package_name() {
        assert_eq!(DEFAULT_PACKAGE, "com.supercell.clashofclans");
    }

    #[test]
    fn collect_xml_files_ignores_bak_and_non_xml() {
        let tmp = std::env::temp_dir().join(format!("xbemod_xml_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("storage.xml"), b"<map/>").unwrap();
        std::fs::write(tmp.join("storage_new.xml"), b"<map/>").unwrap();
        std::fs::write(tmp.join("storage.xml.bak"), b"<map/>").unwrap();
        std::fs::write(tmp.join("readme.txt"), b"hi").unwrap();

        let got = collect_xml_files(&tmp).unwrap();
        let names: Vec<String> = got
            .iter()
            .filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()))
            .collect();
        assert_eq!(names, vec!["storage.xml", "storage_new.xml"]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
