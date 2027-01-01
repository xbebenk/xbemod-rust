//! Configuration schema and loading logic.
//!
//! Configuration is stored per-profile as TOML files. This module defines the
//! strongly-typed config structs with serde deserialization and validation.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Top-level bot configuration loaded per profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BotConfig {
    /// General settings: profile name, emulator, instance, language.
    pub general: GeneralConfig,
    /// Attack strategy and troop/combat settings.
    pub attack: AttackConfig,
    /// Village search filters and dead-base detection.
    pub search: SearchConfig,
    /// Auto-upgrade priority lists.
    pub upgrade: UpgradeConfig,
    /// Clan castle donation / request rules.
    pub donate: DonateConfig,
    /// Discord webhook notifications (events, alerts, and AttackLoot screenshots).
    pub notify: NotifyConfig,
    /// Village routine tasks and loop intervals.
    pub village: VillageTasksConfig,
    /// Scheduled background tasks (boosts, clock tower, shield).
    pub scheduler: SchedulerConfig,
    /// Human-like behavior & randomization settings.
    #[serde(default)]
    pub humanize: HumanizeConfig,
    /// Advanced runtime tuning.
    pub advanced: AdvancedConfig,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            attack: AttackConfig::default(),
            search: SearchConfig::default(),
            upgrade: UpgradeConfig::default(),
            donate: DonateConfig::default(),
            notify: NotifyConfig::default(),
            village: VillageTasksConfig::default(),
            scheduler: SchedulerConfig::default(),
            humanize: HumanizeConfig::default(),
            advanced: AdvancedConfig::default(),
        }
    }
}

/// General settings shared across all modules.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Human-readable profile name (matches folder name under Profiles/).
    pub profile_name: String,
    /// Target emulator: "MuMu", "BlueStacks5", etc.
    pub emulator: String,
    /// Emulator instance name.
    pub instance: String,
    /// UI & activity log language.
    pub language: crate::UiLanguage,
    /// Screen capture backend: "Adb" (memory stream, default) or "SharedFolder".
    pub background_mode: String,
    /// Path to MuMu shared folder (only used for SharedFolder mode).
    pub shared_folder_path: Option<PathBuf>,
    /// Auto-launch the emulator instance if it is not running.
    pub auto_launch: bool,
    /// Override MuMu install directory (empty = auto-detect).
    pub install_dir: String,
    /// Override path to adb executable (empty = auto-detect).
    pub adb_path: String,
    /// Android package name of the game to run (e.g. com.supercell.clashofclans).
    pub package_name: String,
    /// Touch input backend: "minitouch" or "legacy_adb".
    pub input_mode: InputMode,
    /// Ordered list of Supercell ID account slots (1..=16) for rotation.
    /// Empty or single item disables account switching.
    pub switch_accounts: Vec<u32>,
    /// Optional Supercell ID slots (1..=16) kept registered in `switch_accounts`
    /// (so `total_accounts = switch_accounts.max()` matches CoC) but skipped during rotation.
    #[serde(default)]
    pub disabled_accounts: Vec<u32>,
    /// Optional Supercell ID slot (1..=16) to switch to once at bot startup
    /// before running the first routine (`None` = stay on current account).
    pub start_account: Option<u32>,
    /// Optional human-readable names per Supercell ID slot (`"1".."16"` -> `"Main TH16"`).
    /// String keys keep TOML serialization compatible and deterministic.
    pub account_names: std::collections::BTreeMap<String, String>,
    /// Cached/persisted Town Hall level per Supercell ID slot (`"1".."16"` -> `1..=19`).
    /// Prevents falling back to TH=0 when a hero/animation temporarily blocks the TH.
    pub account_th_levels: std::collections::BTreeMap<String, u8>,
    /// Cached normalized Clan Castle tap offset [norm_x, norm_y] per account slot.
    #[serde(default)]
    pub account_cc_positions: std::collections::BTreeMap<String, [f32; 2]>,
    /// Cached per-account Super Troop boost expiry timestamps (Unix secs): slot -> { troop -> expiry }.
    #[serde(default)]
    pub account_super_troop_boosts: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Cached last-seen Capital Gold balance per account slot (`"1".."16"` -> gold).
    #[serde(default)]
    pub account_cc_golds: std::collections::BTreeMap<String, u64>,
    /// Persist GUI debug log toggle state (`DEBUG` filter + runtime tracing level).
    pub debug_log: bool,
}

impl GeneralConfig {
    /// Return the custom nickname for a Supercell ID slot (1..=16), if set and non-empty.
    pub fn account_name(&self, slot: u32) -> Option<&str> {
        self.account_names
            .get(&slot.to_string())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }

    /// Human-friendly label: `"Main TH16 (Slot #5)"` or `"Slot #5"`.
    pub fn account_label(&self, slot: u32) -> String {
        match self.account_name(slot) {
            Some(name) => format!("{} (Slot #{})", name, slot),
            None => format!("Slot #{}", slot),
        }
    }

