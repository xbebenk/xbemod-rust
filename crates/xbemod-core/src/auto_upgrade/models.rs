//! Data models & configuration untuk Auto-Upgrade.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use xbemod_common::{BlacksmithConfig, HeroUpgradeConfig, LabConfig, PetHouseConfig, WallConfig};

const DEFAULT_ESSENTIALS: [&str; 12] = [
    "Town Hall",
    "Clan Castle",
    "Laboratory",
    "Spell Factory",
    "Dark Spell Factory",
    "Barracks",
    "Dark Barracks",
    "Army Camp",
    "Workshop",
    "Blacksmith",
    "Pet House",
    "Hero Hall",
];

const DEFAULT_OTHER_DEFENSES: [&str; 18] = [
    "Cannon",
    "Archer Tower",
    "Mortar",
    "Air Defense",
    "Wizard Tower",
    "Air Sweeper",
    "Hidden Tesla",
    "Bomb Tower",
    "X-Bow",
    "Inferno Tower",
    "Eagle Artillery",
    "Scattershot",
    "Monolith",
    "Spell Tower",
    "Multi-Archer Tower",
    "Ricochet Cannon",
    "Firespitter",
    "Builder's Hut",
];

/// Jenis sumber daya yang dipakai untuk upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceType {
    Gold,
    Elixir,
    DarkElixir,
    Gem,
    Unknown,
}

/// Tab di dalam Builder Menu drawer (kanan layar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpgradeTab {
    Buildings,
    Laboratory,
    Blacksmith,
    PetHouse,
}

/// Section header tempat kartu berada di dalam Builder Menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UpgradeSection {
    #[default]
    Normal,
    Suggested,
    Other,
    Equipped,
    Unequipped,
    Assigned,
    Unassigned,
}

/// Biaya Ore untuk upgrade Hero Equipment di Blacksmith.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OreCost {
    pub shiny: u32,
    pub glowy: u32,
    pub starry: u32,
}

impl OreCost {
    pub fn is_zero(&self) -> bool {
        self.shiny == 0 && self.glowy == 0 && self.starry == 0
    }
}

/// Stok Ore saat ini yang terbaca dari HUD kiri saat tab Blacksmith dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OreBalance {
    pub shiny: u32,
    pub glowy: u32,
    pub starry: u32,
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
    #[serde(default)]
    pub section: UpgradeSection,
    #[serde(default)]
    pub ore_cost: Option<OreCost>,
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
    pub stay_at_th_level: u8,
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
    pub ignore_gold: bool,
    pub ignore_elixir: bool,
    pub ignore_dark: bool,
    pub ignored_upgrades: HashSet<String>,
    pub heroes: HeroUpgradeConfig,
    pub walls: WallConfig,
    pub lab: LabConfig,
    pub blacksmith: BlacksmithConfig,
    pub pet_house: PetHouseConfig,
    pub essential_upgrades: Vec<(String, bool)>,
    pub other_defenses: Vec<String>,
}

impl Default for AutoUpgradeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            test_mode: false,
            town_hall_level: 0,
            stay_at_th_level: 0,
            chk_rush_th: false,
            upgrade_other_defenses: false,
            hero_priority: true,
            use_wall_reserve_builder: false,
            upgrade_wall_save_builder: false,
            hero_reserved_builder: 0,
            use_builder_potion: false,
            use_hero_books: false,
            hero_min_upgrade_days: 0,
            smart_min_gold: 50_000,
            smart_min_elixir: 50_000,
            ignore_gold: false,
            ignore_elixir: false,
            ignore_dark: false,
            ignored_upgrades: HashSet::new(),
            heroes: HeroUpgradeConfig {
                king: true,
                queen: true,
                warden: true,
                champion: true,
            },
            walls: WallConfig {
                enabled: true,
                max_level: 17,
                ..WallConfig::default()
            },
            lab: LabConfig::default(),
            blacksmith: BlacksmithConfig::default(),
            pet_house: PetHouseConfig::default(),
            essential_upgrades: Vec::new(),
            other_defenses: Vec::new(),
        }
    }
}

