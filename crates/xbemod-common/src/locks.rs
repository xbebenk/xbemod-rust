//! OS-level file locks for multi-instance safety (per-profile & per-emulator-instance).

use crate::config::{load_config, BotConfig};
use crate::profile::Profile;
use anyhow::Result;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Held OS advisory/mandatory file lock; automatically released when dropped or process exits.
#[derive(Debug)]
pub struct InstanceLockGuard {
    _file: File,
    path: PathBuf,
}

impl InstanceLockGuard {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn try_lock_file(path: &Path) -> std::io::Result<Option<InstanceLockGuard>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;

    match file.try_lock() {
        Ok(()) => {
            let _ = file.set_len(0);
            let _ = file.seek(SeekFrom::Start(0));
            let _ = writeln!(file, "pid={}", std::process::id());
            let _ = file.flush();
            Ok(Some(InstanceLockGuard {
                _file: file,
                path: path.to_path_buf(),
            }))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Try acquiring exclusive lock for a profile folder (`Profiles/<name>/.instance.lock`).
/// Returns `Ok(None)` when another process already holds the lock.
pub fn try_acquire_profile_lock(profile_root: &Path) -> std::io::Result<Option<InstanceLockGuard>> {
    try_lock_file(&profile_root.join(".instance.lock"))
}

/// Return `true` if another process currently holds the lock on `profile_root`.
pub fn is_profile_locked(profile_root: &Path) -> bool {
    matches!(try_acquire_profile_lock(profile_root), Ok(None))
}

/// Normalize emulator name so `"mumu"` / `"MuMu"` / `"bs5"` / `"BlueStacks5"` share canonical lock keys.
pub fn normalize_emulator_key(emulator: &str) -> String {
    let trimmed = emulator.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.contains("mumu") {
        return "mumu".to_string();
    }
    if trimmed == "bs5" || trimmed.contains("bluestacks") {
        return "bluestacks5".to_string();
    }
    let clean: String = trimmed
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if clean.is_empty() {
        "mumu".to_string()
    } else {
        clean
    }
}

/// Normalize emulator instance identifier for lock filename safety.
pub fn normalize_instance_key(instance: &str) -> String {
    let clean: String = instance
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "0".to_string()
    } else {
        clean
    }
}

fn global_emulator_locks_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|local| PathBuf::from(local).join("xbeMod").join("locks"))
}

fn emulator_lock_path(profiles_dir: &Path, emulator: &str, instance: &str) -> PathBuf {
    let emu = normalize_emulator_key(emulator);
    let inst = normalize_instance_key(instance);
    let base = global_emulator_locks_dir().unwrap_or_else(|| profiles_dir.join(".locks"));
    base.join(format!("emu_{}_{}.lock", emu, inst))
}

/// Try acquiring exclusive lock inside an explicit `locks_dir` (isolated helper for tests).
pub fn try_acquire_emulator_lock_in(
    locks_dir: &Path,
    emulator: &str,
    instance: &str,
) -> std::io::Result<Option<InstanceLockGuard>> {
    let emu = normalize_emulator_key(emulator);
    let inst = normalize_instance_key(instance);
    try_lock_file(&locks_dir.join(format!("emu_{}_{}.lock", emu, inst)))
}

/// Try acquiring machine-wide exclusive lock for `(emulator, instance)` under `%LOCALAPPDATA%\xbeMod\locks\`
/// (falls back to `profiles_dir/.locks` if `LOCALAPPDATA` is unset).
/// Returns `Ok(None)` when another running bot holds this emulator+instance, even from a different folder.
pub fn try_acquire_emulator_lock(
    profiles_dir: &Path,
    emulator: &str,
    instance: &str,
) -> std::io::Result<Option<InstanceLockGuard>> {
    let lock_path = emulator_lock_path(profiles_dir, emulator, instance);
    try_lock_file(&lock_path)
}

/// Return `true` if another process currently holds the lock for `(emulator, instance)`.
pub fn is_emulator_in_use(profiles_dir: &Path, emulator: &str, instance: &str) -> bool {
    matches!(
        try_acquire_emulator_lock(profiles_dir, emulator, instance),
        Ok(None)
    )
}

/// Startup result for GUI launch (with optional redirect to `<profile>2`, etc.).
#[derive(Debug)]
pub struct GuiProfileStartup {
    pub profile: Profile,
    pub lock: InstanceLockGuard,
    pub redirected_from: Option<String>,
    pub created_new: bool,
}

