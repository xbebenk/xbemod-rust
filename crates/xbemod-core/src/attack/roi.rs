//! Centralized 1080x760 coordinates, OCR regions, and drop lines for Attack & Search.
//!
//! All values below are initial 1080x760 placeholders designed to be calibrated
//! against real screenshots using Vision Tester / CLI helpers.

use crate::helpers::image_search::{Rect, RectBounds};
use crate::screen::PixelPoint;
use std::path::PathBuf;

/// Rectangular OCR crop region: `(x, y, width, height)`.
pub type OcrRegion = (i32, i32, u32, u32);

/// A line segment `(x1, y1, x2, y2)` in 1080x760 screen space for troop drops.
#[derive(Debug, Clone, Copy)]
pub struct DropEdge {
    pub label: &'static str,
    pub start: (i32, i32),
    pub end: (i32, i32),
}

/// Centralized coordinates & tuning parameters for Search, Loot OCR, AttackBar, and SmartFarm.
#[derive(Debug, Clone)]
pub struct AttackRoiConfig {
    // --- Navigation buttons (1080x760 placeholders -> calibrate!) ---
    /// "Attack!" button on bottom-left of MainScreen.
    pub main_attack_btn: Rect,
    /// "Find a Match" button inside MultiplayerWindow.
    pub multiplayer_find_match_btn: Rect,
    /// Green "Attack!" button inside ArmyOverviewWindow (normal village).
    pub army_overview_attack_btn: Rect,
    /// Green "OK" button on ConfirmAttackWindow (Break Shield / confirm).
    pub confirm_attack_ok_btn: Rect,
    /// "Next" button on AttackPage while scouting.
    pub next_btn: Rect,
    /// Confirm "Okay" button after tapping End Battle / Surrender.
    pub surrender_ok_btn: Rect,

    // --- Scouting enemy loot OCR (AttackPage before deploying) ---
    /// Enemy Gold region on AttackPage.
    pub enemy_gold: OcrRegion,
    /// Enemy Elixir region on AttackPage.
    pub enemy_elixir: OcrRegion,
    /// Enemy Dark Elixir region on AttackPage.
    pub enemy_dark: OcrRegion,
    /// Optional pixel check to confirm Dark Elixir loot row is visible.
    pub enemy_has_dark: PixelPoint,

    // --- Battle remaining loot OCR (AttackPage after deploying) ---
    /// Remaining Gold region during live attack.
    pub battle_gold: OcrRegion,
    /// Remaining Elixir region during live attack.
    pub battle_elixir: OcrRegion,
    /// Remaining Dark Elixir region during live attack.
    pub battle_dark: OcrRegion,
    /// Optional pixel check to confirm Dark Elixir loot row during live attack.
    pub battle_has_dark: PixelPoint,

    /// Font name loaded in `SymbolOcr` for reading enemy/battle loot.
    pub loot_font: String,
    /// Invert loot crops before OCR (false = bright text on dark background).
    pub loot_invert: bool,

    // --- AttackBar scanning ---
    /// Directory containing unit templates (`King.png`, `Barbarian.png`, `AmountX*.png`, ...).
    pub attack_bar_templates_dir: PathBuf,
    /// Search bounds `(x0, y0, x1, y1)` for unit icons along the bottom attack bar.
    pub bar_region: RectBounds,
    /// Minimum template matching confidence for unit icons.
    pub bar_min_confidence: f32,
    /// Minimum template matching confidence for `AmountX` prefix.
    pub amount_x_min_confidence: f32,
    /// Horizontal deduplication distance (px) when multiple templates hit the same slot.
    pub slot_dedup_x: i32,
    /// Vertical search band `(y0, y1)` for `AmountX` relative to screen.
    pub amount_x_y_bounds: (i32, i32),
    /// Fallback OCR crop `(dx_from_slot_center, y_abs, w, h)` when `AmountX` template is absent.
    pub amount_fallback_crop: (i32, i32, u32, u32),
    /// OCR crop `(dx_from_amount_x, y_abs, w, h)` when `AmountX` is found.
    pub amount_after_x_crop: (i32, i32, u32, u32),
    /// Font name loaded in `SymbolOcr` for reading troop counts (`x24` -> `24`).
    pub bar_font: String,
    /// Header pixel `(dx_from_anchor, y_abs)` for Special units (Hero/Siege/CC) deployed check.
    pub special_header_pixel: (i32, i32),
    /// Header pixel `(dx_from_ocr_x, y_abs)` for Normal units deployed check.
    pub normal_header_pixel: (i32, i32),
    /// Per-channel RGB tolerance for header pixel matching.
    pub header_tolerance: u8,

