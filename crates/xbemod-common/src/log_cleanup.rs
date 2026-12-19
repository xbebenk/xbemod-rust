//! Automatic retention cleanup for `Logs/` (rotated logs and temporary debug images).

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime};

type LogsDirHandler = Box<dyn Fn(&Path) + Send + Sync>;

static LOGS_DIR: OnceLock<RwLock<PathBuf>> = OnceLock::new();
static LOGS_DIR_HANDLER: OnceLock<RwLock<Option<LogsDirHandler>>> = OnceLock::new();

fn logs_dir_lock() -> &'static RwLock<PathBuf> {
    LOGS_DIR.get_or_init(|| RwLock::new(PathBuf::from("Logs")))
}

fn logs_dir_handler_lock() -> &'static RwLock<Option<LogsDirHandler>> {
    LOGS_DIR_HANDLER.get_or_init(|| RwLock::new(None))
}

/// Return the active Logs directory (defaults to `Logs`, or `Profiles/<profile>/Logs` when set).
pub fn logs_dir() -> PathBuf {
    logs_dir_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|e| e.into_inner().clone())
}

/// Return `<active_logs_dir>/<sub>` (e.g. `Profiles/<profile>/Logs/village_crops`).
pub fn logs_path(sub: impl AsRef<Path>) -> PathBuf {
    logs_dir().join(sub)
}

/// Register a callback invoked whenever `set_logs_dir` switches to a different folder (e.g. file logger).
pub fn set_logs_dir_handler(handler: LogsDirHandler) {
    if let Ok(mut g) = logs_dir_handler_lock().write() {
        *g = Some(handler);
    }
}