    /// Set or clear the custom nickname for a Supercell ID slot (1..=16).
    pub fn set_account_name(&mut self, slot: u32, name: &str) {
        let key = slot.to_string();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            self.account_names.remove(&key);
        } else {
            self.account_names.insert(key, trimmed.to_string());
        }
    }

    /// Return `true` if `slot` is enabled in multi-account rotation.
    pub fn is_account_enabled(&self, slot: u32) -> bool {
        !self.disabled_accounts.contains(&slot)
    }

    /// Enable or disable `slot` in multi-account rotation without removing it from `switch_accounts`.
    pub fn set_account_enabled(&mut self, slot: u32, enabled: bool) {
        if enabled {
            self.disabled_accounts.retain(|&s| s != slot);
        } else if !self.disabled_accounts.contains(&slot) {
            self.disabled_accounts.push(slot);
        }
    }

    /// Ordered list of active (enabled) Supercell ID slots for bot rotation.
    pub fn active_switch_accounts(&self) -> Vec<u32> {
        self.switch_accounts
            .iter()
            .copied()
            .filter(|&slot| self.is_account_enabled(slot))
            .collect()
    }

    /// Return the persisted Town Hall level (`1..=19`) for a Supercell ID slot (1..=16).
    pub fn account_th(&self, slot: u32) -> Option<u8> {
        self.account_th_levels
            .get(&slot.to_string())
            .copied()
            .filter(|&th| (1..=19).contains(&th))
    }

    /// Persist or clear the Town Hall level (`1..=19`, `0` clears) for a Supercell ID slot.
    pub fn set_account_th(&mut self, slot: u32, th: u8) {
        let key = slot.to_string();
        if (1..=19).contains(&th) {
            self.account_th_levels.insert(key, th);
        } else {
            self.account_th_levels.remove(&key);
        }
    }

    /// Cached normalized Clan Castle tap offset (norm_x, norm_y) for account slot.
    pub fn account_cc_pos(&self, slot: u32) -> Option<(f32, f32)> {
        self.account_cc_positions
            .get(&slot.to_string())
            .copied()
            .filter(|&[nx, ny]| nx.is_finite() && ny.is_finite())
            .map(|[nx, ny]| (nx, ny))
    }

    /// Store or clear normalized Clan Castle tap offset (norm_x, norm_y) for account slot.
    pub fn set_account_cc_pos(&mut self, slot: u32, pos: Option<(f32, f32)>) {
        let key = slot.to_string();
        match pos {
            Some((nx, ny)) if nx.is_finite() && ny.is_finite() => {
                self.account_cc_positions.insert(key, [nx, ny]);
            }
            _ => {
                self.account_cc_positions.remove(&key);
            }
        }
    }

    /// Cached last-seen Capital Gold balance for account slot.
    pub fn account_cc_gold(&self, slot: u32) -> Option<u64> {
        self.account_cc_golds.get(&slot.to_string()).copied()
    }

    /// Store or clear cached Capital Gold balance for account slot.
    pub fn set_account_cc_gold(&mut self, slot: u32, gold: Option<u64>) {
        let key = slot.to_string();
        match gold {
            Some(v) => {
                self.account_cc_golds.insert(key, v);
            }
            None => {
                self.account_cc_golds.remove(&key);
            }
        }
    }

    /// Get cached Super Troop boost expiry (Unix secs) for an account slot and troop name.
    pub fn super_troop_boost_expiry(&self, slot: u32, troop: &str) -> Option<u64> {
        self.account_super_troop_boosts
            .get(&slot.to_string())
            .and_then(|m| m.get(troop))
            .copied()
    }

    /// Set or clear cached Super Troop boost expiry (Unix secs) for an account slot and troop name.
    pub fn set_super_troop_boost_expiry(&mut self, slot: u32, troop: &str, expiry_unix_secs: Option<u64>) {
        let key = slot.to_string();
        match expiry_unix_secs {
            Some(ts) => {
                self.account_super_troop_boosts
                    .entry(key)
                    .or_default()
                    .insert(troop.to_string(), ts);
            }
            None => {
                if let Some(m) = self.account_super_troop_boosts.get_mut(&key) {
                    m.remove(troop);
                    if m.is_empty() {
                        self.account_super_troop_boosts.remove(&key);
                    }
                }
            }
        }
    }

    /// Return true if cached expiry for `(slot, troop)` is still in the future relative to `now_unix_secs`.
    pub fn is_super_troop_boost_cached_active(&self, slot: u32, troop: &str, now_unix_secs: u64) -> bool {
        self.super_troop_boost_expiry(slot, troop)
            .map(|exp| exp > now_unix_secs)
            .unwrap_or(false)
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            profile_name: "xbemod".to_string(),
            emulator: "MuMu".to_string(),
            instance: "0".to_string(),
            language: crate::UiLanguage::default(),
            background_mode: "Adb".to_string(),
            shared_folder_path: None,
            auto_launch: true,
            install_dir: String::new(),
            adb_path: String::new(),
            package_name: "com.supercell.clashofclans".to_string(),
            input_mode: InputMode::Minitouch,
            switch_accounts: Vec::new(),
            disabled_accounts: Vec::new(),
            start_account: None,
            account_names: std::collections::BTreeMap::new(),
            account_th_levels: std::collections::BTreeMap::new(),
            account_cc_positions: std::collections::BTreeMap::new(),
            account_super_troop_boosts: std::collections::BTreeMap::new(),
            account_cc_golds: std::collections::BTreeMap::new(),
            debug_log: false,
        }
    }
}

/// Touch input backend used by the emulator controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// Fast touch injection via persistent minitouch socket daemon.
    #[default]
    Minitouch,
    /// Legacy fallback via `adb shell input tap/swipe`.
    LegacyAdb,
}

/// Early End Battle options (EBO) evaluated during live battle monitoring.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EndBattleConfig {
    /// End battle when remaining enemy Gold, Elixir, and Dark are all 0.
    pub stop_when_loot_zero: bool,
    /// End battle when remaining enemy loot does not change for `no_loot_change_secs`.
    pub stop_on_no_loot_change: bool,
    /// Seconds of unchanged enemy loot before ending battle early.
    pub no_loot_change_secs: u64,
    /// End battle when 1 star is reached (requires calibrated `battle_stars[0]`).
    pub stop_on_one_star: bool,
    /// End battle when 2 stars are reached (requires calibrated `battle_stars[1]`).
    pub stop_on_two_stars: bool,
    /// End battle when destruction % >= `pct_above_min` (requires calibrated `damage_pct`).
    pub stop_on_pct_above: bool,
    /// Destruction percentage threshold (1..=100).
    pub pct_above_min: u8,
    /// End battle when destruction % does not change for `pct_no_change_secs`.
    pub stop_on_pct_no_change: bool,
    /// Seconds of unchanged destruction % before ending battle early.
    pub pct_no_change_secs: u64,
    /// End battle when calibrated own storage bars are full.
    pub stop_when_storage_full: bool,
}

impl Default for EndBattleConfig {
    fn default() -> Self {
        Self {
            stop_when_loot_zero: true,
            stop_on_no_loot_change: true,
            no_loot_change_secs: 20,
            stop_on_one_star: false,
            stop_on_two_stars: false,
            stop_on_pct_above: false,
            pct_above_min: 70,
            stop_on_pct_no_change: false,
            pct_no_change_secs: 20,
            stop_when_storage_full: false,
        }
    }
}

