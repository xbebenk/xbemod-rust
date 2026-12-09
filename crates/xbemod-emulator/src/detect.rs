//! MuMu instance detection and path resolution.
//!
//! Detection uses `MuMuManager.exe info -v all` (JSON) as the primary source,
//! with `adb devices` as a fallback.

use crate::{EmulatorInfo, EmulatorState, MuMuPaths};
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Resolve MuMu install paths from optional config overrides.
///
/// - install_dir: override, else known path, else scan `C:\Program Files*\Netease\MuMuPlayerGlobal-*`.
/// - adb: override, else `<install>\shell\adb.exe`.
pub fn detect_mumu_paths(install_dir: &str, adb_path: &str) -> Result<MuMuPaths> {
    let install_dir = resolve_install_dir(install_dir)?;
    let mumu_manager = install_dir.join("nx_main").join("MuMuManager.exe");
    if !mumu_manager.exists() {
        return Err(anyhow!(
            "MuMuManager.exe not found at {} (install dir may be wrong)",
            mumu_manager.display()
        ));
    }
    let adb = if adb_path.is_empty() {
        install_dir.join("shell").join("adb.exe")
    } else {
        PathBuf::from(adb_path)
    };
    if !adb.exists() {
        return Err(anyhow!("adb.exe not found at {}", adb.display()));
    }
    Ok(MuMuPaths {
        install_dir,
        mumu_manager,
        adb,
    })
}

fn resolve_install_dir(install_dir: &str) -> Result<PathBuf> {
    if !install_dir.is_empty() {
        let p = PathBuf::from(install_dir);
        if p.is_dir() {
            return Ok(p);
        }
        return Err(anyhow!("configured install_dir does not exist: {}", p.display()));
    }

    let known = PathBuf::from(r"C:\Program Files\Netease\MuMuPlayerGlobal-12.0");
    if known.is_dir() {
        return Ok(known);
    }

    if let Some(found) = scan_install_dirs() {
        return Ok(found);
    }

    Err(anyhow!(
        "MuMu install directory not found; set general.install_dir in config"
    ))
}

fn scan_install_dirs() -> Option<PathBuf> {
    let bases = [
        PathBuf::from(r"C:\Program Files\Netease"),
        PathBuf::from(r"C:\Program Files (x86)\Netease"),
    ];
    for base in bases {
        let entries = std::fs::read_dir(&base).ok()?;
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() && name.starts_with("MuMuPlayerGlobal-") && p.join("nx_main").is_dir() {
                return Some(p);
            }
        }
    }
    None
}

/// List all MuMu instances via `MuMuManager.exe info -v all`.
pub async fn list_mumu_instances(paths: &MuMuPaths) -> Result<Vec<EmulatorInfo>> {
    let output = Command::new(&paths.mumu_manager)
        .arg("info")
        .arg("-v")
        .arg("all")
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager info: {}", e))?;

    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager info failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    match parse_instances_json(&stdout) {
        Ok(list) if !list.is_empty() => Ok(list),
        _ => list_from_adb_devices(paths).await,
    }
}

/// Parse `MuMuManager info -v all` JSON into instance info.
///
/// Handles three shapes: top-level array, `{ "data": [...] }`, and the real
/// MuMu 12 shape: an object keyed by index string whose values are objects.
pub(crate) fn parse_instances_json(stdout: &str) -> Result<Vec<EmulatorInfo>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim())?;
    let mut out = Vec::new();

    if let Some(arr) = value.as_array() {
        for item in arr {
            if let Some(info) = parse_one(item, None) {
                out.push(info);
            }
        }
        return Ok(out);
    }

    if let Some(arr) = value
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| value.get("instances").and_then(|v| v.as_array()))
    {
        for item in arr {
            if let Some(info) = parse_one(item, None) {
                out.push(info);
            }
        }
        return Ok(out);
    }

    if let Some(obj) = value.as_object() {
        for (key, item) in obj {
            if item.is_object() {
                if let Some(info) = parse_one(item, Some(key)) {
                    out.push(info);
                }
            }
        }
    }

    Ok(out)
}

fn parse_one(item: &serde_json::Value, key: Option<&String>) -> Option<EmulatorInfo> {
    let index = item
        .get("index")
        .and_then(index_to_u32)
        .or_else(|| key.and_then(|k| k.parse::<u32>().ok()))
        .unwrap_or(0);
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let state = parse_state(item);
    let is_running = state == EmulatorState::Running;
    Some(EmulatorInfo {
        index,
        name,
        serial: String::new(),
        adb_port: 0,
        screen_size: (1080, 760),
        is_running,
        state,
    })
}

fn index_to_u32(v: &serde_json::Value) -> Option<u32> {
    match v {
        serde_json::Value::String(s) => s.parse().ok(),
        serde_json::Value::Number(n) => n.as_u64().map(|x| x as u32),
        _ => None,
    }
}

