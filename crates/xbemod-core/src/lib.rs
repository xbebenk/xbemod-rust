//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

pub mod attack;
pub mod attack_csv;
pub mod auto_upgrade;
pub mod bot;
pub mod control;
pub mod donate;
pub mod helpers;
pub mod screen;
pub mod state;
pub mod village;
pub mod vision_test;

pub use attack::{AccountLootTotals, AttackReportEntry, SessionLootReport};
pub use bot::{Bot, BotTelemetry, GameState, RunState};
pub use screen::{detect_screen, dismiss_screen_step, inspect_screen, wait_main_screen, CoCScreenConfig, MainKind, ScreenStep};
pub use state::BotState;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}