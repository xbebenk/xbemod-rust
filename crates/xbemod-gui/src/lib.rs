//! egui config UI - headless by default, opens on demand.
//!
//! Tabs mirror the AutoIt GUI: General, Attack, Search, Upgrade, Donate,
//! Notify (placeholder), Scheduler, Advanced, Profiles, Logs.

#![warn(missing_docs)]

pub mod app;

pub use app::ConfigApp;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}
