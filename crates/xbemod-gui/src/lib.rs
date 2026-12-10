//! egui config UI - headless by default, opens on demand.
//!
//! Tabs mirror the AutoIt GUI: General, Attack, Search, Upgrade, Donate,
//! Notify, Scheduler, Advanced, Profiles, Logs.

pub mod app;
pub mod settings;
pub mod theme;
pub mod widgets;

pub use app::{global_log_buffer, push_global_log, set_log_level_handler, ConfigApp, LogEntry};
pub use theme::apply_modern_theme;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}

