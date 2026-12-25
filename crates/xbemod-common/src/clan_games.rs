//! Shared Clan Games challenge catalog, reward priority types, and config schema.

use serde::{Deserialize, Serialize};

/// Minimum allowed value for `stop_before_purge_score`.
pub const CG_STOP_SCORE_MIN: u32 = 4000;
/// Maximum allowed value for `stop_before_purge_score`.
pub const CG_STOP_SCORE_MAX: u32 = 9999;

/// UI grouping for Clan Games challenges.
///
/// Air, Ground, and Spell challenges are merged into [`CgCategory::TroopsAndSpells`]
/// while keeping individual per-challenge toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CgCategory {
    Loot,
    Battle,
    Destruction,
    TroopsAndSpells,
    BbBattle,
    BbDestruction,
    BbTroops,
}

impl CgCategory {
    /// Display ordering used by the GUI.
    pub const ALL: [CgCategory; 7] = [
        CgCategory::Loot,
        CgCategory::Battle,
        CgCategory::Destruction,
        CgCategory::TroopsAndSpells,
        CgCategory::BbBattle,
        CgCategory::BbDestruction,
        CgCategory::BbTroops,
    ];

    /// Translation key for the category label in `locales/*.toml`.
    pub fn i18n_key(self) -> &'static str {
        match self {
            CgCategory::Loot => "cg.cat_loot",
            CgCategory::Battle => "cg.cat_battle",
            CgCategory::Destruction => "cg.cat_destruction",
            CgCategory::TroopsAndSpells => "cg.cat_troops_spells",
            CgCategory::BbBattle => "cg.cat_bb_battle",
            CgCategory::BbDestruction => "cg.cat_bb_destruction",
            CgCategory::BbTroops => "cg.cat_bb_troops",
        }
    }

    /// Whether challenges in this category belong to Builder Base.
    pub fn is_bb(self) -> bool {
        matches!(
            self,
            CgCategory::BbBattle | CgCategory::BbDestruction | CgCategory::BbTroops
        )
    }
}

/// Static definition of one Clan Games challenge tile.
#[derive(Debug, Clone, Copy)]
pub struct CgChallengeDef {
    /// Canonical ID matching the template prefix (e.g. `L-GoldGrab`, `B-StarC`, `BBB-StarM`).
    pub id: &'static str,
    pub category: CgCategory,
    pub min_th: u8,
    pub is_bb: bool,
    /// Official English Clash of Clans name.
    pub name: &'static str,
    /// Short English description (used for tooltips/search).
    pub description: &'static str,
    /// True when the challenge icon is shared between Main Village and Builder Base tiles.
    pub shared_mv_bb: bool,
}

