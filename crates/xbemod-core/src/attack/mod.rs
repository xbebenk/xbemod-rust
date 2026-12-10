//! Search, AttackBar detection, and Attack execution modules (SmartFarm & CSV).

pub mod bar;
pub mod csv;
pub mod models;
pub mod roi;
pub mod runner;
pub mod search;
pub mod smart_farm;

pub use bar::{classify_unit, refresh_remaining_bar, scan_attack_bar, AttackBarAssets};
pub use csv::run_csv_attack;
pub use models::{AttackBar, AttackSlot, AttackSummary, LootInfo, SearchOutcome, UnitKind};
pub use roi::{AttackRoiConfig, DropEdge, OcrRegion};
pub use runner::run_attack_cycle;
pub use search::{
    click_next_base, end_battle_and_return_home, enter_search, matches_search_filters,
    read_enemy_loot, run_village_search,
};
pub use smart_farm::{inspect_battle_ebo, run_smart_farm, BattleEboSnapshot};