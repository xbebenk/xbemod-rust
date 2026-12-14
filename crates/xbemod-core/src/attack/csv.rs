//! CSV Attack script executor (MAKE / DROP / WAIT over opponent village diamond).

use crate::attack::models::{AttackBar, AttackSlot, AttackSummary, LootInfo, UnitKind};
use crate::attack::smart_farm::{
    edge_from_diamond, interpolate_points, monitor_battle_until_end, Side4,
};
use crate::attack_csv::{AttackCsv, CsvStep, DropCommand, MakeCommand};
use crate::bot::Bot;
use crate::control::{check_control, sleep_control};
use crate::helpers::click::rand_range;
use crate::screen::capture_screen;
use crate::village::scenery::ScanScope;
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn parse_main_side(forced_side: &str) -> Side4 {
    let s = forced_side.trim().to_ascii_uppercase();
    if s.contains("RIGHT-BACK") || s.contains("BACK-RIGHT") || s == "BR" {
        Side4::BottomRight
    } else if s.contains("LEFT-BACK") || s.contains("BACK-LEFT") || s == "BL" {
        Side4::BottomLeft
    } else if s.contains("RIGHT") || s == "TR" {
        Side4::TopRight
    } else {
        Side4::TopLeft
    }
}

/// Resolve CSV `SIDE` keyword (`FRONT-LEFT`, `FRONT-RIGHT`, `BACK-LEFT`, `BACK-RIGHT`, `TL`, ...)
/// relative to `main_side`.
pub fn resolve_csv_side(main_side: Side4, side_str: &str) -> Side4 {
    let s = side_str.trim().to_ascii_uppercase();
    match s.as_str() {
        "TL" | "TOP-LEFT" => return Side4::TopLeft,
        "TR" | "TOP-RIGHT" => return Side4::TopRight,
        "BL" | "BOTTOM-LEFT" => return Side4::BottomLeft,
        "BR" | "BOTTOM-RIGHT" => return Side4::BottomRight,
        _ => {}
    }

    // Ring clockwise: TL -> TR -> BR -> BL
    let ring = [
        Side4::TopLeft,
        Side4::TopRight,
        Side4::BottomRight,
        Side4::BottomLeft,
    ];
    let base = ring.iter().position(|&x| x == main_side).unwrap_or(0);

    if s.starts_with("FRONT-LEFT") || s.starts_with("LEFT-FRONT") {
        ring[base]
    } else if s.starts_with("FRONT-RIGHT") || s.starts_with("RIGHT-FRONT") {
        ring[(base + 1) % 4]
    } else if s.starts_with("BACK-RIGHT") || s.starts_with("RIGHT-BACK") {
        ring[(base + 2) % 4]
    } else if s.starts_with("BACK-LEFT") || s.starts_with("LEFT-BACK") {
        ring[(base + 3) % 4]
    } else {
        ring[base]
    }
}

fn reorder_versus(mut pts: Vec<(i32, i32)>, versus: &str) -> Vec<(i32, i32)> {
    let v = versus.trim().to_ascii_uppercase();
    let n = pts.len();
    if n <= 2 || v == "IGNORE" || v.is_empty() {
        return pts;
    }

    if v == "EXT-INT" {
        // Outer ends inward: 0, n-1, 1, n-2, ...
        let mut out = Vec::with_capacity(n);
        let (mut l, mut r) = (0usize, n - 1);
        while l <= r {
            out.push(pts[l]);
            if l != r {
                out.push(pts[r]);
            }
            if r == 0 {
                break;
            }
            l += 1;
            r -= 1;
        }
        return out;
    }

    if v == "INT-EXT" {
        // Center outward
        let ext = reorder_versus(pts, "EXT-INT");
        pts = ext.into_iter().rev().collect();
        return pts;
    }

    pts
}

fn build_make_vector(
    cmd: &MakeCommand,
    diamond: (i32, i32, i32, i32),
    main_side: Side4,
    tile_px: i32,
    bounds: (i32, i32, i32, i32),
) -> Vec<(i32, i32)> {
    let side = resolve_csv_side(main_side, &cmd.side);
    let outward = (cmd.add_tiles.max(0) + 1) * tile_px;
    let (start, end) = edge_from_diamond(diamond, side, outward, bounds);
    let count = cmd.drop_points.max(1) as usize;
    let base_pts = interpolate_points(start, end, count);
    let ordered = reorder_versus(base_pts, &cmd.versus);

    let rx = cmd.random_x as i32;
    let ry = cmd.random_y as i32;
    ordered
        .into_iter()
        .map(|(x, y)| {
            let jx = if rx > 0 { x + rand_range(-rx, rx) } else { x };
            let jy = if ry > 0 { y + rand_range(-ry, ry) } else { y };
            (jx.clamp(bounds.0, bounds.1), jy.clamp(bounds.2, bounds.3))
        })
        .collect()
}

