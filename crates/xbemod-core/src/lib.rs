//! Core bot logic: village, army, attack, search, scheduler.
//!
//! Orchestrates the main loop using VisionSystem + EmulatorControl.

pub mod attack;
pub mod attack_csv;
pub mod auto_upgrade;
pub mod bot;
pub mod builderbase;
pub mod capital;
pub mod clan_games;
pub mod control;
pub mod donate;
pub mod helpers;
pub mod humanize;
pub mod notify;
pub mod screen;
pub mod state;
pub mod village;
pub mod vision_lab;
pub mod vision_test;

pub use attack::{AccountLootTotals, AttackReportEntry, SessionLootReport};
pub use bot::{AccountRuntimeSnapshot, Bot, BotTelemetry, CapitalAccountReport, GameState, RunState};
pub use clan_games::ClanGamesAccountReport;
pub use screen::{
    check_main_screen, check_obstacles, check_screen, classify_problem_kind, crop_problem_image, is_obstacle_stuck_xbemod_error,
    detect_screen, dismiss_screen_step, dismiss_screen_step_with_image, inspect_screen,
    wait_main_screen, wait_main_screen_kind, CoCScreenConfig, MainKind, ProblemClassification,
    ProblemKind, ScreenCheck, ScreenStep,
};
pub use state::BotState;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}