/// Per-hero delay (seconds after drop) before triggering ability.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HeroAbilityDelays {
    pub king: u64,
    pub queen: u64,
    pub warden: u64,
    pub champion: u64,
    pub minion_prince: u64,
    pub duke: u64,
}

impl Default for HeroAbilityDelays {
    fn default() -> Self {
        Self {
            king: 12,
            queen: 12,
            warden: 8,
            champion: 10,
            minion_prince: 10,
            duke: 12,
        }
    }
}

impl HeroAbilityDelays {
    pub fn delay_for(&self, hero_name: &str, fallback: u64) -> u64 {
        let base = hero_name
            .split('_')
            .next()
            .unwrap_or(hero_name)
            .trim_end_matches('+')
            .to_ascii_lowercase();
        let secs = match base.as_str() {
            "king" | "barbarianking" => self.king,
            "queen" | "archerqueen" => self.queen,
            "warden" | "grandwarden" => self.warden,
            "champion" | "royalchampion" => self.champion,
            "minionp" | "prince" | "minion_prince" | "minionprince" => self.minion_prince,
            "duke" | "dragonduke" => self.duke,
            _ => fallback,
        };
        secs.clamp(1, 60)
    }
}

/// Attack strategy configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AttackConfig {
    /// Strategy name: "SmartFarm" or "CSV".
    pub strategy: String,
    /// Path to CSV attack script (used when strategy == "CSV").
    pub csv_file: Option<String>,
    /// Enable emergency 46-49% Lightning rescue zap when stuck at 0 stars.
    pub smart_zap: bool,
    /// Preferred Siege Machine stem to switch to before MV attack deploy (`""` = Auto / no switch).
    #[serde(default)]
    pub preferred_siege: String,
    /// Fallback delay (seconds) after hero drop if hero name is unknown.
    pub hero_ability_delay_secs: u64,
    /// Per-hero ability activation delays (seconds after each hero is dropped).
    pub hero_delays: HeroAbilityDelays,
    /// Use an in-game saved army slot (placeholder; training logic pending).
    pub use_saved_army: bool,
    /// Saved army slot number (1..=3).
    pub saved_army_slot: u8,
    /// Early End Battle options (EBO) during live battle monitoring.
    pub end_battle: EndBattleConfig,
}

impl Default for AttackConfig {
    fn default() -> Self {
        Self {
            strategy: "SmartFarm".to_string(),
            csv_file: None,
            smart_zap: false,
            preferred_siege: String::new(),
            hero_ability_delay_secs: 12,
            hero_delays: HeroAbilityDelays::default(),
            use_saved_army: false,
            saved_army_slot: 1,
            end_battle: EndBattleConfig::default(),
        }
    }
}

/// Condition to halt attacks based on home-village storage bar fullness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HaltAttackWhen {
    #[default]
    Disabled,
    GoldFull,
    ElixirFull,
    DarkFull,
    GoldAndElixirFull,
    AllFull,
    AnyFull,
}

/// Action to take when `halt_attack_when` stays triggered (even after auto-upgrade).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HaltAttackAction {
    /// Skip attacking for this account/cycle; continue other tasks and account rotation.
    #[default]
    SkipAttack,
    /// Multi-account: remove this full account from the runtime switch rotation.
    /// Single-account: falls back to `SkipAttack`.
    ExcludeFromSwitch,
    /// Single-account: stop the bot cleanly. Multi-account: falls back to `SkipAttack`.
    StopBot,
}

/// Village search configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    /// Whether village search is enabled.
    pub enabled: bool,
    /// Resource / TH filters.
    pub filters: SearchFilters,
    /// Dead-base detection settings.
    pub dead_base: DeadBaseConfig,
    /// Maximum number of bases to scout (Next clicks) before returning home (1..=500).
    pub max_searches: u32,
    /// Number of attacks to run per bot cycle / account visit (1..=10).
    pub attacks_per_cycle: u8,
    /// Halt attacking when calibrated home-village storage bars are full.
    pub halt_attack_when: HaltAttackWhen,
    /// Action to take when storage fullness triggers `halt_attack_when`.
    pub halt_attack_action: HaltAttackAction,
    /// Also skip resource collection when `halt_attack_when` is triggered.
    pub skip_collect_when_full: bool,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            filters: SearchFilters::default(),
            dead_base: DeadBaseConfig::default(),
            max_searches: 30,
            attacks_per_cycle: 1,
            halt_attack_when: HaltAttackWhen::Disabled,
            halt_attack_action: HaltAttackAction::SkipAttack,
            skip_collect_when_full: false,
        }
    }
}

/// Resource filters for village search.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchFilters {
    pub min_gold: u64,
    pub min_elixir: u64,
    pub min_gold_plus_elixir: u64,
    pub min_dark_elixir: u64,
}

impl Default for SearchFilters {
    fn default() -> Self {
        Self {
            min_gold: 100_000,
            min_elixir: 100_000,
            min_gold_plus_elixir: 0,
            min_dark_elixir: 0,
        }
    }
}

/// Dead-base detection settings.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeadBaseConfig {
    pub enabled: bool,
    pub elixir_threshold_k: u32,
}

/// Default building & trap names ignored during auto-upgrade (collectors + traps).
pub const DEFAULT_IGNORED_UPGRADES: [&str; 11] = [
    "Gold Mine",
    "Elixir Collector",
    "Dark Elixir Drill",
    "Bomb",
    "Spring Trap",
    "Giant Bomb",
    "Air Bomb",
    "Seeking Air Mine",
    "Skeleton Trap",
    "Tornado Trap",
    "Giga Bomb",
];

/// Return `DEFAULT_IGNORED_UPGRADES` as an owned `Vec<String>`.
pub fn default_ignored_upgrades() -> Vec<String> {
    DEFAULT_IGNORED_UPGRADES.iter().map(|s| (*s).to_string()).collect()
}