/// Parse delay string like `"50-70"` or `"200"` into milliseconds.
pub fn parse_delay_ms(spec: &str) -> u64 {
    let s = spec.trim();
    if s.is_empty() {
        return 0;
    }
    if let Some((a, b)) = s.split_once('-') {
        let lo: i32 = a.trim().parse().unwrap_or(0);
        let hi: i32 = b.trim().parse().unwrap_or(lo);
        return rand_range(lo.min(hi), lo.max(hi)).max(0) as u64;
    }
    s.parse::<u64>().unwrap_or(0)
}

/// Parse 1-based point index specification (`"1"`, `"1-5"`, `"1,3,5"`, `"0"` = all).
pub fn parse_indices(spec: &str, max_len: usize) -> Vec<usize> {
    if max_len == 0 {
        return Vec::new();
    }
    let s = spec.trim();
    if s.is_empty() || s == "0" {
        return (0..max_len).collect();
    }
    let mut out = Vec::new();
    for part in s.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            let start = a.trim().parse::<usize>().unwrap_or(1).max(1);
            let end = b.trim().parse::<usize>().unwrap_or(start).min(max_len);
            if start <= end {
                for idx in start..=end {
                    out.push(idx - 1);
                }
            }
        } else if let Ok(v) = p.parse::<usize>() {
            if v >= 1 && v <= max_len {
                out.push(v - 1);
            }
        }
    }
    out
}

fn parse_vector_keys(spec: &str) -> Vec<char> {
    let s = spec.trim().to_ascii_uppercase();
    if let Some((a, b)) = s.split_once('-') {
        let ca = a.trim().chars().next();
        let cb = b.trim().chars().next();
        if let (Some(c1), Some(c2)) = (ca, cb) {
            if c1 <= c2 {
                return (c1..=c2).collect();
            }
        }
    }
    s.chars().filter(|c| c.is_ascii_alphabetic()).collect()
}

fn unit_aliases(name: &str) -> &'static [&'static str] {
    match name.to_ascii_lowercase().as_str() {
        "barb" | "barbarian" => &["Barb", "Barbarian"],
        "arch" | "archer" => &["Arch", "Archer"],
        "giant" => &["Giant"],
        "gobl" | "goblin" => &["Gobl", "Goblin"],
        "wall" | "wallbreaker" => &["Wall", "WallBreaker"],
        "ball" | "balloon" => &["Ball", "Balloon"],
        "wiza" | "wizard" => &["Wiza", "Wizard"],
        "heal" | "healer" => &["Heal", "Healer"],
        "drag" | "dragon" => &["Drag", "Dragon"],
        "pekk" | "pekka" => &["Pekk", "Pekka"],
        "babyd" | "babydragon" => &["BabyD", "BabyDragon"],
        "mine" | "miner" => &["Mine", "Miner"],
        "edrag" | "electrodragon" => &["EDrag", "ElectroDragon"],
        "yeti" => &["Yeti"],
        "rdrag" | "dragr" | "dragonrider" => &["RDrag", "DragR", "DragonRider"],
        "etitan" | "electrotitan" => &["ETitan", "ElectroTitan"],
        "rootr" | "rootrider" => &["RootR", "RootRider"],
        "thrower" | "throwel" => &["Thrower", "Throwel"],
        "meteorgolem" => &["MeteorGolem"],
        "mini" | "minion" => &["Mini", "Minion"],
        "hogs" | "hogrider" => &["Hogs", "HogRider"],
        "valk" | "valkyrie" => &["Valk", "Valkyrie"],
        "gole" | "golem" => &["Gole", "Golem"],
        "witc" | "witch" => &["Witc", "Witch"],
        "lava" | "lavahound" => &["Lava", "LavaHound"],
        "bowl" | "bowler" => &["Bowl", "Bowler"],
        "iceg" | "icegolem" => &["IceG", "IceGolem"],
        "hunt" | "headhunter" => &["Hunt", "Headhunter"],
        "appward" | "apprenticewarden" => &["AppWard", "ApprenticeWarden"],
        "furn" | "furnace" => &["Furn", "Furnace"],
        "lspell" | "lightning" | "lightningspell" => &["LSpell", "Lightning", "LightningSpell"],
        "hspell" | "healspell" | "healingspell" => &["HSpell", "HealSpell", "HealingSpell"],
        "rspell" | "rage" | "ragespell" => &["RSpell", "Rage", "RageSpell"],
        "jspell" | "jump" | "jumpspell" => &["JSpell", "Jump", "JumpSpell"],
        "fspell" | "freeze" | "freezespell" => &["FSpell", "Freeze", "FreezeSpell"],
        "espell" | "earthquake" | "earthquakespell" => &["ESpell", "Earthquake", "EarthquakeSpell"],
        "pspell" | "poison" | "poisonspell" => &["PSpell", "Poison", "PoisonSpell"],
        "haspell" | "haste" | "hastespell" => &["HaSpell", "Haste", "HasteSpell"],
        "king" | "barbarianking" => &["King", "BarbarianKing"],
        "queen" | "archerqueen" => &["Queen", "ArcherQueen"],
        "warden" | "grandwarden" => &["Warden", "GrandWarden"],
        "champion" | "royalchampion" => &["Champion", "RoyalChampion"],
        "minionp" | "prince" | "minionprince" => &["MinionP", "Prince", "MinionPrince"],
        "duke" | "dragonduke" => &["Duke", "DragonDuke"],
        "castle" | "clancastle" | "cc" => &[
            "Castle", "ClanCastle", "WallW", "WallWrecker", "BattleB", "BattleBlimp",
            "StoneS", "StoneSlammer", "SiegeB", "SiegeBarracks", "LogL", "LogLauncher",
            "FlameF", "FlameFlinger", "BattleD", "BattleDrill", "TroopL", "TroopLauncher", "SkyW",
        ],
        _ => &[],
    }
}

