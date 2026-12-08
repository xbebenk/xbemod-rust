//! Modul Auto-Upgrade: model data, aset, scoring, vision, actions, runner.

pub mod models;
pub mod roi;
pub mod assets;
pub mod apprentice;
pub mod scoring;
pub mod vision;
pub mod actions;
pub mod runner;

pub use models::*;
pub use roi::*;
pub use assets::*;
pub use apprentice::*;
pub use scoring::*;
pub use vision::*;
pub use actions::*;
pub use runner::*;