//! egui desktop studio UI for configuring, monitoring, and testing xbeMod.
//!
//! Tabs: Dashboard, Logs, Attack Report, Vision Tester, Village, Attack & Search,
//! Upgrades, Donate, General & Accounts, Emulator, Notify & Advanced, About.

pub mod app;
pub mod settings;
pub mod theme;
pub mod tray;
pub mod widgets;

pub use app::{format_window_title, global_log_buffer, push_global_log, set_log_level_handler, ConfigApp, LogEntry};
pub use theme::apply_modern_theme;

/// Embedded 256x256 application icon PNG.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app_icon.png");

/// Decode embedded app icon for eframe/egui `ViewportBuilder::with_icon`.
pub fn load_app_icon_data() -> Option<eframe::egui::IconData> {
    eframe::icon_data::from_png_bytes(APP_ICON_PNG).ok()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
}

impl WindowState {
    pub fn is_valid_to_save(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.x > -3000.0
            && self.y > -3000.0
            && self.width >= 400.0
            && self.height >= 300.0
    }

    pub fn approx_eq(&self, other: &Self) -> bool {
        (self.x - other.x).abs() < 1.0
            && (self.y - other.y).abs() < 1.0
            && (self.width - other.width).abs() < 1.0
            && (self.height - other.height).abs() < 1.0
            && self.sidebar_collapsed == other.sidebar_collapsed
    }
}

/// Path to the per-profile `window_state.json` file (`Profiles/<name>/window_state.json`).
pub fn profile_window_state_path(profile_root: &std::path::Path) -> std::path::PathBuf {
    profile_root.join("window_state.json")
}

/// Legacy global `%LOCALAPPDATA%\xbeMod\window_state.json` path (read-only migration fallback).
fn legacy_window_state_path() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| std::path::PathBuf::from(local).join("xbeMod").join("window_state.json"))
}

fn read_window_state_file(path: &std::path::Path) -> Option<WindowState> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut ws: WindowState = serde_json::from_str(&raw).ok()?;
    if !ws.is_valid_to_save() {
        return None;
    }
    ws.width = ws.width.max(560.0);
    ws.height = ws.height.max(480.0);
    Some(ws)
}

/// Load window state for `profile_root`, falling back (read-only) to the legacy AppData file
/// when the profile does not yet have its own `window_state.json`.
pub fn load_window_state_for_profile(profile_root: &std::path::Path) -> Option<WindowState> {
    let profile_path = profile_window_state_path(profile_root);
    if let Some(ws) = read_window_state_file(&profile_path) {
        return Some(ws);
    }
    legacy_window_state_path().and_then(|p| read_window_state_file(&p))
}

/// Save window state to `Profiles/<name>/window_state.json`.
pub fn save_window_state_for_profile(profile_root: &std::path::Path, ws: &WindowState) {
    if !ws.is_valid_to_save() {
        return;
    }
    let path = profile_window_state_path(profile_root);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(ws) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }

    #[test]
    fn window_state_roundtrip_per_profile() {
        let base = std::env::temp_dir().join(format!("xbemod_ws_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let p1 = base.join("ProfileA");
        let p2 = base.join("ProfileB");

        let ws1 = WindowState {
            x: 100.0,
            y: 80.0,
            width: 900.0,
            height: 700.0,
            sidebar_collapsed: false,
        };
        let ws2 = WindowState {
            x: 320.0,
            y: 120.0,
            width: 450.0, // clamped to min 560 on load
            height: 360.0, // clamped to min 480 on load
            sidebar_collapsed: true,
        };

        save_window_state_for_profile(&p1, &ws1);
        save_window_state_for_profile(&p2, &ws2);

        let loaded1 = load_window_state_for_profile(&p1).unwrap();
        let loaded2 = load_window_state_for_profile(&p2).unwrap();
        assert_eq!(loaded1, ws1);
        assert_eq!(loaded2.x, 320.0);
        assert_eq!(loaded2.y, 120.0);
        assert_eq!(loaded2.width, 560.0);
        assert_eq!(loaded2.height, 480.0);
        assert!(loaded2.sidebar_collapsed);

        let _ = std::fs::remove_dir_all(&base);
    }
}