fn find_slot_mut<'a>(bar: &'a mut AttackBar, troop_name: &str) -> Option<&'a mut AttackSlot> {
    let target = troop_name.trim();
    if let Some(pos) = bar
        .slots
        .iter()
        .position(|s| s.amount > 0 && s.name.eq_ignore_ascii_case(target))
    {
        return Some(&mut bar.slots[pos]);
    }

    let aliases = unit_aliases(target);
    if let Some(pos) = bar.slots.iter().position(|s| {
        s.amount > 0
            && aliases
                .iter()
                .any(|a| s.name.eq_ignore_ascii_case(a))
    }) {
        return Some(&mut bar.slots[pos]);
    }
    None
}

async fn execute_drop(
    bot: &Bot,
    cmd: &DropCommand,
    vectors: &HashMap<char, Vec<(i32, i32)>>,
    bar: &mut AttackBar,
    last_selected_slot: &mut Option<usize>,
    dropped_hero_taps: &mut Vec<(String, i32, i32)>,
) -> Result<u32> {
    let vec_keys = parse_vector_keys(&cmd.vector);
    if vec_keys.is_empty() {
        tracing::warn!("CSV DROP: vector kosong '{}'", cmd.vector);
        return Ok(0);
    }

    let Some(slot) = find_slot_mut(bar, &cmd.troop_name) else {
        tracing::debug!("CSV DROP: troop '{}' tidak tersedia / habis", cmd.troop_name);
        return Ok(0);
    };

    let slot_idx = slot.slot_index;
    let tap_x = slot.tap_x;
    let tap_y = slot.tap_y;
    let kind = slot.kind;
    let canonical_name = slot.name.clone();

    if *last_selected_slot != Some(slot_idx) {
        check_control().await?;
        bot.emulator.tap(tap_x, tap_y).await?;
        *last_selected_slot = Some(slot_idx);
        let change_ms = parse_delay_ms(&cmd.delay_change).max(80);
        sleep_control(Duration::from_millis(change_ms)).await?;
    }

    let mut deployed = 0u32;
    let qty_each = cmd.qty_per_vector.max(1);

    for vkey in vec_keys {
        let Some(pts) = vectors.get(&vkey) else {
            tracing::warn!("CSV DROP: vector '{}' belum di-MAKE", vkey);
            continue;
        };
        let indices = parse_indices(&cmd.index, pts.len());
        for idx in indices {
            let (px, py) = pts[idx];
            for _ in 0..qty_each {
                if slot.amount == 0 {
                    break;
                }
                check_control().await?;
                bot.emulator.tap(px, py).await?;
                slot.amount -= 1;
                deployed += 1;
                let drop_ms = parse_delay_ms(&cmd.delay_drop).max(30);
                sleep_control(Duration::from_millis(drop_ms)).await?;
            }
            if slot.amount == 0 {
                break;
            }
        }
        if slot.amount == 0 {
            break;
        }
    }

    if deployed > 0 && kind == UnitKind::Hero {
        dropped_hero_taps.push((canonical_name.clone(), tap_x, tap_y));
    }

    let sleep_after_ms = parse_delay_ms(&cmd.sleep_after);
    if sleep_after_ms > 0 {
        sleep_control(Duration::from_millis(sleep_after_ms)).await?;
    }

    tracing::info!(
        "CSV DROP: {} x{} pada vector '{}' index '{}'",
        canonical_name,
        deployed,
        cmd.vector,
        cmd.index
    );
    Ok(deployed)
}

