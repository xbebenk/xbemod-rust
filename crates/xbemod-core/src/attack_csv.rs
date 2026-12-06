//! CSV attack script parser.
//!
//! Parses the xbebenkMod CSV format (see CSV\Attack\xbebenkMod-EdragLoon.csv).
//! Sections: NOTE, TRAIN, REDLN/DRPLN, CCREQ, SIDE, SIDEB, MAKE, DROP, WAIT.

use xbemod_common::{Result, XbeModError};
use std::collections::HashMap;
use std::path::Path;

/// Parsed CSV attack script.
#[derive(Debug, Clone)]
pub struct AttackCsv {
    pub notes: Vec<String>,
    pub train: TrainConfig,
    pub redln_drpln: RedLineConfig,
    pub ccreq: CCRequestConfig,
    pub side: SideConfig,
    pub sideb: SideBuildingConfig,
    pub make: Vec<MakeCommand>,
    pub drop: Vec<DropCommand>,
    pub wait: Vec<WaitCommand>,
}

impl Default for AttackCsv {
    fn default() -> Self {
        Self {
            notes: Vec::new(),
            train: TrainConfig::default(),
            redln_drpln: RedLineConfig::default(),
            ccreq: CCRequestConfig::default(),
            side: SideConfig::default(),
            sideb: SideBuildingConfig::default(),
            make: Vec::new(),
            drop: Vec::new(),
            wait: Vec::new(),
        }
    }
}

/// TRAIN section: troop/spell/hero counts per Town Hall level.
#[derive(Debug, Clone, Default)]
pub struct TrainConfig {
    pub troops: HashMap<String, Vec<TroopCount>>,
    pub spells: HashMap<String, Vec<SpellCount>>,
    pub heroes: HashMap<String, Vec<HeroCount>>,
}

#[derive(Debug, Clone)]
pub struct TroopCount {
    pub th_level: String,
    pub count: u32,
}

#[derive(Debug, Clone)]
pub struct SpellCount {
    pub th_level: String,
    pub count: u32,
}

#[derive(Debug, Clone)]
pub struct HeroCount {
    pub th_level: String,
    pub level: u32,
    /// 1=autoactivate, 2=timed, 3=checkboth
    pub mode: u32,
}

/// REDLN / DRPLN per TH level.
#[derive(Debug, Clone, Default)]
pub struct RedLineConfig {
    pub redln: HashMap<String, u32>,
    pub drpln: HashMap<String, u32>,
}

/// CCREQ: clan castle request per TH range.
#[derive(Debug, Clone, Default)]
pub struct CCRequestConfig {
    pub requests: HashMap<String, String>,
}

/// SIDE: resource thresholds + forced side.
#[derive(Debug, Clone, Default)]
pub struct SideConfig {
    pub extra_gold: u64,
    pub extra_elixir: u64,
    pub extra_dark: u64,
    pub depo_gold: u64,
    pub depo_elixir: u64,
    pub depo_dark: u64,
    pub townhall_offset: i32,
    pub forced_side: String,
}

/// SIDEB: building targeting priorities per TH.
#[derive(Debug, Clone, Default)]
pub struct SideBuildingConfig {
    pub priorities: HashMap<String, Vec<String>>,
}

/// MAKE command: vector drop setup.
#[derive(Debug, Clone)]
pub struct MakeCommand {
    pub vector: char,
    pub side: String,
    pub drop_points: u32,
    pub add_tiles: i32,
    pub versus: String,
    pub random_x: u32,
    pub random_y: u32,
    pub target_building: Option<String>,
}

/// DROP command: deploy troops/spells/heroes.
#[derive(Debug, Clone)]
pub struct DropCommand {
    pub vector: String,
    pub index: String,
    pub qty_per_vector: u32,
    pub troop_name: String,
    pub delay_drop: String,
    pub delay_change: String,
    pub sleep_after: String,
    pub target_building: Option<String>,
}

/// WAIT command: delay.
#[derive(Debug, Clone)]
pub struct WaitCommand {
    pub ms: u32,
}

/// Parse a CSV attack file from a Path.
pub fn parse_attack_csv(path: &Path) -> Result<AttackCsv> {
    let contents = std::fs::read_to_string(path)
        .map_err(|e| XbeModError::Io(e))?;
    parse_attack_csv_str(&contents)
}

