//! Shared types, config schema, and error handling for xbeMod.
//!
//! This crate defines the core domain model used across all other crates:
//! profiles, configuration, resources, troop definitions, and the error type.

//#![warn(missing_docs)]

pub mod clan_games;
pub mod config;
pub mod debug;
pub mod error;
pub mod i18n;
pub mod locks;
pub mod log_cleanup;
pub mod power;
pub mod profile;

pub use clan_games::*;
pub use config::*;
pub use debug::*;
pub use error::*;
pub use i18n::*;
pub use locks::*;
pub use log_cleanup::*;
pub use power::*;
pub use profile::*;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}
