//! Attack report formatting, session loot aggregation, and persistent log files.

use crate::attack::models::{AttackSummary, LootInfo};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct AttackReportEntry {
    pub index: u32,
    pub account: Option<u32>,
    pub time_hhmm: String,
    pub timestamp: String,
    pub duration_secs: u64,
    pub searches: u32,
    pub strategy: String,
    pub units_deployed: u32,
    pub target_loot: LootInfo,
    pub gained_loot: LootInfo,
    pub bonus_loot: LootInfo,
    pub stars: u8,
    pub destruction_pct: Option<u8>,
    pub won: Option<bool>,
    pub end_reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct AccountLootTotals {
    pub attacks: u32,
    pub wins: u32,
    pub searches: u32,
    pub gold: u64,
    pub elixir: u64,
    pub dark: u64,
    pub bonus_gold: u64,
    pub bonus_elixir: u64,
    pub bonus_dark: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SessionLootReport {
    pub total_attacks: u32,
    pub total_wins: u32,
    pub total_searches: u32,
    pub total_gold: u64,
    pub total_elixir: u64,
    pub total_dark: u64,
    pub total_bonus_gold: u64,
    pub total_bonus_elixir: u64,
    pub total_bonus_dark: u64,
    pub total_stars: u32,
    pub total_pct_sum: u32,
    pub pct_samples: u32,
    pub per_account: BTreeMap<u32, AccountLootTotals>,
    pub entries: Vec<AttackReportEntry>,
}

impl SessionLootReport {
    pub fn record_attack(&mut self, account: Option<u32>, summary: &AttackSummary) -> AttackReportEntry {
        let gained = summary.gained_loot();
        let is_win = summary.won.unwrap_or(summary.stars >= 1);
        self.total_attacks += 1;
        if is_win {
            self.total_wins += 1;
        }
        self.total_searches = self.total_searches.saturating_add(summary.searches);
        self.total_gold = self.total_gold.saturating_add(gained.gold);
        self.total_elixir = self.total_elixir.saturating_add(gained.elixir);
        self.total_dark = self.total_dark.saturating_add(gained.dark);
        self.total_bonus_gold = self.total_bonus_gold.saturating_add(summary.bonus_loot.gold);
        self.total_bonus_elixir = self.total_bonus_elixir.saturating_add(summary.bonus_loot.elixir);
        self.total_bonus_dark = self.total_bonus_dark.saturating_add(summary.bonus_loot.dark);
        self.total_stars = self.total_stars.saturating_add(summary.stars as u32);
        if let Some(p) = summary.destruction_pct {
            self.total_pct_sum = self.total_pct_sum.saturating_add(p as u32);
            self.pct_samples += 1;
        }

        if let Some(ac) = account {
            let acc = self.per_account.entry(ac).or_default();
            acc.attacks += 1;
            if is_win {
                acc.wins += 1;
            }
            acc.searches = acc.searches.saturating_add(summary.searches);
            acc.gold = acc.gold.saturating_add(gained.gold);
            acc.elixir = acc.elixir.saturating_add(gained.elixir);
            acc.dark = acc.dark.saturating_add(gained.dark);
            acc.bonus_gold = acc.bonus_gold.saturating_add(summary.bonus_loot.gold);
            acc.bonus_elixir = acc.bonus_elixir.saturating_add(summary.bonus_loot.elixir);
            acc.bonus_dark = acc.bonus_dark.saturating_add(summary.bonus_loot.dark);
        }

        let (hhmm, ts) = local_time_strings();
        let mode = if summary.strategy.eq_ignore_ascii_case("CSV") {
            "CSV".to_string()
        } else if summary.strategy.eq_ignore_ascii_case("SmartFarm") || summary.strategy.is_empty() {
            "SF".to_string()
        } else {
            summary.strategy.chars().take(3).collect()
        };

        let entry = AttackReportEntry {
            index: self.total_attacks,
            account,
            time_hhmm: hhmm,
            timestamp: ts,
            duration_secs: summary.duration_secs,
            searches: summary.searches,
            strategy: mode,
            units_deployed: summary.units_deployed,
            target_loot: summary.target_loot,
            gained_loot: gained,
            bonus_loot: summary.bonus_loot,
            stars: summary.stars,
            destruction_pct: summary.destruction_pct,
            won: summary.won,
            end_reason: if summary.end_reason.is_empty() {
                "-".to_string()
            } else {
                summary.end_reason.clone()
            },
        };

        self.entries.push(entry.clone());
        if self.entries.len() > 200 {
            let drop_n = self.entries.len() - 200;
            self.entries.drain(0..drop_n);
        }
        entry
    }

    pub fn avg_loot(&self) -> (u64, u64, u64) {
        if self.total_attacks == 0 {
            return (0, 0, 0);
        }
        let n = self.total_attacks as u64;
        (self.total_gold / n, self.total_elixir / n, self.total_dark / n)
    }

    pub fn avg_stars(&self) -> f32 {
        if self.total_attacks == 0 {
            0.0
        } else {
            self.total_stars as f32 / self.total_attacks as f32
        }
    }

    pub fn avg_pct(&self) -> f32 {
        if self.pct_samples == 0 {
            0.0
        } else {
            self.total_pct_sum as f32 / self.pct_samples as f32
        }
    }

    pub fn hourly_rates(&self, elapsed_secs: u64) -> (u64, u64, u64) {
        let denom = elapsed_secs.max(60) as u128;
        (
            ((self.total_gold as u128 * 3600) / denom) as u64,
            ((self.total_elixir as u128 * 3600) / denom) as u64,
            ((self.total_dark as u128 * 3600) / denom) as u64,
        )
    }
}

#[cfg(windows)]
fn local_time_strings() -> (String, String) {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    (
        format!("{:02}:{:02}", st.hour, st.minute),
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        ),
    )
}

#[cfg(not(windows))]
fn local_time_strings() -> (String, String) {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| {
            let s = d.as_secs() % 86400;
            let hhmm = format!("{:02}:{:02}", s / 3600, (s % 3600) / 60);
            let ts = format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60);
            (hhmm, ts)
        })
        .unwrap_or_else(|_| ("??:??".to_string(), "??:??:??".to_string()))
}