/// Switch the active Logs directory (e.g. `Profiles/<name>/Logs`) and notify the registered handler.
pub fn set_logs_dir(dir: impl AsRef<Path>) {
    let next = dir.as_ref().to_path_buf();
    let changed = {
        let mut g = logs_dir_lock().write().unwrap_or_else(|e| e.into_inner());
        if *g == next {
            false
        } else {
            *g = next.clone();
            true
        }
    };
    if changed {
        if let Ok(h) = logs_dir_handler_lock().read() {
            if let Some(cb) = h.as_ref() {
                cb(&next);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LogCleanupConfig {
    pub keep_daily_logs: usize,
    pub log_max_age: Duration,
    pub debug_max_files_per_dir: usize,
    pub debug_max_age: Duration,
    pub sample_max_files_per_dir: usize,
    pub sample_max_age: Duration,
}

impl Default for LogCleanupConfig {
    fn default() -> Self {
        Self {
            keep_daily_logs: 7,
            log_max_age: Duration::from_secs(7 * 24 * 3600),
            debug_max_files_per_dir: 60,
            debug_max_age: Duration::from_secs(3 * 24 * 3600),
            sample_max_files_per_dir: 30,
            sample_max_age: Duration::from_secs(14 * 24 * 3600),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogCleanupSummary {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

/// Clean `Logs/` using default retention limits. Never fails; I/O errors on locked files are ignored.
pub fn cleanup_default_logs() -> LogCleanupSummary {
    cleanup_logs_dir(&logs_dir(), &LogCleanupConfig::default())
}

pub fn cleanup_logs_dir(logs_dir: &Path, cfg: &LogCleanupConfig) -> LogCleanupSummary {
    if !logs_dir.is_dir() {
        return LogCleanupSummary::default();
    }

    let now = SystemTime::now();
    let mut summary = LogCleanupSummary::default();

    // 1. Prune rotated `xbemod.log*` files (never remove files newer than 24h).
    prune_rotated_logs(logs_dir, now, cfg, &mut summary);

    // 2. Prune ephemeral debug image folders.
    for sub in [
        "attack_crops",
        "builderbase_crops",
        "screen_crops",
        "donate_crops",
        "upgrade_crops",
        "village_crops",
        "vision_debug",
        "ocr_debug",
        "image_debug",
    ] {
        prune_dir_tree(
            &logs_dir.join(sub),
            now,
            cfg.debug_max_files_per_dir,
            cfg.debug_max_age,
            &mut summary,
        );
    }

    // 3. Prune loose helper debug image.
    let helper_hut = logs_dir.join("debug_helper_hut.png");
    if let Ok(meta) = std::fs::metadata(&helper_hut) {
        if meta.is_file() {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let age = now.duration_since(mtime).unwrap_or(Duration::ZERO);
            if age > cfg.debug_max_age && std::fs::remove_file(&helper_hut).is_ok() {
                summary.removed_files += 1;
                summary.freed_bytes += meta.len();
            }
        }
    }

    // 4. Prune calibration / unknown sample folders with longer retention.
    for sub in ["problem_crops", "unknown_sceneries"] {
        prune_dir_tree(
            &logs_dir.join(sub),
            now,
            cfg.sample_max_files_per_dir,
            cfg.sample_max_age,
            &mut summary,
        );
    }

    summary
}

fn prune_rotated_logs(
    logs_dir: &Path,
    now: SystemTime,
    cfg: &LogCleanupConfig,
    summary: &mut LogCleanupSummary,
) {
    let Ok(rd) = std::fs::read_dir(logs_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !(name == "xbemod.log" || name.starts_with("xbemod.log.")) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((path, mtime, meta.len()));
            }
        }
    }

    files.sort_by(|a, b| b.1.cmp(&a.1));
    let min_safe_age = Duration::from_secs(24 * 3600);
    for (idx, (path, mtime, len)) in files.into_iter().enumerate() {
        let age = now.duration_since(mtime).unwrap_or(Duration::ZERO);
        if age <= min_safe_age {
            continue;
        }
        if idx >= cfg.keep_daily_logs || age > cfg.log_max_age {
            if std::fs::remove_file(&path).is_ok() {
                summary.removed_files += 1;
                summary.freed_bytes += len;
            }
        }
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<(PathBuf, SystemTime, u64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_files_recursive(&path, out);
        } else if meta.is_file() {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push((path, mtime, meta.len()));
        }
    }
}

fn prune_dir_tree(
    dir: &Path,
    now: SystemTime,
    max_files: usize,
    max_age: Duration,
    summary: &mut LogCleanupSummary,
) {
    if !dir.is_dir() {
        return;
    }
    let mut files = Vec::new();
    collect_files_recursive(dir, &mut files);
    files.sort_by(|a, b| b.1.cmp(&a.1));

    for (idx, (path, mtime, len)) in files.into_iter().enumerate() {
        let age = now.duration_since(mtime).unwrap_or(Duration::ZERO);
        if idx >= max_files || age > max_age {
            if std::fs::remove_file(&path).is_ok() {
                summary.removed_files += 1;
                summary.freed_bytes += len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_dir_defaults_and_switches() {
        let prev = logs_dir();
        let custom = std::env::temp_dir().join("xbemod_test_profile").join("Logs");
        set_logs_dir(&custom);
        assert_eq!(logs_dir(), custom);
        assert_eq!(logs_path("village_crops"), custom.join("village_crops"));
        set_logs_dir(&prev);
    }

    #[test]
    fn cleanup_missing_dir_returns_zero() {
        let missing = std::env::temp_dir().join("xbemod_nonexistent_logs_dir_zzz");
        let s = cleanup_logs_dir(&missing, &LogCleanupConfig::default());
        assert_eq!(s, LogCleanupSummary::default());
    }

    #[test]
    fn cleanup_prunes_excess_debug_files_and_keeps_reports() {
        let root = std::env::temp_dir().join(format!("xbemod_log_clean_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let crops = root.join("attack_crops");
        std::fs::create_dir_all(&crops).unwrap();

        let report_txt = root.join("attack_report.txt");
        let report_csv = root.join("attack_log.csv");
        std::fs::write(&report_txt, "keep me").unwrap();
        std::fs::write(&report_csv, "keep,me").unwrap();

        for i in 0..5 {
            std::fs::write(crops.join(format!("img_{i}.png")), vec![1u8; 64]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }

        let cfg = LogCleanupConfig {
            debug_max_files_per_dir: 2,
            ..Default::default()
        };
        let summary = cleanup_logs_dir(&root, &cfg);
        assert_eq!(summary.removed_files, 3);
        assert_eq!(summary.freed_bytes, 3 * 64);
        assert!(report_txt.exists());
        assert!(report_csv.exists());
        assert_eq!(std::fs::read_dir(&crops).unwrap().count(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }
}