fn norm_ascii(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

impl From<&xbemod_common::UpgradeConfig> for AutoUpgradeConfig {
    fn from(cfg: &xbemod_common::UpgradeConfig) -> Self {
        let ignored_norm: Vec<String> = cfg
            .ignored_upgrades
            .iter()
            .map(|s| norm_ascii(s))
            .filter(|s| !s.is_empty())
            .collect();

        let essential_upgrades = DEFAULT_ESSENTIALS
            .iter()
            .map(|&name| {
                let n = norm_ascii(name);
                let enabled = !ignored_norm.iter().any(|ig| n == *ig);
                (name.to_string(), enabled)
            })
            .collect();

        let other_defenses = DEFAULT_OTHER_DEFENSES
            .iter()
            .map(|&name| name.to_string())
            .collect();

        Self {
            enabled: cfg.enabled,
            test_mode: false,
            town_hall_level: cfg.town_hall_level,
            stay_at_th_level: cfg.stay_at_th_level,
            chk_rush_th: cfg.chk_rush_th,
            upgrade_other_defenses: cfg.upgrade_other_defenses,
            hero_priority: cfg.hero_priority,
            use_wall_reserve_builder: cfg.use_wall_reserve_builder,
            upgrade_wall_save_builder: cfg.upgrade_wall_save_builder,
            hero_reserved_builder: cfg.hero_reserved_builder,
            use_builder_potion: cfg.use_builder_potion,
            use_hero_books: cfg.use_hero_books,
            hero_min_upgrade_days: cfg.hero_min_upgrade_days,
            smart_min_gold: cfg.smart_min_gold,
            smart_min_elixir: cfg.smart_min_elixir,
            ignore_gold: cfg.ignore_gold,
            ignore_elixir: cfg.ignore_elixir,
            ignore_dark: cfg.ignore_dark,
            ignored_upgrades: cfg.ignored_upgrades.iter().cloned().collect(),
            heroes: cfg.heroes.clone(),
            walls: cfg.walls.clone(),
            lab: cfg.lab.clone(),
            blacksmith: cfg.blacksmith.clone(),
            pet_house: cfg.pet_house.clone(),
            essential_upgrades,
            other_defenses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_from_common_upgrade_config() {
        let mut src = xbemod_common::UpgradeConfig::default();
        src.enabled = false;
        src.town_hall_level = 14;
        src.use_builder_potion = true;
        src.smart_min_gold = 250_000;
        src.stay_at_th_level = 15;
        src.ignored_upgrades = vec!["Wall".to_string(), "Mortar".to_string()];
        src.heroes = HeroUpgradeConfig {
            king: true,
            queen: true,
            warden: false,
            champion: false,
        };
        src.walls = WallConfig {
            enabled: true,
            max_level: 15,
            use_gold: true,
            use_elixir: false,
            min_gold: 5_000_000,
            min_elixir: 10_000_000,
        };
        src.lab = LabConfig {
            enabled: true,
            priority: vec!["Dragon".to_string(), "Balloon".to_string()],
            upgrade_any: true,
        };
        src.blacksmith = BlacksmithConfig {
            enabled: true,
            priority: vec!["Spiky Ball".to_string()],
            prioritize_equipped: true,
            upgrade_any: false,
            min_shiny_ore: 1000,
            min_glowy_ore: 100,
            min_starry_ore: 10,
        };
        src.pet_house = PetHouseConfig {
            enabled: true,
            priority: vec!["Unicorn".to_string()],
            prioritize_assigned: true,
            upgrade_any: true,
        };

        let dst = AutoUpgradeConfig::from(&src);
        assert!(!dst.enabled);
        assert_eq!(dst.town_hall_level, 14);
        assert!(dst.use_builder_potion);
        assert_eq!(dst.smart_min_gold, 250_000);
        assert_eq!(dst.stay_at_th_level, 15);
        assert!(dst.ignored_upgrades.contains("Wall"));
        assert!(dst.ignored_upgrades.contains("Mortar"));
        assert!(dst.heroes.king && dst.heroes.queen && !dst.heroes.warden);
        assert!(
            dst.walls.enabled
                && dst.walls.max_level == 15
                && dst.walls.use_gold
                && !dst.walls.use_elixir
                && dst.walls.min_gold == 5_000_000
                && dst.walls.min_elixir == 10_000_000
        );
        assert!(dst.lab.enabled && dst.lab.priority == vec!["Dragon", "Balloon"] && dst.lab.upgrade_any);
        assert!(dst.blacksmith.enabled && dst.blacksmith.min_shiny_ore == 1000 && dst.blacksmith.prioritize_equipped);
        assert!(dst.pet_house.enabled && dst.pet_house.priority == vec!["Unicorn"] && dst.pet_house.prioritize_assigned);
        assert!(!dst.essential_upgrades.is_empty());
        assert!(!dst.other_defenses.is_empty());
    }
}