/// Full list of supported Clan Games challenges (131 unique entries).
///
/// Excluded by design:
/// - `Misc` category (including Gardening & Donate)
/// - Hero destruction challenges in `Destruction`
/// - Other non-core `Battle` challenges outside core battle & hero usage entries
pub const CLAN_GAMES_CHALLENGES: &[CgChallengeDef] = &[
    // --- Loot (6) ---
    CgChallengeDef { id: "L-GoldChallenge", category: CgCategory::Loot, min_th: 7, is_bb: false, name: "Gold Challenge", description: "Loot Gold in a single Multiplayer Battle", shared_mv_bb: false },
    CgChallengeDef { id: "L-ElixirChallenge", category: CgCategory::Loot, min_th: 7, is_bb: false, name: "Elixir Challenge", description: "Loot Elixir in a single Multiplayer Battle", shared_mv_bb: false },
    CgChallengeDef { id: "L-DarkEChallenge", category: CgCategory::Loot, min_th: 8, is_bb: false, name: "Dark Elixir Challenge", description: "Loot Dark Elixir in a single Multiplayer Battle", shared_mv_bb: false },
    CgChallengeDef { id: "L-GoldGrab", category: CgCategory::Loot, min_th: 6, is_bb: false, name: "Gold Grab", description: "Accumulate Gold loot across Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "L-ElixirEmbezz", category: CgCategory::Loot, min_th: 6, is_bb: false, name: "Elixir Embezzlement", description: "Accumulate Elixir loot across Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "L-DarkEHeist", category: CgCategory::Loot, min_th: 9, is_bb: false, name: "Dark Elixir Heist", description: "Accumulate Dark Elixir loot across Multiplayer Battles", shared_mv_bb: false },

    // --- Battle (9) ---
    CgChallengeDef { id: "B-StarC", category: CgCategory::Battle, min_th: 6, is_bb: false, name: "Star Collector", description: "Collect stars across Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "B-Destruction", category: CgCategory::Battle, min_th: 6, is_bb: false, name: "Lord of Destruction", description: "Accumulate destruction % across Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "B-PileOfVictores", category: CgCategory::Battle, min_th: 6, is_bb: false, name: "Pile of Victories", description: "Win Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "B-SpeedyStars", category: CgCategory::Battle, min_th: 6, is_bb: false, name: "Speedy Stars", description: "Earn stars in the first minute of Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "B-WinningStreak", category: CgCategory::Battle, min_th: 6, is_bb: false, name: "Winning Streak", description: "Win consecutive Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "B-UseKing", category: CgCategory::Battle, min_th: 7, is_bb: false, name: "Barbarian King", description: "Win Multiplayer Battles using Barbarian King", shared_mv_bb: false },
    CgChallengeDef { id: "B-UseQueen", category: CgCategory::Battle, min_th: 8, is_bb: false, name: "Archer Queen", description: "Win Multiplayer Battles using Archer Queen", shared_mv_bb: false },
    CgChallengeDef { id: "B-UseWarden", category: CgCategory::Battle, min_th: 11, is_bb: false, name: "Grand Warden", description: "Win Multiplayer Battles using Grand Warden", shared_mv_bb: false },
    CgChallengeDef { id: "B-UseChampion", category: CgCategory::Battle, min_th: 13, is_bb: false, name: "Royal Champion", description: "Win Multiplayer Battles using Royal Champion", shared_mv_bb: false },
    CgChallengeDef { id: "B-UsePrince", category: CgCategory::Battle, min_th: 9, is_bb: false, name: "Minion Prince", description: "Win Multiplayer Battles using Minion Prince", shared_mv_bb: false },
    CgChallengeDef { id: "B-UseDuke", category: CgCategory::Battle, min_th: 16, is_bb: false, name: "Dragon Duke", description: "Win Multiplayer Battles using Dragon Duke", shared_mv_bb: false },

    // --- Destruction (26, non-Hero only) ---
    CgChallengeDef { id: "D-Cannon", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Cannon", description: "Destroy Cannons in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-ArcherT", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Archer Tower", description: "Destroy Archer Towers in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-BuilderHut", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Builder Hut", description: "Destroy Builder Huts in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-Mortar", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Mortar", description: "Destroy Mortars in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-AirD", category: CgCategory::Destruction, min_th: 7, is_bb: false, name: "Air Defense", description: "Destroy Air Defenses in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-WizardT", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Wizard Tower", description: "Destroy Wizard Towers in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-AirSweepers", category: CgCategory::Destruction, min_th: 8, is_bb: false, name: "Air Sweeper", description: "Destroy Air Sweepers in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-Tesla", category: CgCategory::Destruction, min_th: 7, is_bb: false, name: "Hidden Tesla", description: "Destroy Hidden Teslas in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-BombT", category: CgCategory::Destruction, min_th: 8, is_bb: false, name: "Bomb Tower", description: "Destroy Bomb Towers in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-Xbow", category: CgCategory::Destruction, min_th: 9, is_bb: false, name: "X-Bow", description: "Destroy X-Bows in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-Inferno", category: CgCategory::Destruction, min_th: 11, is_bb: false, name: "Inferno Tower", description: "Destroy Inferno Towers in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-EagleA", category: CgCategory::Destruction, min_th: 11, is_bb: false, name: "Eagle Artillery", description: "Destroy Eagle Artillery in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-ClanC", category: CgCategory::Destruction, min_th: 5, is_bb: false, name: "Clan Castle", description: "Destroy Clan Castles in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-GoldSRaid", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Gold Storage", description: "Destroy Gold Storages in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-ElixirSRaid", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Elixir Storage", description: "Destroy Elixir Storages in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-DarkEStorageRaid", category: CgCategory::Destruction, min_th: 8, is_bb: false, name: "Dark Elixir Storage", description: "Destroy Dark Elixir Storages in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-GoldM", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Gold Mine", description: "Destroy Gold Mines in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-ElixirPump", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Elixir Collector", description: "Destroy Elixir Collectors in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-DarkEPlumbers", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Dark Elixir Drill", description: "Destroy Dark Elixir Drills in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-Laboratory", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Laboratory", description: "Destroy Laboratories in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-SFacto", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Spell Factory", description: "Destroy Spell Factories in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-DESpell", category: CgCategory::Destruction, min_th: 8, is_bb: false, name: "Dark Spell Factory", description: "Destroy Dark Spell Factories in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-WallWhacker", category: CgCategory::Destruction, min_th: 10, is_bb: false, name: "Wall Whacker", description: "Destroy Walls in Multiplayer Battles", shared_mv_bb: true },
    CgChallengeDef { id: "D-BBreakdown", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Building Breakdown", description: "Destroy Buildings in Multiplayer Battles", shared_mv_bb: true },
    CgChallengeDef { id: "D-ArmyCamp", category: CgCategory::Destruction, min_th: 6, is_bb: false, name: "Army Camp", description: "Destroy Army Camps in Multiplayer Battles", shared_mv_bb: false },
    CgChallengeDef { id: "D-ScatterShotSabotage", category: CgCategory::Destruction, min_th: 13, is_bb: false, name: "Scattershot", description: "Destroy Scattershots in Multiplayer Battles", shared_mv_bb: false },

    // --- Troops & Spells: Air (14 unique) ---
    CgChallengeDef { id: "A-Ball", category: CgCategory::TroopsAndSpells, min_th: 4, is_bb: false, name: "Balloon", description: "Earn stars using Balloons", shared_mv_bb: false },
    CgChallengeDef { id: "A-Heal", category: CgCategory::TroopsAndSpells, min_th: 4, is_bb: false, name: "Healer", description: "Earn stars using Healers", shared_mv_bb: false },
    CgChallengeDef { id: "A-Drag", category: CgCategory::TroopsAndSpells, min_th: 7, is_bb: false, name: "Dragon", description: "Earn stars using Dragons", shared_mv_bb: false },
    CgChallengeDef { id: "A-BabyD", category: CgCategory::TroopsAndSpells, min_th: 9, is_bb: false, name: "Baby Dragon", description: "Earn stars using Baby Dragons", shared_mv_bb: false },
    CgChallengeDef { id: "A-Edrag", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Electro Dragon", description: "Earn stars using Electro Dragons", shared_mv_bb: false },
    CgChallengeDef { id: "A-RDrag", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Dragon Rider", description: "Earn stars using Dragon Riders", shared_mv_bb: false },
    CgChallengeDef { id: "A-Mini", category: CgCategory::TroopsAndSpells, min_th: 7, is_bb: false, name: "Minion", description: "Earn stars using Minions", shared_mv_bb: false },
    CgChallengeDef { id: "A-Lava", category: CgCategory::TroopsAndSpells, min_th: 9, is_bb: false, name: "Lava Hound", description: "Earn stars using Lava Hounds", shared_mv_bb: false },
    CgChallengeDef { id: "A-RBall", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Rocket Balloon", description: "Earn stars using Rocket Balloons", shared_mv_bb: false },
    CgChallengeDef { id: "A-Smini", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Super Minion", description: "Earn stars using Super Minions", shared_mv_bb: false },
    CgChallengeDef { id: "A-InfernoD", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Inferno Dragon", description: "Earn stars using Inferno Dragons", shared_mv_bb: false },
    CgChallengeDef { id: "A-IceH", category: CgCategory::TroopsAndSpells, min_th: 13, is_bb: false, name: "Ice Hound", description: "Earn stars using Ice Hounds", shared_mv_bb: false },
    CgChallengeDef { id: "A-BattleB", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Battle Blimp", description: "Earn stars using Battle Blimp", shared_mv_bb: false },
    CgChallengeDef { id: "A-StoneS", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Stone Slammer", description: "Earn stars using Stone Slammer", shared_mv_bb: false },

    // --- Troops & Spells: Ground (27) ---
    CgChallengeDef { id: "G-Arch", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Archer", description: "Earn stars using Archers", shared_mv_bb: false },
    CgChallengeDef { id: "G-Barb", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Barbarian", description: "Earn stars using Barbarians", shared_mv_bb: false },
    CgChallengeDef { id: "G-Giant", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Giant", description: "Earn stars using Giants", shared_mv_bb: false },
    CgChallengeDef { id: "G-Gobl", category: CgCategory::TroopsAndSpells, min_th: 2, is_bb: false, name: "Goblin", description: "Earn stars using Goblins", shared_mv_bb: false },
    CgChallengeDef { id: "G-Wall", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Wall Breaker", description: "Earn stars using Wall Breakers", shared_mv_bb: false },
    CgChallengeDef { id: "G-Wiza", category: CgCategory::TroopsAndSpells, min_th: 5, is_bb: false, name: "Wizard", description: "Earn stars using Wizards", shared_mv_bb: false },
    CgChallengeDef { id: "G-Hogs", category: CgCategory::TroopsAndSpells, min_th: 7, is_bb: false, name: "Hog Rider", description: "Earn stars using Hog Riders", shared_mv_bb: false },
    CgChallengeDef { id: "G-Mine", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Miner", description: "Earn stars using Miners", shared_mv_bb: false },
    CgChallengeDef { id: "G-Pekk", category: CgCategory::TroopsAndSpells, min_th: 8, is_bb: false, name: "P.E.K.K.A", description: "Earn stars using P.E.K.K.As", shared_mv_bb: false },
    CgChallengeDef { id: "G-Witc", category: CgCategory::TroopsAndSpells, min_th: 9, is_bb: false, name: "Witch", description: "Earn stars using Witches", shared_mv_bb: false },
    CgChallengeDef { id: "G-Bowl", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Bowler", description: "Earn stars using Bowlers", shared_mv_bb: false },
    CgChallengeDef { id: "G-Valk", category: CgCategory::TroopsAndSpells, min_th: 8, is_bb: false, name: "Valkyrie", description: "Earn stars using Valkyries", shared_mv_bb: false },
    CgChallengeDef { id: "G-Gole", category: CgCategory::TroopsAndSpells, min_th: 8, is_bb: false, name: "Golem", description: "Earn stars using Golems", shared_mv_bb: false },
    CgChallengeDef { id: "G-Yeti", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Yeti", description: "Earn stars using Yetis", shared_mv_bb: false },
    CgChallengeDef { id: "G-IceG", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Ice Golem", description: "Earn stars using Ice Golems", shared_mv_bb: false },
    CgChallengeDef { id: "G-Hunt", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Headhunter", description: "Earn stars using Headhunters", shared_mv_bb: false },
    CgChallengeDef { id: "G-Sbarb", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Super Barbarian", description: "Earn stars using Super Barbarians", shared_mv_bb: false },
    CgChallengeDef { id: "G-Sarch", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Super Archer", description: "Earn stars using Super Archers", shared_mv_bb: false },
    CgChallengeDef { id: "G-Sgiant", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Super Giant", description: "Earn stars using Super Giants", shared_mv_bb: false },
    CgChallengeDef { id: "G-Sgobl", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Sneaky Goblin", description: "Earn stars using Sneaky Goblins", shared_mv_bb: false },
    CgChallengeDef { id: "G-Swall", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Super Wall Breaker", description: "Earn stars using Super Wall Breakers", shared_mv_bb: false },
    CgChallengeDef { id: "G-Swiza", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Super Wizard", description: "Earn stars using Super Wizards", shared_mv_bb: false },
    CgChallengeDef { id: "G-Svalk", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Super Valkyrie", description: "Earn stars using Super Valkyries", shared_mv_bb: false },
    CgChallengeDef { id: "G-Switc", category: CgCategory::TroopsAndSpells, min_th: 12, is_bb: false, name: "Super Witch", description: "Earn stars using Super Witches", shared_mv_bb: false },
    CgChallengeDef { id: "G-WallW", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Wall Wrecker", description: "Earn stars using Wall Wrecker", shared_mv_bb: false },
    CgChallengeDef { id: "G-SiegeB", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Siege Barracks", description: "Earn stars using Siege Barracks", shared_mv_bb: false },
    CgChallengeDef { id: "G-LogL", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Log Launcher", description: "Earn stars using Log Launcher", shared_mv_bb: false },

    // --- Troops & Spells: Spells (12) ---
    CgChallengeDef { id: "S-LSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Lightning Spell", description: "Win stars using Lightning Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-HSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Heal Spell", description: "Win stars using Heal Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-RSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Rage Spell", description: "Win stars using Rage Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-JSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Jump Spell", description: "Win stars using Jump Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-FSpell", category: CgCategory::TroopsAndSpells, min_th: 9, is_bb: false, name: "Freeze Spell", description: "Win stars using Freeze Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-CSpell", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Clone Spell", description: "Win stars using Clone Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-PSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Poison Spell", description: "Win stars using Poison Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-ESpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Earthquake Spell", description: "Win stars using Earthquake Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-HaSpell", category: CgCategory::TroopsAndSpells, min_th: 6, is_bb: false, name: "Haste Spell", description: "Win stars using Haste Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-SkSpell", category: CgCategory::TroopsAndSpells, min_th: 11, is_bb: false, name: "Skeleton Spell", description: "Win stars using Skeleton Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-BtSpell", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Bat Spell", description: "Win stars using Bat Spells", shared_mv_bb: false },
    CgChallengeDef { id: "S-InSpell", category: CgCategory::TroopsAndSpells, min_th: 10, is_bb: false, name: "Invisibility Spell", description: "Win stars using Invisibility Spells", shared_mv_bb: false },

    // --- Builder Base Battle (4) ---
    CgChallengeDef { id: "BBB-StarM", category: CgCategory::BbBattle, min_th: 6, is_bb: true, name: "BB Star Master", description: "Collect stars in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBB-Victories", category: CgCategory::BbBattle, min_th: 6, is_bb: true, name: "BB Victories", description: "Win Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBB-StarTimed", category: CgCategory::BbBattle, min_th: 6, is_bb: true, name: "BB Star Timed", description: "Earn stars in Builder Battles under 1 minute", shared_mv_bb: false },
    CgChallengeDef { id: "BBB-Destruction", category: CgCategory::BbBattle, min_th: 6, is_bb: true, name: "BB Destruction", description: "Earn destruction % in Builder Battles", shared_mv_bb: false },

    // --- Builder Base Destruction (21) ---
    CgChallengeDef { id: "BBD-Airbomb", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Air Bombs", description: "Destroy Air Bombs in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-BuildingDes", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "BB Buildings", description: "Destroy Buildings in Builder Battles", shared_mv_bb: true },
    CgChallengeDef { id: "BBD-BuilderHall", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Builder Hall", description: "Destroy Builder Halls in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-Cannon", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "BB Cannon", description: "Destroy Cannons in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-ClockTower", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Clock Tower", description: "Destroy Clock Towers in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-DoubleCannon", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Double Cannon", description: "Destroy Double Cannons in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-FireCrackers", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Firecrackers", description: "Destroy Firecrackers in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-GemMine", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Gem Mine", description: "Destroy Gem Mines in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-GiantCannon", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Giant Cannon", description: "Destroy Giant Cannons in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-GuardPost", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Guard Post", description: "Destroy Guard Posts in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-MegaTesla", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Mega Tesla", description: "Destroy Mega Teslas in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-MultiMortar", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Multi Mortar", description: "Destroy Multi Mortars in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-Roaster", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Roaster", description: "Destroy Roasters in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-StarLab", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Star Laboratory", description: "Destroy Star Laboratories in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-WallDes", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "BB Walls", description: "Destroy Walls in Builder Battles", shared_mv_bb: true },
    CgChallengeDef { id: "BBD-Crusher", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Crusher", description: "Destroy Crushers in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-ArcherTower", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "BB Archer Tower", description: "Destroy Archer Towers in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-LavaLauncher", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Lava Launcher", description: "Destroy Lava Launchers in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-OttoOutpost", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "O.T.T.O's Outpost", description: "Destroy O.T.T.O's Outposts in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-Xbow", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "BB X-Bow", description: "Destroy X-Bows in Builder Battles", shared_mv_bb: false },
    CgChallengeDef { id: "BBD-HealingHut", category: CgCategory::BbDestruction, min_th: 6, is_bb: true, name: "Healing Hut", description: "Destroy Healing Huts in Builder Battles", shared_mv_bb: false },

    // --- Builder Base Troops (12) ---
    CgChallengeDef { id: "BBT-RBarb", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Raged Barbarian", description: "Win Builder Battles using Raged Barbarians", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-SArch", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Sneaky Archer", description: "Win Builder Battles using Sneaky Archers", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-BGiant", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Boxer Giant", description: "Win Builder Battles using Boxer Giants", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-BMini", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Beta Minion", description: "Win Builder Battles using Beta Minions", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-Bomber", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Bomber", description: "Win Builder Battles using Bombers", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-BabyD", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "BB Baby Dragon", description: "Win Builder Battles using Baby Dragons", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-CannCart", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Cannon Cart", description: "Win Builder Battles using Cannon Carts", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-NWitch", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Night Witch", description: "Win Builder Battles using Night Witches", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-DShip", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Drop Ship", description: "Win Builder Battles using Drop Ships", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-SPekka", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Power P.E.K.K.A", description: "Win Builder Battles using Power P.E.K.K.As", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-HGlider", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Hog Glider", description: "Win Builder Battles using Hog Gliders", shared_mv_bb: false },
    CgChallengeDef { id: "BBT-EFWiza", category: CgCategory::BbTroops, min_th: 6, is_bb: true, name: "Electrofire Wizard", description: "Win Builder Battles using Electrofire Wizards", shared_mv_bb: false },
];

/// Look up a challenge definition by canonical ID.
pub fn find_cg_challenge(id: &str) -> Option<&'static CgChallengeDef> {
    CLAN_GAMES_CHALLENGES.iter().find(|c| c.id == id)
}

/// Reward priority groups used during Clan Games auto-claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CgRewardCategory {
    Books,
    Runes,
    Shovel,
    SuperPotion,
    BuilderClockResearchPotion,
    PowerTrainingHeroPotion,
    Gems,
    ResourcesAndWallRing,
}

impl CgRewardCategory {
    /// Default reward selection priority (highest first).
    pub fn default_priority() -> Vec<CgRewardCategory> {
        vec![
            CgRewardCategory::Books,
            CgRewardCategory::Runes,
            CgRewardCategory::Shovel,
            CgRewardCategory::SuperPotion,
            CgRewardCategory::BuilderClockResearchPotion,
            CgRewardCategory::PowerTrainingHeroPotion,
            CgRewardCategory::Gems,
            CgRewardCategory::ResourcesAndWallRing,
        ]
    }

    /// Translation key for the reward group label in `locales/*.toml`.
    pub fn i18n_key(self) -> &'static str {
        match self {
            CgRewardCategory::Books => "cg.rew_books",
            CgRewardCategory::Runes => "cg.rew_runes",
            CgRewardCategory::Shovel => "cg.rew_shovel",
            CgRewardCategory::SuperPotion => "cg.rew_super_potion",
            CgRewardCategory::BuilderClockResearchPotion => "cg.rew_bcr_potions",
            CgRewardCategory::PowerTrainingHeroPotion => "cg.rew_pth_potions",
            CgRewardCategory::Gems => "cg.rew_gems",
            CgRewardCategory::ResourcesAndWallRing => "cg.rew_resources_ring",
        }
    }
}

/// Action taken when claiming a Clan Games reward whose storage is already full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CgFullStorageAction {
    /// Accept the full-storage popup and take Gems instead.
    #[default]
    TakeGems,
    /// Decline the full-storage popup and try picking another reward.
    SkipAndPickOther,
}

fn default_stop_before_purge_score() -> u32 {
    CG_STOP_SCORE_MIN
}
fn default_purge_until_days() -> u8 {
    2
}
fn default_purge_only_max_mv_attacks() -> u8 {
    1
}
fn default_true() -> bool {
    true
}
fn default_bonus_full_storage() -> CgFullStorageAction {
    CgFullStorageAction::SkipAndPickOther
}

/// Detailed Clan Games automation configuration stored under `village.clan_games_config`.
/// Village challenge filter mode for Clan Games automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CgChallengeMode {
    #[default]
    All,
    MvOnly,
    BbOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClanGamesConfig {
    /// Score threshold (`4000..=9999`). Once `score >= threshold` and remaining time
    /// is greater than `purge_until_days`, the bot only purges bad challenges.
    #[serde(default = "default_stop_before_purge_score")]
    pub stop_before_purge_score: u32,
    /// Days remaining when the bot ignores `stop_before_purge_score` and pushes to limit.
    #[serde(default = "default_purge_until_days")]
    pub purge_until_days: u8,
    /// Max Main Village attacks per visit while in purge-only / maxed mode (`1..=10`).
    #[serde(default = "default_purge_only_max_mv_attacks")]
    pub purge_only_max_mv_attacks: u8,
    /// Purge unwanted challenges when no enabled challenge is available (or in purge-only mode).
    #[serde(default = "default_true")]
    pub auto_purge: bool,
    /// Signal account switching when on purge cooldown, maxed, no matching event, or purge-only.
    pub force_switch_if_no_event: bool,
    /// Automatically claim Clan Games rewards when the event has ended.
    #[serde(default = "default_true")]
    pub auto_claim_reward: bool,
    /// Full-storage handling for regular tier rewards.
    pub normal_tier_full_storage: CgFullStorageAction,
    /// Full-storage handling for the bonus max-point (4000+) reward.
    #[serde(default = "default_bonus_full_storage")]
    pub bonus_tier_full_storage: CgFullStorageAction,
    /// Ordered reward priority list (index 0 = highest priority).
    #[serde(default = "CgRewardCategory::default_priority")]
    pub reward_priority: Vec<CgRewardCategory>,
    /// Explicitly enabled challenge IDs. Empty by default so the user opts in per challenge.
    /// Village challenge filter mode (`all`, `mv_only`, or `bb_only`).
    #[serde(default)]
    pub challenge_mode: CgChallengeMode,
    pub enabled_challenges: Vec<String>,
}

impl Default for ClanGamesConfig {
    fn default() -> Self {
        Self {
            stop_before_purge_score: default_stop_before_purge_score(),
            purge_until_days: default_purge_until_days(),
            purge_only_max_mv_attacks: default_purge_only_max_mv_attacks(),
            challenge_mode: CgChallengeMode::default(),
            auto_purge: true,
            force_switch_if_no_event: false,
            auto_claim_reward: true,
            normal_tier_full_storage: CgFullStorageAction::TakeGems,
            bonus_tier_full_storage: CgFullStorageAction::SkipAndPickOther,
            reward_priority: CgRewardCategory::default_priority(),
            enabled_challenges: Vec::new(),
        }
    }
}

impl ClanGamesConfig {
    /// Returns `stop_before_purge_score` clamped to `4000..=9999`.
    pub fn effective_stop_score(&self) -> u32 {
        self.stop_before_purge_score
            .clamp(CG_STOP_SCORE_MIN, CG_STOP_SCORE_MAX)
    }

    /// Returns `purge_only_max_mv_attacks` clamped to `1..=10`.
    pub fn effective_purge_only_max_mv_attacks(&self) -> u32 {
        (self.purge_only_max_mv_attacks as u32).clamp(1, 10)
    }

    /// Whether a specific challenge ID is currently enabled.
    pub fn is_challenge_enabled(&self, id: &str) -> bool {
        self.enabled_challenges.iter().any(|x| x == id)
    }

    /// Toggle a specific challenge ID on or off without duplicating entries.
    pub fn set_challenge_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            if !self.is_challenge_enabled(id) {
                self.enabled_challenges.push(id.to_string());
            }
        } else {
            self.enabled_challenges.retain(|x| x != id);
        }
    }

    /// Ensure `reward_priority` contains every variant exactly once (preserves user order).
    pub fn normalize_reward_priority(&mut self) {
        let defaults = CgRewardCategory::default_priority();
        let mut out = Vec::with_capacity(defaults.len());
        for item in &self.reward_priority {
            if !out.contains(item) {
                out.push(*item);
            }
        }
        for item in defaults {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        self.reward_priority = out;
    }

    /// Returns `true` when the bot should only purge challenges instead of scoring points.
    ///
    /// - If `score >= limit`, the account is already maxed (caller stops Clan Games entirely).
    /// - Otherwise returns `true` when `score >= effective_stop_score()` and remaining event
    ///   time is strictly greater than `purge_until_days` days.
    pub fn should_purge_only(&self, score: u32, limit: u32, remaining_mins: u32) -> bool {
        if limit > 0 && score >= limit {
            return false;
        }
        let cutoff_mins = (self.purge_until_days as u32).saturating_mul(1440);
        score >= self.effective_stop_score() && remaining_mins > cutoff_mins
    }

    pub fn allows_mv(&self) -> bool {
        matches!(self.challenge_mode, CgChallengeMode::All | CgChallengeMode::MvOnly)
    }

    pub fn allows_bb(&self) -> bool {
        matches!(self.challenge_mode, CgChallengeMode::All | CgChallengeMode::BbOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_ids_are_unique_and_filtered() {
        let mut seen = HashSet::new();
        for c in CLAN_GAMES_CHALLENGES {
            assert!(seen.insert(c.id), "duplicate challenge id: {}", c.id);
            assert!(!c.id.starts_with("M-"), "Misc challenge should be excluded: {}", c.id);
            assert!(!c.id.contains("LevelHunter") && !c.id.contains("LevelHunt"), "Hero destruction should be excluded: {}", c.id);
        }

        let battle_ids: Vec<&str> = CLAN_GAMES_CHALLENGES
            .iter()
            .filter(|c| c.category == CgCategory::Battle)
            .map(|c| c.id)
            .collect();
        assert_eq!(
            battle_ids,
            vec![
                "B-StarC",
                "B-Destruction",
                "B-PileOfVictores",
                "B-SpeedyStars",
                "B-WinningStreak",
                "B-UseKing",
                "B-UseQueen",
                "B-UseWarden",
                "B-UseChampion",
                "B-UsePrince",
                "B-UseDuke",
            ]
        );
        assert_eq!(CLAN_GAMES_CHALLENGES.len(), 133);
    }

    #[test]
    fn default_config_is_empty_and_safe() {
        let cfg = ClanGamesConfig::default();
        assert!(cfg.enabled_challenges.is_empty());
        assert_eq!(cfg.effective_stop_score(), 4000);
        assert_eq!(cfg.purge_until_days, 2);
        assert!(cfg.auto_purge);
        assert!(cfg.auto_claim_reward);
        assert_eq!(cfg.normal_tier_full_storage, CgFullStorageAction::TakeGems);
        assert_eq!(cfg.bonus_tier_full_storage, CgFullStorageAction::SkipAndPickOther);
        assert_eq!(cfg.reward_priority.len(), 8);
    }

    #[test]
    fn should_purge_only_uses_gte_and_last_days_override() {
        let cfg = ClanGamesConfig {
            stop_before_purge_score: 5000,
            purge_until_days: 2,
            ..Default::default()
        };
        assert!(!cfg.should_purge_only(4999, 10000, 4000));
        assert!(cfg.should_purge_only(5000, 10000, 2881));
        assert!(!cfg.should_purge_only(5000, 10000, 2880));
        assert!(!cfg.should_purge_only(10000, 10000, 5000));
    }

    #[test]
    fn legacy_toml_without_clan_games_config_loads() {
        let parsed: crate::VillageTasksConfig = toml::from_str("clan_games = false\n").unwrap();
        assert!(!parsed.clan_games);
        assert!(parsed.clan_games_config.enabled_challenges.is_empty());
        assert_eq!(parsed.clan_games_config.effective_stop_score(), 4000);
        assert_eq!(parsed.clan_games_config.challenge_mode, CgChallengeMode::All);
    }

    #[test]
    fn challenge_mode_defaults_and_deserializes() {
        let mut cfg = ClanGamesConfig::default();
        assert_eq!(cfg.challenge_mode, CgChallengeMode::All);
        assert!(cfg.allows_mv() && cfg.allows_bb());
        cfg.challenge_mode = CgChallengeMode::MvOnly;
        assert!(cfg.allows_mv() && !cfg.allows_bb());
        cfg.challenge_mode = CgChallengeMode::BbOnly;
        assert!(!cfg.allows_mv() && cfg.allows_bb());
        let parsed: ClanGamesConfig = toml::from_str("challenge_mode = \"bb_only\"\n").unwrap();
        assert_eq!(parsed.challenge_mode, CgChallengeMode::BbOnly);
    }
}