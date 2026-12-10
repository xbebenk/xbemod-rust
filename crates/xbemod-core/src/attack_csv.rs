//! CSV attack script parser.
//!
//! Parses the xbebenkMod CSV format (see CSV\Attack\xbebenkMod-EdragLoon.csv).
//! Sections: NOTE, TRAIN, REDLN/DRPLN, CCREQ, SIDE, SIDEB, MAKE, DROP, WAIT.

use std::collections::HashMap;
use std::path::Path;
use xbemod_common::{Result, XbeModError};

/// Ordered execution step in a CSV attack script.
#[derive(Debug, Clone)]
pub enum CsvStep {
    Make(MakeCommand),
    Drop(DropCommand),
    Wait(WaitCommand),
}

/// Parsed CSV attack script.
#[derive(Debug, Clone, Default)]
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
    /// Preserves exact line order across MAKE, DROP, and WAIT directives.
    pub steps: Vec<CsvStep>,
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
    let contents = std::fs::read_to_string(path).map_err(XbeModError::Io)?;
    parse_attack_csv_str(&contents)
}

/// Parse a CSV attack string.
pub fn parse_attack_csv_str(contents: &str) -> Result<AttackCsv> {
    let mut csv = AttackCsv::default();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        let parts: Vec<&str> = line.splitn(2, '|').collect();
        if parts.len() < 2 {
            continue;
        }
        let tag = parts[0].trim().to_ascii_uppercase();
        let rest = parts[1];

        match tag.as_str() {
            "NOTE" => {
                csv.notes.push(rest.trim().to_string());
            }
            "TRAIN" => parse_train_line(rest, &mut csv.train)?,
            "REDLN" => parse_redline_line(rest, &mut csv.redln_drpln.redln),
            "DRPLN" => parse_redline_line(rest, &mut csv.redln_drpln.drpln),
            "CCREQ" => parse_ccreq_line(rest, &mut csv.ccreq)?,
            "SIDE" => parse_side_line(rest, &mut csv.side)?,
            "SIDEB" => parse_sideb_line(rest, &mut csv.sideb),
            "MAKE" => {
                let cmd = parse_make_line(rest)?;
                csv.make.push(cmd.clone());
                csv.steps.push(CsvStep::Make(cmd));
            }
            "DROP" => {
                let cmd = parse_drop_line(rest)?;
                csv.drop.push(cmd.clone());
                csv.steps.push(CsvStep::Drop(cmd));
            }
            "WAIT" => {
                let cmd = parse_wait_line(rest)?;
                csv.wait.push(cmd.clone());
                csv.steps.push(CsvStep::Wait(cmd));
            }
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

fn parse_redline_line(rest: &str, out: &mut HashMap<String, u32>) {
    let fields: Vec<&str> = rest.split('|').collect();
    for (i, field) in fields.iter().enumerate() {
        let val: u32 = field.trim().parse().unwrap_or(0);
        if val > 0 {
            out.insert(format!("TH{}", i + 1), val);
        }
    }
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

fn parse_sideb_line(rest: &str, sideb: &mut SideBuildingConfig) {
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() < 2 {
        return;
    }
    let key = fields[0].trim().to_string();
    let list: Vec<String> = fields[1..]
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !key.is_empty() && !list.is_empty() {
        sideb.priorities.insert(key, list);
    }
}

fn opt_field(fields: &[&str], idx: usize) -> Option<String> {
    fields
        .get(idx)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_make_line(rest: &str) -> Result<MakeCommand> {
    let fields: Vec<&str> = rest.split('|').collect();
    Ok(MakeCommand {
        vector: fields
            .first()
            .and_then(|s| s.trim().chars().next())
            .unwrap_or('Q'),
        side: fields.get(1).unwrap_or(&"").trim().to_string(),
        drop_points: fields.get(2).unwrap_or(&"0").trim().parse().unwrap_or(0),
        add_tiles: fields.get(3).unwrap_or(&"0").trim().parse().unwrap_or(0),
        versus: fields.get(4).unwrap_or(&"").trim().to_string(),
        random_x: fields.get(5).unwrap_or(&"0").trim().parse().unwrap_or(0),
        random_y: fields.get(6).unwrap_or(&"0").trim().parse().unwrap_or(0),
        target_building: opt_field(&fields, 7),
    })
}

fn parse_drop_line(rest: &str) -> Result<DropCommand> {
    let fields: Vec<&str> = rest.split('|').collect();
    Ok(DropCommand {
        vector: fields.first().unwrap_or(&"").trim().to_string(),
        index: fields.get(1).unwrap_or(&"0").trim().to_string(),
        qty_per_vector: fields.get(2).unwrap_or(&"0").trim().parse().unwrap_or(0),
        troop_name: fields.get(3).unwrap_or(&"").trim().to_string(),
        delay_drop: fields.get(4).unwrap_or(&"0").trim().to_string(),
        delay_change: fields.get(5).unwrap_or(&"0").trim().to_string(),
        sleep_after: fields.get(6).unwrap_or(&"0").trim().to_string(),
        target_building: opt_field(&fields, 7),
    })
}

fn parse_wait_line(rest: &str) -> Result<WaitCommand> {
    let first = rest.split('|').next().unwrap_or("").trim();
    let ms: u32 = first.parse().unwrap_or(0);
    Ok(WaitCommand { ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_csv_preserves_order() {
        let contents = "\
NOTE  |Test note
TRAIN |EDrag|0|0|0|0|0|0|0|7|7|8|
SIDE  |0|0|0|0|0|0|0|FRONT-LEFT|
MAKE  |A|FRONT-LEFT|5|1|EXT-INT|5|5|EAGLE|
DROP  |A|1-5|1|EDrag|50-70|200|500||
WAIT  |6000|
";
        let csv = parse_attack_csv_str(contents).unwrap();
        assert_eq!(csv.notes.len(), 1);
        assert_eq!(csv.side.forced_side, "FRONT-LEFT");
        assert_eq!(csv.make.len(), 1);
        assert_eq!(csv.make[0].target_building.as_deref(), Some("EAGLE"));
        assert_eq!(csv.drop.len(), 1);
        assert_eq!(csv.wait.len(), 1);
        assert_eq!(csv.wait[0].ms, 6000);
        assert_eq!(csv.steps.len(), 3);
        assert!(matches!(csv.steps[0], CsvStep::Make(_)));
        assert!(matches!(csv.steps[1], CsvStep::Drop(_)));
        assert!(matches!(csv.steps[2], CsvStep::Wait(_)));
    }
}