/// Auto-upgrade configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UpgradeConfig {
    /// Enable automatic building/hero upgrades during bot loop.
    pub enabled: bool,
    /// Town Hall level (used e.g. for Builder Apprentice >= TH9 and TH cap checks).
    pub town_hall_level: u8,
    /// Stop upgrading Town Hall once `town_hall_level >= stay_at_th_level` (0 = no cap).
    pub stay_at_th_level: u8,
    /// Rush Town Hall scoring mode.
    pub chk_rush_th: bool,
    /// Include other defenses in auto-upgrade scoring.
    pub upgrade_other_defenses: bool,
    /// Prioritize heroes above normal buildings.
    pub hero_priority: bool,
    /// Allow spending the builder reserved for walls on low-cost upgrades.
    pub use_wall_reserve_builder: bool,
    /// Keep 1 builder reserved for wall upgrades.
    pub upgrade_wall_save_builder: bool,
    /// Number of builders reserved exclusively for hero upgrades.
    pub hero_reserved_builder: i32,
    /// Activate Builder Potion when 0 builders are free and min upgrade time > 1d.
    pub use_builder_potion: bool,
    /// Activate Research Potion in Laboratory when current lab upgrade time > 1d.
    pub use_lab_potion: bool,
    /// Use Books of Heroes when upgrading heroes.
    pub use_hero_books: bool,
    /// Minimum upgrade duration (days) to trigger hero books.
    pub hero_min_upgrade_days: u32,
    /// Minimum gold to keep in storage after starting a regular building upgrade.
    pub smart_min_gold: u64,
    /// Minimum elixir to keep in storage after starting a regular building upgrade.
    pub smart_min_elixir: u64,
    /// Skip upgrades costing gold.
    pub ignore_gold: bool,
    /// Skip upgrades costing elixir.
    pub ignore_elixir: bool,
    /// Skip upgrades costing dark elixir.
    pub ignore_dark: bool,
    /// Building names to skip during auto-upgrade.
    pub ignored_upgrades: Vec<String>,
    /// Hero upgrade toggles.
    pub heroes: HeroUpgradeConfig,
    /// Wall upgrade settings.
    pub walls: WallConfig,
    /// Laboratory settings.
    pub lab: LabConfig,
    /// Blacksmith (Hero Equipment) settings.
    pub blacksmith: BlacksmithConfig,
    /// Pet house settings.
    pub pet_house: PetHouseConfig,
}

impl Default for UpgradeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            town_hall_level: 0,
            stay_at_th_level: 0,
            chk_rush_th: false,
            upgrade_other_defenses: false,
            hero_priority: true,
            use_wall_reserve_builder: false,
            upgrade_wall_save_builder: false,
            hero_reserved_builder: 0,
            use_builder_potion: false,
            use_lab_potion: false,
            use_hero_books: false,
            hero_min_upgrade_days: 0,
            smart_min_gold: 50_000,
            smart_min_elixir: 50_000,
            ignore_gold: false,
            ignore_elixir: false,
            ignore_dark: false,
            ignored_upgrades: default_ignored_upgrades(),
            heroes: HeroUpgradeConfig::default(),
            walls: WallConfig::default(),
            lab: LabConfig::default(),
            blacksmith: BlacksmithConfig::default(),
            pet_house: PetHouseConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeroUpgradeConfig {
    pub king: bool,
    pub queen: bool,
    pub warden: bool,
    pub champion: bool,
}

impl Default for HeroUpgradeConfig {
    fn default() -> Self {
        Self {
            king: true,
            queen: true,
            warden: true,
            champion: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallConfig {
    pub enabled: bool,
    pub max_level: u8,
    pub use_gold: bool,
    pub use_elixir: bool,
    pub min_gold: u64,
    pub min_elixir: u64,
}

impl Default for WallConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_level: 0,
            use_gold: true,
            use_elixir: true,
            min_gold: 0,
            min_elixir: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LabConfig {
    pub enabled: bool,
    pub priority: Vec<String>,
    /// Fallback to CoC's Suggested / Any affordable upgrade when priority is empty or unavailable.
    pub upgrade_any: bool,
}

impl Default for LabConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            priority: Vec::new(),
            upgrade_any: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BbBuildingsConfig {
    pub enabled: bool,
    pub priority: Vec<String>,
    /// Fallback to any affordable building upgrade when priority list is empty or unavailable.
    pub upgrade_any: bool,
}

impl Default for BbBuildingsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            priority: Vec::new(),
            upgrade_any: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlacksmithConfig {
    pub enabled: bool,
    pub priority: Vec<String>,
    /// Tier 2 (after Priority List): prioritize Equipped hero equipment.
    pub prioritize_equipped: bool,
    /// Tier 3 fallback: upgrade any affordable equipment when Priority & Equipped have no match.
    pub upgrade_any: bool,
    /// Minimum Shiny Ore to keep in storage.
    pub min_shiny_ore: u32,
    /// Minimum Glowy Ore to keep in storage.
    pub min_glowy_ore: u32,
    /// Minimum Starry Ore to keep in storage.
    pub min_starry_ore: u32,
}

impl Default for BlacksmithConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            priority: Vec::new(),
            prioritize_equipped: true,
            upgrade_any: false,
            min_shiny_ore: 0,
            min_glowy_ore: 0,
            min_starry_ore: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PetHouseConfig {
    pub enabled: bool,
    pub priority: Vec<String>,
    /// Tier 2 (after Priority List): prioritize Assigned pets.
    pub prioritize_assigned: bool,
    /// Tier 3 fallback: upgrade any affordable pet when Priority & Assigned have no match.
    pub upgrade_any: bool,
}

impl Default for PetHouseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            priority: Vec::new(),
            prioritize_assigned: true,
            upgrade_any: true,
        }
    }
}

/// Clan castle donation / request configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DonateConfig {
    /// Enable automatic Clan Castle troop requests.
    pub request_enabled: bool,
    /// Edit CC request to match `request_troops` before sending (defaults to `false` so existing
    /// profiles keep their in-game request unless opted in).
    #[serde(default)]
    pub request_specific_enabled: bool,
    /// Enable automatic Clan Castle donations.
    pub donate_enabled: bool,
    /// Minimum Elixir to keep in storage before donating (0 = no limit).
    pub min_elixir_to_donate: u64,
    /// Requested troops list (kept for upcoming request editing).
    pub request_troops: Vec<String>,
}

impl Default for DonateConfig {
    fn default() -> Self {
        Self {
            request_enabled: true,
            request_specific_enabled: false,
            donate_enabled: true,
            min_elixir_to_donate: 0,
            request_troops: vec!["Balloon".to_string(), "Dragon".to_string()],
        }
    }
}

