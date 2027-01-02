//! MuMu emulator settings: version, renderer, resolution, shared folder.
//!
//! Reads and writes player settings through `MuMuManager.exe setting`,
//! reads the product version through `MuMuManager.exe version`, and resolves
//! the per-instance shared folder from the instance `.nemu` file.

use crate::detect::{get_adb_serial, list_mumu_instances};
use crate::shared::shared_from_instance_nemu;
use crate::{EmulatorState, MuMuPaths};
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::process::Command;

/// Graphics renderer used by the emulator instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererMode {
    /// Vulkan renderer (`renderer_mode = "vk"`).
    Vk,
    /// DirectX renderer (`renderer_mode = "dx"`).
    Dx,
    /// Renderer could not be determined.
    Unknown,
}

impl Default for RendererMode {
    fn default() -> Self {
        RendererMode::Unknown
    }
}

impl RendererMode {
    /// Parse a raw `renderer_mode` value.
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "vk" => RendererMode::Vk,
            "dx" => RendererMode::Dx,
            _ => RendererMode::Unknown,
        }
    }

    /// Canonical string form accepted by MuMuManager.
    pub fn as_str(&self) -> &'static str {
        match self {
            RendererMode::Vk => "vk",
            RendererMode::Dx => "dx",
            RendererMode::Unknown => "unknown",
        }
    }
}

/// Fully detected emulator settings for one instance.
#[derive(Debug, Clone, Default)]
pub struct EmulatorSettings {
    /// Instance display name (e.g. "MuMu-3").
    pub name: String,
    /// Runtime state (Running / Stopped / Unknown).
    pub state: EmulatorState,
    /// Product / core version (e.g. "6.5.2.0").
    pub version: String,
    /// Graphics renderer mode.
    pub renderer: RendererMode,
    /// Horizontal resolution in pixels.
    pub resolution_width: u32,
    /// Vertical resolution in pixels.
    pub resolution_height: u32,
    /// DPI.
    pub resolution_dpi: u32,
    /// Resolution preset mode ("custom", "tablet", "phone", "widescreen").
    pub resolution_mode: String,
    /// Resolved shared folder for this instance (from `.nemu`).
    pub shared_folder: Option<PathBuf>,
    /// ADB serial for the running instance (empty if not running).
    pub adb_serial: String,
    /// All raw key/value settings as reported by MuMuManager.
    pub raw: HashMap<String, String>,
}

/// Query the emulator product version via `MuMuManager.exe version`.
pub async fn get_version(paths: &MuMuPaths) -> Result<String> {
    let output = Command::new(&paths.mumu_manager)
        .arg("version")
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager version: {}", e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager version failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    Ok(value
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

/// Return every setting key/value for an instance via `setting --all`.
pub async fn get_all_settings(
    paths: &MuMuPaths,
    index: u32,
) -> Result<HashMap<String, String>> {
    let output = Command::new(&paths.mumu_manager)
        .arg("setting")
        .arg("-v")
        .arg(index.to_string())
        .arg("--all")
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager setting --all: {}", e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager setting --all failed for {}: {}",
            index,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let mut map = HashMap::new();
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let s = match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            map.insert(k.clone(), s);
        }
    }
    Ok(map)
}

/// Read a single setting value for an instance.
pub async fn get_setting(paths: &MuMuPaths, index: u32, key: &str) -> Result<String> {
    let all = get_all_settings(paths, index).await?;
    all.get(key)
        .cloned()
        .ok_or_else(|| anyhow!("setting key '{}' not found for instance {}", key, index))
}

