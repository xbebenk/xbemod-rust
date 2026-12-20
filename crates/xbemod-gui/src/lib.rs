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

pub fn window_state_path() -> std::path::PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return std::path::PathBuf::from(local)
            .join("xbeMod")
            .join("window_state.json");
    }
    xbemod_common::logs_path("window_state.json")
}

pub fn load_window_state() -> Option<WindowState> {
    let path = window_state_path();
    let raw = std::fs::read_to_string(path).ok()?;
    let mut ws: WindowState = serde_json::from_str(&raw).ok()?;
    if !ws.is_valid_to_save() {
        return None;
    }
    ws.width = ws.width.max(560.0);
    ws.height = ws.height.max(480.0);
    Some(ws)
}

pub fn save_window_state(ws: &WindowState) {
    if !ws.is_valid_to_save() {
        return;
    }
    let path = window_state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(ws) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}