/// Discord webhook notification settings (via Windows curl.exe).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    pub discord_webhook: String,
    /// Optional Discord User ID (digits only) to ping (`<@ID>`) on alert/manual events.
    pub discord_user_id: String,
    /// Attach latest screenshot PNG (if available) on AttackLoot & alert/manual events.
    pub discord_attach_screenshot: bool,
    /// Send periodic LootSummary notifications every N minutes (`0` = only on BotStopped).
    pub loot_summary_interval_mins: u64,
    /// Allowed event names (`BotStarted`, `BotStopped`, `BotError`, `UpdateRequired`,
    /// `AttackLoot`, `LootSummary`, `UpgradeStarted`, `ManualAction`). Empty = allow all events.
    pub events: Vec<String>,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            discord_webhook: String::new(),
            discord_user_id: String::new(),
            discord_attach_screenshot: true,
            loot_summary_interval_mins: 0,
            events: Vec::new(),
        }
    }
}

fn default_capital_attack_interval_secs() -> u64 {
    3600
}

fn default_min_cc_gold_to_upgrade() -> u64 {
    5000
}

pub fn default_capital_exclude_buildings() -> String {
    "Ruined, Big Barbarian, Pyre, Boulder, Bonfire, Grove, Tree, Forest, Campsite, Stone, Pillar, The First, Tombs, Wall".to_string()
}

fn default_trader_true() -> bool {
    true
}

fn default_trader_min_save_medals() -> u64 {
    1000
}

/// Village routine toggles and periodic loop intervals.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VillageTasksConfig {
    /// Collect Gold/Elixir/Dark Elixir from village collectors.
    pub collect_enabled: bool,
    /// Collect Gem Box (MainKind::Normal -> converge -> pre-collect -> scan -> remove).
    #[serde(default)]
    pub collect_gembox: bool,
    /// Collect Gold/Elixir/Dark Elixir from Clan Castle Treasury.
    #[serde(default)]
    pub collect_treasury: bool,
    /// Clear tombstones in Main Village (single highest-confidence tap inside village_diamond).
    #[serde(default)]
    pub clear_tombstones: bool,
    /// Collect Loot Cart in Main Village (no window, tap icon then collect button).
    #[serde(default)]
    pub collect_loot_cart: bool,
    /// Auto-boost selected Super Troops (max 2) via the Super Troop barrel.
    #[serde(default)]
    pub boost_super_troop: bool,
    /// Selected Super Troop names to boost (max 2).
    #[serde(default)]
    pub boost_super_troop_list: Vec<String>,
    /// Legacy flag kept for backward compatibility with older config.toml files.
    #[serde(default)]
    pub boost_super_troop_use_potion: bool,
    /// Payment priority when boosting Super Troops (`dark_elixir_first`, `potion_first`).
    /// Falls back to `boost_super_troop_use_potion` when unset.
    #[serde(default)]
    pub boost_super_troop_priority: Option<SuperTroopBoostPriority>,
    /// Auto-use expiring 24h Free Magic Items (and alert Discord if manual action required).
    #[serde(default)]
    pub free_magic_items: bool,
    /// When a Free Magic Item is marked `Full!`, auto-sell it for Gems (Discord is still notified either way).
    #[serde(default)]
    pub free_magic_sell_when_full: bool,
    /// Sell selected Magic Items directly from `MagicItemWindow` during First Check.
    #[serde(default)]
    pub sell_magic_items: bool,
    /// Selected Magic Item template stems (`assets/templates/collect/magic_items/<stem>.png`) to sell.
    #[serde(default)]
    pub sell_magic_items_list: Vec<String>,
    /// Minimum interval between resource collection passes (seconds).
    pub collect_interval_secs: u64,
    /// Minimum interval between auto-upgrade checks when no attack ran (seconds).
    pub upgrade_interval_secs: u64,
    /// Idle sleep between main-loop iterations (seconds).
    pub cycle_interval_secs: u64,
    /// Claim finished Daily / Season Challenges rewards.
    pub daily_bonus: bool,
    /// When Daily/Season reward storage is full, sell/convert reward to Gems instead of skipping + Discord alert.
    #[serde(default)]
    pub daily_bonus_sell_when_full: bool,
    /// Optional custom priority keywords for "Choose Your Reward!" popup (empty = built-in smart priority).
    #[serde(default)]
    pub daily_bonus_reward_priority: Vec<String>,
    /// Claim finished Profile Achievements rewards.
    pub achievements: bool,
    /// Collect free/crafted Clan Capital Gold from the Forge.
    pub clan_capital_gold: bool,
    /// Contribute collected Capital Gold in Clan Capital upgrades.
    pub clan_capital_contribute: bool,
    /// Minimum Capital Gold balance required before opening Capital Map to contribute.
    #[serde(default = "default_min_cc_gold_to_upgrade")]
    pub min_cc_gold_to_upgrade: u64,
    /// Comma/newline-separated keywords excluded when contributing Capital Gold.
    #[serde(default = "default_capital_exclude_buildings")]
    pub clan_capital_exclude: String,
    /// Claim free daily Magic Item from the Trader Gems tab.
    #[serde(default)]
    pub trader_enabled: bool,
    /// Buy selected Magic Items from the Trader using Raid Medals.
    #[serde(default)]
    pub trader_buy_raid: bool,
    /// Buy Starry Ore with Raid Medals in Trader.
    #[serde(default = "default_trader_true")]
    pub trader_buy_starry_ore: bool,
    /// Buy Glowy Ore with Raid Medals in Trader.
    #[serde(default = "default_trader_true")]
    pub trader_buy_glowy_ore: bool,
    /// Buy Shiny Ore with Raid Medals in Trader.
    #[serde(default = "default_trader_true")]
    pub trader_buy_shiny_ore: bool,
    /// Buy Research Potion with Raid Medals in Trader.
    #[serde(default = "default_trader_true")]
    pub trader_buy_research_pot: bool,
    /// Buy Builder Gold with Raid Medals in Trader.
    #[serde(default)]
    pub trader_buy_builder_gold: bool,
    /// Buy Builder Elixir with Raid Medals in Trader.
    #[serde(default)]
    pub trader_buy_builder_elixir: bool,
    /// Buy Clock Tower Potion with Raid Medals in Trader.
    #[serde(default)]
    pub trader_buy_clock_tower_pot: bool,
    /// Buy Hero Potion with Raid Medals in Trader.
    #[serde(default)]
    pub trader_buy_hero_pot: bool,
    /// Buy Power Potion with Raid Medals in Trader.
    #[serde(default)]
    pub trader_buy_power_pot: bool,
    /// Minimum Raid Medals to keep (stops buying when balance < min_save + 350).
    #[serde(default = "default_trader_min_save_medals")]
    pub trader_min_save_medals: u64,
    /// Run Clan Capital Raid attack routine (Super Miner + Frost tracking).
    #[serde(default)]
    pub capital_attack_enabled: bool,
    /// Minimum interval between Clan Capital Raid checks (seconds).
    #[serde(default = "default_capital_attack_interval_secs")]
    pub capital_attack_interval_secs: u64,
    /// Remove removable normal village obstacles (trees/bushes/mushrooms/trunks).
    pub clear_obstacles: bool,
    /// Remove seasonal/event village obstacles (`obstacles/event/`).
    #[serde(default)]
    pub clear_obstacles_event: bool,
    /// Remove stone/rock village obstacles (`obstacles/stone/`, default disabled).
    #[serde(default)]
    pub clear_obstacles_stone: bool,
    /// Participate in / claim Clan Games when active.
    pub clan_games: bool,
    /// Detailed Clan Games configuration (challenge whitelist, purge & reward rules).
    #[serde(default)]
    pub clan_games_config: crate::clan_games::ClanGamesConfig,
    /// Enable Builder Base Routine (resource collection and Clock Tower boost).
    pub builder_base_enabled: bool,
    /// Collect Builder Gold, Builder Elixir, Gem Mine, and Elixir Cart in Builder Base.
    pub builder_base_collect: bool,
    /// Remove normal Builder Base obstacles (BL trees/stumps/grove & BH roots, Shovel-safe, >= 500k Gold/Elixir).
    #[serde(default)]
    pub bb_clear_obstacles: bool,
    /// Remove Builder Base stone obstacles (BL/BH stone, default off).
    #[serde(default)]
    pub bb_clear_obstacles_stone: bool,
    /// Run Builder Base upgrade routine (Master Builder & Star Laboratory).
    pub builder_base_upgrade: bool,
    /// Builder Base Master Builder building priority order & fallback settings.
    #[serde(default)]
    pub bb_buildings: BbBuildingsConfig,
    /// Builder Base Star Laboratory priority order & fallback settings.
    #[serde(default = "default_bb_lab")]
    pub bb_lab: LabConfig,
    /// Enable dedicated Builder Base Wall Upgrade runner (2-pass via BB Builder Menu).
    pub wallbb_enabled: bool,
    /// Allow spending Builder Gold for BB Wall upgrades.
    pub wallbb_use_gold: bool,
    /// Allow spending Builder Elixir for BB Wall upgrades (tried first; low-level Gold-only walls fall back / skip).
    pub wallbb_use_elixir: bool,
    /// Minimum Builder Gold reserve kept untouched by BB Wall upgrades.
    pub wallbb_min_gold: u64,
    /// Minimum Builder Elixir reserve kept untouched by BB Wall upgrades.
    pub wallbb_min_elixir: u64,
    /// Run Builder Base attack routine (2-star then surrender).
    pub builder_base_attack: bool,
    /// Only run Builder Base attack when daily Star Bonus is still available.
    pub builder_base_attack_only_star_bonus: bool,
    /// Maximum number of Builder Base attacks per cycle (1..=10).
    #[serde(
        default = "default_max_attack_bb",
        alias = "builder_base_attacks_per_cycle"
    )]
    pub max_attack_bb: u32,
    /// Minimum interval between Builder Base visits in single-account mode (seconds).
    /// When multi-account switching is active, Builder Base runs once per account cycle.
    pub builder_base_interval_secs: u64,
}