/// Write multiple settings in one call.
///
/// Keys/values are applied pairwise: `--key k1 --value v1 --key k2 --value v2`.
/// An empty value is sent as `__null__` (MuMuManager convention to clear a key).
pub async fn set_settings(
    paths: &MuMuPaths,
    index: u32,
    pairs: &[(String, String)],
) -> Result<()> {
    if pairs.is_empty() {
        return Ok(());
    }
    let mut cmd = Command::new(&paths.mumu_manager);
    cmd.arg("setting").arg("-v").arg(index.to_string());
    for (k, v) in pairs {
        cmd.arg("--key").arg(k);
        if v.is_empty() {
            cmd.arg("--value").arg("__null__");
        } else {
            cmd.arg("--value").arg(v);
        }
    }
    let output = cmd
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager setting: {}", e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager setting failed for {} (exit {}): stderr={:?} stdout={:?}",
            index,
            output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

/// Change the graphics renderer (`vk` or `dx`).
pub async fn set_renderer(paths: &MuMuPaths, index: u32, mode: RendererMode) -> Result<()> {
    if mode == RendererMode::Unknown {
        return Err(anyhow!("refusing to set renderer to an unknown mode"));
    }
    set_settings(
        paths,
        index,
        &[( "renderer_mode".to_string(), mode.as_str().to_string() )],
    )
    .await
}

/// Resize the instance resolution (switches `resolution_mode` to `custom`).
pub async fn set_resolution(
    paths: &MuMuPaths,
    index: u32,
    width: u32,
    height: u32,
    dpi: u32,
) -> Result<()> {
    set_settings(
        paths,
        index,
        &[
            ("resolution_mode".to_string(), "custom".to_string()),
            ("resolution_width.custom".to_string(), width.to_string()),
            ("resolution_height.custom".to_string(), height.to_string()),
            ("resolution_dpi.custom".to_string(), dpi.to_string()),
        ],
    )
    .await
}

/// Set only the density (DPI). In MuMu 12 this also drives font scaling.
/// Writes the writable `resolution_dpi.custom` key.
pub async fn set_density(paths: &MuMuPaths, index: u32, dpi: u32) -> Result<()> {
    set_settings(
        paths,
        index,
        &[
            ("resolution_mode".to_string(), "custom".to_string()),
            ("resolution_dpi.custom".to_string(), dpi.to_string()),
        ],
    )
    .await
}

/// Set font scaling. MuMu 12 has no separate font key: font scale is tied to
/// the display density, so this writes `resolution_dpi` (value in DPI).
pub async fn set_font_scale(paths: &MuMuPaths, index: u32, dpi: u32) -> Result<()> {
    set_density(paths, index, dpi).await
}

/// Rename an instance via `MuMuManager rename -v <index> --name <name>`.
pub async fn rename_instance(paths: &MuMuPaths, index: u32, name: &str) -> Result<()> {
    let output = Command::new(&paths.mumu_manager)
        .arg("rename")
        .arg("-v")
        .arg(index.to_string())
        .arg("--name")
        .arg(name)
        .output()
        .await
        .map_err(|e| anyhow!("failed to rename instance {}: {}", index, e))?;
    if !output.status.success() {
        return Err(anyhow!(
            "MuMuManager rename failed for {} (exit {}): stderr={:?} stdout={:?}",
            index,
            output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

/// Detect every relevant setting for an instance in one shot.
pub async fn detect_settings(paths: &MuMuPaths, index: u32) -> Result<EmulatorSettings> {
    let version = match get_version(paths).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("MuMu detect_settings(instance={}): get_version failed: {}", index, e);
            String::new()
        }
    };
    let raw = get_all_settings(paths, index).await?;
    let get = |k: &str| raw.get(k).cloned().unwrap_or_default();

    let renderer = RendererMode::from_str(&get("renderer_mode"));
    let parse_px = |k: &str| get(k).parse::<f64>().map(|v| v.round() as u32).unwrap_or(0);
    let resolution_width = parse_px("resolution_width");
    let resolution_height = parse_px("resolution_height");
    let resolution_dpi = parse_px("resolution_dpi");
    let resolution_mode = get("resolution_mode");

    let shared_folder = shared_from_instance_nemu(paths, &index.to_string());

    // Determine running state; only query adb when actually running.
    let state = match list_mumu_instances(paths).await {
        Ok(list) => list
            .into_iter()
            .find(|i| i.index == index)
            .map(|i| i.state)
            .unwrap_or_else(|| {
                tracing::warn!("MuMu detect_settings(instance={}): not found in list_mumu_instances", index);
                EmulatorState::Unknown
            }),
        Err(e) => {
            tracing::warn!("MuMu detect_settings(instance={}): list_mumu_instances failed: {}", index, e);
            EmulatorState::Unknown
        }
    };
    let adb_serial = if state == EmulatorState::Running {
        match get_adb_serial(paths, index).await {
            Some(s) => s,
            None => {
                tracing::warn!("MuMu detect_settings(instance={}): running but ADB serial unavailable", index);
                String::new()
            }
        }
    } else {
        String::new()
    };
    let name = get("player_name");

    Ok(EmulatorSettings {
        name,
        state,
        version,
        renderer,
        resolution_width,
        resolution_height,
        resolution_dpi,
        resolution_mode,
        shared_folder,
        adb_serial,
        raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_parse() {
        assert_eq!(RendererMode::from_str("vk"), RendererMode::Vk);
        assert_eq!(RendererMode::from_str("DX"), RendererMode::Dx);
        assert_eq!(RendererMode::from_str("gl"), RendererMode::Unknown);
        assert_eq!(RendererMode::Vk.as_str(), "vk");
    }
}