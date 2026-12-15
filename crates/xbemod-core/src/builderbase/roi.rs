//! ROI (Region of Interest) configuration for Builder Base (1080x760).

use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::helpers::image_search::{rect_center, Rect, RectBounds};
use serde::{Deserialize, Serialize};

/// Standardized template asset paths for Builder Base.
pub mod asset_paths {
    pub const DIR: &str = "assets/templates/builderbase";

    pub const BOAT_TO_BUILDER: &str = "assets/templates/builderbase/boat_to_builder.png";
    pub const BOAT_TO_BUILDER_2: &str = "assets/templates/builderbase/boat_to_builder_2.png";
    pub const BOAT_TO_BUILDER_3: &str = "assets/templates/builderbase/boat_to_builder_3.png";
    pub const BOAT_TO_BUILDER_TEMPLATES: &[&str] = &[
        BOAT_TO_BUILDER,
        BOAT_TO_BUILDER_2,
        BOAT_TO_BUILDER_3,
    ];

    pub const BOAT_TO_MAIN: &str = "assets/templates/builderbase/boat_to_main.png";
    pub const BOAT_TO_MAIN_2: &str = "assets/templates/builderbase/boat_to_main_2.png";
    pub const BOAT_TO_MAIN_3: &str = "assets/templates/builderbase/boat_to_main_3.png";
    pub const BOAT_TO_MAIN_TEMPLATES: &[&str] = &[
        BOAT_TO_MAIN,
        BOAT_TO_MAIN_2,
        BOAT_TO_MAIN_3,
    ];

    pub const CLOCK_TOWER: &str = "assets/templates/builderbase/clock_tower.png";
    pub const CLOCK_TOWER_BOOST_FREE: &str =
        "assets/templates/builderbase/clock_tower_boost_free.png";
    pub const CLOCK_TOWER_BOOST: &str = "assets/templates/builderbase/clock_tower_boost.png";

    pub const COLLECT_GOLD: &str = "assets/templates/builderbase/collect/bb_gold.png";
    pub const COLLECT_ELIXIR: &str = "assets/templates/builderbase/collect/bb_elixir.png";
    pub const COLLECT_GEMS: &str = "assets/templates/builderbase/collect/bb_gems.png";
    pub const ELIXIR_CART: &str = "assets/templates/builderbase/collect/elixir_cart.png";
    pub const ELIXIR_CART_COLLECT: &str =
        "assets/templates/builderbase/collect/elixir_cart_collect.png";

    pub const UPGRADE_TAB_BUILDINGS: &str =
        "assets/templates/builderbase/upgrade/tab_buildings.png";
    pub const UPGRADE_TAB_LAB: &str = "assets/templates/builderbase/upgrade/tab_lab.png";
    pub const UPGRADE_RES_GOLD: &str = "assets/templates/builderbase/upgrade/res_gold.png";
    pub const UPGRADE_RES_ELIXIR: &str = "assets/templates/builderbase/upgrade/res_elixir.png";
    pub const UPGRADE_BUTTON_GOLD: &str =
        "assets/templates/builderbase/upgrade/upgrade_button_gold.png";
    pub const UPGRADE_BUTTON_ELIX: &str =
        "assets/templates/builderbase/upgrade/upgrade_button_elix.png";
    pub const UPGRADE_BUTTON: &str = "assets/templates/builderbase/upgrade/upgrade_button.png";

    pub const ATTACK_BAR_BB_DIR: &str = "assets/templates/attack_bar_bb";
}