/// Payment priority when boosting Super Troops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperTroopBoostPriority {
    /// Try Dark Elixir first; fall back to Super Potion if DE fails and Potion is available.
    #[default]
    #[serde(alias = "dark_elixir_only")]
    DarkElixirFirst,
    /// Try Super Potion first; fall back to Dark Elixir if Potion is unavailable.
    PotionFirst,
}

impl VillageTasksConfig {
    /// Resolve effective Super Troop boost priority, keeping backward compatibility with
    /// older configs that only specify `boost_super_troop_use_potion`.
    pub fn effective_super_troop_priority(&self) -> SuperTroopBoostPriority {
        if let Some(p) = self.boost_super_troop_priority {
            p
        } else if self.boost_super_troop_use_potion {
            SuperTroopBoostPriority::PotionFirst
        } else {
            SuperTroopBoostPriority::DarkElixirFirst
        }
    }
}

fn default_max_attack_bb() -> u32 { 1 }

fn default_bb_lab() -> LabConfig {
    LabConfig {
        enabled: true,
        priority: Vec::new(),
        upgrade_any: true,
    }
}

impl Default for VillageTasksConfig {
    fn default() -> Self {
        Self {
            collect_enabled: true,
            collect_gembox: false,
            collect_treasury: false,
            clear_tombstones: false,
            collect_loot_cart: false,
            boost_super_troop: false,
            boost_super_troop_list: Vec::new(),
            boost_super_troop_use_potion: false,
            boost_super_troop_priority: None,
            free_magic_items: false,
            free_magic_sell_when_full: false,
            sell_magic_items: false,
            sell_magic_items_list: Vec::new(),
            collect_interval_secs: 600,
            upgrade_interval_secs: 300,
            cycle_interval_secs: 30,
            daily_bonus: false,
            daily_bonus_sell_when_full: false,
            daily_bonus_reward_priority: Vec::new(),
            achievements: false,
            clan_capital_gold: false,
            clan_capital_contribute: false,
            min_cc_gold_to_upgrade: default_min_cc_gold_to_upgrade(),
            clan_capital_exclude: default_capital_exclude_buildings(),
            trader_enabled: false,
            trader_buy_raid: false,
            trader_buy_starry_ore: true,
            trader_buy_glowy_ore: true,
            trader_buy_shiny_ore: true,
            trader_buy_research_pot: true,
            trader_buy_builder_gold: false,
            trader_buy_builder_elixir: false,
            trader_buy_clock_tower_pot: false,
            trader_buy_hero_pot: false,
            trader_buy_power_pot: false,
            trader_min_save_medals: default_trader_min_save_medals(),
            capital_attack_enabled: false,
            capital_attack_interval_secs: default_capital_attack_interval_secs(),
            clear_obstacles: false,
            clear_obstacles_event: false,
            clear_obstacles_stone: false,
            clan_games: false,
            clan_games_config: crate::clan_games::ClanGamesConfig::default(),
            builder_base_enabled: false,
            builder_base_collect: true,
            bb_clear_obstacles: false,
            bb_clear_obstacles_stone: false,
            builder_base_upgrade: false,
            bb_buildings: BbBuildingsConfig::default(),
            bb_lab: default_bb_lab(),
            wallbb_enabled: false,
            wallbb_use_gold: true,
            wallbb_use_elixir: true,
            wallbb_min_gold: 0,
            wallbb_min_elixir: 0,
            builder_base_attack: false,
            builder_base_attack_only_star_bonus: true,
            max_attack_bb: default_max_attack_bb(),
            builder_base_interval_secs: 1800,
        }
    }
}

