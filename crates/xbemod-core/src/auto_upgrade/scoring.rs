//! Logika pure untuk Auto-Upgrade (tanpa I/O).

use crate::auto_upgrade::models::{
    AutoUpgradeConfig, ResourceType, UpgradeCandidate, UpgradeCategory, UpgradeScore,
};

/// Kata kunci hero untuk prioritas & ignore.
const HERO_PRIORITY_KEYWORDS: [&str; 6] = ["Barbarian", "Queen", "Warden", "Champion", "Prince", "Duke"];
const HERO_IGNORE_KEYWORDS: [&str; 6] = ["Barbarian", "Queen", "Warden", "Champ", "Prince", "Duke"];

/// Tabel prioritas biasa: (kata kunci, nilai dasar).
const PRIORITY_TABLE: [(&str, u32); 8] = [
    ("Castle", 13),
    ("Pet", 13),
    ("Laboratory", 16),
    ("Storage", 13),
    ("Barracks", 14),
    ("Army", 11),
    ("Giga", 12),
    ("Town", 10),
];

/// Tabel RushTH: (kata kunci, nilai dasar).
const RUSH_TABLE: [(&str, u32); 9] = [
    ("Hero", 13),
    ("Barracks", 8),
    ("Spell", 9),
    ("Workshop", 10),
    ("Blacksmith", 9),
    ("Barbarian", 8),
    ("Queen", 8),
    ("Warden", 8),
    ("Champion", 8),
];

#[inline]
fn normalize_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[inline]
fn name_matches(candidate_name: &str, rule_name: &str) -> bool {
    let rule = normalize_name(rule_name);
    if rule.is_empty() {
        return false;
    }
    let cand = normalize_name(candidate_name);
    cand == rule || cand.contains(&rule)
}

#[inline]
fn bypasses_smart_min(name: &str) -> bool {
    let n = normalize_name(name);
    n.contains("townhall")
        || n == "town"
        || n.contains("barracks")
        || n.contains("laboratory")
        || HERO_PRIORITY_KEYWORDS
            .iter()
            .any(|k| n.contains(&k.to_ascii_lowercase()))
}

/// Apakah upgrade ini diabaikan berdasarkan konfigurasi.
pub fn check_ignore_upgrade(name: &str, config: &AutoUpgradeConfig) -> bool {
    let norm = if name.contains("Wall") { "Wall" } else { name };
    if norm == "Wall" && !config.walls.enabled {
        return true;
    }
    let cand_norm = normalize_name(norm);
    if (cand_norm.contains("townhall") || cand_norm == "town")
        && config.stay_at_th_level > 0
        && config.town_hall_level >= config.stay_at_th_level
    {
        return true;
    }
    if config.ignored_upgrades.contains(norm) {
        return true;
    }
    if config.ignored_upgrades.iter().any(|ig| {
        let ig_norm = normalize_name(ig);
        !ig_norm.is_empty() && cand_norm == ig_norm
    }) {
        return true;
    }
    if (name.contains("Barbarian") && !config.heroes.king)
        || (name.contains("Queen") && !config.heroes.queen)
        || (name.contains("Warden") && !config.heroes.warden)
        || (name.contains("Champ") && !config.heroes.champion)
    {
        return true;
    }
    for k in HERO_IGNORE_KEYWORDS {
        if name.contains(k) && config.ignored_upgrades.contains(k) {
            return true;
        }
    }
    false
}

/// Apakah sumber daya cukup untuk upgrade kandidat.
pub fn check_resource_for_upgrade(
    candidate: &UpgradeCandidate,
    gold: u64,
    elixir: u64,
    dark: u64,
    config: &AutoUpgradeConfig,
) -> bool {
    match candidate.resource {
        ResourceType::Gold if config.ignore_gold => return false,
        ResourceType::Elixir if config.ignore_elixir => return false,
        ResourceType::DarkElixir if config.ignore_dark => return false,
        _ => {}
    }

    let cost = candidate.cost as u64;
    let bypass = bypasses_smart_min(&candidate.name);
    match candidate.resource {
        ResourceType::Gold => {
            if bypass {
                gold >= cost
            } else {
                gold >= cost + config.smart_min_gold
            }
        }
        ResourceType::Elixir => {
            if bypass {
                elixir >= cost
            } else {
                elixir >= cost + config.smart_min_elixir
            }
        }
        ResourceType::DarkElixir => dark >= cost,
        ResourceType::Gem | ResourceType::Unknown => false,
    }
}

