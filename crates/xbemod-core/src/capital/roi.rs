//! ROI (Region of Interest) & asset paths for Clan Capital (1080x760).

use crate::helpers::image_search::Rect;
use serde::{Deserialize, Serialize};

/// Standardized template asset paths for Clan Capital.
pub mod asset_paths {
    pub const DIR: &str = "assets/templates/capital";

    pub const AIRSHIP: &str = "assets/templates/capital/airship.png";
    pub const CC_MEDAL: &str = "assets/templates/capital/cc_medal.png";
    pub const RETURN_HOME: &str = "assets/templates/capital/return_home.png";
    pub const RETURN_TO_CAPITAL: &str = "assets/templates/capital/return_to_capital.png";
    pub const START_RAID: &str = "assets/templates/capital/start_raid.png";
    pub const RAID_MAP: &str = "assets/templates/capital/raid_map.png";
    pub const PERCENT: &str = "assets/templates/capital/percent.png";
    pub const ATTACK_1: &str = "assets/templates/capital/attack_1.png";
    pub const ATTACK_2: &str = "assets/templates/capital/attack_2.png";
    pub const CLOSE_ATTACKNOW: &str = "assets/templates/capital/close_attacknow.png";
    pub const SUPER_MINER: &str = "assets/templates/capital/super_miner.png";
    pub const ATTACKPAGE_SURRENDER: &str = "assets/templates/capital/attackpage_surrender.png";
    pub const RETURN_MAP_CAPITAL: &str = "assets/templates/capital/return_map_capital.png";
    pub const NEXT_RAID_CAPITAL: &str = "assets/templates/capital/next_raid_capital.png";
    pub const ATTACK_BAR_DIR: &str = "assets/templates/capital/attack_bar";
    pub const AMOUNT_X_FALLBACK: &str = "assets/templates/attack_bar/AmountX.png";
    pub const DISTRICT_MAP_NAMES_DIR: &str = "assets/templates/capital/auto_upgrade/map-name";
}

/// Search ROI & navigation config `(x, y, w, h)` for Clan Capital (1080x760).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapitalRoiConfig {
    /// Search area `(x, y, w, h)` on Normal Village (after converge + bottom pan) for `airship.png`.
    pub airship_search_rect: Rect,
    /// Search area `(x, y, w, h)` on Clan Capital Map for `cc_medal.png`.
    pub cc_medal_rect: Rect,
    /// Search area `(x, y, w, h)` on Clan Capital Map for `return_home.png`.
    pub return_home_search_rect: Rect,
    /// Fallback tap rect `(x, y, w, h)` for Return Home button on Clan Capital Map around `(81, 651)`.
    pub return_home_fallback_rect: Rect,
    /// Search area `(x, y, w, h)` on a Capital District view for `return_to_capital.png`.
    pub return_to_capital_search_rect: Rect,
    /// Search & random-tap rect `(x, y, w, h)` on Clan Capital Map for `start_raid.png` / Raid Map button.
    pub start_raid_rect: Rect,
    /// Minimum template confidence for `airship.png`.
    pub airship_min_confidence: f32,
    /// Minimum template confidence for Capital UI buttons (`return_home.png`, `return_to_capital.png`).
    pub button_min_confidence: f32,
    /// Minimum template confidence for `start_raid.png`.
    pub raid_button_min_confidence: f32,
    /// Search area `(x, y, w, h)` on `CapitalRaidMap` for district `percent.png` markers.
    pub raid_percent_roi: Rect,
    /// Minimum template confidence for `percent.png`.
    pub percent_min_confidence: f32,
    /// OCR crop rect `(dx, dy, w, h)` relative to matched `%` center `(cx, cy)`.
    pub percent_ocr_offset: (i32, i32, u32, u32),
    /// OCR font name for reading district destruction percentage (`0..=100`).
    pub percent_ocr_font: String,
    /// OCR rect `(x, y, w, h)` on `CapitalRaidMap` for remaining attacks (`0..=6`).
    pub remain_attack_ocr_rect: Rect,
    /// OCR font name for reading remaining attacks.
    pub remain_attack_ocr_font: String,
    /// OCR rect `(x, y, w, h)` on `ClanCapital` for Capital Gold (`coc-ms`).
    pub report_gold_rect: Rect,
    /// OCR rect `(x, y, w, h)` on `ClanCapital` for Raid Medals (`coc-ms`).
    pub report_medal_rect: Rect,
    /// OCR rect `(x, y, w, h)` on `ClanCapital` for Capital Trophies (`coc-Builders`).
    pub report_trophy_rect: Rect,
    /// Random-tap rect `(dx, dy, w, h)` relative to matched `percent.png` top-left `(m.x, m.y)`.
    pub district_tap_offset: (i32, i32, u32, u32),
    /// Search & random-tap rect `(x, y, w, h)` for `attack_1.png` on district view.
    pub attack_1_rect: Rect,
    /// Search & random-tap rect `(x, y, w, h)` for `close_attacknow.png` on `AttackNow` window.
    pub close_attacknow_rect: Rect,
    /// Search rect `(x, y, w, h)` for `super_miner.png` inside `AttackNow` window.
    pub super_miner_rect: Rect,
    /// Search & random-tap rect `(x, y, w, h)` for `attack_2.png` inside `AttackNow` window.
    pub attack_2_rect: Rect,
    /// Minimum template confidence for district/attack UI templates.
    pub attack_min_confidence: f32,
    /// ROI `(x, y, w, h)` on `AttackPageCapital` for `attackpage_surrender.png` / End Battle button.
    pub attackpage_surrender_rect: Rect,
    /// ROI & random-tap rect `(x, y, w, h)` on `ReturnMapCapital` for `return_map_capital.png`.
    pub return_map_capital_rect: Rect,
    /// Lead distance (px) ahead of Super Miner cluster movement vector when placing Frost Spell.
    pub frost_lead_px: i32,
    /// Minimum center distance (px) between consecutive Frost Spell casts.
    pub frost_min_spacing_px: i32,
    /// Cooldown (ms) between Frost Spell casts while tracking Super Miners.
    pub frost_cooldown_ms: u64,
    /// Maximum seconds to monitor a single Clan Capital battle.
    pub capital_max_battle_secs: u64,
    /// Swipe delta `(dx, dy)` from village center to pan camera downward (swipe center -> top).
    pub camera_pan_dx: i32,
    pub camera_pan_dy: i32,
    /// Initial wait after tapping Airship (ms) before polling `ScreenStep::ClanCapital`.
    pub airship_initial_wait_ms: u64,
    /// Polling timeout (ms) after initial wait for `ScreenStep::ClanCapital`.
    pub airship_poll_timeout_ms: u64,
    /// ROI `(x, y, w, h)` on `ClanCapital` Map for `capital/auto_upgrade/builder.png`.
    pub builder_btn_rect: Rect,
    /// ROI `(x, y, w, h)` inside the opened Capital Builder Menu for `cc_gold_menu.png`.
    pub builder_menu_gold_rect: Rect,
    /// ROI `(x, y, w, h)` on the Capital district map for `upgrade_button.png`.
    pub upgrade_btn_rect: Rect,
    /// ROI `(x, y, w, h)` inside the Capital Upgrade Window for `cc_gold_upgrade.png` (and random tap rect).
    pub upgrade_window_contribute_rect: Rect,
    /// ROI `(x, y, w, h)` on `ClanCapital` Map for scanning unlocked district name labels (`map-name/*.png`).
    pub district_map_names_rect: Rect,
}