/// Execute a parsed CSV attack script (`MAKE`, `DROP`, `WAIT`) then monitor battle until ReturnHome.
pub async fn run_csv_attack(
    bot: &mut Bot,
    csv: &AttackCsv,
    bar: &mut AttackBar,
    target_loot: &LootInfo,
) -> Result<AttackSummary> {
    let started = Instant::now();
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let vs = get_village_size_with_scope(&img, ScanScope::AllSceneries);
    let diamond = vs.diamond.unwrap_or((99, 903, 59, 672));
    let main_side = parse_main_side(&csv.side.forced_side);

    tracing::info!(
        "CSV Attack: scenery={} diamond={:?} main_side={} steps={}",
        vs.scenery,
        diamond,
        main_side.as_str(),
        csv.steps.len()
    );

    let mut vectors: HashMap<char, Vec<(i32, i32)>> = HashMap::new();
    let mut last_selected_slot: Option<usize> = None;
    let mut dropped_hero_taps: Vec<(String, i32, i32)> = Vec::new();
    let mut units_deployed = 0u32;

    for step in &csv.steps {
        check_control().await?;
        match step {
            CsvStep::Make(cmd) => {
                let pts = build_make_vector(
                    cmd,
                    diamond,
                    main_side,
                    bot.attack_roi.tile_px,
                    bot.attack_roi.deploy_bounds,
                );
                tracing::debug!(
                    "CSV MAKE '{}': side={} points={} add_tiles={} versus={}",
                    cmd.vector,
                    cmd.side,
                    pts.len(),
                    cmd.add_tiles,
                    cmd.versus
                );
                vectors.insert(cmd.vector, pts);
            }
            CsvStep::Drop(cmd) => {
                units_deployed += execute_drop(
                    bot,
                    cmd,
                    &vectors,
                    bar,
                    &mut last_selected_slot,
                    &mut dropped_hero_taps,
                )
                .await?;
            }
            CsvStep::Wait(cmd) => {
                if cmd.ms > 0 {
                    tracing::info!("CSV WAIT {}ms", cmd.ms);
                    sleep_control(Duration::from_millis(cmd.ms as u64)).await?;
                }
            }
        }
    }

    let outcome =
        monitor_battle_until_end(bot, bar, target_loot, &dropped_hero_taps, started).await?;

    Ok(AttackSummary {
        searches: 0,
        target_loot: *target_loot,
        remaining_loot: outcome.remaining_loot,
        return_home_gain: outcome.gain_loot,
        bonus_loot: outcome.bonus_loot,
        units_deployed,
        duration_secs: started.elapsed().as_secs(),
        stars: outcome.stars,
        destruction_pct: outcome.destruction_pct,
        won: outcome.won,
        end_reason: outcome.end_reason,
        strategy: "CSV".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_indices_ranges_and_lists() {
        assert_eq!(parse_indices("1-3", 5), vec![0, 1, 2]);
        assert_eq!(parse_indices("2,4", 5), vec![1, 3]);
        assert_eq!(parse_indices("0", 3), vec![0, 1, 2]);
    }

    #[test]
    fn reorder_ext_int_works() {
        let pts = vec![(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)];
        let ext = reorder_versus(pts.clone(), "EXT-INT");
        assert_eq!(ext, vec![(0, 0), (4, 4), (1, 1), (3, 3), (2, 2)]);
        let int = reorder_versus(pts, "INT-EXT");
        assert_eq!(int, vec![(2, 2), (3, 3), (1, 1), (4, 4), (0, 0)]);
    }

    #[test]
    fn side_resolution_clockwise() {
        assert_eq!(resolve_csv_side(Side4::TopLeft, "FRONT-LEFT"), Side4::TopLeft);
        assert_eq!(resolve_csv_side(Side4::TopLeft, "FRONT-RIGHT"), Side4::TopRight);
        assert_eq!(resolve_csv_side(Side4::TopLeft, "BACK-RIGHT"), Side4::BottomRight);
        assert_eq!(resolve_csv_side(Side4::TopLeft, "BACK-LEFT"), Side4::BottomLeft);
    }
}