//! ROI (Region of Interest) configuration for Builder Base (1080x760).

use crate::auto_upgrade::roi::AutoUpgradeRoiConfig;
use crate::helpers::image_search::Rect;
use serde::{Deserialize, Serialize};

/// Standardized template asset paths for Builder Base.
pub mod asset_paths {
    pub const DIR: &str = "assets/templates/builderbase";
    pub const BOAT_TO_BUILDER: &str = "assets/templates/builderbase/boat_to_builder.png";
    pub const BOAT_TO_MAIN: &str = "assets/templates/builderbase/boat_to_main.png";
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
    pub const UPGRADE_BUTTON: &str = "assets/templates/builderbase/upgrade/upgrade_button.png";
}

/// Search ROI `(x0, y0, x1, y1)` & HUD coordinates `(x, y, w, h)` for Builder Base (1080x760).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderBaseRoiConfig {
    /// Search area on Main Village (left/bottom-left shore) for `boat_to_builder.png`.
    pub main_boat_search_rect: (i32, i32, i32, i32),
    /// Search area on Builder Base Lower (right/bottom-right shore) for `boat_to_main.png`.
    pub builder_boat_search_rect: (i32, i32, i32, i32),
    /// Search area on Builder Base Lower for `elixir_cart.png` (gentong near boat).
    pub elixir_cart_search_rect: (i32, i32, i32, i32),
    /// Search area inside Elixir Cart modal for `elixir_cart_collect.png`.
    pub elixir_cart_collect_rect: (i32, i32, i32, i32),
    /// Outside click-away rect to close Elixir Cart / Clock Tower modal safely.
    pub modal_click_away_rect: Rect,
    /// Search area for Clock Tower boost inside Builder Base.
    pub clock_tower_search_rect: (i32, i32, i32, i32),
    /// Search area inside Clock Tower popup for boost button.
    pub clock_tower_boost_rect: (i32, i32, i32, i32),

    /// Minimum template confidence for Boat matching.
    pub boat_min_confidence: f32,
    /// Minimum template confidence for Builder Base collect bubbles & Elixir Cart.
    pub collect_min_confidence: f32,

    /// Builder Gold HUD region on Builder Base MainScreen.
    pub bb_gold_hud: (i32, i32, u32, u32),
    /// Builder Elixir HUD region on Builder Base MainScreen.
    pub bb_elixir_hud: (i32, i32, u32, u32),
    /// Gems HUD region on Builder Base MainScreen (no Dark Elixir row).
    pub bb_gems_hud: (i32, i32, u32, u32),
    /// Master Builder count `"free#total"` region on Builder Base MainScreen.
    pub bb_builders_hud: (i32, i32, u32, u32),

    /// Pixel check for Builder Base Master Builder button.
    pub bb_builder_btn_pixel: (i32, i32),
    /// Tap coordinate for Builder Base Master Builder button.
    pub bb_builder_btn: (i32, i32),
    /// Bottom tab tap for Master Builder (Buildings) inside BB BuilderMenu.
    pub bb_tab_buildings: (i32, i32),
    /// Bottom tab tap for Star Laboratory inside BB BuilderMenu.
    pub bb_tab_lab: (i32, i32),
    /// Y coordinate to check active tab brightness inside BB BuilderMenu.
    pub bb_tab_active_check_y: i32,
}

impl Default for BuilderBaseRoiConfig {
    fn default() -> Self {
        Self {
            main_boat_search_rect: (60, 475, 270, 190),
            builder_boat_search_rect: (580, 0, 260, 160),
            elixir_cart_search_rect: (550, 10, 260, 190),
            elixir_cart_collect_rect: (750, 600, 130, 50),
            modal_click_away_rect: (320, 20, 350, 10),
            clock_tower_search_rect: (180, 60, 730, 530),
            clock_tower_boost_rect: (450, 460, 190, 65),
            boat_min_confidence: 0.78,
            collect_min_confidence: 0.78,
            bb_gold_hud: (900, 25, 125, 18),
            bb_elixir_hud: (900, 68, 125, 18),
            bb_gems_hud: (950, 113, 80, 15),
            bb_builders_hud: (954, 606, 48, 18),
            bb_builder_btn_pixel: (1046, 646),
            bb_builder_btn: (1046, 660),
            bb_tab_buildings: (770, 715),
            bb_tab_lab: (965, 715),
            bb_tab_active_check_y: 678,
        }
    }
}

impl BuilderBaseRoiConfig {
    /// Build an [`AutoUpgradeRoiConfig`] adjusted with Builder Base drawer button & tab positions.
    pub fn as_auto_upgrade_roi(&self, base: &AutoUpgradeRoiConfig) -> AutoUpgradeRoiConfig {
        let mut roi = base.clone();
        roi.builder_btn_pixel = self.bb_builder_btn_pixel;
        roi.builder_btn = self.bb_builder_btn;
        roi.tab_buildings = self.bb_tab_buildings;
        roi.tab_lab = self.bb_tab_lab;
        roi.tab_active_check_y = self.bb_tab_active_check_y;
        roi
    }
}