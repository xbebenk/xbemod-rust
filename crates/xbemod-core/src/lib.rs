//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

pub mod village;
pub mod village_size;
pub mod bot;
pub mod state;
pub mod screen;
pub mod village_report;
pub mod attack_csv;
pub mod vision_test;
pub mod auto_upgrade;
pub mod helpers;

pub use village::*;
pub use village_size::*;
pub use bot::*;
pub use state::*;
pub use screen::*;
pub use village_report::*;
pub use attack_csv::*;
pub use auto_upgrade::*;
pub use helpers::*;

// Re-export specific vision_test functions needed by GUI
pub use vision_test::{read_upgrade_menu, UpgradeRow};

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}