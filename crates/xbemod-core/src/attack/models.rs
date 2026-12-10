//! Data models for village search, attack bar detection, and battle execution.

use image::Rgba;

/// Resource values read during scouting (enemy loot) or live battle (remaining loot).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LootInfo {
    pub gold: u64,
    pub elixir: u64,
    pub dark: u64,
    /// True when at least Gold or Elixir was parsed (> 0).
    pub ok: bool,
}

impl LootInfo {
    pub fn total(&self) -> u64 {
        self.gold.saturating_add(self.elixir)
    }
}

/// High-level unit category in the bottom attack bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    Troop,
    Spell,
    Hero,
    Siege,
    ClanCastle,
}

impl UnitKind {
    /// Heroes, Siege Machines, and Clan Castle stay in the bar with count 1
    /// and do not show an `xN` multiplier badge.
    pub fn is_special(self) -> bool {
        matches!(self, Self::Hero | Self::Siege | Self::ClanCastle)
    }
}

/// Single detected slot in the battle attack bar.
#[derive(Debug, Clone)]
pub struct AttackSlot {
    pub slot_index: usize,
    pub name: String,
    pub kind: UnitKind,
    pub amount: u32,
    pub tap_x: i32,
    pub tap_y: i32,
    pub ocr_x: i32,
    pub ocr_y: i32,
    /// Header pixel captured on initial scan `(x, y, rgba)` used to detect
    /// when a slot turns gray / empty during `refresh_remaining_bar`.
    pub header_pixel: Option<(u32, u32, Rgba<u8>)>,
}

/// Full scanned attack bar.
#[derive(Debug, Clone, Default)]
pub struct AttackBar {
    pub slots: Vec<AttackSlot>,
}

impl AttackBar {
    pub fn total_troops(&self) -> u32 {
        self.slots
            .iter()
            .filter(|s| s.kind == UnitKind::Troop)
            .map(|s| s.amount)
            .sum()
    }

    pub fn total_remaining(&self) -> u32 {
        self.slots.iter().map(|s| s.amount).sum()
    }

    pub fn has_any_unit(&self) -> bool {
        self.slots.iter().any(|s| s.amount > 0)
    }
}

/// Outcome of the matchmaking / village search loop.
#[derive(Debug, Clone)]
pub enum SearchOutcome {
    Found {
        searches: u32,
        loot: LootInfo,
    },
    AbortedMaxSearches {
        searches: u32,
        last_loot: LootInfo,
    },
    AbortedDisabled,
}

/// Summary returned after an attack finishes and returns home.
#[derive(Debug, Clone, Default)]
pub struct AttackSummary {
    pub searches: u32,
    pub target_loot: LootInfo,
    pub remaining_loot: LootInfo,
    pub return_home_gain: LootInfo,
    pub bonus_loot: LootInfo,
    pub units_deployed: u32,
    pub duration_secs: u64,
    pub stars: u8,
    pub destruction_pct: Option<u8>,
    pub won: Option<bool>,
    pub end_reason: String,
    pub strategy: String,
}

impl AttackSummary {
    pub fn gained_loot(&self) -> LootInfo {
        if self.return_home_gain.ok {
            return self.return_home_gain;
        }
        LootInfo {
            gold: self.target_loot.gold.saturating_sub(self.remaining_loot.gold),
            elixir: self.target_loot.elixir.saturating_sub(self.remaining_loot.elixir),
            dark: self.target_loot.dark.saturating_sub(self.remaining_loot.dark),
            ok: self.target_loot.ok,
        }
    }
}