fn loot_mult(resource: ResourceType, gold: u64, elixir: u64) -> u32 {
    match resource {
        ResourceType::Gold => {
            if gold > elixir {
                2
            } else {
                1
            }
        }
        ResourceType::Elixir => {
            if elixir > gold {
                2
            } else {
                1
            }
        }
        _ => 1,
    }
}

/// Tentukan skor & kategori tiap kandidat (berhenti di langkah pertama yang cocok).
pub fn score_candidates(
    candidates: &mut [UpgradeCandidate],
    gold: u64,
    elixir: u64,
    config: &AutoUpgradeConfig,
) {
    for c in candidates.iter_mut() {
        let mult = loot_mult(c.resource, gold, elixir);

        // 1. Default.
        c.score = UpgradeScore::Value(1);
        c.category = UpgradeCategory::Common;

        // 2. Hero priority.
        if config.hero_priority && HERO_PRIORITY_KEYWORDS.iter().any(|k| c.name.contains(k)) {
            c.score = UpgradeScore::Value(20);
            c.category = UpgradeCategory::HeroPriority;
            continue;
        }

        // 3. Priority vs RushTH table.
        let table: &[(&str, u32)] = if config.chk_rush_th {
            &RUSH_TABLE
        } else {
            &PRIORITY_TABLE
        };
        if let Some((_, base)) = table.iter().find(|(k, _)| c.name.contains(k)) {
            c.score = UpgradeScore::Value(base * mult);
            c.category = if config.chk_rush_th {
                UpgradeCategory::RushTH
            } else {
                UpgradeCategory::Priority
            };
            continue;
        }

        // 5. Essential.
        if let Some((_, enabled)) = config
            .essential_upgrades
            .iter()
            .find(|(n, _)| name_matches(&c.name, n))
        {
            if *enabled {
                c.score = UpgradeScore::Value(9);
                c.category = UpgradeCategory::Essential;
            } else {
                c.score = UpgradeScore::Disabled;
                c.category = UpgradeCategory::EssentialDisabled;
            }
            continue;
        }

        // 6. Other defense.
        if config.upgrade_other_defenses
            && c.category != UpgradeCategory::EssentialDisabled
            && (config.other_defenses.is_empty()
                || config
                    .other_defenses
                    .iter()
                    .any(|d| name_matches(&c.name, d)))
        {
            c.score = UpgradeScore::Value(8);
            c.category = UpgradeCategory::OtherDefense;
        }
    }
}