impl Default for CapitalRoiConfig {
    fn default() -> Self {
        Self {
            airship_search_rect: (120, 520, 310, 240),
            cc_medal_rect: (1010, 75, 65, 60),
            return_home_search_rect: (25, 640, 94, 95),
            return_home_fallback_rect: (35, 650, 75, 75),
            return_to_capital_search_rect: (25, 640, 94, 95),
            start_raid_rect: (960, 645, 95, 95),
            airship_min_confidence: 0.78,
            button_min_confidence: 0.78,
            raid_button_min_confidence: 0.78,
            raid_percent_roi: (160, 160, 700, 520),
            percent_min_confidence: 0.78,
            percent_ocr_offset: (-50, -10, 43, 18),
            percent_ocr_font: "coc-capital".to_string(),
            remain_attack_ocr_rect: (985, 603, 20, 24),
            remain_attack_ocr_font: "coc-ms".to_string(),
            report_gold_rect: (910, 26, 105, 20),
            report_medal_rect: (910, 88, 105, 20),
            report_trophy_rect: (90, 109, 58, 22),
            district_tap_offset: (0, 0, 60, 100),
            attack_1_rect: (595, 670, 95, 38),
            close_attacknow_rect: (940, 120, 75, 75),
            super_miner_rect: (85, 265, 820, 80),
            attack_2_rect: (830, 405, 145, 45),
            attack_min_confidence: 0.78,
            attackpage_surrender_rect: (20, 585, 115, 35),
            return_map_capital_rect: (460, 630, 160, 55),
            frost_lead_px: 65,
            frost_min_spacing_px: 120,
            frost_cooldown_ms: 4500,
            capital_max_battle_secs: 185,
            camera_pan_dx: 0,
            camera_pan_dy: -220,
            airship_initial_wait_ms: 2000,
            airship_poll_timeout_ms: 4000,
            builder_btn_rect: (360, 5, 300, 65),
            builder_menu_gold_rect: (530, 125, 230, 345),
            upgrade_btn_rect: (340, 630, 400, 80),
            upgrade_window_contribute_rect: (770, 630, 175, 60),
            district_map_names_rect: (209, 274, 664, 447),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_capital_roi_matches_calibrated_bounds() {
        let cfg = CapitalRoiConfig::default();
        assert_eq!(cfg.airship_search_rect, (120, 520, 310, 240));
        assert_eq!(cfg.cc_medal_rect, (1010, 75, 65, 60));
        assert_eq!(cfg.start_raid_rect, (960, 645, 95, 95));
        assert_eq!(cfg.raid_percent_roi, (160, 160, 700, 520));
        assert_eq!(cfg.remain_attack_ocr_rect, (985, 603, 20, 24));
        assert_eq!(cfg.report_gold_rect, (910, 26, 105, 20));
        assert_eq!(cfg.report_medal_rect, (910, 88, 105, 20));
        assert_eq!(cfg.report_trophy_rect, (90, 109, 58, 22));
        assert_eq!(cfg.attack_1_rect, (595, 670, 95, 38));
        assert_eq!(cfg.super_miner_rect, (85, 265, 820, 80));
        assert_eq!(cfg.attack_2_rect, (830, 405, 145, 45));
        assert!(cfg.camera_pan_dy < 0);
        assert_eq!(cfg.builder_btn_rect, (360, 5, 300, 65));
        assert_eq!(cfg.builder_menu_gold_rect, (530, 125, 230, 345));
        assert_eq!(cfg.upgrade_btn_rect, (340, 630, 400, 80));
        assert_eq!(cfg.upgrade_window_contribute_rect, (770, 630, 175, 60));
        assert_eq!(cfg.district_map_names_rect, (209, 274, 664, 447));
    }
}