/// Parse a CSV attack string.
pub fn parse_attack_csv_str(contents: &str) -> Result<AttackCsv> {
    let mut csv = AttackCsv::default();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let parts: Vec<&str> = line.splitn(2, '|').collect();
        if parts.len() < 2 {
            continue;
        }
        let tag = parts[0].trim();
        let rest = parts[1];

        match tag {
            "NOTE" => {
                csv.notes.push(rest.trim().to_string());
            }
            "TRAIN" => parse_train_line(rest, &mut csv.train)?,
            "CCREQ" => parse_ccreq_line(rest, &mut csv.ccreq)?,
            "SIDE" => parse_side_line(rest, &mut csv.side)?,
            "MAKE" => csv.make.push(parse_make_line(rest)?),
            "DROP" => csv.drop.push(parse_drop_line(rest)?),
            "WAIT" => csv.wait.push(parse_wait_line(rest)?),
            _ => {}
        }
    }

    Ok(csv)
}

fn parse_train_line(rest: &str, train: &mut TrainConfig) -> Result<()> {
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() < 2 {
        return Ok(());
    }
    let troop_name = fields[0].trim().to_string();
    for (i, field) in fields.iter().enumerate().skip(2) {
        let th_level = format!("TH{}", i);
        let count: u32 = field.trim().parse().unwrap_or(0);
        if count > 0 {
            train
                .troops
                .entry(troop_name.clone())
                .or_default()
                .push(TroopCount { th_level, count });
        }
    }
    Ok(())
}

fn parse_ccreq_line(rest: &str, ccreq: &mut CCRequestConfig) -> Result<()> {
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() < 2 {
        return Ok(());
    }
    let th_range = fields[0].trim().to_string();
    let request = fields[1..].join(" - ").trim().to_string();
    if !request.is_empty() {
        ccreq.requests.insert(th_range, request);
    }
    Ok(())
}

fn parse_side_line(rest: &str, side: &mut SideConfig) -> Result<()> {
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() >= 8 {
        side.extra_gold = fields[0].trim().parse().unwrap_or(0);
        side.extra_elixir = fields[1].trim().parse().unwrap_or(0);
        side.extra_dark = fields[2].trim().parse().unwrap_or(0);
        side.depo_gold = fields[3].trim().parse().unwrap_or(0);
        side.depo_elixir = fields[4].trim().parse().unwrap_or(0);
        side.depo_dark = fields[5].trim().parse().unwrap_or(0);
        side.townhall_offset = fields[6].trim().parse().unwrap_or(0);
        side.forced_side = fields[7].trim().to_string();
    }
    Ok(())
}

fn parse_make_line(rest: &str) -> Result<MakeCommand> {
    let fields: Vec<&str> = rest.split('|').collect();
    Ok(MakeCommand {
        vector: fields.get(0).and_then(|s| s.trim().chars().next()).unwrap_or('Q'),
        side: fields.get(1).unwrap_or(&"").trim().to_string(),
        drop_points: fields.get(2).unwrap_or(&"0").trim().parse().unwrap_or(0),
        add_tiles: fields.get(3).unwrap_or(&"0").trim().parse().unwrap_or(0),
        versus: fields.get(4).unwrap_or(&"").trim().to_string(),
        random_x: fields.get(5).unwrap_or(&"0").trim().parse().unwrap_or(0),
        random_y: fields.get(6).unwrap_or(&"0").trim().parse().unwrap_or(0),
        target_building: None,
    })
}

fn parse_drop_line(rest: &str) -> Result<DropCommand> {
    let fields: Vec<&str> = rest.split('|').collect();
    Ok(DropCommand {
        vector: fields.get(0).unwrap_or(&"").trim().to_string(),
        index: fields.get(1).unwrap_or(&"0").trim().to_string(),
        qty_per_vector: fields.get(2).unwrap_or(&"0").trim().parse().unwrap_or(0),
        troop_name: fields.get(3).unwrap_or(&"").trim().to_string(),
        delay_drop: fields.get(4).unwrap_or(&"0").trim().to_string(),
        delay_change: fields.get(5).unwrap_or(&"0").trim().to_string(),
        sleep_after: fields.get(6).unwrap_or(&"0").trim().to_string(),
        target_building: None,
    })
}

fn parse_wait_line(rest: &str) -> Result<WaitCommand> {
    let ms: u32 = rest.trim().parse().unwrap_or(0);
    Ok(WaitCommand { ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_csv() {
        let contents = "NOTE  |Test note\nTRAIN |EDrag|0|0|0|0|0|0|0|7|7|8|\nWAIT |6000\n";
        let csv = parse_attack_csv_str(contents).unwrap();
        assert_eq!(csv.notes.len(), 1);
        assert_eq!(csv.wait.len(), 1);
        assert_eq!(csv.wait[0].ms, 6000);
    }
}