/// Search ROI & HUD coordinates `(x, y, w, h)` for Builder Base (1080x760).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderBaseRoiConfig {
    /// Search area `(x, y, w, h)` on Main Village (left/bottom-left shore) for `boat_to_builder*.png`.
    pub main_boat_search_rect: Rect,
    /// Search area `(x, y, w, h)` on Builder Base (top-right shore) for `boat_to_main*.png`.
    pub builder_boat_search_rect: Rect,
    /// Search area `(x, y, w, h)` on Builder Base for `elixir_cart.png` (gentong near boat).
    pub elixir_cart_search_rect: Rect,
    /// Search area `(x, y, w, h)` inside Elixir Cart modal for `elixir_cart_collect.png`.
    pub elixir_cart_collect_rect: Rect,
    /// Outside click-away rect `(x, y, w, h)` to close Elixir Cart / Clock Tower modal safely.
    pub modal_click_away_rect: Rect,
    /// Search area `(x, y, w, h)` for Clock Tower boost inside Builder Base.
    pub clock_tower_search_rect: Rect,
    /// Bottom bar area `(x, y, w, h)` after tapping Clock Tower for `clock_tower_boost_free.png`.
    pub clock_tower_free_rect: Rect,
    /// Search area `(x, y, w, h)` inside Clock Tower popup for `clock_tower_boost.png`.
    pub clock_tower_boost_rect: Rect,
    /// Search area `(x, y, w, h)` for BB upgrade button (`upgrade_button_gold/elix.png`):
    /// mencakup bangunan biasa (tengah) maupun Hero & Star Lab (pojok kanan window).
    pub upgrade_button_search_rect: Rect,

    /// Minimum template confidence for Boat matching.
    pub boat_min_confidence: f32,
    /// Minimum template confidence for Builder Base collect bubbles & Elixir Cart.
    pub collect_min_confidence: f32,

    /// Builder Gold HUD region `(x, y, w, h)` on Builder Base MainScreen.
    pub bb_gold_hud: Rect,
    /// Builder Elixir HUD region `(x, y, w, h)` on Builder Base MainScreen.
    pub bb_elixir_hud: Rect,
    /// Gems HUD region `(x, y, w, h)` on Builder Base MainScreen (no Dark Elixir row).
    pub bb_gems_hud: Rect,
    /// Master Builder count `"free#total"` region `(x, y, w, h)` on Builder Base MainScreen.
    pub bb_builders_hud: Rect,

    /// Pixel check `(x, y)` for Builder Base Master Builder button.
    pub bb_builder_btn_pixel: (i32, i32),
    /// Orange color RGBA for Master Builder button pixel (`#F9CD0D`).
    pub bb_builder_btn_orange: (u8, u8, u8, u8),
    /// Tap rectangle `(x, y, w, h)` for Builder Base Master Builder button.
    pub bb_builder_btn_rect: Rect,
    /// Bottom tab tap `(x, y)` for Master Builder (Buildings) inside BB BuilderMenu.
    pub bb_tab_buildings: (i32, i32),
    /// Bottom tab tap `(x, y)` for Star Laboratory inside BB BuilderMenu.
    pub bb_tab_lab: (i32, i32),
    /// Y coordinate to check active tab brightness inside BB BuilderMenu.
    pub bb_tab_active_check_y: i32,

    // --- Builder Base Attack (1080x760) ---
    /// Bottom-left Battle button on BB MainScreen.
    pub bb_attack_btn: Rect,
    /// Star Bonus pill region `(x, y, w, h)` above the Battle button on BB MainScreen.
    pub bb_star_bonus_rect: Rect,
    /// Green "Find Now!" button inside StartAttackWindow.
    pub bb_find_now_btn: Rect,
    /// Attack bar scan bounds `(x0, y0, x1, y1)` on BB AttackPage.
    pub bb_bar_region: RectBounds,
    /// Fixed Y coordinate for tapping/activating BB attack bar cards.
    pub bb_slot_tap_y: i32,
    /// Minimum template confidence for BB attack bar unit matching.
    pub bb_bar_min_confidence: f32,
    /// Red "End Battle" button on BB AttackPage.
    pub bb_end_battle_btn: Rect,
    /// Green "Okay" button inside Confirm Surrender popup.
    pub bb_surrender_ok_btn: Rect,
    /// Green "Return Home" button on BB ReturnHome screen.
    pub bb_return_home_btn: Rect,
    /// 3 battle star center points `(x, y)` inside Overall Damage box on BB AttackPage.
    pub bb_stars: [(u32, u32); 3],
    /// Safe deploy bounds `(min_x, max_x, min_y, max_y)` on BB AttackPage.
    pub bb_deploy_bounds: (i32, i32, i32, i32),
    /// Maximum seconds to run a single BB attack before surrendering.
    pub bb_max_battle_secs: u64,
}

impl Default for BuilderBaseRoiConfig {
    fn default() -> Self {
        Self {
            main_boat_search_rect: (60, 475, 270, 190),
            builder_boat_search_rect: (560, 0, 320, 220),
            elixir_cart_search_rect: (550, 10, 260, 190),
            elixir_cart_collect_rect: (750, 600, 130, 50),
            modal_click_away_rect: (320, 20, 350, 10),
            clock_tower_search_rect: (180, 60, 730, 530),
            clock_tower_free_rect: (375, 585, 340, 70),
            clock_tower_boost_rect: (450, 460, 190, 65),
            upgrade_button_search_rect: (530, 535, 420, 95),
            boat_min_confidence: 0.78,
            collect_min_confidence: 0.78,
            bb_gold_hud: (900, 25, 125, 18),
            bb_elixir_hud: (900, 68, 125, 18),
            bb_gems_hud: (950, 113, 80, 15),
            bb_builders_hud: (954, 606, 48, 18),
            bb_builder_btn_pixel: (1046, 646),
            bb_builder_btn_orange: (0xF9, 0xCD, 0x0D, 255),
            bb_builder_btn_rect: (960, 640, 100, 100),
            bb_tab_buildings: (770, 715),
            bb_tab_lab: (965, 715),
            bb_tab_active_check_y: 678,

            bb_attack_btn: (20, 640, 100, 100),
            bb_star_bonus_rect: (15, 608, 105, 30),
            bb_find_now_btn: (720, 450, 190, 60),
            bb_bar_region: (0, 625, 1080, 755),
            bb_slot_tap_y: 690,
            bb_bar_min_confidence: 0.74,
            bb_end_battle_btn: (18, 554, 120, 34),
            bb_surrender_ok_btn: (580, 450, 170, 70),
            bb_return_home_btn: (425, 644, 160, 54),
            bb_stars: [(907, 605), (939, 605), (971, 605)],
            bb_deploy_bounds: (24, 1056, 52, 620),
            bb_max_battle_secs: 120,
        }
    }
}

impl BuilderBaseRoiConfig {
    /// Build an [`AutoUpgradeRoiConfig`] adjusted with Builder Base drawer button & tab positions.
    pub fn as_auto_upgrade_roi(&self, base: &AutoUpgradeRoiConfig) -> AutoUpgradeRoiConfig {
        let mut roi = base.clone();
        roi.builder_btn_pixel = self.bb_builder_btn_pixel;
        roi.builder_btn_orange = self.bb_builder_btn_orange;
        roi.builder_btn = rect_center(self.bb_builder_btn_rect);
        roi.upgrade_btn = self.upgrade_button_search_rect;
        roi.tab_buildings = self.bb_tab_buildings;
        roi.tab_lab = self.bb_tab_lab;
        roi.tab_active_check_y = self.bb_tab_active_check_y;
        roi
    }
}