/// Scheduler & auto-start settings (Builder Base Clock Tower + GUI auto-start + daily active window).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SchedulerConfig {
    pub clock_tower: bool,
    pub clock_tower_interval_hours: u32,
    /// Automatically start the bot after a countdown when the GUI opens.
    pub auto_start: bool,
    /// Countdown delay in seconds before auto-starting (default: 10s).
    pub auto_start_delay_secs: u64,
    /// Pause the main bot loop outside the configured daily active window (local PC time).
    pub daily_schedule_enabled: bool,
    /// Daily active start time in 24h `"HH:MM"` format (local PC time).
    pub daily_active_start: String,
    /// Daily active end time in 24h `"HH:MM"` format (supports overnight windows like `"22:00"` -> `"06:00"`).
    pub daily_active_end: String,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            clock_tower: true,
            clock_tower_interval_hours: 8,
            auto_start: false,
            auto_start_delay_secs: 10,
            daily_schedule_enabled: false,
            daily_active_start: "06:00".to_string(),
            daily_active_end: "23:00".to_string(),
        }
    }
}

impl SchedulerConfig {
    /// Parse a 24h `"HH:MM"` string into minutes since midnight (`0..1440`).
    pub fn parse_hhmm(spec: &str) -> Option<u16> {
        let (h_s, m_s) = spec.trim().split_once(':')?;
        let h: u16 = h_s.trim().parse().ok()?;
        let m: u16 = m_s.trim().parse().ok()?;
        if h > 23 || m > 59 {
            return None;
        }
        Some(h * 60 + m)
    }

    /// Check whether local `(hour, minute)` falls inside the configured daily active window.
    /// Returns `true` when disabled, when start == end (24h), or when either bound is invalid (fail-safe).
    pub fn is_within_active_window(&self, hour: u8, minute: u8) -> bool {
        if !self.daily_schedule_enabled {
            return true;
        }
        let (Some(start), Some(end)) = (
            Self::parse_hhmm(&self.daily_active_start),
            Self::parse_hhmm(&self.daily_active_end),
        ) else {
            return true;
        };
        if start == end {
            return true;
        }
        let now = (hour as u16).saturating_mul(60).saturating_add(minute as u16);
        if start < end {
            now >= start && now < end
        } else {
            now >= start || now < end
        }
    }
}

#[cfg(test)]
mod scheduler_window_tests {
    use super::SchedulerConfig;

    #[test]
    fn parses_hhmm_and_evaluates_normal_and_overnight_windows() {
        assert_eq!(SchedulerConfig::parse_hhmm("06:00"), Some(360));
        assert_eq!(SchedulerConfig::parse_hhmm("23:59"), Some(1439));
        assert_eq!(SchedulerConfig::parse_hhmm("24:00"), None);
        assert_eq!(SchedulerConfig::parse_hhmm("12:60"), None);

        let mut cfg = SchedulerConfig::default();
        assert!(cfg.is_within_active_window(2, 0)); // disabled => always active

        cfg.daily_schedule_enabled = true;
        cfg.daily_active_start = "06:00".to_string();
        cfg.daily_active_end = "23:00".to_string();
        assert!(cfg.is_within_active_window(6, 0));
        assert!(cfg.is_within_active_window(22, 59));
        assert!(!cfg.is_within_active_window(23, 0));
        assert!(!cfg.is_within_active_window(5, 59));

        // Overnight window: 22:00 -> 06:00
        cfg.daily_active_start = "22:00".to_string();
        cfg.daily_active_end = "06:00".to_string();
        assert!(cfg.is_within_active_window(22, 30));
        assert!(cfg.is_within_active_window(3, 15));
        assert!(!cfg.is_within_active_window(12, 0));

        // Invalid bound fails open
        cfg.daily_active_start = "invalid".to_string();
        assert!(cfg.is_within_active_window(12, 0));
    }
}

/// Human-like timing jitter, housekeeping shuffle, and occasional idle pauses.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HumanizeConfig {
    /// Master toggle for human-like behavior & randomization.
    pub enabled: bool,
    /// Timing jitter percentage applied to cycle & switch delays (0..=40, default: 20).
    pub timing_jitter_pct: u8,
    /// Randomize execution order of independent non-critical housekeeping tasks each cycle.
    pub shuffle_housekeeping: bool,
    /// Enable occasional short idle pauses (3-8s) between routines or post-attack.
    pub occasional_idle_pause: bool,
}

impl Default for HumanizeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            timing_jitter_pct: 20,
            shuffle_housekeeping: true,
            occasional_idle_pause: true,
        }
    }
}

/// Advanced runtime tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedConfig {
    pub template_confidence: f32,
    pub debug_images: bool,
    pub headless: bool,
    pub multi_instance: bool,
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            template_confidence: 0.85,
            debug_images: false,
            headless: false,
            multi_instance: true,
        }
    }
}

