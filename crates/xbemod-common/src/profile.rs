//! Profile management: folder paths, building data, stats.
//!
//! Each profile lives under `Profiles/<name>/` with config.ini (now config.toml),
//! building.ini, stats_buildings.ini, Logs/, Loots/, Temp/Debug/.

use crate::config::{BotConfig, load_config, save_config, validate_config};
use crate::error::{XbeModError, Result};
use std::path::{Path, PathBuf};

/// A profile encapsulates a village's configuration and runtime state.
#[derive(Debug, Clone)]
pub struct Profile {
    /// Human-readable profile name.
    pub name: String,
    /// Loaded configuration.
    pub config: BotConfig,
    /// Root path to the profile folder.
    pub root: PathBuf,
    /// Path to config.toml.
    pub config_path: PathBuf,
    /// Path to building.ini.
    pub building_path: PathBuf,
    /// Path to stats_buildings.ini.
    pub stats_path: PathBuf,
    /// Path to Logs/ directory.
    pub logs_path: PathBuf,
    /// Path to Loots/ directory.
    pub loots_path: PathBuf,
    /// Path to Temp/Debug/ directory.
    pub temp_debug_path: PathBuf,
}

impl Profile {
    /// Create a new Profile from a root folder path.
    pub fn load(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| XbeModError::NotFound("profile root has no name".into()))?
            .to_string();

        let config_path = root.join("config.toml");
        let building_path = root.join("building.ini");
        let stats_path = root.join("stats_buildings.ini");
        let logs_path = root.join("Logs");
        let loots_path = root.join("Loots");
        let temp_debug_path = root.join("Temp").join("Debug");

        // Ensure directories exist
        for dir in &[&logs_path, &loots_path, &temp_debug_path] {
            std::fs::create_dir_all(dir).map_err(|e| XbeModError::Io(e))?;
        }

        let config = if config_path.exists() {
            load_config(&config_path)?
        } else {
            BotConfig::default()
        };

        validate_config(&config)?;

        Ok(Self {
            name,
            config,
            root,
            config_path,
            building_path,
            stats_path,
            logs_path,
            loots_path,
            temp_debug_path,
        })
    }

    /// Save the current config to disk.
    pub fn save(&self) -> Result<()> {
        save_config(&self.config, &self.config_path)
            .map_err(|e| XbeModError::Config(e.to_string()))
    }

    /// Reload config from disk (discarding in-memory changes).
    pub fn reload(&mut self) -> Result<()> {
        self.config = load_config(&self.config_path)?;
        validate_config(&self.config)?;
        Ok(())
    }

    /// Update config and persist.
    pub fn update_config<F>(&mut self, f: F) -> Result<()>
    where
        F: FnOnce(&mut BotConfig),
    {
        f(&mut self.config);
        validate_config(&self.config)?;
        self.save()
    }

    /// Get the path for a debug screenshot filename.
    pub fn debug_path(&self, feature: &str, filename: &str) -> PathBuf {
        self.temp_debug_path.join(feature).join(filename)
    }
}

/// Scan the Profiles/ directory and return all profile names.
pub fn list_profiles(base: impl AsRef<Path>) -> Result<Vec<String>> {
    let base = base.as_ref();
    if !base.exists() {
        return Ok(vec![]);
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(base).map_err(|e| XbeModError::Io(e))? {
        let entry = entry.map_err(|e| XbeModError::Io(e))?;
        let path = entry.path();
        if path.is_dir() && path.join("config.toml").exists() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn list_profiles_empty_when_missing() {
        let names = list_profiles(std::env::temp_dir().join("nonexistent_xbemod_profiles")).unwrap();
        assert!(names.is_empty());
    }
}