/// Open `requested_name` with an exclusive profile lock.
/// If `requested_name` is already locked by another instance, reuse the first unlocked
/// `<requested_name>2..` profile or auto-create a new copy of `<requested_name>`'s config.
pub fn resolve_or_auto_create_gui_profile(
    profiles_dir: &Path,
    requested_name: &str,
) -> Result<GuiProfileStartup> {
    let req_dir = profiles_dir.join(requested_name);
    if let Some(lock) = try_acquire_profile_lock(&req_dir)? {
        let mut profile = Profile::load(&req_dir)?;
        if !profile.config_path.exists() {
            profile.config.general.profile_name = profile.name.clone();
            profile.save()?;
        }
        return Ok(GuiProfileStartup {
            profile,
            lock,
            redirected_from: None,
            created_new: false,
        });
    }

    let source_cfg_path = req_dir.join("config.toml");
    let source_cfg = if source_cfg_path.exists() {
        load_config(&source_cfg_path).unwrap_or_else(|_| BotConfig::default())
    } else {
        BotConfig::default()
    };

    for idx in 2..=99u32 {
        let cand_name = format!("{}{}", requested_name, idx);
        let cand_dir = profiles_dir.join(&cand_name);
        let existed = cand_dir.join("config.toml").exists();

        let Some(lock) = try_acquire_profile_lock(&cand_dir)? else {
            continue;
        };

        if existed {
            let profile = Profile::load(&cand_dir)?;
            return Ok(GuiProfileStartup {
                profile,
                lock,
                redirected_from: Some(requested_name.to_string()),
                created_new: false,
            });
        }

        let mut profile = Profile::load(&cand_dir)?;
        profile.config = source_cfg.clone();
        profile.config.general.profile_name = cand_name.clone();
        profile.save()?;
        return Ok(GuiProfileStartup {
            profile,
            lock,
            redirected_from: Some(requested_name.to_string()),
            created_new: true,
        });
    }

    anyhow::bail!(
        "Semua slot profile turunan '{}' (2..99) sedang terpakai.",
        requested_name
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xbemod_locks_test_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn profile_and_emulator_locks_block_concurrent_holders_and_release_on_drop() {
        let dir = temp_test_dir("basic");
        let prof_a = dir.join("AkunA");

        let g1 = try_acquire_profile_lock(&prof_a).unwrap();
        assert!(g1.is_some());
        assert!(is_profile_locked(&prof_a));
        assert!(try_acquire_profile_lock(&prof_a).unwrap().is_none());
        drop(g1);
        assert!(!is_profile_locked(&prof_a));
        assert!(try_acquire_profile_lock(&prof_a).unwrap().is_some());

        let e1 = try_acquire_emulator_lock_in(&dir, "MuMu", "0").unwrap();
        assert!(e1.is_some());
        assert!(try_acquire_emulator_lock_in(&dir, "mumu", "0").unwrap().is_none());
        assert!(try_acquire_emulator_lock_in(&dir, "mumu", "1").unwrap().is_some());
        assert!(try_acquire_emulator_lock_in(&dir, "bs5", "0").unwrap().is_some());
        drop(e1);
        assert!(try_acquire_emulator_lock_in(&dir, "MuMu", "0").unwrap().is_some());

        // Cross-folder check: two different Profiles directories share the global emulator lock
        let dir_a = dir.join("FolderA");
        let dir_b = dir.join("FolderB");
        let uniq_inst = format!("test_cross_{}", std::process::id());
        let g_lock = try_acquire_emulator_lock(&dir_a, "MuMu", &uniq_inst).unwrap();
        assert!(g_lock.is_some());
        let g_lock_path = g_lock.as_ref().unwrap().path().to_path_buf();
        assert!(is_emulator_in_use(&dir_b, "mumu", &uniq_inst));
        drop(g_lock);
        assert!(!is_emulator_in_use(&dir_b, "mumu", &uniq_inst));
        let _ = std::fs::remove_file(g_lock_path);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_gui_profile_auto_creates_then_reuses_unlocked_copy() {
        let dir = temp_test_dir("gui_redirect");
        let mut p1 = Profile::load(dir.join("xbemod")).unwrap();
        p1.config.general.profile_name = "xbemod".to_string();
        p1.config.search.filters.min_gold = 123_456;
        p1.save().unwrap();

        let s1 = resolve_or_auto_create_gui_profile(&dir, "xbemod").unwrap();
        assert_eq!(s1.profile.name, "xbemod");
        assert!(s1.redirected_from.is_none());
        assert!(!s1.created_new);

        // Second instance while xbemod is held -> auto-creates xbemod2 copying config
        let s2 = resolve_or_auto_create_gui_profile(&dir, "xbemod").unwrap();
        assert_eq!(s2.profile.name, "xbemod2");
        assert_eq!(s2.redirected_from.as_deref(), Some("xbemod"));
        assert!(s2.created_new);
        assert_eq!(s2.profile.config.search.filters.min_gold, 123_456);

        // Drop s2 and re-open second instance while s1 is still held -> reuses xbemod2!
        drop(s2);
        let s2_again = resolve_or_auto_create_gui_profile(&dir, "xbemod").unwrap();
        assert_eq!(s2_again.profile.name, "xbemod2");
        assert_eq!(s2_again.redirected_from.as_deref(), Some("xbemod"));
        assert!(!s2_again.created_new);

        drop(s2_again);
        drop(s1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}