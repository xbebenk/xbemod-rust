//! Angry Roots: the user's SmartFarm variant strategy.
//!
//! Identical tactical flow to `run_smart_farm` (side scoring, King/Queen funnel,
//! tank-first waves, live spell monitoring, EBO exit) with:
//! - a single attack side (the plan's primary side);
//! - every Earthquake spell pre-cast on the detected enemy Town Hall;
//! - the Bat spell cast LAST, on the Town Hall.
//!
//! Designed for TH17 raid farming (3 quakes donated via Clan Castle).
//! The shared tactical sequence stays in `smart_farm.rs`; this file only selects
//! the variant via [`SmartFarmOptions::anger_roots`].

use crate::attack::models::{AttackBar, AttackSummary, LootInfo};
use crate::attack::smart_farm::{run_smart_farm_opts, SmartFarmOptions};
use crate::bot::Bot;
use anyhow::Result;

/// Run the "Angry Roots" attack strategy on `AttackPage`.
pub async fn run_anger_roots(
    bot: &mut Bot,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    run_smart_farm_opts(bot, bar, target_loot, SmartFarmOptions::anger_roots()).await
}
