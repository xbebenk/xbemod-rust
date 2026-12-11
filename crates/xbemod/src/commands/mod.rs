//! Test subcommands.

pub mod test_donate;
pub mod test_upgrade_flow;
pub mod test_upgrades;

pub use test_donate::{test_donate_cmd, TestDonateArgs};
pub use test_upgrade_flow::test_upgrade_flow_cmd;
pub use test_upgrades::test_upgrades_cmd;