fn parse_state(item: &serde_json::Value) -> EmulatorState {
    if let Some(android) = item.get("is_android_started").and_then(|v| v.as_bool()) {
        if android {
            return EmulatorState::Running;
        }
        let proc_started = item
            .get("is_process_started")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        return if proc_started {
            EmulatorState::Unknown
        } else {
            EmulatorState::Stopped
        };
    }
    if let Some(b) = item.get("is_process_started").and_then(|v| v.as_bool()) {
        return if b {
            EmulatorState::Running
        } else {
            EmulatorState::Stopped
        };
    }
    match item.get("state") {
        Some(serde_json::Value::String(s)) => {
            let s = s.to_lowercase();
            if s.contains("run") || s.contains("start") || s == "1" {
                EmulatorState::Running
            } else if s.contains("stop") || s == "0" {
                EmulatorState::Stopped
            } else {
                EmulatorState::Unknown
            }
        }
        Some(serde_json::Value::Number(n)) => {
            if n.as_i64().unwrap_or(-1) == 1 {
                EmulatorState::Running
            } else if n.as_i64().unwrap_or(-1) == 0 {
                EmulatorState::Stopped
            } else {
                EmulatorState::Unknown
            }
        }
        _ => EmulatorState::Stopped,
    }
}

/// Query the ADB serial for a running instance via `MuMuManager adb -v <index>`.
/// Returns None if the instance is not running or the serial cannot be parsed.
pub async fn get_adb_serial(paths: &MuMuPaths, index: u32) -> Option<String> {
    let output = Command::new(&paths.mumu_manager)
        .arg("adb")
        .arg("-v")
        .arg(index.to_string())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    extract_serial(&stdout)
}

fn extract_serial(s: &str) -> Option<String> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(s.trim()) {
        // MuMuManager adb -v returns {"adb_host": "...", "adb_port": NNNN}
        if let Some(host) = v.get("adb_host").and_then(|x| x.as_str()) {
            if let Some(port) = v.get("adb_port").and_then(|x| x.as_u64()) {
                return Some(format!("{}:{}", host, port));
            }
        }
        if let Some(serial) = v.get("serial").and_then(|x| x.as_str()) {
            return Some(serial.to_string());
        }
    }
    for token in s.split_whitespace() {
        if token.contains(':') && token.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
        {
            return Some(token.to_string());
        }
        if token.starts_with("emulator-") {
            return Some(token.to_string());
        }
    }
    None
}

async fn list_from_adb_devices(paths: &MuMuPaths) -> Result<Vec<EmulatorInfo>> {
    let output = crate::adb_command(&paths.adb)
        .arg("devices")
        .output()
        .await
        .map_err(|e| anyhow!("failed to run adb devices: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in stdout.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let serial = parts.next().unwrap_or("").to_string();
        let status = parts.next().unwrap_or("");
        if serial.is_empty() {
            continue;
        }
        let port = serial.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let state = if status == "device" {
            EmulatorState::Running
        } else {
            EmulatorState::Unknown
        };
        out.push(EmulatorInfo {
            index: 0,
            name: serial.clone(),
            serial,
            adb_port: port,
            screen_size: (1080, 760),
            is_running: state == EmulatorState::Running,
            state,
        });
    }
    Ok(out)
}

/// Detect a specific running instance by index.
pub async fn detect_running_mumu(paths: &MuMuPaths, index: u32) -> Option<EmulatorInfo> {
    let instances = list_mumu_instances(paths).await.ok()?;
    instances
        .into_iter()
        .find(|i| i.index == index && i.is_running)
}

/// Parse the `hostPath` of the `MuMuShared` shared folder from a `.nemu` file.
pub(crate) fn parse_shared_from_nemu(nemu: &Path) -> Option<PathBuf> {
    let content = std::fs::read_to_string(nemu).ok()?;
    for line in content.lines() {
        if line.contains("SharedFolder") && line.contains("MuMuShared") {
            if let Some(start) = line.find("hostPath=\"") {
                let rest = &line[start + "hostPath=\"".len()..];
                if let Some(end) = rest.find('"') {
                    return Some(PathBuf::from(&rest[..end]));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_real_mumu_object() {
        let json = r#"{
            "0": {"index":"0","name":"Android Device","is_android_started":false,"is_process_started":false},
            "1": {"index":"1","name":"MuMu-1","is_android_started":true,"is_process_started":true},
            "3": {"index":"3","name":"MuMu-3","is_android_started":false,"is_process_started":false}
        }"#;
        let list = parse_instances_json(json).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].index, 0);
        assert!(!list[0].is_running);
        assert_eq!(list[1].index, 1);
        assert!(list[1].is_running);
        assert_eq!(list[1].name, "MuMu-1");
    }

    #[test]
    fn parse_array_still_works() {
        let json = r#"[{"index":0,"name":"x","state":"running","adb_port":5555}]"#;
        let list = parse_instances_json(json).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].is_running);
    }

    #[test]
    fn parse_empty_object() {
        assert!(parse_instances_json("{}").unwrap().is_empty());
    }

    #[test]
    fn extract_serial_from_plain() {
        assert_eq!(extract_serial("127.0.0.1:16384"), Some("127.0.0.1:16384".to_string()));
    }

    #[test]
    fn extract_serial_from_json() {
        assert_eq!(
            extract_serial(r#"{"serial":"127.0.0.1:5555"}"#),
            Some("127.0.0.1:5555".to_string())
        );
    }

    #[test]
    fn detect_paths_missing_install() {
        let err = detect_mumu_paths(r"C:\nonexistent\mumu", "").unwrap_err();
        assert!(err.to_string().contains("install_dir"));
    }
}