/// Apakah builder bebas tersedia (memperhitungkan reserve).
pub fn can_use_builder(free_builders: i32, config: &AutoUpgradeConfig) -> bool {
    let wall_reserve = if config.upgrade_wall_save_builder { 1 } else { 0 };
    (free_builders - wall_reserve - config.hero_reserved_builder) >= 1
        || (config.use_wall_reserve_builder && free_builders > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_upgrade::models::ResourceType;

    fn cand(resource: ResourceType, name: &str, cost: u32) -> UpgradeCandidate {
        UpgradeCandidate {
            resource,
            click_x: 0,
            click_y: 0,
            anchor_y: 0,
            name: name.to_string(),
            cost,
            score: UpgradeScore::Value(0),
            category: UpgradeCategory::Common,
        }
    }

    #[test]
    fn ignore_wall_normalized() {
        let mut cfg = AutoUpgradeConfig::default();
        cfg.ignored_upgrades.insert("Wall".to_string());
        assert!(check_ignore_upgrade("Wall", &cfg));
        assert!(check_ignore_upgrade("Stone Wall", &cfg));
        assert!(!check_ignore_upgrade("Cannon", &cfg));
    }

    #[test]
    fn ignore_exact_and_hero() {
        let mut cfg = AutoUpgradeConfig::default();
        cfg.ignored_upgrades.insert("Cannon".to_string());
        assert!(check_ignore_upgrade("Cannon", &cfg));

        let mut cfg2 = AutoUpgradeConfig::default();
        cfg2.ignored_upgrades.insert("Barbarian".to_string());
        assert!(check_ignore_upgrade("Barbarian King", &cfg2));
        assert!(!check_ignore_upgrade("Barbarian", &AutoUpgradeConfig::default()));
    }

    #[test]
    fn resource_ignore_override() {
        let cfg = AutoUpgradeConfig {
            ignore_gold: true,
            ..Default::default()
        };
        let c = cand(ResourceType::Gold, "Cannon", 100);
        assert!(!check_resource_for_upgrade(&c, 10_000, 0, 0, &cfg));
    }

    #[test]
    fn resource_gold_threshold_and_bypass() {
        let cfg = AutoUpgradeConfig {
            smart_min_gold: 500,
            ..Default::default()
        };
        let normal = cand(ResourceType::Gold, "Cannon", 1000);
        assert!(!check_resource_for_upgrade(&normal, 1400, 0, 0, &cfg));
        assert!(check_resource_for_upgrade(&normal, 1500, 0, 0, &cfg));

        let town = cand(ResourceType::Gold, "Town Hall", 1000);
        assert!(check_resource_for_upgrade(&town, 1000, 0, 0, &cfg));
        let lab = cand(ResourceType::Elixir, "Laboratory", 1000);
        let cfg_all = AutoUpgradeConfig {
            smart_min_gold: 500,
            smart_min_elixir: 500,
            ..Default::default()
        };
        assert!(check_resource_for_upgrade(&lab, 0, 1000, 0, &cfg_all));
        let barracks = cand(ResourceType::Elixir, "Dark Barracks", 1000);
        assert!(check_resource_for_upgrade(&barracks, 0, 1000, 0, &cfg_all));
        let king = cand(ResourceType::DarkElixir, "Barbarian King", 1000);
        assert!(check_resource_for_upgrade(&king, 0, 0, 1000, &cfg_all));
    }

    #[test]
    fn resource_elixir_dark_gem() {
        let cfg = AutoUpgradeConfig {
            smart_min_elixir: 200,
            ..Default::default()
        };
        let el = cand(ResourceType::Elixir, "Army Camp", 1000);
        assert!(check_resource_for_upgrade(&el, 0, 1200, 0, &cfg));
        assert!(!check_resource_for_upgrade(&el, 0, 1100, 0, &cfg));

        let dk = cand(ResourceType::DarkElixir, "Dark Drill", 100);
        assert!(check_resource_for_upgrade(&dk, 0, 0, 100, &cfg));
        assert!(!check_resource_for_upgrade(&dk, 0, 0, 99, &cfg));

        let gem = cand(ResourceType::Gem, "Gem", 10);
        assert!(!check_resource_for_upgrade(&gem, 0, 0, 0, &cfg));
    }

    #[test]
    fn score_default_and_hero_priority() {
        let cfg = AutoUpgradeConfig::default();
        let mut cs = vec![cand(ResourceType::Gold, "Cannon", 100)];
        score_candidates(&mut cs, 100, 50, &cfg);
        assert_eq!(cs[0].score, UpgradeScore::Value(1));
        assert_eq!(cs[0].category, UpgradeCategory::Common);

        let mut cs2 = vec![cand(ResourceType::Elixir, "Barbarian King", 100)];
        score_candidates(&mut cs2, 0, 1000, &cfg);
        assert_eq!(cs2[0].score, UpgradeScore::Value(20));
        assert_eq!(cs2[0].category, UpgradeCategory::HeroPriority);
    }

    #[test]
    fn score_priority_loot_mult() {
        let cfg = AutoUpgradeConfig::default();
        // Gold > Elixir -> gold mult 2. "Barracks" base 14.
        let mut cs = vec![cand(ResourceType::Gold, "Dark Barracks", 100)];
        score_candidates(&mut cs, 1000, 100, &cfg);
        assert_eq!(cs[0].score, UpgradeScore::Value(14 * 2));
        assert_eq!(cs[0].category, UpgradeCategory::Priority);
    }

    #[test]
    fn score_rush_overrides_priority() {
        let cfg = AutoUpgradeConfig {
            chk_rush_th: true,
            ..Default::default()
        };
        // "Barracks" ada di kedua tabel; RushTH base 8. gold>elixir -> Elixir mult 1.
        let mut cs = vec![cand(ResourceType::Elixir, "Barracks", 100)];
        score_candidates(&mut cs, 1000, 0, &cfg);
        assert_eq!(cs[0].score, UpgradeScore::Value(8));
        assert_eq!(cs[0].category, UpgradeCategory::RushTH);
    }

    #[test]
    fn score_essential_enabled_disabled() {
        // Nama essential tidak boleh cocok tabel prioritas/hero.
        let cfg = AutoUpgradeConfig {
            essential_upgrades: vec![
                ("Inferno Tower".to_string(), true),
                ("Hidden Tesla".to_string(), false),
            ],
            ..Default::default()
        };
        let mut cs = vec![
            cand(ResourceType::Elixir, "Inferno Tower", 100),
            cand(ResourceType::Elixir, "Hidden Tesla", 100),
        ];
        score_candidates(&mut cs, 0, 1000, &cfg);
        assert_eq!(cs[0].score, UpgradeScore::Value(9));
        assert_eq!(cs[0].category, UpgradeCategory::Essential);
        assert_eq!(cs[1].score, UpgradeScore::Disabled);
        assert_eq!(cs[1].category, UpgradeCategory::EssentialDisabled);
    }

    #[test]
    fn score_other_defense_gating() {
        let cfg_on = AutoUpgradeConfig {
            upgrade_other_defenses: true,
            ..Default::default()
        };
        let mut cs = vec![cand(ResourceType::Gold, "Mortar", 100)];
        score_candidates(&mut cs, 100, 0, &cfg_on);
        assert_eq!(cs[0].score, UpgradeScore::Value(8));
        assert_eq!(cs[0].category, UpgradeCategory::OtherDefense);

        let cfg_off = AutoUpgradeConfig::default();
        let mut cs2 = vec![cand(ResourceType::Gold, "Mortar", 100)];
        score_candidates(&mut cs2, 100, 0, &cfg_off);
        assert_eq!(cs2[0].category, UpgradeCategory::Common);
    }

    #[test]
    fn score_dark_not_multiplied() {
        let cfg = AutoUpgradeConfig::default();
        // Dark selalu mult 1 walau gold > elixir.
        let mut cs = vec![cand(ResourceType::DarkElixir, "Dark Drill", 100)];
        score_candidates(&mut cs, 1000, 100, &cfg);
        // "Dark Drill" tidak cocok tabel -> default Value(1).
        assert_eq!(cs[0].score, UpgradeScore::Value(1));
    }

    #[test]
    fn builder_reserve_math() {
        let cfg = AutoUpgradeConfig::default();
        assert!(can_use_builder(1, &cfg));
        assert!(!can_use_builder(0, &cfg));

        let cfg_save = AutoUpgradeConfig {
            upgrade_wall_save_builder: true,
            ..Default::default()
        };
        // 1 builder - 1 reserve = 0 -> false.
        assert!(!can_use_builder(1, &cfg_save));
        assert!(can_use_builder(2, &cfg_save));

        let cfg_hero = AutoUpgradeConfig {
            hero_reserved_builder: 1,
            ..Default::default()
        };
        assert!(!can_use_builder(1, &cfg_hero));
        assert!(can_use_builder(2, &cfg_hero));

        let cfg_wall = AutoUpgradeConfig {
            use_wall_reserve_builder: true,
            ..Default::default()
        };
        assert!(can_use_builder(1, &cfg_wall));
    }

    #[test]
    fn stay_at_th_and_exact_ignore_prevent_false_matches() {
        let mut cfg = AutoUpgradeConfig::default();
        cfg.town_hall_level = 12;
        cfg.stay_at_th_level = 12;
        cfg.ignored_upgrades.insert("Archer Tower".to_string());
        assert!(check_ignore_upgrade("Town Hall", &cfg));
        assert!(check_ignore_upgrade("Archer Tower", &cfg));
        assert!(!check_ignore_upgrade("Multi-Archer Tower", &cfg));
    }

    #[test]
    fn walls_and_hero_toggles_ignore_when_disabled() {
        let mut src = xbemod_common::UpgradeConfig::default();
        src.walls.enabled = false;
        src.heroes.warden = false;
        src.heroes.champion = false;
        src.heroes.queen = false;
        let cfg = AutoUpgradeConfig::from(&src);

        assert!(check_ignore_upgrade("Wall", &cfg));
        assert!(check_ignore_upgrade("Stone Wall", &cfg));
        assert!(!check_ignore_upgrade("Barbarian King", &cfg));
        assert!(check_ignore_upgrade("Archer Queen", &cfg));
        assert!(check_ignore_upgrade("Grand Warden", &cfg));
        assert!(check_ignore_upgrade("Royal Champion", &cfg));
    }

    #[test]
    fn other_defenses_filters_non_defenses_when_mapped() {
        let mut src = xbemod_common::UpgradeConfig::default();
        src.upgrade_other_defenses = true;
        let cfg = AutoUpgradeConfig::from(&src);

        let mut cs = vec![
            cand(ResourceType::Gold, "Mortar", 100),
            cand(ResourceType::Elixir, "Gold Mine", 100),
        ];
        score_candidates(&mut cs, 100, 100, &cfg);
        assert_eq!(cs[0].category, UpgradeCategory::OtherDefense);
        assert_eq!(cs[1].category, UpgradeCategory::Common);
    }
}