    // --- Search & Battle behavior ---
    /// Safety cap on Next clicks per search session.
    pub max_searches: u32,
    /// Wait for AttackPage after entering search or clicking Next.
    pub attack_page_timeout_secs: u64,
    /// Extra settle delay (ms) after AttackPage pixel matches so clouds/loot finish rendering.
    pub post_cloud_settle_ms: u64,
    /// Maximum battle duration (secs) before tapping End Battle / waiting ReturnHome.
    pub max_battle_secs: u64,
    /// Delay (secs) after dropping heroes before tapping hero slot again to trigger ability.
    pub hero_ability_delay_secs: u64,
    /// Four outer perimeter drop lines (Top-Left, Top-Right, Bottom-Left, Bottom-Right) fallback.
    pub drop_edges: [DropEdge; 4],
    /// Optional directory with collector/mine/drill templates for SmartFarm side scoring.
    pub smartfarm_templates_dir: PathBuf,
    /// Minimum template confidence for SmartFarm building detection.
    pub smartfarm_min_confidence: f32,
    /// If percentage of inside collectors exceeds this (0..=100), focus 1 best side.
    pub smartfarm_inside_pct: u32,
    /// Maximum sides to attack when attacking from outside (1..=4).
    pub smartfarm_max_sides: usize,
    /// Safe playable tap bounds `(min_x, max_x, min_y, max_y)` on 1080x760 AttackPage.
    pub deploy_bounds: (i32, i32, i32, i32),
    /// Outward offset (px) from diamond edge to deploy line (~15px ≈ 1 tile on 1080x760).
    pub tile_px: i32,
}

impl Default for AttackRoiConfig {
    fn default() -> Self {
        Self {
            main_attack_btn: (20, 640, 100, 100),
            multiplayer_find_match_btn: (50, 500, 240, 65),
            army_overview_attack_btn: (835, 555, 145, 60),
            confirm_attack_ok_btn: (825, 580, 175, 35),
            next_btn: (895, 545, 170, 70),
            surrender_ok_btn: (560, 430, 190, 75),

            // TODO: calibrate loot OCR regions (x, y, w, h) on AttackPage 1080x760
            enemy_gold: (60, 80, 160, 20),
            enemy_elixir: (60, 115, 160, 20),
            enemy_dark: (60, 153, 90, 20),
            enemy_has_dark: PixelPoint::todo(40, 165), //312431

            // TODO: calibrate live battle remaining loot OCR regions (x, y, w, h)
            battle_gold: (850, 26, 175, 15),
            battle_elixir: (850, 69, 175, 15),
            battle_dark: (925, 113, 110, 15),
            battle_has_dark: PixelPoint::todo(1050, 125), //3E303E

            loot_font: "coc-loot".to_string(),
            loot_invert: false,

            // TODO: calibrate AttackBar ROI & drop edges for 1080x760
            attack_bar_templates_dir: PathBuf::from("assets/templates/attack_bar"),
            bar_region: (0, 672, 1080, 745),
            bar_min_confidence: 0.78,
            amount_x_min_confidence: 0.75,
            slot_dedup_x: 32,
            amount_x_y_bounds: (650, 675),
            amount_fallback_crop: (-25, 612, 54, 22),
            amount_after_x_crop: (2, 654, 26, 18),
            bar_font: "coc-troopcount".to_string(),
            special_header_pixel: (0, 656),
            normal_header_pixel: (-15, 656),
            header_tolerance: 30,

            max_searches: 30,
            attack_page_timeout_secs: 25,
            post_cloud_settle_ms: 800,
            max_battle_secs: 185,
            hero_ability_delay_secs: 12,
            drop_edges: [
                DropEdge {
                    label: "TopLeft",
                    start: (500, 55),
                    end: (110, 345),
                },
                DropEdge {
                    label: "TopRight",
                    start: (580, 55),
                    end: (970, 345),
                },
                DropEdge {
                    label: "BottomLeft",
                    start: (110, 385),
                    end: (450, 595),
                },
                DropEdge {
                    label: "BottomRight",
                    start: (970, 385),
                    end: (630, 595),
                },
            ],
            smartfarm_templates_dir: PathBuf::from("assets/templates/smartfarm"),
            smartfarm_min_confidence: 0.78,
            smartfarm_inside_pct: 65,
            smartfarm_max_sides: 4,
            deploy_bounds: (18, 1062, 28, 590),
            tile_px: 15,
        }
    }
}