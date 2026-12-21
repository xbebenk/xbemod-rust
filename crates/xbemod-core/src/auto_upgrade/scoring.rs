//! Logika pure untuk Auto-Upgrade (tanpa I/O).

use crate::auto_upgrade::models::{
    AutoUpgradeConfig, OreBalance, OreCost, ResourceType, UpgradeCandidate, UpgradeCategory,
    UpgradeScore, UpgradeSection,
};
use xbemod_common::{BlacksmithConfig, LabConfig, PetHouseConfig};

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

/// Strip trailing OCR count artifact `'x'` (e.g. `"goldminex"` when font lacks digits),
/// while keeping real words ending in `'x'` such as `"phoenix"` / `"spiritfox"`.
#[inline]
pub fn strip_ocr_trailing_x(norm: &str) -> &str {
    if norm == "phoenix" || norm == "spiritfox" || norm.len() < 4 {
        return norm;
    }
    norm.strip_suffix('x').unwrap_or(norm)
}

/// Apakah upgrade ini diabaikan berdasarkan konfigurasi.
/// Batas biaya maksimum untuk `low_cost_mode` (wall reserve saat builder sisa 1 & waktu > 1 hari).
pub const LOW_COST_MAX_COST: u32 = 500_000;

/// Aturan ignore "keras" yang tidak boleh ditembus bahkan pada `low_cost_mode`:
/// `Wall` saat OFF, `Town Hall` pada `stay_at_th_level`, serta toggle/ignore Hero.
pub fn check_hard_ignore_upgrade(name: &str, config: &AutoUpgradeConfig) -> bool {
    let norm = if name.contains("Wall") { "Wall" } else { name };
    if norm == "Wall" && !config.walls.enabled {
        return true;
    }
    let cand_norm_raw = normalize_name(norm);
    let cand_norm = strip_ocr_trailing_x(&cand_norm_raw);
    if (cand_norm.contains("townhall") || cand_norm == "town")
        && config.stay_at_th_level > 0
        && config.town_hall_level >= config.stay_at_th_level
    {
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

pub fn check_ignore_upgrade(name: &str, config: &AutoUpgradeConfig) -> bool {
    if check_hard_ignore_upgrade(name, config) {
        return true;
    }
    let norm = if name.contains("Wall") { "Wall" } else { name };
    if config.ignored_upgrades.contains(norm) {
        return true;
    }
    let cand_norm_raw = normalize_name(norm);
    let cand_norm = strip_ocr_trailing_x(&cand_norm_raw);
    let cand_il = cand_norm.replace('l', "i");
    config.ignored_upgrades.iter().any(|ig| {
        let ig_norm = normalize_name(ig);
        !ig_norm.is_empty()
            && (cand_norm_raw == ig_norm
                || cand_norm == ig_norm
                || cand_il == ig_norm.replace('l', "i"))
    })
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

fn edit_distance_at_most_one(a: &[u8], b: &[u8]) -> bool {
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0usize, 0usize, 0usize);
    while i < la && j < lb {
        if a[i] == b[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if la > lb {
                i += 1;
            } else if lb > la {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    if i < la || j < lb {
        edits += 1;
    }
    edits <= 1
}

/// Cari indeks item di `priority` yang cocok dengan nama kandidat (exact normalized, l/i, lalu toleransi 1 huruf untuk nama >= 7 char).
fn find_priority_index(cand_name: &str, priority: &[String]) -> Option<usize> {
    let cand = normalize_name(cand_name);
    if cand.is_empty() {
        return None;
    }
    if let Some(exact) = priority.iter().position(|p| {
        let pn = normalize_name(p);
        !pn.is_empty() && cand == pn
    }) {
        return Some(exact);
    }
    let cand_il = cand.replace('l', "i");
    if let Some(il) = priority.iter().position(|p| {
        let pn = normalize_name(p);
        !pn.is_empty() && cand_il == pn.replace('l', "i")
    }) {
        return Some(il);
    }
    if cand_il.len() >= 7 {
        return priority.iter().position(|p| {
            let pn = normalize_name(p).replace('l', "i");
            pn.len() >= 7 && edit_distance_at_most_one(cand_il.as_bytes(), pn.as_bytes())
        });
    }
    None
}

/// Cek kecukupan Ore untuk kandidat Blacksmith dengan memperhitungkan stok minimum yang disimpan user.
pub fn check_ores_for_upgrade(cost: &OreCost, ores: &OreBalance, cfg: &BlacksmithConfig) -> bool {
    if cost.is_zero() {
        return false;
    }
    let ok_shiny = cost.shiny == 0 || ores.shiny >= cost.shiny.saturating_add(cfg.min_shiny_ore);
    let ok_glowy = cost.glowy == 0 || ores.glowy >= cost.glowy.saturating_add(cfg.min_glowy_ore);
    let ok_starry = cost.starry == 0 || ores.starry >= cost.starry.saturating_add(cfg.min_starry_ore);
    ok_shiny && ok_glowy && ok_starry
}

/// Cek kecukupan resource untuk Lab / Pet House (bypass `smart_min_*`, tetap hormati `ignore_*`).
pub fn check_lab_or_pet_resource(
    candidate: &UpgradeCandidate,
    elixir: u64,
    dark: u64,
    config: &AutoUpgradeConfig,
) -> bool {
    let cost = candidate.cost as u64;
    if cost == 0 {
        return false;
    }
    match candidate.resource {
        ResourceType::Elixir => !config.ignore_elixir && elixir >= cost,
        ResourceType::DarkElixir => !config.ignore_dark && dark >= cost,
        _ => false,
    }
}

/// Skor kandidat Laboratory (`Army Upgrades`):
/// 1. Priority list user (index 0 paling tinggi: `10_000 - idx`)
/// 2. Fallback (`upgrade_any = true`): `Suggested` (500) -> `Other`/`Normal` (100)
/// 3. Jika tidak cocok & `upgrade_any = false` -> `Disabled`
pub fn score_lab_candidates(candidates: &mut [UpgradeCandidate], cfg: &LabConfig) {
    for c in candidates.iter_mut() {
        if let Some(idx) = find_priority_index(&c.name, &cfg.priority) {
            c.score = UpgradeScore::Value(10_000u32.saturating_sub(idx as u32));
            c.category = UpgradeCategory::Priority;
        } else if cfg.upgrade_any {
            c.score = match c.section {
                UpgradeSection::Suggested => UpgradeScore::Value(500),
                _ => UpgradeScore::Value(100),
            };
            c.category = UpgradeCategory::Common;
        } else {
            c.score = UpgradeScore::Disabled;
            c.category = UpgradeCategory::EssentialDisabled;
        }
    }
}

/// Skor kandidat Blacksmith (`Hero Equipment`, Opsi A):
/// 1. Priority list user (`10_000 - idx`)
/// 2. (`prioritize_equipped = true`) Section `Equipped` (`2_000`)
/// 3. (`upgrade_any = true`) Item lainnya (`100`)
/// 4. Selain itu -> `Disabled`
pub fn score_blacksmith_candidates(
    candidates: &mut [UpgradeCandidate],
    cfg: &BlacksmithConfig,
) {
    for c in candidates.iter_mut() {
        if let Some(idx) = find_priority_index(&c.name, &cfg.priority) {
            c.score = UpgradeScore::Value(10_000u32.saturating_sub(idx as u32));
            c.category = UpgradeCategory::Priority;
        } else if cfg.prioritize_equipped && c.section == UpgradeSection::Equipped {
            c.score = UpgradeScore::Value(2_000);
            c.category = UpgradeCategory::HeroPriority;
        } else if cfg.upgrade_any {
            c.score = UpgradeScore::Value(100);
            c.category = UpgradeCategory::Common;
        } else {
            c.score = UpgradeScore::Disabled;
            c.category = UpgradeCategory::EssentialDisabled;
        }
    }
}

/// Skor kandidat Pet House (`Hero Pets`, Opsi A):
/// 1. Priority list user (`10_000 - idx`)
/// 2. (`prioritize_assigned = true`) Section `Assigned` (`2_000`)
/// 3. (`upgrade_any = true`) Item lainnya (`100`)
/// 4. Selain itu -> `Disabled`
pub fn score_pet_candidates(candidates: &mut [UpgradeCandidate], cfg: &PetHouseConfig) {
    for c in candidates.iter_mut() {
        if let Some(idx) = find_priority_index(&c.name, &cfg.priority) {
            c.score = UpgradeScore::Value(10_000u32.saturating_sub(idx as u32));
            c.category = UpgradeCategory::Priority;
        } else if cfg.prioritize_assigned && c.section == UpgradeSection::Assigned {
            c.score = UpgradeScore::Value(2_000);
            c.category = UpgradeCategory::HeroPriority;
        } else if cfg.upgrade_any {
            c.score = UpgradeScore::Value(100);
            c.category = UpgradeCategory::Common;
        } else {
            c.score = UpgradeScore::Disabled;
            c.category = UpgradeCategory::EssentialDisabled;
        }
    }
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
            section: UpgradeSection::Normal,
            ore_cost: None,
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

    #[test]
    fn ignore_handles_missing_digit_trailing_x_without_breaking_phoenix() {
        let mut cfg = AutoUpgradeConfig::default();
        cfg.ignored_upgrades.insert("Gold Mine".to_string());
        cfg.ignored_upgrades.insert("Elixir Collector".to_string());
        cfg.ignored_upgrades.insert("Dark Elixir Drill".to_string());

        assert!(check_ignore_upgrade("goldminex", &cfg));
        assert!(check_ignore_upgrade("elixircollectorx", &cfg));
        assert!(check_ignore_upgrade("darkelixirdrillx", &cfg));
        assert!(!check_ignore_upgrade("phoenix", &cfg));
        assert!(!check_ignore_upgrade("spiritfox", &cfg));
    }

    #[test]
    fn lab_scoring_prefers_priority_then_suggested_then_other() {
        let cfg = LabConfig {
            enabled: true,
            priority: vec!["Root Rider".to_string(), "Druid".to_string()],
            upgrade_any: true,
        };
        let mut cs = vec![
            UpgradeCandidate { section: UpgradeSection::Other, ..cand(ResourceType::DarkElixir, "BatSpell", 140_000) },
            UpgradeCandidate { section: UpgradeSection::Suggested, ..cand(ResourceType::DarkElixir, "OvergrowthSpell", 175_000) },
            UpgradeCandidate { section: UpgradeSection::Other, ..cand(ResourceType::DarkElixir, "Druid", 110_000) },
            UpgradeCandidate { section: UpgradeSection::Suggested, ..cand(ResourceType::Elixir, "RootRider", 16_000_000) },
        ];
        score_lab_candidates(&mut cs, &cfg);
        assert!(cs[3].score > cs[2].score);
        assert!(cs[2].score > cs[1].score);
        assert!(cs[1].score > cs[0].score);

        let strict = LabConfig { upgrade_any: false, ..cfg };
        score_lab_candidates(&mut cs, &strict);
        assert_eq!(cs[0].score, UpgradeScore::Disabled);
        assert_eq!(cs[1].score, UpgradeScore::Disabled);
        assert!(cs[2].score > UpgradeScore::Value(0));
    }

    #[test]
    fn blacksmith_option_a_priority_equipped_any_and_ore_reserves() {
        let cfg = BlacksmithConfig {
            enabled: true,
            priority: vec!["Barbarian Puppet".to_string()],
            prioritize_equipped: true,
            upgrade_any: false,
            min_shiny_ore: 1000,
            min_glowy_ore: 100,
            min_starry_ore: 10,
        };
        let mut cs = vec![
            UpgradeCandidate { section: UpgradeSection::Unequipped, ..cand(ResourceType::Unknown, "Vampstache", 0) },
            UpgradeCandidate { section: UpgradeSection::Equipped, ..cand(ResourceType::Unknown, "SpikyBall", 0) },
            UpgradeCandidate { section: UpgradeSection::Unequipped, ..cand(ResourceType::Unknown, "BarbarianPuppet", 0) },
        ];
        score_blacksmith_candidates(&mut cs, &cfg);
        assert!(cs[2].score > cs[1].score);
        assert_eq!(cs[0].score, UpgradeScore::Disabled);

        let cost = OreCost { shiny: 3300, glowy: 600, starry: 120 };
        let ok_bal = OreBalance { shiny: 4300, glowy: 700, starry: 130 };
        let low_bal = OreBalance { shiny: 4299, glowy: 700, starry: 130 };
        assert!(check_ores_for_upgrade(&cost, &ok_bal, &cfg));
        assert!(!check_ores_for_upgrade(&cost, &low_bal, &cfg));

        // Equipment common (0 Glowy, 0 Starry) tidak boleh terblokir oleh reserve Glowy/Starry.
        let shiny_only = OreCost { shiny: 2500, glowy: 0, starry: 0 };
        let no_starry_bal = OreBalance { shiny: 3500, glowy: 0, starry: 0 };
        assert!(check_ores_for_upgrade(&shiny_only, &no_starry_bal, &cfg));
        // Tapi kalau Starry memang dipakai, reserve Starry tetap berlaku.
        let needs_starry = OreCost { shiny: 2500, glowy: 0, starry: 1 };
        assert!(!check_ores_for_upgrade(&needs_starry, &no_starry_bal, &cfg));
    }

    #[test]
    fn pet_house_option_a_priority_assigned_any() {
        let cfg = PetHouseConfig {
            enabled: true,
            priority: vec!["Spirit Fox".to_string()],
            prioritize_assigned: true,
            upgrade_any: true,
        };
        let mut cs = vec![
            UpgradeCandidate { section: UpgradeSection::Unassigned, ..cand(ResourceType::DarkElixir, "Frosty", 70_000) },
            UpgradeCandidate { section: UpgradeSection::Assigned, ..cand(ResourceType::DarkElixir, "Unicorn", 95_000) },
            UpgradeCandidate { section: UpgradeSection::Unassigned, ..cand(ResourceType::DarkElixir, "SpiritFox", 150_000) },
        ];
        score_pet_candidates(&mut cs, &cfg);
        assert!(cs[2].score > cs[1].score);
        assert!(cs[1].score > cs[0].score);
    }

    #[test]
    fn hard_ignore_keeps_wall_th_and_heroes_blocked() {
        let mut cfg = AutoUpgradeConfig::default();
        cfg.town_hall_level = 16;
        cfg.stay_at_th_level = 16;
        cfg.walls.enabled = false;
        cfg.heroes.king = false;
        cfg.ignored_upgrades.insert("Gold Mine".to_string());
        cfg.ignored_upgrades.insert("Bomb".to_string());
        cfg.ignored_upgrades.insert("Spring Trap".to_string());

        // Hard ignores stay blocked
        assert!(check_hard_ignore_upgrade("Wall", &cfg));
        assert!(check_hard_ignore_upgrade("TownHall", &cfg));
        assert!(check_hard_ignore_upgrade("BarbarianKing", &cfg));

        // Regular ignored buildings are bypassed only by hard-ignore check
        assert!(check_ignore_upgrade("GoldMine", &cfg));
        assert!(check_ignore_upgrade("Bomb", &cfg));
        assert!(check_ignore_upgrade("SpringTrap", &cfg));
        assert!(!check_hard_ignore_upgrade("GoldMine", &cfg));
        assert!(!check_hard_ignore_upgrade("Bomb", &cfg));
        assert!(!check_hard_ignore_upgrade("SpringTrap", &cfg));
    }
}