/// Load a profile config from a TOML file.
pub fn load_config(path: &Path) -> anyhow::Result<BotConfig> {
    let contents = std::fs::read_to_string(path)?;
    let config: BotConfig = toml::from_str(&contents)?;
    Ok(config)
}

/// Save a profile config to a TOML file.
pub fn save_config(config: &BotConfig, path: &Path) -> anyhow::Result<()> {
    let contents = toml::to_string_pretty(config)?;
    std::fs::write(path, contents)?;
    Ok(())
}

/// Validate a BotConfig against basic invariants.
pub fn validate_config(config: &BotConfig) -> anyhow::Result<()> {
    if config.general.profile_name.is_empty() {
        anyhow::bail!("profile_name must not be empty");
    }
    if config.general.emulator.is_empty() {
        anyhow::bail!("emulator must not be empty");
    }
    if config.upgrade.town_hall_level > 19 {
        anyhow::bail!(
            "upgrade.town_hall_level must be between 0 and 19 (got {})",
            config.upgrade.town_hall_level
        );
    }
    if config.upgrade.stay_at_th_level > 18 {
        anyhow::bail!(
            "upgrade.stay_at_th_level must be between 0 and 19 (got {})",
            config.upgrade.stay_at_th_level
        );
    }
    for (slot_key, &th) in &config.general.account_th_levels {
        if !(1..=19).contains(&th) {
            anyhow::bail!(
                "general.account_th_levels[{}] must be between 1 and 19 (got {})",
                slot_key,
                th
            );
        }
    }
    if config.advanced.template_confidence < 0.0 || config.advanced.template_confidence > 1.0 {
        anyhow::bail!("template_confidence must be between 0.0 and 1.0");
    }
    let mut seen_accounts = std::collections::HashSet::new();
    for &acc in &config.general.switch_accounts {
        if !(1..=16).contains(&acc) {
            anyhow::bail!("switch_accounts entries must be between 1 and 16 (got {})", acc);
        }
        if !seen_accounts.insert(acc) {
            anyhow::bail!("switch_accounts must not contain duplicate account {}", acc);
        }
    }
    let mut seen_disabled = std::collections::HashSet::new();
    for &acc in &config.general.disabled_accounts {
        if !(1..=16).contains(&acc) {
            anyhow::bail!("disabled_accounts entries must be between 1 and 16 (got {})", acc);
        }
        if !seen_disabled.insert(acc) {
            anyhow::bail!("disabled_accounts must not contain duplicate account {}", acc);
        }
    }
    if !(1..=3).contains(&config.attack.saved_army_slot) {
        anyhow::bail!(
            "attack.saved_army_slot must be between 1 and 3 (got {})",
            config.attack.saved_army_slot
        );
    }
    if let Some(acc) = config.general.start_account {
        if !(1..=16).contains(&acc) {
            anyhow::bail!("start_account must be between 1 and 16 (got {})", acc);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrips() {
        let cfg = BotConfig::default();
        let toml_str = toml::to_string(&cfg).unwrap();
        let parsed: BotConfig = toml::from_str(&toml_str).unwrap();
        assert_eq!(cfg.general.profile_name, parsed.general.profile_name);
        assert_eq!(cfg.search.filters.min_gold, parsed.search.filters.min_gold);
    }

    #[test]
    fn validate_rejects_empty_profile() {
        let mut cfg = BotConfig::default();
        cfg.general.profile_name = "".to_string();
        assert!(validate_config(&cfg).is_err());
    }

    #[test]
    fn default_general_uses_xbemod_and_adb() {
        let cfg = BotConfig::default();
        assert_eq!(cfg.general.profile_name, "xbemod");
        assert_eq!(cfg.general.background_mode, "Adb");
        assert!(cfg.general.auto_launch);
    }

    #[test]
    fn account_label_formats_named_and_unnamed() {
        let mut gen = GeneralConfig::default();
        assert_eq!(gen.account_label(5), "Slot #5");
        gen.set_account_name(5, "  Donator  ");
        assert_eq!(gen.account_name(5), Some("Donator"));
        assert_eq!(gen.account_label(5), "Donator (Slot #5)");
        gen.set_account_name(5, "   ");
        assert_eq!(gen.account_name(5), None);
        assert_eq!(gen.account_label(5), "Slot #5");
    }

    #[test]
    fn account_th_levels_roundtrips_and_validates_th18() {
        let mut cfg = BotConfig::default();
        cfg.upgrade.town_hall_level = 18;
        cfg.upgrade.stay_at_th_level = 18;
        cfg.general.set_account_th(2, 16);
        cfg.general.set_account_th(3, 18);
        assert_eq!(cfg.general.account_th(2), Some(16));
        assert_eq!(cfg.general.account_th(3), Some(18));
        validate_config(&cfg).unwrap();

        cfg.general.set_account_th(2, 0);
        assert_eq!(cfg.general.account_th(2), None);
    }

    #[test]
    fn village_tasks_defaults_and_roundtrip() {
        let mut cfg = BotConfig::default();
        assert!(cfg.village.collect_enabled);
        assert_eq!(cfg.village.collect_interval_secs, 600);
        assert_eq!(cfg.village.upgrade_interval_secs, 300);
        assert_eq!(cfg.village.cycle_interval_secs, 30);
        assert!(!cfg.village.achievements);

        cfg.village.achievements = true;
        cfg.village.collect_interval_secs = 900;
        let toml_str = toml::to_string(&cfg).unwrap();
        let parsed: BotConfig = toml::from_str(&toml_str).unwrap();
        assert!(parsed.village.achievements);
        assert_eq!(parsed.village.collect_interval_secs, 900);
    }

    #[test]
    fn general_language_deserializes_legacy_and_unknown_to_en() {
        let parsed_id: BotConfig = toml::from_str("[general]\nlanguage = \"id\"\n").unwrap();
        assert_eq!(parsed_id.general.language, crate::UiLanguage::Id);

        let parsed_en: BotConfig = toml::from_str("[general]\nlanguage = \"en\"\n").unwrap();
        assert_eq!(parsed_en.general.language, crate::UiLanguage::En);

        let parsed_unknown: BotConfig = toml::from_str("[general]\nlanguage = \"zz\"\n").unwrap();
        assert_eq!(parsed_unknown.general.language, crate::UiLanguage::En);
    }
}
