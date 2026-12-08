//! Data models & configuration untuk Auto-Upgrade.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Jenis sumber daya yang dipakai untuk upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceType {
    Gold,
    Elixir,
    DarkElixir,
    Gem,
    Unknown,
}

/// Kategori prioritas upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeCategory {
    Common,
    HeroPriority,
    Priority,
    RushTH,
    Essential,
    EssentialDisabled,
    OtherDefense,
}

/// Skor upgrade (nilai atau dinonaktifkan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UpgradeScore {
    Value(u32),
    Disabled,
}

/// Kandidat upgrade yang siap dievaluasi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeCandidate {
    pub resource: ResourceType,
    pub click_x: i32,
    pub click_y: i32,
    pub anchor_y: i32,
    pub name: String,
    pub cost: u32,
    pub score: UpgradeScore,
    pub category: UpgradeCategory,
}

/// State sesi auto-upgrade.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeSession {
    pub gear_up_done: bool,
    pub found_new_upgrade: bool,
}

/// Konfigurasi Auto-Upgrade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoUpgradeConfig {
    pub enabled: bool,
    pub test_mode: bool,
    pub town_hall_level: u8,
    pub chk_rush_th: bool,
    pub upgrade_other_defenses: bool,
    pub hero_priority: bool,
    pub use_wall_reserve_builder: bool,
    pub upgrade_wall_save_builder: bool,
    pub hero_reserved_builder: i32,
    pub use_builder_potion: bool,
    pub use_hero_books: bool,
    pub hero_min_upgrade_days: u32,
    pub smart_min_gold: u64,
    pub smart_min_elixir: u64,
    pub smart_min_dark: u64,
    pub ignore_gold: bool,
    pub ignore_elixir: bool,
    pub ignore_dark: bool,
    pub ignored_upgrades: HashSet<String>,
    pub essential_upgrades: Vec<(String, bool)>,
    pub other_defenses: Vec<String>,
}

impl Default for AutoUpgradeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            test_mode: false,
            town_hall_level: 0,
            chk_rush_th: false,
            upgrade_other_defenses: false,
            hero_priority: true,
            use_wall_reserve_builder: false,
            upgrade_wall_save_builder: false,
            hero_reserved_builder: 0,
            use_builder_potion: false,
            use_hero_books: false,
            hero_min_upgrade_days: 0,
            smart_min_gold: 0,
            smart_min_elixir: 0,
            smart_min_dark: 0,
            ignore_gold: false,
            ignore_elixir: false,
            ignore_dark: false,
            ignored_upgrades: HashSet::new(),
            essential_upgrades: Vec::new(),
            other_defenses: Vec::new(),
        }
    }
}