pub fn format_res_k(v: u64) -> String {
    if v == 0 {
        "0K".to_string()
    } else if v < 1000 {
        v.to_string()
    } else {
        format!("{}K", v / 1000)
    }
}

pub fn format_res_short(v: u64) -> String {
    if v >= 1_000_000 {
        format!("{:.2}M", v as f64 / 1_000_000.0)
    } else if v >= 1_000 {
        format!("{:.1}K", v as f64 / 1_000.0)
    } else {
        v.to_string()
    }
}

pub fn format_duration_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{:02}h {:02}m", h, m)
    } else if m > 0 {
        format!("{:02}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}

pub const ATTACK_LOG_BANNER: &str = "=================================== ATTACK LOG ====================================";
pub const ATTACK_LOG_HEADER: &str = " #|AC|TIME |DUR |SRC|MD | GOLD| ELIX|   DE|S|  %|RES |REASON    |B.GLD|B.ELX| B.DE";

pub fn format_entry_row(e: &AttackReportEntry) -> String {
    let ac = e.account.map(|a| format!("{:>2}", a)).unwrap_or_else(|| " -".to_string());
    let pct = e.destruction_pct.map(|p| format!("{:>2}%", p)).unwrap_or_else(|| "  -".to_string());
    let res = match e.won {
        Some(true) => "WIN ",
        Some(false) => "LOSE",
        None => " -  ",
    };
    let bg = if e.bonus_loot.ok { format_res_k(e.bonus_loot.gold) } else { "-".to_string() };
    let be = if e.bonus_loot.ok { format_res_k(e.bonus_loot.elixir) } else { "-".to_string() };
    let bd = if e.bonus_loot.ok { e.bonus_loot.dark.to_string() } else { "-".to_string() };
    format!(
        "{:>2}|{}|{}|{:>3}s|{:>3}|{:<3}|{:>5}|{:>5}|{:>5}|{}|{}|{}|{:<10}|{:>5}|{:>5}|{:>5}",
        e.index,
        ac,
        e.time_hhmm,
        e.duration_secs,
        e.searches,
        e.strategy,
        format_res_k(e.gained_loot.gold),
        format_res_k(e.gained_loot.elixir),
        e.gained_loot.dark,
        e.stars,
        pct,
        res,
        e.end_reason,
        bg,
        be,
        bd
    )
}

pub fn format_session_summary(report: &SessionLootReport, elapsed_secs: u64) -> Vec<String> {
    let losses = report.total_attacks.saturating_sub(report.total_wins);
    let (rg, re, rd) = report.hourly_rates(elapsed_secs);
    let (ag, ae, ad) = report.avg_loot();
    let mut lines = vec![
        format!(
            "--- SESSION LOOT ({} | {} atk: {}W/{}L | {} search) ---",
            format_duration_hms(elapsed_secs),
            report.total_attacks,
            report.total_wins,
            losses,
            report.total_searches
        ),
        format!(
            "Total : Gold +{} ({}/h) | Elix +{} ({}/h) | Dark +{} ({}/h)",
            format_res_short(report.total_gold),
            format_res_short(rg),
            format_res_short(report.total_elixir),
            format_res_short(re),
            format_res_short(report.total_dark),
            format_res_short(rd),
        ),
        format!(
            "Avg   : Gold {} | Elix {} | Dark {} | Stars {:.1} | {:.0}%",
            format_res_k(ag),
            format_res_k(ae),
            ad,
            report.avg_stars(),
            report.avg_pct()
        ),
    ];
    if !report.per_account.is_empty() {
        let parts: Vec<String> = report
            .per_account
            .iter()
            .map(|(ac, st)| {
                format!(
                    "#{} {}atk (+{}G/+{}E/+{}D)",
                    ac,
                    st.attacks,
                    format_res_short(st.gold),
                    format_res_short(st.elixir),
                    format_res_short(st.dark)
                )
            })
            .collect();
        lines.push(format!("Per AC: {}", parts.join(" | ")));
    }
    lines
}

pub fn log_and_persist_attack_report(
    entry: &AttackReportEntry,
    report: &SessionLootReport,
    elapsed_secs: u64,
) {
    let row = format_entry_row(entry);
    tracing::info!("{}", ATTACK_LOG_BANNER);
    tracing::info!("{}", ATTACK_LOG_HEADER);
    tracing::info!("{}", row);
    for line in format_session_summary(report, elapsed_secs) {
        tracing::info!("{}", line);
    }

    let logs_dir = Path::new("Logs");
    if let Err(e) = std::fs::create_dir_all(logs_dir) {
        tracing::warn!("Gagal buat folder Logs: {}", e);
        return;
    }

    let txt_path = logs_dir.join("attack_report.txt");
    let write_txt_header = std::fs::metadata(&txt_path).map(|m| m.len() == 0).unwrap_or(true);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&txt_path) {
        if write_txt_header {
            let _ = writeln!(f, "{}", ATTACK_LOG_BANNER);
            let _ = writeln!(f, "{}", ATTACK_LOG_HEADER);
        }
        let _ = writeln!(f, "{}", row);
    }

    let csv_path = logs_dir.join("attack_log.csv");
    let write_csv_header = std::fs::metadata(&csv_path).map(|m| m.len() == 0).unwrap_or(true);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&csv_path) {
        if write_csv_header {
            let _ = writeln!(
                f,
                "index,timestamp,account,duration_s,searches,mode,deployed,target_g,target_e,target_d,gained_g,gained_e,gained_d,bonus_g,bonus_e,bonus_d,stars,pct,result,end_reason"
            );
        }
        let ac_s = entry.account.map(|a| a.to_string()).unwrap_or_default();
        let pct_s = entry.destruction_pct.map(|p| p.to_string()).unwrap_or_default();
        let res_s = match entry.won {
            Some(true) => "WIN",
            Some(false) => "LOSE",
            None => "",
        };
        let clean_reason = entry.end_reason.replace(',', ";");
        let _ = writeln!(
            f,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            entry.index,
            entry.timestamp,
            ac_s,
            entry.duration_secs,
            entry.searches,
            entry.strategy,
            entry.units_deployed,
            entry.target_loot.gold,
            entry.target_loot.elixir,
            entry.target_loot.dark,
            entry.gained_loot.gold,
            entry.gained_loot.elixir,
            entry.gained_loot.dark,
            entry.bonus_loot.gold,
            entry.bonus_loot.elixir,
            entry.bonus_loot.dark,
            entry.stars,
            pct_s,
            res_s,
            clean_reason
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_attack_accumulates_gained_and_per_account() {
        let mut rep = SessionLootReport::default();
        let s1 = AttackSummary {
            searches: 3,
            target_loot: LootInfo { gold: 1_500_000, elixir: 2_100_000, dark: 12_000, ok: true },
            remaining_loot: LootInfo { gold: 94_000, elixir: 5_000, dark: 533, ok: true },
            return_home_gain: LootInfo::default(),
            bonus_loot: LootInfo::default(),
            units_deployed: 32,
            duration_secs: 54,
            stars: 2,
            destruction_pct: Some(82),
            won: Some(true),
            end_reason: "NoChg20s".to_string(),
            strategy: "SmartFarm".to_string(),
        };
        let e1 = rep.record_attack(Some(7), &s1);
        assert_eq!(e1.gained_loot.gold, 1_406_000);
        assert_eq!(e1.gained_loot.elixir, 2_095_000);
        assert_eq!(e1.gained_loot.dark, 11_467);
        assert_eq!(rep.total_attacks, 1);
        assert_eq!(rep.total_wins, 1);
        assert_eq!(rep.per_account[&7].gold, 1_406_000);
        let row = format_entry_row(&e1);
        assert!(row.contains("1406K"));
        assert!(row.contains("WIN"));
    }
}