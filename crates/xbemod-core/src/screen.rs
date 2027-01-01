//! Game screen detection & shared navigation helpers via pixel checks.
//!
//! Clash of Clans loads in stages (Supercell logo -> loading bar -> main
//! screen) and may display popups, drawers, or sub-windows at any time.
//! All coordinates/colors live in [`CoCScreenConfig`] so they can be tweaked
//! or calibrated in one place. Uncalibrated placeholders use
//! [`PixelPoint::todo`] (alpha = 0) and are safely ignored until filled in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use image::Rgba;
use xbemod_common::{Result, XbeModError};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ScreenCapture, Template, TemplateMatcher};
use crate::helpers::click::tap_rect_random;
use crate::helpers::image_search::Rect;

/// A single pixel check: coordinate + expected color.
///
/// Pixels with `color.0[3] == 0` (created via [`PixelPoint::todo`]) are treated
/// as uncalibrated placeholders and skipped during matching.
#[derive(Debug, Clone, Copy)]
pub struct PixelPoint {
    pub x: u32,
    pub y: u32,
    pub color: Rgba<u8>,
}

impl PixelPoint {
    /// Active calibrated RGB pixel check (alpha = 255).
    pub const fn rgb(x: u32, y: u32, r: u8, g: u8, b: u8) -> Self {
        Self {
            x,
            y,
            color: Rgba([r, g, b, 255]),
        }
    }

    /// Uncalibrated placeholder pixel check (alpha = 0, skipped by `all_match`).
    pub const fn todo(x: u32, y: u32) -> Self {
        Self {
            x,
            y,
            color: Rgba([0, 0, 0, 0]),
        }
    }

    /// Returns `true` if this point has been calibrated (`alpha != 0`).
    pub const fn is_calibrated(self) -> bool {
        self.color.0[3] != 0
    }
}

/// Coordinates and colors for all Clash of Clans screens/modals (1080x760).
///
/// Edit these values here if the game UI changes or while calibrating pages.
#[derive(Debug, Clone)]
pub struct CoCScreenConfig {
    /// Supercell logo stage: white on logo, black above it.
    pub logo: [PixelPoint; 2],
    /// Loading-bar stage: purple bar start, white "d" glyph.
    pub loading: [PixelPoint; 2],
    /// Main screen: cyan profile button, silver chat tab.
    pub main: [PixelPoint; 2],
    /// Main screen top-right gold icon (covered when BuilderMenu or modals open).
    pub main_top_right: PixelPoint,
    /// Main screen bottom-right Shop/Settings icon.
    pub main_bottom_right: PixelPoint,
    /// Positive pixel checks for Normal (Main Village) bottom-left Attack button.
    pub main_village_attack: [PixelPoint; 2],
    /// Positive pixel checks for Builder Base bottom-left Attack button.
    pub builder_base_attack: [PixelPoint; 2],
    /// Boat rect on Main Village to sail to Builder Base (`(0,0,0,0)` = uncalibrated).
    pub main_boat_to_builder: Rect,
    /// Boat rect on Builder Base to return to Main Village (`(0,0,0,0)` = uncalibrated).
    pub builder_boat_to_main: Rect,
    /// Main-screen discriminator: optional pixel override for normal village.
    pub main_mode: PixelPoint,
    /// Main-screen discriminator: optional pixel override for builder base.
    pub builder_mode: PixelPoint,
    /// ROI `(x, y, w, h)` in top-right resource bar covering Shield icon (Row 4 & Row 5)
    /// used with `assets/templates/screen/shield*.png` for Normal vs Builder detection.
    pub main_shield_rect: Rect,
    /// Minimum template-matching confidence for `shield*.png` (default 0.80).
    pub main_shield_confidence: f32,

    /// "Welcome Back" window: red title bar, white window bar.
    pub welcome: [PixelPoint; 2],
    /// Rect/coord of the "Okay" button on the Welcome Back window.
    pub welcome_ok: Rect,

    /// Gold Pass popup: pixel checks (3rd slot optional anti-collision).
    pub goldpass: [PixelPoint; 3],
    /// Rect/coord of the button to dismiss the Gold Pass popup.
    pub goldpass_ok: Rect,

    /// Snack Pack popup: two pixel checks.
    pub snackpack: [PixelPoint; 2],
    /// Rect/coord of the button to open/dismiss the Snack Pack popup.
    pub snackpack_ok: Rect,

    /// Snack Pack collect screen: two pixel checks.
    pub snackpack_collect: [PixelPoint; 2],
    /// Rect/coord of the button to collect/dismiss Snack Pack.
    pub snackpack_collect_ok: Rect,

    /// Problem popup (e.g. disconnected): greyed screen at two points (Android 12 Material).
    pub problem: [PixelPoint; 2],
    /// Problem popup alternate grey points for Android 9 Pie (`#424242`).
    pub problem_pie: [PixelPoint; 2],
    /// Rect/coord of the "Okay" button on the problem popup (fallback tap target).
    pub problem_ok: Rect,
    /// Rate / Review popup 'Never' button.
    pub problem_rate_review_never: Rect,
    /// Crop rect `(x, y, w, h)` inside the Problem popup used to classify [`ProblemKind`]
    /// against `assets/templates/problem/*.png`. `(0, 0, 0, 0)` = uncalibrated (`Unknown`).
    pub problem_crop_rect: Rect,

    /// Cooldown in seconds before tapping reconnect on `ProblemKind::AnotherDevice` (default 300s).
    pub problem_another_device_wait_secs: u64,
    /// Minimum template-matching confidence for `assets/templates/problem/*.png` (default 0.85).
    pub problem_match_confidence: f32,

    /// Chest page: open chest bonus.
    pub chestpage: [PixelPoint; 2],
    /// Rect/coord to tap open chest.
    pub chestpage_ok: Rect,

    /// Chest page collect button.
    pub chestpage_collect: [PixelPoint; 2],
    /// Rect/coord to tap collect chest.
    pub chestpage_collect_ok: Rect,

    /// Hoggy Bank reward opening page (tap 5x inside bank area, wait 10s).
    pub hoggy_bank: [PixelPoint; 2],
    /// Rect for tapping Hoggy Bank 5x randomly.
    pub hoggy_bank_ok: Rect,

    /// Hoggy Bank collect page (after tapping Hoggy Bank 5x).
    pub hoggy_bank_collect: [PixelPoint; 2],
    /// Rect for tapping the Hoggy Bank collect button.
    pub hoggy_bank_collect_ok: Rect,

    /// Card Unpack reward opening page (tap 5x inside card area, wait 10s).
    pub card_unpack: [PixelPoint; 2],
    /// Rect for tapping Card Unpack 5x randomly.
    pub card_unpack_ok: Rect,

    /// Card Unpack collect page (after tapping Card Unpack 5x).
    pub card_unpack_collect: [PixelPoint; 2],
    /// Rect for tapping the Card Unpack collect button.
    pub card_unpack_collect_ok: Rect,

    /// Profile button rect `(x, y, w, h)` on main screen to open Profile/Settings modal.
    pub profile_btn: Rect,
    /// Profile/Settings modal checks (red X at 975,118 + left top/bottom borders).
    pub settings_modal: [PixelPoint; 3],
    /// Close button (red X) rect/coord on Profile/Settings modal.
    pub settings_close: Rect,
    /// My Profile tab inside the Profile/Settings modal.
    pub profile_tab: PixelPoint,
    /// Settings tab inside the Profile/Settings modal.
    pub settings_tab: PixelPoint,
    /// Supercell ID "Switch Account" button inside the Settings tab.
    pub switch_account_btn: PixelPoint,

    /// Supercell ID account list drawer (slides out on top of Settings).
    pub supercell_drawer: [PixelPoint; 2],
    /// Rect/coord to close/back out of the Supercell ID drawer.
    pub supercell_drawer_close: Rect,

    /// Tap target on MainScreen to open the left chat drawer (silver chat tab).
    pub chat_tab_open: Rect,
    /// Unread red notification badge on the MainScreen chat tab (2 placeholder pixels).
    pub chat_new_badge: [PixelPoint; 2],

    /// Left chat drawer open over the village.
    pub chat_drawer: [PixelPoint; 2],
    /// Rect to close the chat drawer (arrow/tab on right edge of drawer).
    pub chat_drawer_close: Rect,

    /// CC Request popup window (opened after tapping "Request" in chat).
    pub request_window: [PixelPoint; 2],
    /// Click-away / close rect to dismiss the Request popup window.
    pub request_window_close: Rect,

    /// Clan Castle Donate popup window (opened after tapping "Donate" in chat).
    pub donate_window: [PixelPoint; 2],
    /// Rect/coord to close/click-away the Donate popup window.
    pub donate_window_close: Rect,
    /// Offset rect `(dx, dy, w, h)` relative to `donate_window_anchor.png` top-left `(wx, wy)`
    /// for scanning troop & siege icons inside DonateWindow.
    pub donate_troop_offset_rect: Rect,
    /// Offset rect `(dx, dy, w, h)` relative to `donate_window_anchor.png` top-left `(wx, wy)`
    /// for scanning spell icons inside DonateWindow.
    pub donate_spell_offset_rect: Rect,

    /// Left chat popup/bubble open over the village (no close X, click-away).
    pub left_chat_popup: [PixelPoint; 2],
    /// Outside click-away rect to dismiss the left chat popup.
    pub left_chat_popup_close: Rect,

    /// Left chat gacha/event popup over the village (no close X, click-away).
    pub left_chat_popup_gatcha: [PixelPoint; 2],
    /// Outside click-away rect to dismiss the left chat gacha popup.
    pub left_chat_popup_gatcha_close: Rect,

    /// Wider global/clan chat drawer open over the village.
    pub globalchat_drawer: [PixelPoint; 2],
    /// Rect to close the global chat drawer.
    pub globalchat_drawer_close: Rect,

    /// Shop window open (Normal Village).
    pub shop_window: [PixelPoint; 2],
    /// Shop window open in Builder Base (indigo/purple border `#8D8DE8`).
    pub shop_window_bb: [PixelPoint; 2],
    /// Rect/coord to close the Shop window.
    pub shop_window_close: Rect,

    /// In-battle event 3-card choice popup (33% / 66% mid-battle).
    pub battle_card_choice: [PixelPoint; 2],
    /// 100% Victory event 3-card choice popup (ribbon pushed down below Victory banner).
    pub battle_card_choice_victory: [PixelPoint; 2],
    /// Clickable rects for the 3 horizontal cards: [left, middle, right].
    pub battle_card_rects: [Rect; 3],

    /// Live attack / scouting page (End Battle + gold icon).
    pub attack_page: [PixelPoint; 2],
    /// Rect of End Battle / close button on Attack page.
    pub attack_page_close: Rect,

    /// Builder Base live attack / scouting page (End Battle at y=554..588).
    pub attack_page_bb: [PixelPoint; 2],
    /// Rect of the Builder Base "End Battle" button.
    pub attack_page_bb_close: Rect,

    /// Post-battle / visit screen with "Return Home" button.
    pub return_home: [PixelPoint; 2],
    /// Rect of the "Return Home" button.
    pub return_home_ok: Rect,
    /// Post-battle defeat screen ("Defeat" + "Return Home" button).
    pub return_home_lose: [PixelPoint; 2],
    /// Builder Base post-battle Return Home screen.
    pub return_home_bb: [PixelPoint; 2],
    /// Rect of the Builder Base "Return Home" button.
    pub return_home_bb_ok: Rect,

    /// Multiplayer matchmaking clouds (6 bright cloud points, with or without Return Home button).
    pub clouds: [PixelPoint; 6],
    /// Bottom-left "Return Home" villager button visible when Clouds stall.
    pub clouds_return_home: [PixelPoint; 2],
    /// Rect of the bottom-left "Return Home" button on the Clouds screen.
    pub clouds_return_home_ok: Rect,

    /// Post-defense summary ("While you were away!") screen.
    pub post_defense: [PixelPoint; 2],
    /// Rect of the "Okay" / dismiss button on post-defense screen.
    pub post_defense_ok: Rect,

    /// Raid Weekend Result summary popup.
    pub raid_weekend_result: [PixelPoint; 2],
    /// Rect of the close/dismiss button on Raid Weekend Result popup.
    pub raid_weekend_result_ok: Rect,

    /// Welcome Back Reward popup (`assets/templates/screens/welcomback_reward.png`).
    pub welcomback_reward: [PixelPoint; 2],
    /// Rect of the close button on Welcome Back Reward popup.
    pub welcomback_reward_close: Rect,
    /// Search area for `welcomback_reward_claim.png` Claim buttons.
    pub welcomback_reward_claim_rect: Rect,
    /// Builder Base Layout Editor / Village Edit Mode popup (`X` at top-right).
    pub village_edit_mode_bb: [PixelPoint; 2],
    /// Rect to close the Builder Base Village Edit Mode screen.
    pub village_edit_mode_bb_close: Rect,
    /// Main Village Layout Editor / Village Edit Mode popup (`X` at top-right).
    pub village_edit_mode_main: [PixelPoint; 2],
    /// Rect to close the Main Village Edit Mode screen.
    pub village_edit_mode_main_close: Rect,

    /// Star Bonus reward popup.
    pub star_bonus_page: [PixelPoint; 2],
    /// Rect of the dismiss/okay button on Star Bonus popup.
    pub star_bonus_page_ok: Rect,

    /// Top-right Builder upgrade dropdown menu.
    pub builder_menu: [PixelPoint; 2],
    /// Rect/coord of red X to close the Builder menu.
    pub builder_menu_close: Rect,

    /// Building upgrade detail/confirmation popup (opened from BuilderMenu item).
    pub upgrade_window: [PixelPoint; 2],
    /// Rect to close/cancel the UpgradeWindow popup.
    pub upgrade_window_close: Rect,
    /// Builder Base Buildings/Traps upgrade popup (`X` at `(939, 111)`).
    pub upgrade_window_bb: [PixelPoint; 2],
    /// Rect to close/cancel the BB Buildings UpgradeWindow popup.
    pub upgrade_window_bb_close: Rect,
    /// Builder Base Star Lab upgrade popup (`X` at `(994, 60)`).
    pub upgrade_window_bb_lab: [PixelPoint; 2],
    /// Rect to close/cancel the BB Star Lab UpgradeWindow popup.
    pub upgrade_window_bb_lab_close: Rect,

    /// Events window open.
    pub event_window: [PixelPoint; 2],
    /// Rect/coord to close the Events window.
    pub event_window_close: Rect,

    /// Daily / Season Challenges window open.
    pub dailychallenge_window: [PixelPoint; 2],
    /// Rect/coord to close the Daily Challenge window.
    pub dailychallenge_window_close: Rect,

    /// Boost Super Troop window open.
    pub boost_supertroop_window: [PixelPoint; 2],
    /// Rect/coord to close the Boost Super Troop window.
    pub boost_supertroop_window_close: Rect,

    /// Trader shop window open.
    pub trader_window: [PixelPoint; 2],
    /// Rect/coord to close the Trader window.
    pub trader_window_close: Rect,

    /// Clan Games board window open.
    pub clangames_window: [PixelPoint; 2],
    /// Rect/coord to close the Clan Games window.
    pub clangames_window_close: Rect,

    /// Multiplayer / Attack mode selection window.
    pub multiplayer_window: [PixelPoint; 2],
    /// Outside click-away rect to dismiss Multiplayer window (no close X).
    pub multiplayer_window_close: Rect,

    /// Start Attack / Find Now confirmation popup (Builder Base).
    pub start_attack_window: [PixelPoint; 2],
    /// Rect to close the Start Attack confirmation popup.
    pub start_attack_window_close: Rect,

    /// Normal-village Army Overview popup (after Find a Match).
    pub army_overview_window: [PixelPoint; 2],
    /// Rect to close the Army Overview popup.
    pub army_overview_close: Rect,

    /// OK/Cancel confirmation popup (e.g. Break Shield before search).
    pub ok_cancel_page: [PixelPoint; 2],
    /// Rect to dismiss/cancel the OK/Cancel confirmation popup.
    pub ok_cancel_close: Rect,
    /// Rect to tap Okay on the End Battle / Surrender confirmation popup.
    pub confirm_surrender_close: Rect,

    /// Magic Items window open.
    pub magic_item_window: [PixelPoint; 2],
    /// Rect/coord to close the Magic Items window.
    pub magic_item_window_close: Rect,

    /// "Update Available" popup (optional event/content update, no close X, click-away).
    pub update_available: [PixelPoint; 2],
    /// Outside click-away rect to dismiss the "Update Available" popup.
    pub update_available_close: Rect,

    /// Strict tolerance specifically for `Problem` popup neutral grey checks.
    pub problem_tolerance: u8,
    /// Per-channel RGB tolerance for every pixel check.
    pub tolerance: u8,
    /// Enable optional mini-template verification (`assets/templates/screens/<stage>.png`) inside tight ROIs.
    pub use_screen_templates: bool,
    /// Minimum template-matching confidence for `assets/templates/screens/<stage>.png` (default 0.85).
    pub screen_template_confidence: f32,
}

impl Default for CoCScreenConfig {
    fn default() -> Self {
        Self {
            logo: [
                PixelPoint::rgb(520, 360, 0xFF, 0xFF, 0xFF), // check putih di logo supercell
                PixelPoint::rgb(520, 130, 0x00, 0x00, 0x00), // check hitam di background
            ],
            loading: [
                PixelPoint::rgb(404, 680, 0xAD, 0x2D, 0xBD), // check ungu di awal progressbar
                PixelPoint::rgb(561, 661, 0xFF, 0xFF, 0xFF), // check putih huruf d (loading)
            ],
            main: [
                PixelPoint::rgb(31, 20, 0x1F, 0xDC, 0xFE),  // check cyan di profile button
                PixelPoint::rgb(60, 340, 0xF7, 0xEF, 0xD0), // check silver di chat tab
            ],
            main_top_right: PixelPoint::rgb(1045, 35, 0xFF, 0xE5, 0x50),
            main_bottom_right: PixelPoint::rgb(1055, 741, 0xFC, 0xB0, 0x10),
            main_village_attack: [
                PixelPoint::rgb(25, 741, 0xFC, 0xB2, 0x10), // FCB210 yellow Attack! button
                PixelPoint::rgb(122, 741, 0xFC, 0xB2, 0x10), // FCB210 yellow Attack! button bottom-right
            ],
            builder_base_attack: [
                PixelPoint::rgb(44, 669, 0x88, 0x90, 0xA1), // 8890A1 yellow BB Attack button kiri atas
                PixelPoint::rgb(91, 709, 0x20, 0x1D, 0x20), // 201D20 gagang kapak sebelah kanan bawah
            ],
            main_boat_to_builder: (0, 0, 0, 0),
            builder_boat_to_main: (0, 0, 0, 0),
            main_mode: PixelPoint::todo(1060, 60),
            builder_mode: PixelPoint::todo(1060, 60),
            main_shield_rect: (980, 140, 100, 96),
            main_shield_confidence: 0.80,

            welcome: [
                PixelPoint::rgb(812, 162, 0xC3, 0x37, 0x26), // check red window title
                PixelPoint::rgb(812, 600, 0xE7, 0xE8, 0xE1), // check white window bar
            ],
            welcome_ok: (495, 575, 120, 50),

            goldpass: [
                PixelPoint::rgb(935, 155, 0xF4, 0x15, 0x1D), // check red button
                PixelPoint::rgb(952, 136, 0x5D, 0x55, 0x52), // check grey border
                PixelPoint::todo(0, 0),                      // optional 3rd GoldPass anchor
            ],
            goldpass_ok: (920, 150, 0, 0),

            snackpack: [
                PixelPoint::rgb(865, 415, 0xFC, 0xFB, 0xFC), // knife
                PixelPoint::rgb(528, 248, 0x9F, 0x86, 0x63), // snackpack handle
            ],
            snackpack_ok: (355, 430, 0, 0), // click 5x, delay 500ms, sleep 10s

            snackpack_collect: [
                PixelPoint::rgb(600, 266, 0x78, 0xB9, 0xD9), // info icon on center
                PixelPoint::rgb(520, 610, 0x88, 0xD4, 0x3B), // green button
            ],
            snackpack_collect_ok: (520, 600, 0, 0),

            problem: [
                PixelPoint::rgb(335, 305, 0x1C, 0x1B, 0x1B), // check gray (Android 12)
                PixelPoint::rgb(750, 305, 0x1C, 0x1B, 0x1B), // check gray (Android 12)
            ],
            problem_pie: [
                PixelPoint::rgb(355, 305, 0x42, 0x42, 0x42), // check gray (Android 9 Pie)
                PixelPoint::rgb(750, 305, 0x42, 0x42, 0x42), // check gray (Android 9 Pie)
            ],
            problem_ok: (355, 430, 0, 0),
            problem_rate_review_never: (695, 430, 0, 0),
            problem_crop_rect: (325, 310, 380, 75), // (x, y, w, h) area teks/judul popup Problem

            problem_another_device_wait_secs: 300,
            problem_match_confidence: 0.85,

            chestpage: [
                PixelPoint::rgb(165, 155, 0x79, 0x51, 0x2C), // pilar kiri krem
                PixelPoint::rgb(822, 152, 0x99, 0x66, 0x31), // pilar kanan krem
            ],
            chestpage_ok: (355, 430, 0, 0), // click 5x, delay 500ms, sleep 10s

            chestpage_collect: [
                PixelPoint::rgb(550, 650, 0xDE, 0xA5, 0x79), // lantai krem
                PixelPoint::rgb(550, 622, 0x88, 0xD4, 0x3B), // hijau button collect
            ],
            chestpage_collect_ok: (550, 610, 0, 0),

            hoggy_bank: [
                PixelPoint::rgb(621, 147, 0xB4, 0x39, 0x36),
                PixelPoint::rgb(392, 524, 0x5A, 0x52, 0x52),
            ],
            hoggy_bank_ok: (316, 133, 503, 476),
            hoggy_bank_collect: [
                PixelPoint::rgb(534, 157, 0xFF, 0xFF, 0xF6),
                PixelPoint::rgb(540, 652, 0x75, 0xBB, 0x2E),
            ],
            hoggy_bank_collect_ok: (484, 617, 112, 42),

            card_unpack: [
                PixelPoint::rgb(237, 143, 0x6F, 0x3C, 0x1C),
                PixelPoint::rgb(1036, 618, 0xFF, 0xFF, 0x2E),
            ],
            card_unpack_ok: (316, 133, 503, 476),
            card_unpack_collect: [
                PixelPoint::rgb(500, 586, 0xC3, 0xE4, 0x93),
                PixelPoint::rgb(1044, 624, 0x80, 0x80, 0x17),
            ],
            card_unpack_collect_ok: (492, 588, 139, 36),

            profile_btn: (25, 35, 70, 70),
            settings_modal: [
                PixelPoint::rgb(975, 118, 0xDE, 0x21, 0x25), // red X button on Settings modal
                PixelPoint::rgb(77, 140, 0x5D, 0x55, 0x52),  // left top border settings 5D5552
                PixelPoint::rgb(77, 600, 0x5D, 0x55, 0x52),  // left bottom border settings 5D5552
            ],
            settings_close: (975, 118, 0, 0),
            profile_tab: PixelPoint::rgb(150, 130, 0xE7, 0xE8, 0xE1),
            settings_tab: PixelPoint::rgb(875, 85, 0xE7, 0xE8, 0xE1),
            switch_account_btn: PixelPoint::rgb(725, 178, 0x32, 0x8C, 0xFF),

            supercell_drawer: [
                PixelPoint::rgb(687, 304, 0xFF, 0xFF, 0xFF), // drawer white header/ready pixel
                PixelPoint::rgb(885, 275, 0x2F, 0xF3, 0xC6), // 2nd anchor on Supercell ID drawer
            ],
            supercell_drawer_close: (1045, 35, 0, 0),

            chat_tab_open: (45, 315, 25, 50),
            chat_new_badge: [
                PixelPoint::rgb(96, 356, 0xC9, 0x19, 0x36), // red badge center pixel on chat tab #C91936
                PixelPoint::rgb(96, 338, 0xFF, 0x66, 0x80), // 2nd red badge pixel on chat tab #FF6680
            ],

            chat_drawer: [
                PixelPoint::rgb(460, 375, 0xEB, 0x8A, 0x3B), // chat close button
                PixelPoint::rgb(5, 375, 0x42, 0x3B, 0x39),   // chat left border
            ],
            chat_drawer_close: (440, 310, 50, 80),

            request_window: [
                PixelPoint::rgb(675, 535, 0x6D, 0xBB, 0x20), // green Send button
                PixelPoint::rgb(320, 110, 0xFF, 0xFF, 0xFF), // white header anchor
            ],
            request_window_close: (300, 20, 500, 60),

            donate_window: [
                PixelPoint::rgb(421, 60, 0x21, 0x1E, 0x1D),  // dimmed chat border top
                PixelPoint::rgb(421, 695, 0x21, 0x1E, 0x1D), // dimmed chat border bottom
            ],
            donate_window_close: (125, 125, 125, 300), // click-away on dimmed left chat area
            donate_troop_offset_rect: (-19, 78, 570, 195), // (dx, dy, w, h) relative to donate_window_anchor top-left
            donate_spell_offset_rect: (-19, 323, 570, 85), // (dx, dy, w, h) relative to donate_window_anchor top-left

            left_chat_popup: [
                PixelPoint::rgb(400, 438, 0xFF, 0xFF, 0xFF), // left chat popup white pixel 1
                PixelPoint::rgb(400, 534, 0xFF, 0xFF, 0xFF), // left chat popup white pixel 2
            ],
            left_chat_popup_close: (300, 20, 500, 60), // click-away on right side

            left_chat_popup_gatcha: [
                PixelPoint::rgb(290, 500, 0xFF, 0xFF, 0xFF), // gacha popup white pixel 1
                PixelPoint::rgb(540, 500, 0xFF, 0xFF, 0xFF), // gacha popup white pixel 2
            ],
            left_chat_popup_gatcha_close: (300, 20, 500, 60), // click-away on right side

            globalchat_drawer: [
                PixelPoint::rgb(660, 375, 0xE6, 0x86, 0x3E), // global chat close button
                PixelPoint::rgb(300, 30, 0x41, 0x3B, 0x38),  // global chat top border
            ],
            globalchat_drawer_close: (635, 205, 50, 80),

            shop_window: [
                PixelPoint::rgb(1035, 65, 0xD0, 0x18, 0x1D), // red close button
                PixelPoint::rgb(15, 101, 0xE9, 0xE9, 0xE8),  // left border under menu (Normal)
            ],
            shop_window_bb: [
                PixelPoint::rgb(1035, 65, 0xD0, 0x18, 0x1D), // red close button
                PixelPoint::rgb(15, 101, 0x8D, 0x8D, 0xE8),  // left border under menu (Builder Base)
            ],
            shop_window_close: (1035, 45, 0, 0),

            battle_card_choice: [
                PixelPoint::rgb(310, 120, 0x9F, 0x2C, 0x2C), // red left flag / pita (mid-battle)
                PixelPoint::rgb(645, 122, 0xFF, 0xFF, 0xCC), // yellow "Pick a reward!" char !
            ],
            battle_card_choice_victory: [
                PixelPoint::rgb(645, 205, 0x94, 0x29, 0x29), // red ribbon right of text (100% Victory)
                PixelPoint::rgb(540, 210, 0xEF, 0xEF, 0xBF), // yellow "Pick a reward!" text (100% Victory)
            ],
            battle_card_rects: [
                (175, 245, 200, 300), // left card
                (445, 245, 200, 300), // center card
                (715, 245, 200, 300), // right card
            ],

            attack_page: [
                PixelPoint::rgb(24, 610, 0xD0, 0x0D, 0x0D),  // left end battle button
                PixelPoint::rgb(1065, 31, 0xFF, 0xFF, 0x3E), // yellow gold icon
            ],
            attack_page_close: (20, 580, 120, 40),
            attack_page_bb: [
                PixelPoint::rgb(30, 580, 0xCF, 0x0D, 0x0D), // CF0D0D
                PixelPoint::rgb(130, 580, 0xCF, 0x0D, 0x0D), // CF0D0D
            ],
            attack_page_bb_close: (18, 554, 120, 34),

            return_home: [
                PixelPoint::rgb(590, 675, 0x6D, 0xBB, 0x20), // hijau di button return home
                PixelPoint::rgb(980, 490, 0xFA, 0xF4, 0xEC), // putih di badge bonus
            ],
            return_home_ok: (460, 625, 160, 65),
            return_home_lose: [
                PixelPoint::rgb(590, 675, 0x6D, 0xBB, 0x20), // hijau di button return home
                PixelPoint::rgb(478, 209, 0xFF, 0x61, 0x33), // huruf D merah pada Defeat FF6133
            ],
            return_home_bb: [
                PixelPoint::rgb(470, 645, 0x88, 0xD4, 0x3B), // 8BD43B
                PixelPoint::rgb(786, 470, 0xFF, 0xDB, 0x47), // FFDB47
            ],
            return_home_bb_ok: (465, 610, 145, 60),

            clouds: [
                PixelPoint::rgb(260, 220, 0xFF, 0xFF, 0xFF), // top-left bright cloud
                PixelPoint::rgb(820, 220, 0xFF, 0xFF, 0xFF), // top-right bright cloud
                PixelPoint::rgb(260, 520, 0xFF, 0xFF, 0xFF), // bottom-left bright cloud
                PixelPoint::rgb(820, 520, 0xFF, 0xFF, 0xFF), // bottom-right bright cloud
                PixelPoint::rgb(160, 380, 0xFF, 0xFF, 0xFF), // mid-left bright cloud
                PixelPoint::rgb(920, 380, 0xFF, 0xFF, 0xFF), // mid-right bright cloud
            ],
            clouds_return_home: [
                PixelPoint::rgb(25, 640, 0xD7, 0xCB, 0x9F),  // bottom-left Return Home button left
                PixelPoint::rgb(120, 640, 0xD7, 0xCB, 0x9F), // bottom-left Return Home button right
            ],
            clouds_return_home_ok: (24, 640, 100, 100),

            post_defense: [
                PixelPoint::rgb(25, 640, 0xD3, 0xC6, 0x96),
                PixelPoint::rgb(120, 640, 0xD3, 0xC7, 0x96),
            ],
            post_defense_ok: (24, 640, 100, 100),

            raid_weekend_result: [
                PixelPoint::rgb(345, 142, 0xDB, 0xE8, 0xEF),
                PixelPoint::rgb(990, 690, 0x88, 0xD3, 0x3A),
            ],
            raid_weekend_result_ok: (965, 45, 40, 40),
            welcomback_reward: [
                PixelPoint::rgb(85, 145, 0x91, 0x57, 0x01),
                PixelPoint::rgb(970, 575, 0x69, 0x34, 0x00),
            ],
            welcomback_reward_close: (935, 120, 40, 40),
            welcomback_reward_claim_rect: (100, 280, 830, 300),
            village_edit_mode_bb: [
                PixelPoint::rgb(20, 25, 0x72, 0x71, 0xCE),   // top-left purple header (BB Layout Editor)
                PixelPoint::rgb(1030, 10, 0x74, 0x73, 0xD3), // top-right purple header (BB Layout Editor)
            ],
            village_edit_mode_bb_close: (1010, 25, 40, 40),
            village_edit_mode_main: [
                PixelPoint::rgb(20, 25, 0xE4, 0xE2, 0xD6),   // top-left cream header (Main Layout Editor)
                PixelPoint::rgb(1030, 15, 0xE7, 0xE6, 0xD9), // top-right cream header (Main Layout Editor)
            ],
            village_edit_mode_main_close: (1010, 25, 40, 40),

            star_bonus_page: [
                PixelPoint::rgb(545, 615, 0x8B, 0xD4, 0x3B), // green dismiss button
                PixelPoint::rgb(543, 223, 0xFF, 0xFF, 0xFF), // white popup anchor
            ],
            star_bonus_page_ok: (445, 570, 180, 60),

            builder_menu: [
                PixelPoint::rgb(1054, 42, 0xCF, 0x1B, 0x24), // red X top-right BuilderMenu
                PixelPoint::rgb(663, 330, 0x62, 0x44, 0x31), // left border of BuilderMenu
            ],
            builder_menu_close: (1054, 42, 0, 0),

            upgrade_window: [
                PixelPoint::rgb(1020, 102, 0xE8, 0x21, 0x25), // red on X button
                PixelPoint::rgb(40, 80, 0x63, 0x55, 0x4F),    // left border
            ],
            upgrade_window_close: (990, 65, 45, 45),
            upgrade_window_bb: [
                PixelPoint::rgb(375, 680, 0x63, 0x5A, 0x57), // bottom border (BB Buildings)
                PixelPoint::rgb(939, 111, 0xEB, 0x11, 0x15), // red on X button (BB Buildings)
            ],
            upgrade_window_bb_close: (900, 82, 44, 44),
            upgrade_window_bb_lab: [
                PixelPoint::rgb(140, 75, 0x6E, 0xB2, 0x44),  // green accent (BB Star Lab)
                PixelPoint::rgb(994, 60, 0xEB, 0x11, 0x15),  // red on X button (BB Star Lab)
            ],
            upgrade_window_bb_lab_close: (958, 51, 44, 44),

            event_window: [
                PixelPoint::rgb(980, 74, 0xE9, 0x11, 0x15), // red X
                PixelPoint::rgb(80, 75, 0x42, 0x3E, 0x36),  // left border
            ],
            event_window_close: (980, 55, 0, 0),

            dailychallenge_window: [
                PixelPoint::rgb(1038, 62, 0xCE, 0x18, 0x1F), // red X
                PixelPoint::rgb(35, 45, 0xAD, 0xCB, 0xD6),   // left border
            ],
            dailychallenge_window_close: (1035, 45, 0, 0),

            boost_supertroop_window: [
                PixelPoint::rgb(455, 120, 0xBD, 0x23, 0x24), // left red accent
                PixelPoint::rgb(920, 147, 0xD0, 0x19, 0x1D), // red X button
            ],
            boost_supertroop_window_close: (940, 125, 0, 0),

            trader_window: [
                PixelPoint::rgb(1015, 110, 0xDE, 0x21, 0x25), // red close button
                PixelPoint::rgb(46, 561, 0xF3, 0x36, 0xEB),   // bottom-left accent (valid on Gems & Raid tabs)
            ],
            trader_window_close: (1015, 110, 0, 0),

            clangames_window: [
                PixelPoint::rgb(320, 695, 0x4F, 0x86, 0xC6), // bottom blue border left
                PixelPoint::rgb(1030, 695, 0x4F, 0x86, 0xC6), // bottom blue border right
            ],
            clangames_window_close: (1010, 40, 50, 50),

            multiplayer_window: [
                PixelPoint::rgb(275, 555, 0xF9, 0xAE, 0x2B), // find match button
                PixelPoint::rgb(662, 70, 0x6E, 0x66, 0x5B),  // right border of multiplayer window
            ],
            multiplayer_window_close: (660, 20, 140, 80), // click away outside right border


            start_attack_window: [
                PixelPoint::rgb(940, 192, 0xE0, 0x21, 0x25), // red X (Builder Base)
                PixelPoint::rgb(815, 505, 0x8B, 0xD4, 0x3B), // green find now button
            ],
            start_attack_window_close: (920, 160, 40, 40), //close button

            army_overview_window: [
                PixelPoint::rgb(995, 168, 0xCF, 0x1C, 0x25), // CF1C25 red x
                PixelPoint::rgb(70, 630, 0x52, 0x33, 0x2C), // 52332C left bottom border 
            ],
            army_overview_close: (980, 140, 30, 30), //close button

            ok_cancel_page: [
                PixelPoint::rgb(660, 495, 0x6D, 0xBC, 0x20), // button confirm attack ok 6DBC20
                PixelPoint::rgb(405, 495, 0xDB, 0x4F, 0x22), // button confirm attack cancel DB4F22
            ],
            ok_cancel_close: (340, 450, 170, 70), //button cancel nya
            confirm_surrender_close: (580, 450, 170, 70), //button okay end battle

            magic_item_window: [
                PixelPoint::rgb(1032, 167, 0xF4, 0x24, 0x28), // red X
                PixelPoint::rgb(35, 185, 0x60, 0x52, 0x4A),   // left border
            ],
            magic_item_window_close: (1020, 165, 0, 0),

            update_available: [
                PixelPoint::rgb(535, 495, 0x6D, 0xBC, 0x20), // green button Update
                PixelPoint::rgb(535, 247, 0xFF, 0xFF, 0xFF), // header "Update Available" letter A
            ],
            update_available_close: (524, 60, 120, 140), // click-away outside right border

            problem_tolerance: 15,
            tolerance: 35,
            use_screen_templates: true,
            screen_template_confidence: 0.85,
        }
    }
}

/// Detection context to restrict obstacle checks to stages that can plausibly appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenContext {
    /// Full check: MainScreen + all popups/drawers/battle/loading (startup, recovery, vision_test).
    All,
    /// Attack & battle context: MainScreen, AttackPage, BattleCardChoice, ConfirmSurrenderWindow,
    /// OkCancelPage, ReturnHome, ReturnHomeLose, Problem, Loading, Logo.
    Attack,
    /// Clan chat context: MainScreen, ChatDrawer, GlobalChatDrawer, RequestWindow, DonateWindow,
    /// LeftChatPopup, LeftChatPopupGatcha, Problem, Loading, Logo.
    ClanChat,
    /// Village management context (collect, upgrade, builder base): MainScreen + village/global modals.
    Village,
}

/// Placeholder ROI specification `(x, y, w, h)` for optional `assets/templates/screens/<stage_key>.png`.
#[derive(Debug, Clone, Copy)]
pub struct ScreenTemplateSpec {
    pub stage_key: &'static str,
    pub roi: Rect,
}

/// Placeholder scan ROIs (~60x60) for each screen stage (crop ~30x30 inside ROI).
pub const SCREEN_TEMPLATE_SPECS: &[ScreenTemplateSpec] = &[
    ScreenTemplateSpec { stage_key: "logo", roi: (500, 365, 80, 80) }, //done
    ScreenTemplateSpec { stage_key: "loading", roi: (555, 655, 40, 30) }, //done
    ScreenTemplateSpec { stage_key: "main_normal", roi: (1030, 16, 50, 50) }, //done
    ScreenTemplateSpec { stage_key: "main_builder", roi: (1030, 16, 50, 50) },
    ScreenTemplateSpec { stage_key: "axe_builderbase", roi: (30, 645, 90, 70) }, //done
    ScreenTemplateSpec { stage_key: "welcome", roi: (685, 105, 70, 60) }, //done
    ScreenTemplateSpec { stage_key: "goldpass", roi: (905, 125, 60, 60) },
    ScreenTemplateSpec { stage_key: "snackpack", roi: (880, 385, 100, 80) },
    ScreenTemplateSpec { stage_key: "snackpack_collect", roi: (130, 410, 100, 60) }, 
    ScreenTemplateSpec { stage_key: "problem", roi: (485, 315, 60, 60) },
    ScreenTemplateSpec { stage_key: "chestpage", roi: (690, 520, 100, 80) },
    ScreenTemplateSpec { stage_key: "chestpage_collect", roi: (480, 590, 140, 40) },
    ScreenTemplateSpec { stage_key: "hoggy_bank", roi: (488, 334, 106, 94) },
    ScreenTemplateSpec { stage_key: "hoggy_bank_collect", roi: (484, 617, 112, 42) },
    ScreenTemplateSpec { stage_key: "card_unpack", roi: (439, 423, 233, 164) },
    ScreenTemplateSpec { stage_key: "card_unpack_collect", roi: (492, 588, 139, 36) },
    ScreenTemplateSpec { stage_key: "settings_modal", roi: (825, 80, 100, 60) }, //done
    ScreenTemplateSpec { stage_key: "supercell_drawer", roi: (840, 290, 80, 60) }, //done
    ScreenTemplateSpec { stage_key: "chat_drawer", roi: (430, 325, 60, 60) }, //done
    ScreenTemplateSpec { stage_key: "globalchat_drawer", roi: (620, 420, 80, 70) }, //done
    ScreenTemplateSpec { stage_key: "request_window", roi: (265, 135, 70, 70) },
    ScreenTemplateSpec { stage_key: "donate_window", roi: (420, 20, 130, 280) }, //done
    ScreenTemplateSpec { stage_key: "left_chat_popup", roi: (370, 410, 60, 60) },
    ScreenTemplateSpec { stage_key: "left_chat_popup_gatcha", roi: (260, 470, 60, 60) },
    ScreenTemplateSpec { stage_key: "shop_window", roi: (995, 15, 80, 70) }, //done
    ScreenTemplateSpec { stage_key: "battle_card_choice", roi: (610, 110, 50, 40) }, //done
    ScreenTemplateSpec { stage_key: "battle_card_choice_victory", roi: (610, 190, 40, 40) }, 
    ScreenTemplateSpec { stage_key: "attack_page", roi: (0, 580, 80, 60) }, //done
    ScreenTemplateSpec { stage_key: "attack_page_surrender", roi: (0, 580, 80, 60) },
    ScreenTemplateSpec { stage_key: "attack_page_bb", roi: (85, 550, 45, 35) },
    ScreenTemplateSpec { stage_key: "attack_page_bb_surrender", roi: (85, 550, 45, 35) },
    ScreenTemplateSpec { stage_key: "attack_page_bb_2", roi: (85, 550, 45, 35) },
    ScreenTemplateSpec { stage_key: "return_home", roi: (500, 195, 70, 55) }, //done
    ScreenTemplateSpec { stage_key: "return_home_lose", roi: (500, 190, 80, 60) }, //done
    ScreenTemplateSpec { stage_key: "return_home_bb", roi: (775, 495, 50, 50) }, // done
    ScreenTemplateSpec { stage_key: "clouds", roi: (335, 390, 410, 50) },
    ScreenTemplateSpec { stage_key: "post_defense", roi: (24, 640, 100, 100) },
    ScreenTemplateSpec { stage_key: "raid_weekend_result", roi: (80, 380, 70, 60) },
    ScreenTemplateSpec { stage_key: "welcomback_reward", roi: (600, 120, 60, 50) },
    ScreenTemplateSpec { stage_key: "village_edit_mode_bb", roi: (560, 10, 85, 75) },
    ScreenTemplateSpec { stage_key: "village_edit_mode_main", roi: (300, 675, 100, 70) },
    ScreenTemplateSpec { stage_key: "live_replay", roi: (960, 330, 70, 70) }, //done
    ScreenTemplateSpec { stage_key: "star_bonus_page", roi: (520, 570, 80, 50) },
    ScreenTemplateSpec { stage_key: "builder_menu", roi: (1020, 0, 60, 60) },
    ScreenTemplateSpec { stage_key: "upgrade_window", roi: (980, 60, 60, 60) },
    ScreenTemplateSpec { stage_key: "upgrade_window_bb", roi: (890, 75, 60, 60) },
    ScreenTemplateSpec { stage_key: "upgrade_window_bb_lab", roi: (925, 615, 70, 60) }, //done
    ScreenTemplateSpec { stage_key: "event_window", roi: (490, 25, 90, 60) },
    ScreenTemplateSpec { stage_key: "dailychallenge_window", roi: (15, 20, 50, 50) }, //done
    ScreenTemplateSpec { stage_key: "boost_supertroop_window", roi: (490, 100, 100, 80) },
    ScreenTemplateSpec { stage_key: "trader_window", roi: (445, 60, 60, 60) },
    ScreenTemplateSpec { stage_key: "clangames_window", roi: (95, 295, 75, 75) },
    ScreenTemplateSpec { stage_key: "multiplayer_window", roi: (15, 40, 60, 60) }, //done
    ScreenTemplateSpec { stage_key: "start_attack_window", roi: (720, 450, 190, 60) }, //done
    ScreenTemplateSpec { stage_key: "army_overview_window", roi: (970, 130, 50, 50) }, //done
    ScreenTemplateSpec { stage_key: "ok_cancel_page", roi: (630, 465, 60, 60) },
    ScreenTemplateSpec { stage_key: "confirm_surrender_window", roi: (600, 230, 60, 60) }, //done
    ScreenTemplateSpec { stage_key: "magic_item_window", roi: (245, 145, 50, 50) },
    ScreenTemplateSpec { stage_key: "update_available", roi: (535, 225, 85, 70) },
    ScreenTemplateSpec { stage_key: "forge_window", roi: (500, 125, 90, 60) },
    ScreenTemplateSpec { stage_key: "middle_builder_tunnel", roi: (175, 260, 560, 350) },
];

/// Return the placeholder ROI `(x, y, w, h)` configured for `stage_key`.
pub fn screen_template_roi(stage_key: &str) -> Option<Rect> {
    SCREEN_TEMPLATE_SPECS
        .iter()
        .find(|s| s.stage_key == stage_key)
        .map(|s| s.roi)
}

fn resolve_screens_templates_dir() -> PathBuf {
    let local = Path::new("assets").join("templates").join("screens");
    if xbemod_vision::assets::is_dir(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("templates")
            .join("screens")
    }
}

/// ROI `(175, 260, 560, 350)` to detect the Builder Base stage-switch tunnel (`middle_builder_tunnel.png`).
/// ROI (500, 125, 90, 60) to detect the Forge popup window (orge_window.png).
pub const FORGE_WINDOW_ROI: Rect = (500, 125, 90, 60);

/// ROI (175, 260, 560, 350) to detect the Builder Base stage-switch tunnel (middle_builder_tunnel.png).
pub const MIDDLE_BUILDER_TUNNEL_ROI: Rect = (175, 260, 560, 350);

fn loaded_screen_templates() -> &'static HashMap<String, Template> {
    static SCREEN_TEMPLATES: OnceLock<HashMap<String, Template>> = OnceLock::new();
    SCREEN_TEMPLATES.get_or_init(|| {
        let mut map = HashMap::new();
        let dir = resolve_screens_templates_dir();
        if let Ok(files) = xbemod_vision::assets::list_files(&dir) {
            for path in files {
                if path.extension().and_then(|e| e.to_str()) != Some("png") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                match Template::load(&path) {
                    Ok(t) => {
                        tracing::debug!("Loaded screen template '{}': {}", stem, path.display());
                        map.insert(stem.to_string(), t);
                    }
                    Err(e) => {
                        tracing::warn!("Failed to load screen template {}: {}", path.display(), e);
                    }
                }
            }
        }
        map
    })
}

fn match_template_in_rect(
    img: &Image,
    tmpl: &Template,
    roi: Rect,
    min_conf: f32,
    stage_key: &str,
) -> Option<xbemod_vision::Match> {
    let (iw, ih) = img.dimensions();
    let x0 = roi.0.clamp(0, iw as i32);
    let y0 = roi.1.clamp(0, ih as i32);
    let x1 = (roi.0 + roi.2 as i32).clamp(0, iw as i32);
    let y1 = (roi.1 + roi.3 as i32).clamp(0, ih as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (tw, th) = tmpl.image.dimensions();
    if (x1 - x0) < tw as i32 || (y1 - y0) < th as i32 {
        tracing::warn!(
            "screen template '{}': ROI {}x{} smaller than template {}x{}",
            stage_key,
            x1 - x0,
            y1 - y0,
            tw,
            th
        );
        return None;
    }
    let matcher = TemplateMatcher {
        min_confidence: min_conf,
        ..Default::default()
    };
    matcher.find_best_region(img, tmpl, (x0, y0, x1, y1))
}

pub(crate) fn verify_template_in_rect(
    img: &Image,
    tmpl: &Template,
    roi: Rect,
    min_conf: f32,
    stage_key: &str,
) -> bool {
    let (iw, ih) = img.dimensions();
    let x0 = roi.0.clamp(0, iw as i32);
    let y0 = roi.1.clamp(0, ih as i32);
    let x1 = (roi.0 + roi.2 as i32).clamp(0, iw as i32);
    let y1 = (roi.1 + roi.3 as i32).clamp(0, ih as i32);
    let (tw, th) = tmpl.image.dimensions();
    if x1 > x0 && y1 > y0 && ((x1 - x0) < tw as i32 || (y1 - y0) < th as i32) {
        tracing::warn!(
            "screen template '{}': ROI {}x{} smaller than template {}x{} -> skipping template check",
            stage_key,
            x1 - x0,
            y1 - y0,
            tw,
            th
        );
        return true;
    }
    let best = match_template_in_rect(img, tmpl, roi, min_conf, stage_key);
    let ok = best.as_ref().map(|m| m.confidence >= min_conf).unwrap_or(false);
    if xbemod_common::log_image_enabled() {
        if let Some(ref m) = best {
            tracing::info!(
                "[SCREEN-TMPL][{}] roi={:?} min={:.2} -> match={} ({},{}) conf={:.3}",
                stage_key, roi, min_conf, ok, m.x, m.y, m.confidence
            );
        } else {
            tracing::info!(
                "[SCREEN-TMPL][{}] roi={:?} min={:.2} -> match=false (None)",
                stage_key, roi, min_conf
            );
        }
    }
    ok
}

fn screen_check_template_key(check: ScreenCheck) -> Option<&'static str> {
    match check {
        ScreenCheck::Main(MainKind::Normal) => Some("main_normal"),
        ScreenCheck::Main(MainKind::Builder) => Some("main_builder"),
        ScreenCheck::Main(MainKind::Unknown) | ScreenCheck::Unknown => None,
        ScreenCheck::Obstacle(step) => match step {
            ScreenStep::Logo => Some("logo"),
            ScreenStep::Loading => Some("loading"),
            ScreenStep::UpdateAvailable => Some("update_available"),
            ScreenStep::Welcome => Some("welcome"),
            ScreenStep::GoldPass => Some("goldpass"),
            ScreenStep::SnackPack => Some("snackpack"),
            ScreenStep::SnackPackCollect => Some("snackpack_collect"),
            ScreenStep::Problem => Some("problem"),
            ScreenStep::ChestPage => Some("chestpage"),
            ScreenStep::ChestPageCollect => Some("chestpage_collect"),
        ScreenStep::HoggyBank => Some("hoggy_bank"),
        ScreenStep::HoggyBankCollect => Some("hoggy_bank_collect"),
        ScreenStep::CardUnpack => Some("card_unpack"),
        ScreenStep::CardUnpackCollect => Some("card_unpack_collect"),
            ScreenStep::SettingsModal => Some("settings_modal"),
            ScreenStep::SupercellIdDrawer => Some("supercell_drawer"),
            ScreenStep::MagicItemWindow => Some("magic_item_window"),
            ScreenStep::UpgradeWindow => Some("upgrade_window"),
            ScreenStep::BuilderMenu => Some("builder_menu"),
            ScreenStep::ConfirmSurrenderWindow => Some("confirm_surrender_window"),
            ScreenStep::OkCancelPage => Some("ok_cancel_page"),
            ScreenStep::ArmyOverviewWindow => Some("army_overview_window"),
            ScreenStep::StartAttackWindow => Some("start_attack_window"),
            ScreenStep::MultiplayerWindow => Some("multiplayer_window"),
            ScreenStep::ForgeWindow => Some("forge_window"),
            ScreenStep::EventWindow => Some("event_window"),
            ScreenStep::DailyChallengeWindow => Some("dailychallenge_window"),
            ScreenStep::BoostSupertroopWindow => Some("boost_supertroop_window"),
            ScreenStep::TraderWindow => Some("trader_window"),
            ScreenStep::ClanGamesWindow => Some("clangames_window"),
            ScreenStep::ShopWindow => Some("shop_window"),
            ScreenStep::LeftChatPopup => Some("left_chat_popup"),
            ScreenStep::LeftChatPopupGatcha => Some("left_chat_popup_gatcha"),
            ScreenStep::RequestWindow => Some("request_window"),
            ScreenStep::DonateWindow => Some("donate_window"),
            ScreenStep::GlobalChatDrawer => Some("globalchat_drawer"),
            ScreenStep::ChatDrawer => Some("chat_drawer"),
            ScreenStep::BattleCardChoice => Some("battle_card_choice"),
            ScreenStep::AttackPage => Some("attack_page"),
            ScreenStep::AttackPageBb => Some("attack_page_bb"),
            ScreenStep::ReturnHome => Some("return_home"),
            ScreenStep::ReturnHomeLose => Some("return_home_lose"),
            ScreenStep::ReturnHomeBb => Some("return_home_bb"),
            ScreenStep::Clouds => Some("clouds"),
            ScreenStep::PostDefense => Some("post_defense"),
            ScreenStep::RaidWeekendResult => Some("raid_weekend_result"),
            ScreenStep::WelcombackReward => Some("welcomback_reward"),
            ScreenStep::VillageEditModeBb => Some("village_edit_mode_bb"),
            ScreenStep::VillageEditModeMain => Some("village_edit_mode_main"),
            ScreenStep::LiveReplay => Some("live_replay"),
            ScreenStep::StarBonusPage => Some("star_bonus_page"),
            ScreenStep::MiddleBuilderTunnel => Some("middle_builder_tunnel"),
            ScreenStep::ClanCapital
            | ScreenStep::CapitalRaidMap
            | ScreenStep::AttackPageCapital
            | ScreenStep::NextRaidCapital
            | ScreenStep::ReturnMapCapital
            | ScreenStep::MainScreen
            | ScreenStep::Unknown => None,
        },
    }
}

fn obstacle_pixel_points(step: ScreenStep, cfg: &CoCScreenConfig) -> &[PixelPoint] {
    match step {
        ScreenStep::Logo => &cfg.logo,
        ScreenStep::Loading => &cfg.loading,
        ScreenStep::UpdateAvailable => &cfg.update_available,
        ScreenStep::Welcome => &cfg.welcome,
        ScreenStep::GoldPass => &cfg.goldpass,
        ScreenStep::SnackPack => &cfg.snackpack,
        ScreenStep::SnackPackCollect => &cfg.snackpack_collect,
        ScreenStep::Problem => &cfg.problem,
        ScreenStep::ChestPage => &cfg.chestpage,
        ScreenStep::ChestPageCollect => &cfg.chestpage_collect,
        ScreenStep::HoggyBank => &cfg.hoggy_bank,
        ScreenStep::HoggyBankCollect => &cfg.hoggy_bank_collect,
        ScreenStep::CardUnpack => &cfg.card_unpack,
        ScreenStep::CardUnpackCollect => &cfg.card_unpack_collect,
        ScreenStep::SettingsModal => &cfg.settings_modal,
        ScreenStep::SupercellIdDrawer => &cfg.supercell_drawer,
        ScreenStep::MagicItemWindow => &cfg.magic_item_window,
        ScreenStep::UpgradeWindow => &cfg.upgrade_window,
        ScreenStep::BuilderMenu => &cfg.builder_menu,
        ScreenStep::ConfirmSurrenderWindow | ScreenStep::OkCancelPage => {
            &cfg.ok_cancel_page
        }
        ScreenStep::ArmyOverviewWindow => &cfg.army_overview_window,
        ScreenStep::StartAttackWindow => &cfg.start_attack_window,
        ScreenStep::MultiplayerWindow => &cfg.multiplayer_window,
        ScreenStep::EventWindow => &cfg.event_window,
        ScreenStep::DailyChallengeWindow => &cfg.dailychallenge_window,
        ScreenStep::BoostSupertroopWindow => &cfg.boost_supertroop_window,
        ScreenStep::TraderWindow => &cfg.trader_window,
        ScreenStep::ClanGamesWindow => &cfg.clangames_window,
        ScreenStep::ShopWindow => &cfg.shop_window,
        ScreenStep::LeftChatPopup => &cfg.left_chat_popup,
        ScreenStep::LeftChatPopupGatcha => &cfg.left_chat_popup_gatcha,
        ScreenStep::RequestWindow => &cfg.request_window,
        ScreenStep::DonateWindow => &cfg.donate_window,
        ScreenStep::GlobalChatDrawer => &cfg.globalchat_drawer,
        ScreenStep::ChatDrawer => &cfg.chat_drawer,
        ScreenStep::BattleCardChoice => &cfg.battle_card_choice,
        ScreenStep::AttackPage => &cfg.attack_page,
        ScreenStep::AttackPageBb => &cfg.attack_page_bb,
        ScreenStep::ReturnHome => &cfg.return_home,
        ScreenStep::ReturnHomeLose => &cfg.return_home_lose,
        ScreenStep::ReturnHomeBb => &cfg.return_home_bb,
        ScreenStep::Clouds => &cfg.clouds,
        ScreenStep::PostDefense => &cfg.post_defense,
        ScreenStep::RaidWeekendResult => &cfg.raid_weekend_result,
        ScreenStep::WelcombackReward => &cfg.welcomback_reward,
        ScreenStep::VillageEditModeBb => &cfg.village_edit_mode_bb,
        ScreenStep::VillageEditModeMain => &cfg.village_edit_mode_main,
        ScreenStep::StarBonusPage => &cfg.star_bonus_page,
        ScreenStep::ForgeWindow
        | ScreenStep::LiveReplay
        | ScreenStep::MiddleBuilderTunnel
        | ScreenStep::ClanCapital
        | ScreenStep::CapitalRaidMap
        | ScreenStep::AttackPageCapital
        | ScreenStep::NextRaidCapital
        | ScreenStep::ReturnMapCapital
        | ScreenStep::MainScreen
        | ScreenStep::Unknown => &[],
    }
}

#[inline]
fn verify_optional_stage_template(img: &Image, cfg: &CoCScreenConfig, stage_key: &str) -> bool {
    if !cfg.use_screen_templates {
        return true;
    }
    let templates = loaded_screen_templates();
    let Some(tmpl) = templates.get(stage_key) else {
        return true;
    };
    let Some(roi) = screen_template_roi(stage_key) else {
        return true;
    };
    if verify_template_in_rect(img, tmpl, roi, cfg.screen_template_confidence, stage_key) {
        return true;
    }
    if stage_key == "attack_page" {
        if let Some(surrender_tmpl) = templates.get("attack_page_surrender") {
            let surrender_roi = screen_template_roi("attack_page_surrender").unwrap_or(roi);
            return verify_template_in_rect(
                img,
                surrender_tmpl,
                surrender_roi,
                cfg.screen_template_confidence,
                "attack_page_surrender",
            );
        }
    }
    if stage_key == "attack_page_bb" {         for alt_key in ["attack_page_bb_surrender", "attack_page_bb_2"] {             if let Some(alt_tmpl) = templates.get(alt_key) {                 let alt_roi = screen_template_roi(alt_key).unwrap_or(roi);                 if verify_template_in_rect(                     img,                     alt_tmpl,                     alt_roi,                     cfg.screen_template_confidence,                     alt_key,                 ) {                     return true;                 }             }         }     }
    false
}

#[inline]
fn stage_match(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    pixels: &[PixelPoint],
    stage_key: &str,
) -> bool {
    all_match(analyzer, img, pixels, cfg.tolerance)
        && verify_optional_stage_template(img, cfg, stage_key)
}

#[inline]
fn verify_required_stage_template(img: &Image, cfg: &CoCScreenConfig, stage_key: &str) -> bool {
    if !cfg.use_screen_templates {
        return false;
    }
    let templates = loaded_screen_templates();
    let Some(tmpl) = templates.get(stage_key) else {
        return false;
    };
    let Some(roi) = screen_template_roi(stage_key) else {
        return false;
    };
    verify_template_in_rect(img, tmpl, roi, cfg.screen_template_confidence, stage_key)
}

/// High-level screen/page state detected from a single frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenStep {
    /// Supercell logo.
    Logo,
    /// Loading bar.
    Loading,
    /// "Update Available" optional update popup (dismiss via click-away).
    UpdateAvailable,
    /// "Welcome Back" popup over the main screen.
    Welcome,
    /// Gold Pass popup.
    GoldPass,
    /// Snack Pack popup.
    SnackPack,
    /// Snack Pack collect screen.
    SnackPackCollect,
    /// Problem popup (disconnected / another login / etc.).
    Problem,
    /// Chest page (tap to open chest).
    ChestPage,
    /// Chest page collect button.
    ChestPageCollect,
    HoggyBank,
    HoggyBankCollect,
    CardUnpack,
    CardUnpackCollect,
    /// Supercell ID account list drawer (over SettingsModal).
    SupercellIdDrawer,
    /// Profile/Settings modal left open (can be dismissed via close X).
    SettingsModal,
    /// Magic Items modal.
    MagicItemWindow,
    /// Building upgrade detail/confirmation popup (over BuilderMenu or village).
    UpgradeWindow,
    /// Top-right Builder upgrade dropdown menu.
    BuilderMenu,
    /// End Battle / Surrender confirmation popup over darkened AttackPage.
    ConfirmSurrenderWindow,
    /// OK/Cancel confirmation popup (e.g. Break Shield before search).
    OkCancelPage,
    /// Normal-village Army Overview popup (after Find a Match).
    ArmyOverviewWindow,
    /// Start Attack / Find Now confirmation popup (Builder Base).
    StartAttackWindow,
    /// Multiplayer / Attack mode selection window.
    MultiplayerWindow,

    /// Forge (Clan Capital Gold) popup window (image-only).
    ForgeWindow,
    /// Events window.
    EventWindow,
    /// Daily / Season Challenges window.
    DailyChallengeWindow,
    /// Boost Super Troop window.
    BoostSupertroopWindow,
    /// Trader shop window.
    TraderWindow,
    /// Clan Games board window.
    ClanGamesWindow,
    /// Shop window open.
    ShopWindow,
    /// Left chat popup open (dismiss via click-away).
    LeftChatPopup,
    /// Left chat gacha/event popup open (dismiss via click-away).
    LeftChatPopupGatcha,
    /// CC Request popup window open over chat.
    RequestWindow,
    /// Clan Castle Donate popup window open over chat.
    DonateWindow,
    /// Wider global/clan chat drawer open.
    GlobalChatDrawer,
    /// Left chat tab drawer open.
    ChatDrawer,
    /// In-battle event 3-card choice popup (33% / 66% / 100%).
    BattleCardChoice,
    /// Live attack / scouting page (End Battle).
    AttackPage,
    /// Builder Base live attack / scouting page (End Battle at y=554..588).
    AttackPageBb,
    /// Post-battle / visit screen with Return Home button (Victory / bonus badge).
    ReturnHome,
    /// Post-battle defeat screen with Return Home button (no bonus badge).
    ReturnHomeLose,
    /// Builder Base post-battle Return Home screen (green button at 425,644).
    ReturnHomeBb,
    /// Multiplayer matchmaking clouds ("Searching for opponents..." + Return Home button).
    Clouds,
    /// Post-defense summary ("While you were away!").
    PostDefense,
    /// Raid Weekend Result summary popup.
    RaidWeekendResult,
    /// Welcome Back Reward popup.
    WelcombackReward,
    VillageEditModeBb,
    VillageEditModeMain,
    /// Live Replay screen when switching into an account currently under attack.
    LiveReplay,
    /// Star Bonus reward popup.
    StarBonusPage,
    /// Builder Base middle cave/tunnel switch button (middle_builder_tunnel.png).
    MiddleBuilderTunnel,
    /// Clan Capital Map screen.
    ClanCapital,
    /// Clan Capital Raid Map screen.
    CapitalRaidMap,
    /// Clan Capital live attack / scouting page.
    AttackPageCapital,
    /// Clan Capital post-battle Next Raid / district cleared overlay.
    NextRaidCapital,
    /// Clan Capital post-battle Return to Map overlay.
    ReturnMapCapital,
    /// Main screen (ready).
    MainScreen,
    /// No known stage matched.
    Unknown,
}

/// Which main screen is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainKind {
    /// Normal (home) village.
    Normal,
    /// Builder base (night).
    Builder,
    /// Could not be determined.
    Unknown,
}

/// Top-level two-stage screen recognition result:
/// 1) `check_main_screen` -> `Main(Normal | Builder)`
/// 2) `check_obstacles`   -> `Obstacle(ScreenStep)` when not on a main screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenCheck {
    Main(MainKind),
    Obstacle(ScreenStep),
    Unknown,
}

/// Specific kind of Clash of Clans `Problem` popup classified from `problem_crop_rect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// Mandatory / Play Store update popup — NEVER tap Update; halt bot.
    Update,
    /// "Another device is connecting/connected" — wait cooldown (default 5m), then reconnect.
    AnotherDevice,
    /// "Anyone there?" prompt — tap `problem_ok` to reload.
    AnyoneThere,
    /// "Connection lost" — tap `problem_ok` to reload.
    ConnectionLost,
    /// "Out of sync" — tap `problem_ok` to reload.
    OutOfSync,
    /// Generic reloadable popup (`reload*.png` / `try_again*.png` / `dismiss*.png`).
    Dismissible,
    /// Rate / Review prompt (`review*.png` / `rate_review*.png`) — tap Never (695, 430).
    RateReview,
    /// Unrecognized popup — save debug crop and tap `problem_ok` (not Update/AnotherDevice).
    Unknown,
}

/// Result of classifying a `ScreenStep::Problem` frame via cropped template matching.
#[derive(Debug, Clone)]
pub struct ProblemClassification {
    pub kind: ProblemKind,
    pub matched_template: Option<String>,
    pub confidence: f32,
    pub best_candidate: Option<(String, f32)>,
}

/// Action taken by [`handle_problem_popup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProblemAction {
    Tapped,
    Idle,
    WaitedCooldown(Duration),
}

pub const SCREEN_TEMPLATES_DIR: &str = "assets/templates/screens";
pub const PROBLEM_TEMPLATES_DIR: &str = "assets/templates/problem";
pub const PROBLEM_CROPS_DIR: &str = "Logs/problem_crops";

/// Map a template filename stem in `assets/templates/problem/` to [`ProblemKind`].
pub fn problem_kind_from_template_name(stem: &str) -> Option<ProblemKind> {
    let s = stem.to_ascii_lowercase();
    if s.starts_with("update") {
        Some(ProblemKind::Update)
    } else if s.starts_with("another_device") {
        Some(ProblemKind::AnotherDevice)
    } else if s.starts_with("anyone_there") || s.starts_with("anyone_here") {
        Some(ProblemKind::AnyoneThere)
    } else if s.starts_with("connection_lost") {
        Some(ProblemKind::ConnectionLost)
    } else if s.starts_with("out_of_sync") || s.starts_with("outofsync") {
        Some(ProblemKind::OutOfSync)
    } else if s.starts_with("review") || s.starts_with("rate_review") {
        Some(ProblemKind::RateReview)
    } else if s.starts_with("reload") || s.starts_with("try_again") || s.starts_with("dismiss") {
        Some(ProblemKind::Dismissible)
    } else {
        None
    }
}

/// Crop `rect = (x, y, w, h)` from `img` (clamped to bounds). Returns `None` if empty/uncalibrated.
pub fn crop_problem_image(img: &Image, rect: Rect) -> Option<Image> {
    let (rx, ry, rw, rh) = rect;
    if rw == 0 || rh == 0 {
        return None;
    }
    let (iw, ih) = img.dimensions();
    let x0 = rx.max(0) as u32;
    let y0 = ry.max(0) as u32;
    if x0 >= iw || y0 >= ih {
        return None;
    }
    let w0 = rw.min(iw - x0);
    let h0 = rh.min(ih - y0);
    if w0 == 0 || h0 == 0 {
        return None;
    }
    Some(image::imageops::crop_imm(img, x0, y0, w0, h0).to_image())
}

/// Classify a `Problem` popup by cropping `cfg.problem_crop_rect` and matching against
/// `assets/templates/problem/*.png`.
pub fn classify_problem_kind(img: &Image, cfg: &CoCScreenConfig) -> ProblemClassification {
    classify_problem_kind_in_dir(img, cfg, Path::new(PROBLEM_TEMPLATES_DIR))
}

/// Classify a `Problem` popup using templates inside `templates_dir`.
pub fn classify_problem_kind_in_dir(
    img: &Image,
    cfg: &CoCScreenConfig,
    templates_dir: &Path,
) -> ProblemClassification {
    let Some(crop) = crop_problem_image(img, cfg.problem_crop_rect) else {
        return ProblemClassification {
            kind: ProblemKind::Unknown,
            matched_template: None,
            confidence: 0.0,
            best_candidate: None,
        };
    };

    let Ok(entries) = xbemod_vision::assets::list_files(templates_dir) else {
        return ProblemClassification {
            kind: ProblemKind::Unknown,
            matched_template: None,
            confidence: 0.0,
            best_candidate: None,
        };
    };

    let mut files: Vec<std::path::PathBuf> = entries
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("png"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();

    let matcher = TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.0,
        ..Default::default()
    };

    let mut best: Option<(ProblemKind, String, f32)> = None;
    for path in files {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(kind) = problem_kind_from_template_name(stem) else {
            continue;
        };
        let Ok(tmpl) = Template::load(&path) else {
            continue;
        };
        let tmpl = tmpl.with_scales(vec![1.0]);
        let (tw, th) = tmpl.image.dimensions();
        if tw > crop.width() || th > crop.height() {
            tracing::debug!(
                "problem template {} ({}x{}) larger than crop ({}x{}), skipped",
                path.display(),
                tw,
                th,
                crop.width(),
                crop.height()
            );
            continue;
        }
        if let Some(m) = matcher.find_best(&crop, &tmpl) {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(stem)
                .to_string();
            if best.as_ref().map_or(true, |b| m.confidence > b.2) {
                best = Some((kind, name, m.confidence));
            }
        }
    }

    match best {
        Some((kind, name, conf)) if conf >= cfg.problem_match_confidence => ProblemClassification {
            kind,
            matched_template: Some(name.clone()),
            confidence: conf,
            best_candidate: Some((name, conf)),
        },
        Some((_, name, conf)) => ProblemClassification {
            kind: ProblemKind::Unknown,
            matched_template: None,
            confidence: conf,
            best_candidate: Some((name, conf)),
        },
        None => ProblemClassification {
            kind: ProblemKind::Unknown,
            matched_template: None,
            confidence: 0.0,
            best_candidate: None,
        },
    }
}

/// Save raw frame, cropped `problem_crop_rect`, and overlay to `Logs/problem_crops/`.
pub fn save_problem_debug_crops(img: &Image, cfg: &CoCScreenConfig, tag: &str) {
    let dbg_dir = xbemod_common::logs_path("problem_crops");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let _ = img.save(dbg_dir.join(format!("problem_{}_raw.png", tag)));

    if let Some(crop) = crop_problem_image(img, cfg.problem_crop_rect) {
        let _ = crop.save(dbg_dir.join(format!("problem_{}_crop.png", tag)));
    }

    let mut overlay = img.clone();
    let (cx, cy, cw, ch) = cfg.problem_crop_rect;
    if cw > 0 && ch > 0 {
        crate::helpers::pixels::draw_rect(&mut overlay, cx, cy, cw, ch, (0, 220, 255, 255), 2);
    }
    let (rx, ry, rw, rh) = cfg.problem_ok;
    if rw > 0 && rh > 0 {
        crate::helpers::pixels::draw_rect(&mut overlay, rx, ry, rw, rh, (0, 255, 0, 255), 2);
    } else if rx > 0 || ry > 0 {
        crate::helpers::pixels::draw_rect(
            &mut overlay,
            (rx - 10).max(0),
            (ry - 10).max(0),
            20,
            20,
            (0, 255, 0, 255),
            2,
        );
    }
    let _ = overlay.save(dbg_dir.join(format!("problem_{}_overlay.png", tag)));
}

async fn handle_problem_popup(
    emulator: &dyn EmulatorControl,
    img: &Image,
    cfg: &CoCScreenConfig,
    save_unknown_debug: bool,
) -> Result<ProblemAction> {
    let cls = classify_problem_kind(img, cfg);
    match cls.kind {
        ProblemKind::Update => {
            tracing::error!(
                "Problem popup: Update required (tmpl={:?}, conf={:.2}); stopping bot to avoid clicking Update to Play Store!",
                cls.matched_template,
                cls.confidence
            );
            save_problem_debug_crops(img, cfg, "update");
            Err(XbeModError::UpdateRequired)
        }
        ProblemKind::AnotherDevice => {
            let wait_secs = cfg.problem_another_device_wait_secs;
            tracing::warn!(
                "Problem popup: AnotherDevice (tmpl={:?}, conf={:.2}); waiting {}s before clicking reconnect...",
                cls.matched_template,
                cls.confidence,
                wait_secs
            );
            let started = tokio::time::Instant::now();
            if wait_secs > 0 {
                crate::control::sleep_control(Duration::from_secs(wait_secs)).await?;
            }
            let elapsed = tokio::time::Instant::now().saturating_duration_since(started);
            let _ = tap_if_calibrated(emulator, "Problem popup (AnotherDevice reconnect)", cfg.problem_ok).await?;
            Ok(ProblemAction::WaitedCooldown(elapsed))
        }
        ProblemKind::AnyoneThere
        | ProblemKind::ConnectionLost
        | ProblemKind::OutOfSync
        | ProblemKind::Dismissible => {
            tracing::warn!(
                "Problem popup: {:?} (tmpl={:?}, conf={:.2}); tap problem_ok...",
                cls.kind,
                cls.matched_template,
                cls.confidence
            );
            if tap_if_calibrated(emulator, "Problem popup (reconnect)", cfg.problem_ok).await? {
                Ok(ProblemAction::Tapped)
            } else {
                Ok(ProblemAction::Idle)
            }
        }
        ProblemKind::RateReview => {
            tracing::warn!(
                "Problem popup: RateReview (tmpl={:?}, conf={:.2}); tap Never...",
                cls.matched_template,
                cls.confidence
            );
            if tap_if_calibrated(
                emulator,
                "Problem popup (RateReview Never)",
                cfg.problem_rate_review_never,
            )
            .await?
            {
                Ok(ProblemAction::Tapped)
            } else {
                Ok(ProblemAction::Idle)
            }
        }
        ProblemKind::Unknown => {
            tracing::warn!(
                "Problem popup: Unknown (crop_rect={:?}, best={:?}); tap problem_ok...",
                cfg.problem_crop_rect,
                cls.best_candidate
            );
            if save_unknown_debug {
                save_problem_debug_crops(img, cfg, "unknown");
            }
            if tap_if_calibrated(emulator, "Problem popup (unknown -> problem_ok)", cfg.problem_ok).await? {
                Ok(ProblemAction::Tapped)
            } else {
                Ok(ProblemAction::Idle)
            }
        }
    }
}

/// Match all calibrated `PixelPoint`s (`alpha != 0`).
/// Returns `false` if no calibrated points exist in `points`.
fn all_match(analyzer: &ColorAnalyzer, img: &Image, points: &[PixelPoint], tolerance: u8) -> bool {
    let mut checked = 0usize;
    for p in points {
        if !p.is_calibrated() {
            continue;
        }
        checked += 1;
        if !analyzer.color_at(img, p.x, p.y, p.color, tolerance) {
            return false;
        }
    }
    checked > 0
}

fn hex(c: Rgba<u8>) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn pixel_matches_raw(actual: Rgba<u8>, target: Rgba<u8>, tol: u8) -> bool {
    let dr = actual[0] as i32 - target[0] as i32;
    let dg = actual[1] as i32 - target[1] as i32;
    let db = actual[2] as i32 - target[2] as i32;
    (dr * dr + dg * dg + db * db) as f32 <= (tol as f32).powi(2)
}

/// Log every calibrated pixel check for a stage: coordinate, expected vs actual, match.
fn log_stage(analyzer: &ColorAnalyzer, img: &Image, name: &str, points: &[PixelPoint], tol: u8) {
    let pixel_dbg = xbemod_common::debug_flags().is_pixel();
    for p in points {
        if !p.is_calibrated() {
            continue;
        }
        match analyzer.pixel_color(img, p.x, p.y) {
            Some(actual) => {
                let m = pixel_matches_raw(actual, p.color, tol);
                if pixel_dbg {
                    tracing::info!(
                        "[PIXEL][{:<21}] ({:>4},{:>4}) exp={} act={} tol={} match={}",
                        name, p.x, p.y, hex(p.color), hex(actual), tol, m
                    );
                } else {
                    tracing::debug!(
                        "pixel[{:<21}] ({:>4},{:>4}) expected {} actual {} match={}",
                        name, p.x, p.y, hex(p.color), hex(actual), m
                    );
                }
            }
            None => {
                tracing::warn!(
                    "[PIXEL][{:<21}] ({:>4},{:>4}) out of bounds (expected {})",
                    name, p.x, p.y, hex(p.color)
                );
            }
        }
    }
}

/// Log all calibrated stage pixel checks for one captured frame.
pub fn log_all_pixels(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) {
    log_stage(analyzer, img, "logo", &cfg.logo, cfg.tolerance);
    log_stage(analyzer, img, "loading", &cfg.loading, cfg.tolerance);
    log_stage(analyzer, img, "problem", &cfg.problem, cfg.problem_tolerance);
    log_stage(analyzer, img, "problem_pie", &cfg.problem_pie, cfg.problem_tolerance);
    log_stage(analyzer, img, "clouds", &cfg.clouds, cfg.tolerance);
    log_stage(analyzer, img, "post_defense", &cfg.post_defense, cfg.tolerance);
    log_stage(analyzer, img, "raid_weekend_result", &cfg.raid_weekend_result, cfg.tolerance);
    log_stage(analyzer, img, "welcomback_reward", &cfg.welcomback_reward, cfg.tolerance);
    log_stage(analyzer, img, "village_edit_mode_bb", &cfg.village_edit_mode_bb, cfg.tolerance);
    log_stage(analyzer, img, "village_edit_mode_main", &cfg.village_edit_mode_main, cfg.tolerance);
    log_stage(analyzer, img, "star_bonus_page", &cfg.star_bonus_page, cfg.tolerance);
    log_stage(analyzer, img, "return_home", &cfg.return_home, cfg.tolerance);
    log_stage(analyzer, img, "return_home_lose", &cfg.return_home_lose, cfg.tolerance);
    log_stage(analyzer, img, "update_available", &cfg.update_available, cfg.tolerance);
    log_stage(analyzer, img, "welcome", &cfg.welcome, cfg.tolerance);
    log_stage(analyzer, img, "goldpass", &cfg.goldpass, cfg.tolerance);
    log_stage(analyzer, img, "snackpack", &cfg.snackpack, cfg.tolerance);
    log_stage(analyzer, img, "snackpack_collect", &cfg.snackpack_collect, cfg.tolerance);
    log_stage(analyzer, img, "chestpage", &cfg.chestpage, cfg.tolerance);
    log_stage(analyzer, img, "chestpage_collect", &cfg.chestpage_collect, cfg.tolerance);
    log_stage(analyzer, img, "hoggy_bank", &cfg.hoggy_bank, cfg.tolerance);
    log_stage(analyzer, img, "hoggy_bank_collect", &cfg.hoggy_bank_collect, cfg.tolerance);
    log_stage(analyzer, img, "card_unpack", &cfg.card_unpack, cfg.tolerance);
    log_stage(analyzer, img, "card_unpack_collect", &cfg.card_unpack_collect, cfg.tolerance);
    log_stage(analyzer, img, "supercell_drawer", &cfg.supercell_drawer, cfg.tolerance);
    log_stage(analyzer, img, "settings", &cfg.settings_modal, cfg.tolerance);
    log_stage(analyzer, img, "magic_item_window", &cfg.magic_item_window, cfg.tolerance);
    log_stage(analyzer, img, "upgrade_window", &cfg.upgrade_window, cfg.tolerance);
    log_stage(analyzer, img, "upgrade_window_bb", &cfg.upgrade_window_bb, cfg.tolerance);
    log_stage(analyzer, img, "upgrade_window_bb_lab", &cfg.upgrade_window_bb_lab, cfg.tolerance);
    log_stage(analyzer, img, "builder_menu", &cfg.builder_menu, cfg.tolerance);
    log_stage(analyzer, img, "ok_cancel_page", &cfg.ok_cancel_page, cfg.tolerance);
    log_stage(analyzer, img, "army_overview_window", &cfg.army_overview_window, cfg.tolerance);
    log_stage(analyzer, img, "start_attack_window", &cfg.start_attack_window, cfg.tolerance);
    log_stage(analyzer, img, "multiplayer_window", &cfg.multiplayer_window, cfg.tolerance);

    log_stage(analyzer, img, "event_window", &cfg.event_window, cfg.tolerance);
    log_stage(analyzer, img, "dailychallenge_window", &cfg.dailychallenge_window, cfg.tolerance);
    log_stage(analyzer, img, "boost_supertroop_window", &cfg.boost_supertroop_window, cfg.tolerance);
    log_stage(analyzer, img, "trader_window", &cfg.trader_window, cfg.tolerance);
    log_stage(analyzer, img, "clangames_window", &cfg.clangames_window, cfg.tolerance);
    log_stage(analyzer, img, "shop_window", &cfg.shop_window, cfg.tolerance);
    log_stage(analyzer, img, "shop_window_bb", &cfg.shop_window_bb, cfg.tolerance);
    log_stage(analyzer, img, "left_chat_popup", &cfg.left_chat_popup, cfg.tolerance);
    log_stage(analyzer, img, "left_chat_popup_gatcha", &cfg.left_chat_popup_gatcha, cfg.tolerance);
    log_stage(analyzer, img, "request_window", &cfg.request_window, cfg.tolerance);
    log_stage(analyzer, img, "donate_window", &cfg.donate_window, cfg.tolerance);
    log_stage(analyzer, img, "chat_new_badge", &cfg.chat_new_badge, cfg.tolerance);
    log_stage(analyzer, img, "globalchat_drawer", &cfg.globalchat_drawer, cfg.tolerance);
    log_stage(analyzer, img, "chat_drawer", &cfg.chat_drawer, cfg.tolerance);
    log_stage(analyzer, img, "battle_card_choice", &cfg.battle_card_choice, cfg.tolerance);
    log_stage(analyzer, img, "battle_card_victory", &cfg.battle_card_choice_victory, cfg.tolerance);
    log_stage(analyzer, img, "attack_page", &cfg.attack_page, cfg.tolerance);
    log_stage(analyzer, img, "attack_page_bb", &cfg.attack_page_bb, cfg.tolerance);
    log_stage(analyzer, img, "return_home_bb", &cfg.return_home_bb, cfg.tolerance);
    log_stage(analyzer, img, "main", &cfg.main, cfg.tolerance);
    log_stage(analyzer, img, "main_corners", &[cfg.main_top_right, cfg.main_bottom_right], cfg.tolerance);
    log_stage(analyzer, img, "main_village_atk", &cfg.main_village_attack, cfg.tolerance);
    log_stage(analyzer, img, "builder_base_atk", &cfg.builder_base_attack, cfg.tolerance);
    log_stage(analyzer, img, "mode", &[cfg.main_mode, cfg.builder_mode], cfg.tolerance);
}

/// Determine which main screen is showing (normal village vs builder base).
pub fn detect_main_kind(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> MainKind {
    detect_main_kind_in_dir(analyzer, img, cfg, Path::new(SCREEN_TEMPLATES_DIR))
}

/// Determine which main screen is showing using `shield*.png` templates in `templates_dir`
/// (falling back to calibrated `main_mode` / `builder_mode` pixel overrides when set).
pub fn detect_main_kind_in_dir(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    templates_dir: &Path,
) -> MainKind {
    // 1. Check shield templates (shield.png / shield_none.png) in top-right main_shield_rect
    // Shield only exists in Normal Village, never in Builder Base.
    let (_, _, rw, rh) = cfg.main_shield_rect;
    if rw > 0 && rh > 0 {
        if let Ok(entries) = xbemod_vision::assets::list_files(templates_dir) {
            let mut files: Vec<std::path::PathBuf> = entries
                .into_iter()
                .filter(|p| {
                    let is_png = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("png"))
                        .unwrap_or(false);
                    let is_shield = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase().starts_with("shield"))
                        .unwrap_or(false);
                    is_png && is_shield
                })
                .collect();
            files.sort();

            if !files.is_empty() {
                if let Some(crop) = crop_problem_image(img, cfg.main_shield_rect) {
                    let cw = crop.width() as usize;
                    let ch = crop.height() as usize;
                    let crop_raw = crop.as_raw();
                    for path in files {
                        let Ok(tmpl) = Template::load(&path) else {
                            continue;
                        };
                        let (tw, th) = tmpl.image.dimensions();
                        let nw = tw as usize;
                        let nh = th as usize;
                        if nw == 0 || nh == 0 || nw > cw || nh > ch {
                            continue;
                        };
                        let n_raw = tmpl.image.as_raw();
                        let area_c = (nw * nh * 3) as f64;
                        let mut sum_n = 0u64;
                        for px in n_raw.chunks_exact(4) {
                            sum_n += px[0] as u64 + px[1] as u64 + px[2] as u64;
                        }
                        let n_mean = (sum_n as f64 / area_c) as f32;
                        let mut n_vec = Vec::with_capacity(nw * nh * 3);
                        let mut n_norm_sq = 0.0f64;
                        for px in n_raw.chunks_exact(4) {
                            let r = px[0] as f32 - n_mean;
                            let g = px[1] as f32 - n_mean;
                            let b = px[2] as f32 - n_mean;
                            n_vec.push(r);
                            n_vec.push(g);
                            n_vec.push(b);
                            n_norm_sq += (r as f64) * (r as f64)
                                + (g as f64) * (g as f64)
                                + (b as f64) * (b as f64);
                        }
                        let n_norm = n_norm_sq.sqrt();
                        if n_norm < 1e-6 {
                            continue;
                        }
                        for y in 0..=(ch - nh) {
                            for x in 0..=(cw - nw) {
                                let mut sum_x = 0.0f64;
                                let mut sum_x2 = 0.0f64;
                                let mut sum_xy = 0.0f64;
                                let mut ni = 0usize;
                                for dy in 0..nh {
                                    let row_idx = ((y + dy) * cw + x) * 4;
                                    for dx in 0..nw {
                                        let pi = row_idx + dx * 4;
                                        let r = crop_raw[pi] as f64;
                                        let g = crop_raw[pi + 1] as f64;
                                        let b = crop_raw[pi + 2] as f64;
                                        sum_x += r + g + b;
                                        sum_x2 += r * r + g * g + b * b;
                                        sum_xy += r * (n_vec[ni] as f64)
                                            + g * (n_vec[ni + 1] as f64)
                                            + b * (n_vec[ni + 2] as f64);
                                        ni += 3;
                                    }
                                }
                                let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
                                if x_var < 1e-6 {
                                    continue;
                                }
                                let conf = ((sum_xy / (x_var.sqrt() * n_norm)).clamp(-1.0, 1.0)) as f32;
                                if conf >= cfg.main_shield_confidence {
                                    return MainKind::Normal;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Check axe_builderbase template on the battle button (30, 645, 90, 70)
    let tmpls = loaded_screen_templates();
    if let Some(axe_tmpl) = tmpls.get("axe_builderbase") {
        if verify_template_in_rect(img, axe_tmpl, (30, 645, 90, 70), cfg.screen_template_confidence, "axe_builderbase") {
            return MainKind::Builder;
        }
    }

    // 3. Fallback pixel overrides
    if all_match(analyzer, img, &cfg.builder_base_attack, cfg.tolerance) {
        return MainKind::Builder;
    }
    if cfg.builder_mode.is_calibrated()
        && analyzer.color_at(img, cfg.builder_mode.x, cfg.builder_mode.y, cfg.builder_mode.color, cfg.tolerance)
    {
        return MainKind::Builder;
    }
    if cfg.main_mode.is_calibrated()
        && analyzer.color_at(img, cfg.main_mode.x, cfg.main_mode.y, cfg.main_mode.color, cfg.tolerance)
    {
        return MainKind::Normal;
    }

    MainKind::Normal
}

/// Door 1: Check whether the frame is a Main Screen (`MainKind::Normal` or `MainKind::Builder`).
///
/// Verifies 4-corner main anchors (`cfg.main`, `main_top_right`, `main_bottom_right`),
/// rejects right-side panels such as `BuilderMenu`, and requires positive village/builder markers.
pub fn check_main_screen(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> Option<MainKind> {
    // 3 static corner anchors: EXP badge top-left, Battle button bottom-left, Build button bottom-right
    if !all_match(analyzer, img, &cfg.main, cfg.tolerance) {
        return None;
    }
    if !all_match(analyzer, img, &cfg.main_village_attack, cfg.tolerance) {
        return None;
    }
    if cfg.main_bottom_right.is_calibrated()
        && !analyzer.color_at(
            img,
            cfg.main_bottom_right.x,
            cfg.main_bottom_right.y,
            cfg.main_bottom_right.color,
            cfg.tolerance,
        )
    {
        return None;
    }
    if is_builder_menu(analyzer, img, cfg) || is_confirmed_problem_popup(analyzer, img, cfg) {
        return None;
    }

    let kind = detect_main_kind(analyzer, img, cfg);
    if kind != MainKind::Unknown {
        Some(kind)
    } else {
        Some(MainKind::Normal)
    }
}

/// Door 2: Check for popups, problems, modals, drawers, battle overlays, or loading stages.
///
/// Intended to be called when [`check_main_screen`] returns `None`.
pub fn check_obstacles(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> ScreenStep {
    check_obstacles_in_context(analyzer, img, cfg, ScreenContext::All)
}

/// Check obstacles restricted to stages plausible within `ctx`.
pub fn check_obstacles_in_context(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    ctx: ScreenContext,
) -> ScreenStep {
    let allow_attack = matches!(ctx, ScreenContext::All | ScreenContext::Attack);
    let allow_chat = matches!(
        ctx,
        ScreenContext::All | ScreenContext::ClanChat | ScreenContext::Village
    );
    let allow_village = matches!(ctx, ScreenContext::All | ScreenContext::Village);

    if is_confirmed_problem_popup(analyzer, img, cfg) {
        ScreenStep::Problem
    } else if is_clan_capital(analyzer, img, cfg) {
        ScreenStep::ClanCapital
    } else if is_capital_raid_map(analyzer, img, cfg) {
        ScreenStep::CapitalRaidMap
    } else if is_attack_page_capital(analyzer, img, cfg) {
        ScreenStep::AttackPageCapital
    } else if is_next_raid_capital(analyzer, img, cfg) {
        ScreenStep::NextRaidCapital
    } else if is_return_map_capital(analyzer, img, cfg) {
        ScreenStep::ReturnMapCapital
    } else if allow_village && is_dailychallenge_window(analyzer, img, cfg) {
        ScreenStep::DailyChallengeWindow
    } else if allow_village && is_boost_supertroop_window(analyzer, img, cfg) {
        ScreenStep::BoostSupertroopWindow
    } else if allow_village && is_trader_window(analyzer, img, cfg) {
        ScreenStep::TraderWindow
    } else if allow_village && is_clangames_window(analyzer, img, cfg) {
        ScreenStep::ClanGamesWindow
    } else if allow_attack && is_clouds(analyzer, img, cfg) {
        ScreenStep::Clouds
    } else if allow_village && is_post_defense_core(analyzer, img, cfg) {
        ScreenStep::PostDefense
    } else if allow_village && is_village_edit_mode_bb(analyzer, img, cfg) {
        ScreenStep::VillageEditModeBb
    } else if allow_village && is_village_edit_mode_main(analyzer, img, cfg) {
        ScreenStep::VillageEditModeMain
    } else if allow_village && is_raid_weekend_result(analyzer, img, cfg) {
        ScreenStep::RaidWeekendResult
    } else if allow_village && is_welcomback_reward(analyzer, img, cfg) {
        ScreenStep::WelcombackReward
    } else if allow_village && is_star_bonus_page(analyzer, img, cfg) {
        ScreenStep::StarBonusPage
    } else if allow_attack && is_return_home(analyzer, img, cfg) {
        ScreenStep::ReturnHome
    } else if allow_attack && is_return_home_lose(analyzer, img, cfg) {
        ScreenStep::ReturnHomeLose
    } else if allow_attack && !is_main_screen(analyzer, img, cfg) && is_return_home_bb(analyzer, img, cfg) {
        ScreenStep::ReturnHomeBb
    } else if allow_village && is_update_available(analyzer, img, cfg) {
        ScreenStep::UpdateAvailable
    } else if allow_village && is_supercell_drawer(analyzer, img, cfg) {
        ScreenStep::SupercellIdDrawer
    } else if allow_village && is_settings_modal(analyzer, img, cfg) {
        ScreenStep::SettingsModal
    } else if allow_village && is_welcome_page(analyzer, img, cfg) {
        ScreenStep::Welcome
    } else if allow_village && is_goldpass_page(analyzer, img, cfg) {
        ScreenStep::GoldPass
    } else if allow_village && is_snackpack_collect_page(analyzer, img, cfg) {
        ScreenStep::SnackPackCollect
    } else if allow_village && is_snackpack_page(analyzer, img, cfg) {
        ScreenStep::SnackPack
    } else if allow_village && is_chest_page_collect(analyzer, img, cfg) {
        ScreenStep::ChestPageCollect
    } else if allow_village && is_chest_page(analyzer, img, cfg) {
        ScreenStep::ChestPage
    } else if allow_village && is_hoggy_bank_collect_page(analyzer, img, cfg) {
        ScreenStep::HoggyBankCollect
    } else if allow_village && is_hoggy_bank_page(analyzer, img, cfg) {
        ScreenStep::HoggyBank
    } else if allow_village && is_card_unpack_collect_page(analyzer, img, cfg) {
        ScreenStep::CardUnpackCollect
    } else if allow_village && is_card_unpack_page(analyzer, img, cfg) {
        ScreenStep::CardUnpack
    } else if allow_village && is_magic_item_window(analyzer, img, cfg) {
        ScreenStep::MagicItemWindow
    } else if allow_village && is_upgrade_window(analyzer, img, cfg) {
        ScreenStep::UpgradeWindow
    } else if allow_village && is_builder_menu(analyzer, img, cfg) {
        ScreenStep::BuilderMenu
    } else if allow_attack && is_confirm_surrender_window(analyzer, img, cfg) {
        ScreenStep::ConfirmSurrenderWindow
    } else if allow_attack && is_ok_cancel_page(analyzer, img, cfg) {
        ScreenStep::OkCancelPage
    } else if allow_attack && is_battle_card_choice(analyzer, img, cfg) {
        ScreenStep::BattleCardChoice
    } else if allow_attack && is_attack_page(analyzer, img, cfg) {
        ScreenStep::AttackPage
    } else if allow_attack && !is_main_screen(analyzer, img, cfg) && is_attack_page_bb(analyzer, img, cfg) {
        ScreenStep::AttackPageBb
    } else if allow_village && is_army_overview_window(analyzer, img, cfg) {
        ScreenStep::ArmyOverviewWindow
    } else if allow_village && is_start_attack_window(analyzer, img, cfg) {
        ScreenStep::StartAttackWindow
    } else if allow_village && is_multiplayer_window(analyzer, img, cfg) {
        ScreenStep::MultiplayerWindow
    } else if allow_village && is_event_window(analyzer, img, cfg) {
        ScreenStep::EventWindow
    } else if allow_village && is_shop_window(analyzer, img, cfg) {
        ScreenStep::ShopWindow
    } else if allow_chat && is_left_chat_popup(analyzer, img, cfg) {
        ScreenStep::LeftChatPopup
    } else if allow_chat && is_left_chat_popup_gatcha(analyzer, img, cfg) {
        ScreenStep::LeftChatPopupGatcha
    } else if allow_chat && is_request_window(analyzer, img, cfg) {
        ScreenStep::RequestWindow
    } else if allow_chat && is_globalchat_drawer(analyzer, img, cfg) {
        ScreenStep::GlobalChatDrawer
    } else if allow_chat && is_chat_drawer(analyzer, img, cfg) {
        ScreenStep::ChatDrawer
    } else if allow_village && is_live_replay(img, cfg) {
        ScreenStep::LiveReplay
    } else if allow_village && is_forge_window(img, cfg) {
        ScreenStep::ForgeWindow
    } else if is_problem_affect(analyzer, img, cfg) {
        ScreenStep::Problem
    } else if allow_chat && is_donate_window(analyzer, img, cfg) {
        ScreenStep::DonateWindow
    } else if is_loading(analyzer, img, cfg) {
        ScreenStep::Loading
    } else if is_logo(analyzer, img, cfg) {
        ScreenStep::Logo
    } else {
        ScreenStep::Unknown
    }
}

/// Unified two-door screen check within `ctx`: `check_main_screen` first, then `check_obstacles_in_context`.
pub fn check_screen_in_context(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    ctx: ScreenContext,
) -> ScreenCheck {
    if let Some(kind) = check_main_screen(analyzer, img, cfg) {
        return ScreenCheck::Main(kind);
    }
    match check_obstacles_in_context(analyzer, img, cfg, ctx) {
        ScreenStep::Unknown => ScreenCheck::Unknown,
        step => ScreenCheck::Obstacle(step),
    }
}

/// Unified two-door screen check: `check_main_screen` first, then `check_obstacles` on miss.
pub fn check_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> ScreenCheck {
    check_screen_in_context(analyzer, img, cfg, ScreenContext::All)
}

/// Classify the current screen within `ctx`.
pub fn detect_screen_in_context(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    ctx: ScreenContext,
) -> ScreenStep {
    match check_screen_in_context(analyzer, img, cfg, ctx) {
        ScreenCheck::Main(_) => ScreenStep::MainScreen,
        ScreenCheck::Obstacle(step) => step,
        ScreenCheck::Unknown => ScreenStep::Unknown,
    }
}

/// Classify the current screen (compatibility wrapper over [`check_screen`]).
pub fn detect_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> ScreenStep {
    detect_screen_in_context(analyzer, img, cfg, ScreenContext::All)
}

/// Return all calibrated screens matching `img` (useful to detect pixel collisions).
pub fn matching_screens(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> Vec<ScreenStep> {
    let mut hits = Vec::new();
    if is_problem_affect(analyzer, img, cfg) { hits.push(ScreenStep::Problem); }
    if is_clan_capital(analyzer, img, cfg) { hits.push(ScreenStep::ClanCapital); }
    if is_capital_raid_map(analyzer, img, cfg) { hits.push(ScreenStep::CapitalRaidMap); }
    if is_attack_page_capital(analyzer, img, cfg) { hits.push(ScreenStep::AttackPageCapital); }
    if is_next_raid_capital(analyzer, img, cfg) { hits.push(ScreenStep::NextRaidCapital); }
    if is_return_map_capital(analyzer, img, cfg) { hits.push(ScreenStep::ReturnMapCapital); }
    if is_clouds(analyzer, img, cfg) { hits.push(ScreenStep::Clouds); }
    if is_post_defense(analyzer, img, cfg) { hits.push(ScreenStep::PostDefense); }
    if is_raid_weekend_result(analyzer, img, cfg) { hits.push(ScreenStep::RaidWeekendResult); }
    if is_welcomback_reward(analyzer, img, cfg) { hits.push(ScreenStep::WelcombackReward); }
    if is_village_edit_mode_bb(analyzer, img, cfg) { hits.push(ScreenStep::VillageEditModeBb); }
    if is_village_edit_mode_main(analyzer, img, cfg) { hits.push(ScreenStep::VillageEditModeMain); }
    if is_live_replay(img, cfg) { hits.push(ScreenStep::LiveReplay); }
    if is_builder_screen(analyzer, img, cfg) && is_middle_builder_tunnel(img, cfg) { hits.push(ScreenStep::MiddleBuilderTunnel); }
    if is_star_bonus_page(analyzer, img, cfg) { hits.push(ScreenStep::StarBonusPage); }
    if is_return_home(analyzer, img, cfg) {
        hits.push(ScreenStep::ReturnHome);
    } else if is_return_home_lose(analyzer, img, cfg) {
        hits.push(ScreenStep::ReturnHomeLose);
    }
    if !is_main_screen(analyzer, img, cfg) && is_return_home_bb(analyzer, img, cfg) {
        hits.push(ScreenStep::ReturnHomeBb);
    }
    if is_update_available(analyzer, img, cfg) { hits.push(ScreenStep::UpdateAvailable); }
    if is_welcome_page(analyzer, img, cfg) { hits.push(ScreenStep::Welcome); }
    if is_goldpass_page(analyzer, img, cfg) { hits.push(ScreenStep::GoldPass); }
    if is_snackpack_collect_page(analyzer, img, cfg) { hits.push(ScreenStep::SnackPackCollect); }
    if is_snackpack_page(analyzer, img, cfg) { hits.push(ScreenStep::SnackPack); }
    if is_chest_page_collect(analyzer, img, cfg) { hits.push(ScreenStep::ChestPageCollect); }
    if is_chest_page(analyzer, img, cfg) { hits.push(ScreenStep::ChestPage); }
    if is_hoggy_bank_collect_page(analyzer, img, cfg) { hits.push(ScreenStep::HoggyBankCollect); }
    if is_hoggy_bank_page(analyzer, img, cfg) { hits.push(ScreenStep::HoggyBank); }
    if is_card_unpack_collect_page(analyzer, img, cfg) { hits.push(ScreenStep::CardUnpackCollect); }
    if is_card_unpack_page(analyzer, img, cfg) { hits.push(ScreenStep::CardUnpack); }
    if is_supercell_drawer(analyzer, img, cfg) { hits.push(ScreenStep::SupercellIdDrawer); }
    if is_settings_modal(analyzer, img, cfg) { hits.push(ScreenStep::SettingsModal); }
    if is_magic_item_window(analyzer, img, cfg) { hits.push(ScreenStep::MagicItemWindow); }
    if is_upgrade_window(analyzer, img, cfg) { hits.push(ScreenStep::UpgradeWindow); }
    if is_builder_menu(analyzer, img, cfg) { hits.push(ScreenStep::BuilderMenu); }
    if is_confirm_surrender_window(analyzer, img, cfg) {
        hits.push(ScreenStep::ConfirmSurrenderWindow);
    } else if is_ok_cancel_page(analyzer, img, cfg) {
        hits.push(ScreenStep::OkCancelPage);
    }
    if is_army_overview_window(analyzer, img, cfg) { hits.push(ScreenStep::ArmyOverviewWindow); }
    if is_start_attack_window(analyzer, img, cfg) { hits.push(ScreenStep::StartAttackWindow); }
    if is_multiplayer_window(analyzer, img, cfg) { hits.push(ScreenStep::MultiplayerWindow); }

    if is_forge_window(img, cfg) { hits.push(ScreenStep::ForgeWindow); }
    if is_event_window(analyzer, img, cfg) { hits.push(ScreenStep::EventWindow); }
    if is_dailychallenge_window(analyzer, img, cfg) { hits.push(ScreenStep::DailyChallengeWindow); }
    if is_boost_supertroop_window(analyzer, img, cfg) { hits.push(ScreenStep::BoostSupertroopWindow); }
    if is_trader_window(analyzer, img, cfg) { hits.push(ScreenStep::TraderWindow); }
    if is_clangames_window(analyzer, img, cfg) { hits.push(ScreenStep::ClanGamesWindow); }
    if is_shop_window(analyzer, img, cfg) { hits.push(ScreenStep::ShopWindow); }
    if is_left_chat_popup(analyzer, img, cfg) { hits.push(ScreenStep::LeftChatPopup); }
    if is_left_chat_popup_gatcha(analyzer, img, cfg) { hits.push(ScreenStep::LeftChatPopupGatcha); }
    if is_request_window(analyzer, img, cfg) { hits.push(ScreenStep::RequestWindow); }
    if is_donate_window(analyzer, img, cfg) { hits.push(ScreenStep::DonateWindow); }
    if is_globalchat_drawer(analyzer, img, cfg) { hits.push(ScreenStep::GlobalChatDrawer); }
    if is_chat_drawer(analyzer, img, cfg) { hits.push(ScreenStep::ChatDrawer); }
    if is_battle_card_choice(analyzer, img, cfg) { hits.push(ScreenStep::BattleCardChoice); }
    if is_attack_page(analyzer, img, cfg) { hits.push(ScreenStep::AttackPage); }
    if !is_main_screen(analyzer, img, cfg) && is_attack_page_bb(analyzer, img, cfg) { hits.push(ScreenStep::AttackPageBb); }
    if is_main_screen(analyzer, img, cfg) { hits.push(ScreenStep::MainScreen); }
    if is_loading(analyzer, img, cfg) { hits.push(ScreenStep::Loading); }
    if is_logo(analyzer, img, cfg) { hits.push(ScreenStep::Logo); }
    hits
}

pub const SCREEN_CROPS_DIR: &str = "Logs/screen_crops";

/// Save top-right bar crop, `main_shield_rect` crop, and overlay to `Logs/screen_crops/`.
pub fn save_shield_debug_crops(img: &Image, cfg: &CoCScreenConfig) {
    let dbg_dir = Path::new(SCREEN_CROPS_DIR);
    let _ = std::fs::create_dir_all(&dbg_dir);

    if let Some(roi) = crop_problem_image(img, cfg.main_shield_rect) {
        let _ = roi.save(dbg_dir.join("shield_roi.png"));
    }
    if let Some(top_right) = crop_problem_image(img, (950, 0, 130, 245)) {
        let _ = top_right.save(dbg_dir.join("top_right_bars.png"));
    }

    let mut overlay = img.clone();
    let (rx, ry, rw, rh) = cfg.main_shield_rect;
    if rw > 0 && rh > 0 {
        crate::helpers::pixels::draw_rect(&mut overlay, rx, ry, rw, rh, (0, 220, 255, 255), 2);
    }
    let _ = overlay.save(dbg_dir.join("shield_overlay.png"));
}

pub const VISION_DEBUG_DIR: &str = "Logs/vision_debug";
pub const UNKNOWN_SAFE_CLICK_RECT: Rect = (300, 5, 500, 10);
pub const MAX_OBSTACLE_ATTEMPTS: usize = 18;

/// Returns `true` if `err` was produced when obstacle/unknown recovery gave up after max attempts.
#[inline]
pub fn is_obstacle_stuck_xbemod_error(err: &XbeModError) -> bool {
    matches!(err, XbeModError::Capture(msg) if msg.contains("OBSTACLE_STUCK:"))
}

#[cfg(windows)]
pub fn stuck_obstacle_debug_filename() -> String {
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
    format!(
        "stuck_obstacle_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.png",
        st.year, st.month, st.day, st.hour, st.minute, st.second, st.milliseconds
    )
}

#[cfg(not(windows))]
pub fn stuck_obstacle_debug_filename() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => format!("stuck_obstacle_{}_{:03}.png", d.as_secs(), d.subsec_millis()),
        Err(_) => "stuck_obstacle_0_000.png".to_string(),
    }
}

/// Save an informative overlay image showing main/village/builder pixel checks and ROIs
/// to `Logs/vision_debug/screen_check_latest.png`.
pub fn save_screen_debug_overlay(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    check: ScreenCheck,
) {
    save_screen_debug_overlay_as(analyzer, img, cfg, check, "screen_check_latest.png");
}

/// Save an informative screen-check overlay image to `Logs/vision_debug/<filename>`.
pub fn save_screen_debug_overlay_as(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
    check: ScreenCheck,
    filename: &str,
) {
    let dbg_dir = xbemod_common::logs_path("vision_debug");
    let _ = std::fs::create_dir_all(&dbg_dir);
    let mut overlay = img.clone();

    let mut draw_pt = |p: PixelPoint, label: &str| {
        if !p.is_calibrated() {
            return;
        }
        let ok = analyzer
            .pixel_color(img, p.x, p.y)
            .map(|act| pixel_matches_raw(act, p.color, cfg.tolerance))
            .unwrap_or(false);
        let col = if ok { (0, 235, 90, 255) } else { (255, 65, 65, 255) };
        let bx = (p.x as i32 - 6).max(0);
        let by = (p.y as i32 - 6).max(0);
        crate::helpers::pixels::draw_rect(&mut overlay, bx, by, 13, 13, col, 2);
        crate::helpers::pixels::draw_text_5x7(&mut overlay, bx, (by - 10).max(2), label, 1, col);
    };

    draw_pt(cfg.main[0], "M0");
    draw_pt(cfg.main[1], "M1");
    draw_pt(cfg.main_top_right, "TR");
    draw_pt(cfg.main_bottom_right, "BR");
    draw_pt(cfg.main_village_attack[0], "MV0");
    draw_pt(cfg.main_village_attack[1], "MV1");
    draw_pt(cfg.builder_base_attack[0], "BB0");
    draw_pt(cfg.builder_base_attack[1], "BB1");
    if let ScreenCheck::Obstacle(step) = check {
        for (idx, pt) in obstacle_pixel_points(step, cfg).iter().enumerate() {
            let lbl = format!("OB{}", idx);
            draw_pt(*pt, &lbl);
        }
    }

    let (sx, sy, sw, sh) = cfg.main_shield_rect;
    if sw > 0 && sh > 0 {
        crate::helpers::pixels::draw_rect(&mut overlay, sx, sy, sw, sh, (0, 220, 255, 255), 2);
    }
    if matches!(check, ScreenCheck::Obstacle(ScreenStep::Problem)) {
        let (px, py, pw, ph) = cfg.problem_crop_rect;
        if pw > 0 && ph > 0 {
            crate::helpers::pixels::draw_rect(&mut overlay, px, py, pw, ph, (255, 220, 0, 255), 2);
        }
    }
    if matches!(check, ScreenCheck::Main(MainKind::Builder)) {
        let roi = screen_template_roi("middle_builder_tunnel").unwrap_or(MIDDLE_BUILDER_TUNNEL_ROI);
        if let Some(m) = detect_middle_builder_tunnel(img, cfg) {
            crate::helpers::pixels::draw_rect(&mut overlay, roi.0, roi.1, roi.2, roi.3, (255, 220, 0, 255), 2);
            crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, (0, 255, 90, 255), 2);
            let lbl = format!("tunnel {:.2}", m.confidence);
            crate::helpers::pixels::draw_text_5x7(&mut overlay, m.x, (m.y - 10).max(2), &lbl, 1, (0, 255, 90, 255));
        }
    }
    if matches!(check, ScreenCheck::Obstacle(ScreenStep::LiveReplay)) {
        crate::helpers::pixels::draw_rect(&mut overlay, 852, 576, 220, 76, (255, 80, 120, 255), 2);
        crate::helpers::pixels::draw_rect(&mut overlay, 900, 500, 172, 108, (0, 220, 255, 255), 2);
    }

    if let Some(stage_key) = screen_check_template_key(check) {
        if let Some(roi) = screen_template_roi(stage_key) {
            let (rx, ry, rw, rh) = roi;
            crate::helpers::pixels::draw_rect(&mut overlay, rx, ry, rw, rh, (255, 220, 0, 255), 2);
            if cfg.use_screen_templates {
                if let Some(tmpl) = loaded_screen_templates().get(stage_key) {
                    if let Some(m) = match_template_in_rect(img, tmpl, roi, 0.0, stage_key) {
                        let ok = m.confidence >= cfg.screen_template_confidence;
                        let col = if ok { (0, 255, 90, 255) } else { (255, 70, 70, 255) };
                        crate::helpers::pixels::draw_rect(&mut overlay, m.x, m.y, m.w, m.h, col, 2);
                        let lbl = format!("{} {:.2}", stage_key, m.confidence);
                        crate::helpers::pixels::draw_text_5x7(
                            &mut overlay,
                            rx,
                            (ry - 10).max(2),
                            &lbl,
                            1,
                            col,
                        );
                    } else {
                        let lbl = format!("{} MISS", stage_key);
                        crate::helpers::pixels::draw_text_5x7(
                            &mut overlay,
                            rx,
                            (ry - 10).max(2),
                            &lbl,
                            1,
                            (255, 70, 70, 255),
                        );
                    }
                } else {
                    let lbl = format!("ROI:{}", stage_key);
                    crate::helpers::pixels::draw_text_5x7(
                        &mut overlay,
                        rx,
                        (ry - 10).max(2),
                        &lbl,
                        1,
                        (255, 220, 0, 255),
                    );
                }
            }
        }
    }

    let banner = match check {
        ScreenCheck::Main(k) => format!("CHECK: MAIN({:?})", k),
        ScreenCheck::Obstacle(s) => format!("CHECK: OBSTACLE({:?})", s),
        ScreenCheck::Unknown => "CHECK: UNKNOWN".to_string(),
    };
    crate::helpers::pixels::draw_filled_rect_alpha(&mut overlay, 8, 8, 360, 24, (15, 18, 24, 210));
    crate::helpers::pixels::draw_text_5x7(&mut overlay, 14, 14, &banner, 2, (255, 255, 255, 255));

    let out_path = dbg_dir.join(filename);
    if let Err(e) = overlay.save(&out_path) {
        tracing::warn!("[IMAGE] failed to save {}: {}", out_path.display(), e);
    } else {
        tracing::info!("[IMAGE] saved {}", out_path.display());
    }
}

/// Inspect a captured frame for GUI Vision Tester and diagnostics.
pub fn inspect_screen(
    img: &Image,
    cfg: &CoCScreenConfig,
) -> (ScreenStep, MainKind, Vec<ScreenStep>) {
    let analyzer = ColorAnalyzer::new();
    let dbg = xbemod_common::debug_flags();
    let pixel_on = dbg.is_pixel();
    let image_on = dbg.is_image();
    if pixel_on {
        log_all_pixels(&analyzer, img, cfg);
    }
    let check = if pixel_on {
        xbemod_common::with_pixel_log_suppressed(|| check_screen(&analyzer, img, cfg))
    } else {
        check_screen(&analyzer, img, cfg)
    };
    if image_on {
        xbemod_common::with_pixel_log_suppressed(|| {
            xbemod_common::with_image_log_suppressed(|| {
                save_screen_debug_overlay(&analyzer, img, cfg, check);
            })
        });
    }
    let (step, kind) = match check {
        ScreenCheck::Main(k) => {
            if image_on {
                save_shield_debug_crops(img, cfg);
            }
            (ScreenStep::MainScreen, k)
        }
        ScreenCheck::Obstacle(s) => {
            if s == ScreenStep::Problem {
                let cls = classify_problem_kind(img, cfg);
                tracing::info!(
                    "inspect_screen Problem classification: kind={:?} tmpl={:?} conf={:.2} best={:?}",
                    cls.kind,
                    cls.matched_template,
                    cls.confidence,
                    cls.best_candidate
                );
                save_problem_debug_crops(img, cfg, "inspect");
            }
            (s, MainKind::Unknown)
        }
        ScreenCheck::Unknown => (ScreenStep::Unknown, MainKind::Unknown),
    };
    let matches = xbemod_common::with_pixel_log_suppressed(|| {
        xbemod_common::with_image_log_suppressed(|| matching_screens(&analyzer, img, cfg))
    });
    if pixel_on || image_on {
        tracing::info!("[SCREEN-MATCH] check={:?} all={:?}", check, matches);
    }
    (step, kind, matches)
}

/// Search `assets/templates/screens/middle_builder_tunnel.png` inside
/// `MIDDLE_BUILDER_TUNNEL_ROI` `(175, 260, 560, 350)` and return the best match.
pub fn detect_middle_builder_tunnel(
    img: &Image,
    cfg: &CoCScreenConfig,
) -> Option<xbemod_vision::Match> {
    let tmpl = loaded_screen_templates().get("middle_builder_tunnel")?;
    let roi = screen_template_roi("middle_builder_tunnel").unwrap_or(MIDDLE_BUILDER_TUNNEL_ROI);
    match_template_in_rect(
        img,
        tmpl,
        roi,
        cfg.screen_template_confidence,
        "middle_builder_tunnel",
    )
}

/// Whether the Builder Base tunnel (`middle_builder_tunnel.png`) is visible in `MIDDLE_BUILDER_TUNNEL_ROI`.
/// Detect Forge popup window via template `assets/templates/screens/forge_window.png`
/// inside `FORGE_WINDOW_ROI` `(500, 125, 90, 60)`.
pub fn is_forge_window(img: &Image, cfg: &CoCScreenConfig) -> bool {
    let Some(tmpl) = loaded_screen_templates().get("forge_window") else {
        return false;
    };
    let roi = screen_template_roi("forge_window").unwrap_or(FORGE_WINDOW_ROI);
    verify_template_in_rect(img, tmpl, roi, cfg.screen_template_confidence, "forge_window")
}

pub fn is_middle_builder_tunnel(img: &Image, cfg: &CoCScreenConfig) -> bool {
    detect_middle_builder_tunnel(img, cfg).is_some()
}

/// Supercell logo stage.
pub fn is_logo(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.logo, "logo")
}

/// Loading-bar stage.
pub fn is_loading(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.loading, "loading")
}

/// Main screen (either normal village or builder base).
pub fn is_main_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    check_main_screen(analyzer, img, cfg).is_some()
}

/// "Update Available" popup (optional mini-update modal).
pub fn is_update_available(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.update_available, "update_available")
}

/// "Welcome Back" popup.
pub fn is_welcome_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.welcome, "welcome")
}

/// Gold Pass popup.
pub fn is_goldpass_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.goldpass, "goldpass")
        && !is_settings_modal(analyzer, img, cfg)
        && !is_supercell_drawer(analyzer, img, cfg)
}

/// Snack Pack popup.
pub fn is_snackpack_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.snackpack, "snackpack")
}

/// Snack Pack collect screen.
pub fn is_snackpack_collect_page(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.snackpack_collect, "snackpack_collect")
}

/// Problem popup (disconnected / another login / etc.).
pub fn is_problem_affect(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    (all_match(analyzer, img, &cfg.problem, cfg.problem_tolerance)
        || all_match(analyzer, img, &cfg.problem_pie, cfg.problem_tolerance))
        && verify_optional_stage_template(img, cfg, "problem")
}

/// High-confidence Problem popup: matches `problem`/`problem_pie` dark anchors AND matches a known
/// template in `assets/templates/problem/*.png` (prevents false hits on dark Builder Base backgrounds).
pub fn is_confirmed_problem_popup(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    is_problem_affect(analyzer, img, cfg)
        && classify_problem_kind(img, cfg).kind != ProblemKind::Unknown
}

/// Chest page (open chest bonus).
pub fn is_chest_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.chestpage, "chestpage")
}

/// Chest page collect button.
pub fn is_chest_page_collect(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.chestpage_collect, "chestpage_collect")
}

pub fn is_hoggy_bank_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.hoggy_bank, "hoggy_bank")
}

pub fn is_hoggy_bank_collect_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.hoggy_bank_collect, "hoggy_bank_collect")
}

pub fn is_card_unpack_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.card_unpack, "card_unpack")
}

pub fn is_card_unpack_collect_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.card_unpack_collect, "card_unpack_collect")
}

/// Builder base (night) main screen.
pub fn is_builder_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    is_main_screen(analyzer, img, cfg) && detect_main_kind(analyzer, img, cfg) == MainKind::Builder
}

/// Normal (home) village main screen.
pub fn is_normal_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    is_main_screen(analyzer, img, cfg) && detect_main_kind(analyzer, img, cfg) == MainKind::Normal
}

/// Profile/Settings modal.
pub fn is_settings_modal(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.settings_modal, "settings_modal")
}

/// Supercell ID account list drawer.
pub fn is_supercell_drawer(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.supercell_drawer, "supercell_drawer")
}

/// CC Request popup window open.
pub fn is_request_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.request_window, "request_window")
}

/// Clan Castle Donate popup window open.
pub fn is_donate_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.donate_window, "donate_window")
        && !is_settings_modal(analyzer, img, cfg)
        && !is_supercell_drawer(analyzer, img, cfg)
}

/// Check whether the unread red badge is visible on the chat tab (MainScreen).
///
/// Returns `None` if `cfg.chat_new_badge` is uncalibrated (`PixelPoint::todo`),
/// `Some(true)` if all calibrated pixels match, or `Some(false)` otherwise.
pub fn has_new_chat_badge(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> Option<bool> {
    if !cfg.chat_new_badge.iter().any(|p| p.is_calibrated()) {
        return None;
    }
    Some(all_match(analyzer, img, &cfg.chat_new_badge, cfg.tolerance))
}

/// Left chat drawer open.
pub fn is_chat_drawer(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.chat_drawer, "chat_drawer")
}

/// Left chat popup open.
pub fn is_left_chat_popup(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    !is_clouds(analyzer, img, cfg)
        && stage_match(analyzer, img, cfg, &cfg.left_chat_popup, "left_chat_popup")
}

/// Left chat gacha/event popup open.
pub fn is_left_chat_popup_gatcha(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    !is_clouds(analyzer, img, cfg)
        && stage_match(analyzer, img, cfg, &cfg.left_chat_popup_gatcha, "left_chat_popup_gatcha")
}

/// Wider global/clan chat drawer open.
pub fn is_globalchat_drawer(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.globalchat_drawer, "globalchat_drawer")
}

/// Shop window open (Normal Village or Builder Base theme).
pub fn is_shop_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    (all_match(analyzer, img, &cfg.shop_window, cfg.tolerance)
        || all_match(analyzer, img, &cfg.shop_window_bb, cfg.tolerance))
        && verify_optional_stage_template(img, cfg, "shop_window")
}

/// In-battle / Victory event 3-card choice popup open.
pub fn is_battle_card_choice(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    (all_match(analyzer, img, &cfg.battle_card_choice, cfg.tolerance)
        && verify_optional_stage_template(img, cfg, "battle_card_choice"))
        || (all_match(analyzer, img, &cfg.battle_card_choice_victory, cfg.tolerance)
            && verify_optional_stage_template(img, cfg, "battle_card_choice_victory"))
}

/// Detect whether card `rect` shows a red `"Full!"` ribbon at its top-left corner.
fn is_battle_card_full(img: &Image, rect: Rect, victory_variant: bool) -> bool {
    let (rx, _ry, _, _) = rect;
    let (iw, ih) = img.dimensions();
    let x0 = (rx - 20).max(0) as u32;
    let x1 = (rx + 90).min(iw as i32).max(0) as u32;
    let (y_top, y_bot) = if victory_variant { (275, 325) } else { (190, 245) };
    let y0 = y_top.max(0) as u32;
    let y1 = y_bot.min(ih as i32).max(0) as u32;
    let mut red_px = 0usize;
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[0] >= 140 && p[1] <= 65 && p[2] <= 65 {
                red_px += 1;
                if red_px >= 12 {
                    return true;
                }
            }
        }
    }
    false
}

/// Live attack / scouting page open.
pub fn is_attack_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.attack_page, "attack_page")
}

fn is_attack_page_bb_fallback(img: &Image) -> bool {
    let (iw, ih) = img.dimensions();
    if iw < 140 || ih < 590 {
        return false;
    }
    let mut red_px = 0usize;
    for y in (554u32..588).step_by(2) {
        for x in (18u32..138).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[0] >= 175 && p[1] <= 55 && p[2] <= 55 {
                red_px += 1;
                if red_px >= 60 {
                    return true;
                }
            }
        }
    }
    false
}

/// Builder Base live attack / scouting page.
/// Uses `cfg.attack_page_bb` + `attack_page_bb.png` once calibrated, else falls back to red End Battle rect.
pub fn is_attack_page_bb(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    if cfg.attack_page_bb.iter().any(|p| p.is_calibrated()) {
        stage_match(analyzer, img, cfg, &cfg.attack_page_bb, "attack_page_bb")
    } else {
        is_attack_page_bb_fallback(img)
            && verify_optional_stage_template(img, cfg, "attack_page_bb")
    }
}

fn is_return_home_bb_fallback(img: &Image) -> bool {
    if is_attack_page_bb_fallback(img) {
        return false;
    }
    let (iw, ih) = img.dimensions();
    if iw < 590 || ih < 700 {
        return false;
    }
    let mut green_px = 0usize;
    for y in (644u32..698).step_by(2) {
        for x in (425u32..585).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[1] >= 155 && p[1] >= p[0].saturating_add(40) && p[1] >= p[2].saturating_add(70) {
                green_px += 1;
                if green_px >= 150 {
                    return true;
                }
            }
        }
    }
    false
}

/// Builder Base post-battle Return Home screen.
/// Uses `cfg.return_home_bb` + `return_home_bb.png` once calibrated, else falls back to green Return Home rect.
pub fn is_return_home_bb(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    if cfg.return_home_bb.iter().any(|p| p.is_calibrated()) {
        stage_match(analyzer, img, cfg, &cfg.return_home_bb, "return_home_bb")
    } else {
        is_return_home_bb_fallback(img)
            && verify_optional_stage_template(img, cfg, "return_home_bb")
    }
}

/// Return Home screen after battle/visit (Victory / bonus badge).
pub fn is_return_home(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.return_home, "return_home")
}

/// Return Home defeat screen after battle.
pub fn is_return_home_lose(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.return_home_lose, "return_home_lose")
}

/// Post-defense ("While you were away!") / Live Replay Return Home kiri-bawah.
/// Cocok via pixel anchor+template (`stage_match`) atau langsung via template `post_defense.png`
/// di `(24, 640, 100, 100)` selama bukan `MainScreen` dan bukan `DailyChallengeWindow`.
#[inline]
fn is_post_defense_core(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.post_defense, "post_defense")
        || verify_required_stage_template(img, cfg, "post_defense")
}

/// Multiplayer matchmaking clouds (works both with and without the bottom-left Return Home button).
pub fn is_clouds(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.clouds, "clouds")
}

/// Whether the bottom-left "Return Home" button is visible on the Clouds screen.
pub fn is_clouds_return_home_visible(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    all_match(analyzer, img, &cfg.clouds_return_home, cfg.tolerance)
}

pub fn is_post_defense(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    if is_dailychallenge_window(analyzer, img, cfg)
        || is_clan_capital(analyzer, img, cfg)
        || is_capital_raid_map(analyzer, img, cfg)
        || is_main_screen(analyzer, img, cfg)
        || is_clouds(analyzer, img, cfg)
    {
        return false;
    }
    is_post_defense_core(analyzer, img, cfg)
}

/// Live Replay screen shown when switching into an account currently under attack:
/// template-only memakai `assets/templates/screens/live_replay.png` di ROI `(960, 330, 70, 70)`.
pub fn is_live_replay(img: &Image, cfg: &CoCScreenConfig) -> bool {
    verify_required_stage_template(img, cfg, "live_replay")
}

/// Builder Base `Star Bonus!` popup (blue gradient modal + white header + centered green `Okay` button
/// calibrated from 1080x760 live screen: `Okay` bbox `(456..624, 527..590)`).
pub fn is_star_bonus_page_bb(img: &Image) -> bool {
    let (iw, ih) = img.dimensions();
    if iw < 900 || ih < 600 {
        return false;
    }

    let count_cobalt_blue = |x0: u32, y0: u32, x1: u32, y1: u32| -> usize {
        let mut hits = 0usize;
        for y in (y0..y1).step_by(2) {
            for x in (x0..x1).step_by(2) {
                let p = img.get_pixel(x, y).0;
                if p[2] >= 120 && p[2] >= p[0].saturating_add(60) && p[0] <= 90 {
                    hits += 1;
                }
            }
        }
        hits
    };

    if count_cobalt_blue(180, 250, 340, 360) < 1200 || count_cobalt_blue(720, 250, 860, 360) < 1200
    {
        return false;
    }

    let mut white_hdr = 0usize;
    for y in (155u32..215).step_by(2) {
        for x in (400u32..680).step_by(2) {
            let p = img.get_pixel(x, y).0;
            let min_c = p[0].min(p[1]).min(p[2]);
            let max_c = p[0].max(p[1]).max(p[2]);
            if min_c >= 215 && max_c.saturating_sub(min_c) <= 40 {
                white_hdr += 1;
                if white_hdr >= 200 {
                    break;
                }
            }
        }
        if white_hdr >= 200 {
            break;
        }
    }
    if white_hdr < 200 {
        return false;
    }

    let mut green_ok = 0usize;
    for y in (530u32..587).step_by(2) {
        for x in (460u32..620).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[1] >= 150 && p[1] >= p[0].saturating_add(30) && p[1] >= p[2].saturating_add(60) {
                green_ok += 1;
                if green_ok >= 500 {
                    return true;
                }
            }
        }
    }
    false
}

/// Builder Base post-battle / Star Bonus / result modal variant with solid black bottom bar
/// (`y=695..745`) and centered green `Okay` / `Return Home` button at `(455..625, 622..672)`.
pub fn is_bb_post_battle_modal_green_btn(img: &Image) -> bool {
    let (iw, ih) = img.dimensions();
    if iw < 980 || ih < 750 {
        return false;
    }

    let mut black_samples = 0usize;
    let mut black_hits = 0usize;
    for y in (695u32..745).step_by(5) {
        for x in (120u32..960).step_by(30) {
            let p = img.get_pixel(x, y).0;
            black_samples += 1;
            if p[0] <= 12 && p[1] <= 12 && p[2] <= 12 {
                black_hits += 1;
            }
        }
    }
    if black_samples == 0 || black_hits * 10 < black_samples * 9 {
        return false;
    }

    let mut green_ok = 0usize;
    for y in (622u32..672).step_by(2) {
        for x in (455u32..625).step_by(2) {
            let p = img.get_pixel(x, y).0;
            if p[1] >= 150 && p[1] >= p[0].saturating_add(30) && p[1] >= p[2].saturating_add(60) {
                green_ok += 1;
                if green_ok >= 500 {
                    return true;
                }
            }
        }
    }
    false
}

/// Raid Weekend Result summary popup.
pub fn is_raid_weekend_result(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.raid_weekend_result, "raid_weekend_result")
}

const WELCOMBACK_REWARD_CLAIM_TMPL: &str = "assets/templates/screens/welcomback_reward_claim.png";

/// Detect all visible `Claim` buttons on the Welcome Back Reward popup, deduplicated (<40px) left-to-right.
fn find_welcomback_claim_buttons(img: &Image, roi: Rect) -> Vec<xbemod_vision::Match> {
    let Ok(tmpl) = xbemod_vision::Template::load(Path::new(WELCOMBACK_REWARD_CLAIM_TMPL)) else {
        tracing::warn!("Welcome Back Reward: missing template {}", WELCOMBACK_REWARD_CLAIM_TMPL);
        return Vec::new();
    };
    let bounds = crate::helpers::image_search::rect_bounds(roi);
    let Some(cache) = xbemod_vision::TemplateMatcher::prepare_region_cache(img, bounds) else {
        return Vec::new();
    };
    let matcher = xbemod_vision::TemplateMatcher {
        scales: vec![1.0],
        min_confidence: 0.78,
        ..Default::default()
    };
    let mut hits: Vec<xbemod_vision::Match> = Vec::new();
    for m in matcher.find_all_cached(&cache, &tmpl) {
        let (cx, cy) = m.center();
        if let Some(existing) = hits.iter_mut().find(|h| {
            let (ex, ey) = h.center();
            (ex - cx).abs() < 40 && (ey - cy).abs() < 40
        }) {
            if m.confidence > existing.confidence {
                *existing = m;
            }
        } else {
            hits.push(m);
        }
    }
    hits.sort_by(|a, b| {
        let (ax, ay) = a.center();
        let (bx, by) = b.center();
        ax.cmp(&bx).then_with(|| ay.cmp(&by))
    });
    hits
}

/// Welcome Back Reward popup.
pub fn is_welcomback_reward(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.welcomback_reward, "welcomback_reward")
}

/// Star Bonus reward popup (Home Village gold or Builder Base blue theme).
pub fn is_star_bonus_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    if is_return_map_capital(analyzer, img, cfg)
        || is_next_raid_capital(analyzer, img, cfg)
        || (!is_main_screen(analyzer, img, cfg) && is_return_home_bb(analyzer, img, cfg))
    {
        return false;
    }
    stage_match(analyzer, img, cfg, &cfg.star_bonus_page, "star_bonus_page")
        || is_star_bonus_page_bb(img)
        || is_bb_post_battle_modal_green_btn(img)
}

/// Top-right Builder upgrade dropdown menu.
pub fn is_builder_menu(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.builder_menu, "builder_menu")
}

/// Building upgrade detail/confirmation popup.
pub fn is_upgrade_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.upgrade_window, "upgrade_window")
        || stage_match(analyzer, img, cfg, &cfg.upgrade_window_bb, "upgrade_window_bb")
        || stage_match(analyzer, img, cfg, &cfg.upgrade_window_bb_lab, "upgrade_window_bb_lab")
}

/// Events window.
/// Builder Base Layout Editor / Village Edit Mode screen.
pub fn is_village_edit_mode_bb(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.village_edit_mode_bb, "village_edit_mode_bb")
}

/// Main Village Layout Editor / Village Edit Mode screen.
pub fn is_village_edit_mode_main(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.village_edit_mode_main, "village_edit_mode_main")
}

pub fn is_event_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.event_window, "event_window")
}

/// Daily / Season Challenges window.
pub fn is_dailychallenge_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.dailychallenge_window, "dailychallenge_window")
}

/// Boost Super Troop window.
pub fn is_boost_supertroop_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.boost_supertroop_window, "boost_supertroop_window")
}

/// Trader shop window.
pub fn is_trader_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.trader_window, "trader_window")
}

/// Clan Games board window.
pub fn is_clangames_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.clangames_window, "clangames_window")
}

/// Multiplayer / Attack mode selection window.
pub fn is_multiplayer_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    if stage_match(analyzer, img, cfg, &cfg.multiplayer_window, "multiplayer_window") {
        return true;
    }
    // Saat Find a Match sedang cooldown (mis. baru reconnect setelah battle), tombol abu-abu 0x9D9D9D.
    let border_pt = cfg.multiplayer_window[1];
    let border_ok = analyzer.color_at(img, border_pt.x, border_pt.y, border_pt.color, cfg.tolerance);
    let grey = Rgba([0x9D, 0x9D, 0x9D, 255]);
    let btn_pt = cfg.multiplayer_window[0];
    let grey_btn_ok = analyzer.color_at(img, 290, 560, grey, cfg.tolerance)
        || analyzer.color_at(img, btn_pt.x, btn_pt.y, grey, cfg.tolerance);
    border_ok && grey_btn_ok && verify_optional_stage_template(img, cfg, "multiplayer_window")
}


/// End Battle / Surrender confirmation popup over darkened AttackPage (Main Village or Builder Base).
pub fn is_confirm_surrender_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    let dimmed_main_attack_bg = [
        PixelPoint::rgb(24, 610, 0x68, 0x07, 0x07),
        PixelPoint::rgb(1065, 31, 0x80, 0x80, 0x1F),
    ];
    let dimmed_bb_attack_bg = [
        PixelPoint::rgb(24, 570, 0x77, 0x2F, 0x30),
    ];
    let in_battle_bg = all_match(analyzer, img, &dimmed_main_attack_bg, cfg.tolerance)
        || all_match(analyzer, img, &dimmed_bb_attack_bg, cfg.tolerance);
    all_match(analyzer, img, &cfg.ok_cancel_page, cfg.tolerance)
        && in_battle_bg
        && verify_optional_stage_template(img, cfg, "confirm_surrender_window")
}

/// OK/Cancel confirmation popup (e.g. Break Shield before search).
pub fn is_ok_cancel_page(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.ok_cancel_page, "ok_cancel_page")
}

/// Normal-village Army Overview popup (after Find a Match).
pub fn is_army_overview_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.army_overview_window, "army_overview_window")
}

/// Start Attack / Find Now confirmation popup (Builder Base).
pub fn is_start_attack_window(
    analyzer: &ColorAnalyzer,
    img: &Image,
    cfg: &CoCScreenConfig,
) -> bool {
    stage_match(analyzer, img, cfg, &cfg.start_attack_window, "start_attack_window")
}

/// Magic Items window.
pub fn is_magic_item_window(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    stage_match(analyzer, img, cfg, &cfg.magic_item_window, "magic_item_window")
}

/// Capture a fresh screenshot (when `screenshot_path` is non-empty) and read it.
pub async fn capture_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
) -> Result<Image> {
    if !screenshot_path.as_os_str().is_empty() {
        emulator.take_screenshot(screenshot_path).await?;
    }
    let img = capture.capture(None).await?;
    crate::bot::publish_live_preview_if_due(&img);
    Ok(img)
}

async fn tap_if_calibrated(
    emulator: &dyn EmulatorControl,
    label: &str,
    rect: Rect,
) -> Result<bool> {
    if rect == (0, 0, 0, 0) {
        tracing::warn!("{}: dismiss rect (0,0,0,0) not calibrated yet", label);
        return Ok(false);
    }
    tracing::info!("{} detected; tapping rect {:?}.", label, rect);
    tap_rect_random(emulator, rect)
        .await
        .map_err(|e| XbeModError::Capture(e.to_string()))?;
    Ok(true)
}

async fn tap_multi_and_wait(
    emulator: &dyn EmulatorControl,
    label: &str,
    rect: Rect,
    taps: usize,
    tap_delay: Duration,
    post_wait: Duration,
) -> Result<bool> {
    if rect == (0, 0, 0, 0) {
        tracing::warn!("{}: dismiss rect (0,0,0,0) not calibrated yet", label);
        return Ok(false);
    }
    tracing::info!(
        "{} detected; tapping rect {:?} {}x then waiting {}s.",
        label,
        rect,
        taps,
        post_wait.as_secs()
    );
    for i in 0..taps {
        crate::control::check_control().await?;
        tap_rect_random(emulator, rect)
            .await
            .map_err(|e| XbeModError::Capture(e.to_string()))?;
        if i + 1 < taps {
            // `tap_rect_random` sudah sleep TAP_DELAY_MS (300ms); tambah sisa delay jika perlu.
            let extra = tap_delay.saturating_sub(Duration::from_millis(
                crate::helpers::click::TAP_DELAY_MS,
            ));
            if !extra.is_zero() {
                crate::control::sleep_control(extra).await?;
            }
        }
    }
    crate::control::sleep_control(post_wait).await?;
    Ok(true)
}

/// Perform the dismiss/close action for a detected [`ScreenStep`].
///
/// For `ScreenStep::Problem`, this no-frame wrapper stays idle without tapping;
/// prefer [`dismiss_screen_step_with_image`] whenever a frame `&Image` is available
/// so [`ProblemKind`] can be classified from `problem_crop_rect`.
pub async fn dismiss_screen_step(
    emulator: &dyn EmulatorControl,
    step: ScreenStep,
    cfg: &CoCScreenConfig,
) -> Result<bool> {
    dismiss_screen_step_with_image(emulator, step, None, cfg).await
}

/// Frame-aware version of [`dismiss_screen_step`] that classifies `ScreenStep::Problem`
/// via [`classify_problem_kind`] before deciding whether to tap, wait, idle, or halt.
pub async fn dismiss_screen_step_with_image(
    emulator: &dyn EmulatorControl,
    step: ScreenStep,
    img: Option<&Image>,
    cfg: &CoCScreenConfig,
) -> Result<bool> {
    match step {
        ScreenStep::MainScreen => Ok(false),
        ScreenStep::UpdateAvailable => {
            tap_if_calibrated(emulator, "Update Available popup", cfg.update_available_close).await
        }
        ScreenStep::Welcome => tap_if_calibrated(emulator, "Welcome Back window", cfg.welcome_ok).await,
        ScreenStep::GoldPass => tap_if_calibrated(emulator, "Gold Pass popup", cfg.goldpass_ok).await,
        ScreenStep::SnackPack => {
            tap_multi_and_wait(
                emulator,
                "Snack Pack popup",
                cfg.snackpack_ok,
                5,
                Duration::from_millis(500),
                Duration::from_secs(10),
            )
            .await
        }
        ScreenStep::SnackPackCollect => {
            tap_if_calibrated(emulator, "Snack Pack collect", cfg.snackpack_collect_ok).await
        }
        ScreenStep::Problem => {
            let Some(frame) = img else {
                tracing::warn!("Problem popup detected without screenshot frame; bot idle (no tap).");
                return Ok(false);
            };
            match handle_problem_popup(emulator, frame, cfg, true).await? {
                ProblemAction::Tapped | ProblemAction::WaitedCooldown(_) => Ok(true),
                ProblemAction::Idle => Ok(false),
            }
        }
        ScreenStep::ChestPage => {
            tap_multi_and_wait(
                emulator,
                "Chest page",
                cfg.chestpage_ok,
                5,
                Duration::from_millis(500),
                Duration::from_secs(10),
            )
            .await
        }
        ScreenStep::ChestPageCollect => {
            tap_if_calibrated(emulator, "Chest collect button", cfg.chestpage_collect_ok).await
        }
        ScreenStep::HoggyBank => {
            tap_multi_and_wait(
                emulator,
                "Hoggy bank",
                cfg.hoggy_bank_ok,
                5,
                Duration::from_millis(500),
                Duration::from_secs(5),
            )
            .await
        }
        ScreenStep::HoggyBankCollect => {
            tap_if_calibrated(emulator, "Hoggy bank collect button", cfg.hoggy_bank_collect_ok).await
        }
        ScreenStep::CardUnpack => {
            tap_multi_and_wait(
                emulator,
                "Card unpack",
                cfg.card_unpack_ok,
                5,
                Duration::from_millis(500),
                Duration::from_secs(5),
            )
            .await
        }
        ScreenStep::CardUnpackCollect => {
            tap_if_calibrated(emulator, "Card unpack collect button", cfg.card_unpack_collect_ok).await
        }
        ScreenStep::SupercellIdDrawer => {
            tap_if_calibrated(emulator, "Supercell ID drawer", cfg.supercell_drawer_close).await
        }
        ScreenStep::SettingsModal => {
            tap_if_calibrated(emulator, "Settings modal", cfg.settings_close).await
        }
        ScreenStep::MagicItemWindow => {
            tap_if_calibrated(emulator, "Magic Items window", cfg.magic_item_window_close).await
        }
        ScreenStep::UpgradeWindow => {
            if img.map_or(false, |im| {
                stage_match(
                    &ColorAnalyzer::new(),
                    im,
                    cfg,
                    &cfg.upgrade_window_bb_lab,
                    "upgrade_window_bb_lab",
                )
            }) {
                tap_if_calibrated(
                    emulator,
                    "BB Star Lab Upgrade window",
                    cfg.upgrade_window_bb_lab_close,
                )
                .await
            } else if img.map_or(false, |im| {
                stage_match(
                    &ColorAnalyzer::new(),
                    im,
                    cfg,
                    &cfg.upgrade_window_bb,
                    "upgrade_window_bb",
                )
            }) {
                tap_if_calibrated(
                    emulator,
                    "BB Buildings Upgrade window",
                    cfg.upgrade_window_bb_close,
                )
                .await
            } else {
                tap_if_calibrated(emulator, "Upgrade window", cfg.upgrade_window_close).await
            }
        }
        ScreenStep::BuilderMenu => {
            tap_if_calibrated(emulator, "Builder menu", cfg.builder_menu_close).await
        }
        ScreenStep::ConfirmSurrenderWindow => {
            tap_if_calibrated(emulator, "Confirm Surrender popup", cfg.confirm_surrender_close).await
        }
        ScreenStep::OkCancelPage => {
            tap_if_calibrated(emulator, "OK/Cancel popup", cfg.ok_cancel_close).await
        }
        ScreenStep::ArmyOverviewWindow => {
            tap_if_calibrated(emulator, "Army Overview window", cfg.army_overview_close).await
        }
        ScreenStep::StartAttackWindow => {
            tap_if_calibrated(emulator, "Start Attack window", cfg.start_attack_window_close).await
        }
        ScreenStep::MultiplayerWindow => {
            tap_if_calibrated(emulator, "Multiplayer window", cfg.multiplayer_window_close).await
        }

        ScreenStep::EventWindow => {
            tap_if_calibrated(emulator, "Event window", cfg.event_window_close).await
        }
        ScreenStep::DailyChallengeWindow => {
            tap_if_calibrated(
                emulator,
                "Daily Challenge window",
                cfg.dailychallenge_window_close,
            )
            .await
        }
        ScreenStep::BoostSupertroopWindow => {
            tap_if_calibrated(
                emulator,
                "Boost Super Troop window",
                cfg.boost_supertroop_window_close,
            )
            .await
        }
        ScreenStep::TraderWindow => {
            tap_if_calibrated(emulator, "Trader window", cfg.trader_window_close).await
        }
        ScreenStep::ClanGamesWindow => {
            tap_if_calibrated(emulator, "Clan Games window", cfg.clangames_window_close).await
        }
        ScreenStep::ShopWindow => {
            tap_if_calibrated(emulator, "Shop window", cfg.shop_window_close).await
        }
        ScreenStep::LeftChatPopup => {
            tap_if_calibrated(emulator, "Left chat popup", cfg.left_chat_popup_close).await
        }
        ScreenStep::LeftChatPopupGatcha => {
            tap_if_calibrated(
                emulator,
                "Left chat gacha popup",
                cfg.left_chat_popup_gatcha_close,
            )
            .await
        }
        ScreenStep::RequestWindow => {
            tap_if_calibrated(emulator, "Request window", cfg.request_window_close).await
        }
        ScreenStep::DonateWindow => {
            tap_if_calibrated(emulator, "Donate window", cfg.donate_window_close).await
        }
        ScreenStep::GlobalChatDrawer => {
            tap_if_calibrated(emulator, "Global chat drawer", cfg.globalchat_drawer_close).await
        }
        ScreenStep::ChatDrawer => {
            tap_if_calibrated(emulator, "Chat drawer", cfg.chat_drawer_close).await
        }
        ScreenStep::BattleCardChoice => {
            let all_valid: Vec<(usize, Rect)> = cfg
                .battle_card_rects
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, r)| r != (0, 0, 0, 0))
                .collect();
            if all_valid.is_empty() {
                tracing::warn!("BattleCardChoice: no battle_card_rects calibrated yet");
                Ok(false)
            } else if let Some(frame) = img {
                let analyzer = ColorAnalyzer::new();
                let victory_variant =
                    all_match(&analyzer, frame, &cfg.battle_card_choice_victory, cfg.tolerance);
                let mut open_cards: Vec<(usize, Rect)> = Vec::with_capacity(all_valid.len());
                let mut full_indices: Vec<usize> = Vec::new();
                for (slot_idx, rect) in &all_valid {
                    if is_battle_card_full(frame, *rect, victory_variant) {
                        full_indices.push(*slot_idx);
                    } else {
                        open_cards.push((*slot_idx, *rect));
                    }
                }
                if !full_indices.is_empty() {
                    tracing::info!(
                        "BattleCardChoice: skip kartu Full! {:?} (victory={})",
                        full_indices,
                        victory_variant
                    );
                }
                if open_cards.is_empty() {
                    tracing::warn!(
                        "BattleCardChoice: all cards ({}) marked Full!; waiting for popup auto-timeout...",
                        all_valid.len()
                    );
                    Ok(false)
                } else {
                    let pick = (crate::helpers::click::rand_range(0, open_cards.len() as i32 - 1)
                        as usize)
                        .min(open_cards.len() - 1);
                    let (slot_idx, rect) = open_cards[pick];
                    tap_if_calibrated(
                        emulator,
                        &format!("Battle card choice #{}", slot_idx),
                        rect,
                    )
                    .await
                }
            } else {
                let pick = (crate::helpers::click::rand_range(0, all_valid.len() as i32 - 1)
                    as usize)
                    .min(all_valid.len() - 1);
                tap_if_calibrated(emulator, "Battle card choice popup", all_valid[pick].1).await
            }
        }
        ScreenStep::AttackPage => {
            tap_if_calibrated(emulator, "Attack page", cfg.attack_page_close).await
        }
        ScreenStep::AttackPageBb => {
            tap_if_calibrated(emulator, "Builder Base Attack page", cfg.attack_page_bb_close).await
        }
        ScreenStep::ReturnHome | ScreenStep::ReturnHomeLose => {
            let tapped = tap_if_calibrated(emulator, "Return Home screen", cfg.return_home_ok).await?;
            if tapped {
                crate::control::sleep_control(Duration::from_secs(5)).await?;
            }
            Ok(tapped)
        }
        ScreenStep::ReturnHomeBb => {
            tap_if_calibrated(emulator, "Builder Base Return Home screen", cfg.return_home_bb_ok).await
        }
        ScreenStep::ClanCapital => {
            tap_if_calibrated(emulator, "Clan Capital Return Home button", CLAN_CAPITAL_RETURN_HOME_ROI).await
        }
        ScreenStep::CapitalRaidMap => {
            tap_if_calibrated(emulator, "Clan Capital Raid Map Return button", CAPITAL_RAID_RETURN_ROI).await
        }
        ScreenStep::NextRaidCapital => {
            tap_if_calibrated(emulator, "Clan Capital Next Raid button", (460, 650, 160, 55)).await
        }
        ScreenStep::ReturnMapCapital => {
            tap_if_calibrated(emulator, "Clan Capital Return Map button", RETURN_MAP_CAPITAL_ROI).await
        }
        ScreenStep::AttackPageCapital => {
            tracing::info!("AttackPageCapital active — skipping auto-dismiss during battle.");
            Ok(false)
        }
        ScreenStep::Clouds => {
            if img.map_or(false, |frame| {
                is_clouds_return_home_visible(&ColorAnalyzer::new(), frame, cfg)
            }) {
                tap_if_calibrated(emulator, "Clouds Return Home button", cfg.clouds_return_home_ok).await
            } else {
                tracing::info!("Clouds active without Return Home button; waiting...");
                Ok(false)
            }
        }
        ScreenStep::PostDefense => {
            tap_if_calibrated(emulator, "Post-defense screen", cfg.post_defense_ok).await
        }
        ScreenStep::RaidWeekendResult => {
            tap_if_calibrated(emulator, "Raid Weekend Result popup", cfg.raid_weekend_result_ok).await
        }
        ScreenStep::WelcombackReward => {
            if let Some(frame) = img {
                let claims = find_welcomback_claim_buttons(frame, cfg.welcomback_reward_claim_rect);
                if !claims.is_empty() {
                    tracing::info!(
                        "Welcome Back Reward popup: found {} Claim button(s) in {:?} -> claiming all before close",
                        claims.len(),
                        cfg.welcomback_reward_claim_rect
                    );
                    for (idx, m) in claims.iter().enumerate() {
                        tracing::info!(
                            "Welcome Back Reward: tapping Claim {}/{} @ ({},{}) conf={:.3}",
                            idx + 1,
                            claims.len(),
                            m.center().0,
                            m.center().1,
                            m.confidence
                        );
                        let _ = tap_if_calibrated(emulator, "Welcome Back Reward Claim", (m.x, m.y, m.w, m.h)).await?;
                        crate::control::sleep_control(Duration::from_millis(350)).await?;
                    }
                    crate::control::sleep_control(Duration::from_millis(500)).await?;
                }
            }
            tap_if_calibrated(emulator, "Welcome Back Reward popup", cfg.welcomback_reward_close).await
        }
        ScreenStep::VillageEditModeBb => {
            tap_if_calibrated(emulator, "BB Village Edit Mode", cfg.village_edit_mode_bb_close).await
        }
        ScreenStep::VillageEditModeMain => {
            tap_if_calibrated(emulator, "Main Village Edit Mode", cfg.village_edit_mode_main_close).await
        }
        ScreenStep::MiddleBuilderTunnel => {
            if let Some(frame) = img {
                if let Some(m) = detect_middle_builder_tunnel(frame, cfg) {
                    let rect = (m.x, m.y, m.w, m.h);
                    tracing::info!(
                        "MiddleBuilderTunnel detected conf={:.2} -> tapping {:?}",
                        m.confidence,
                        rect
                    );
                    return tap_if_calibrated(emulator, "Middle Builder Tunnel", rect).await;
                }
            }
            Ok(false)
        }
        ScreenStep::ForgeWindow => {
            tap_rect_random(emulator, UNKNOWN_SAFE_CLICK_RECT)
                .await
                .map_err(|e| XbeModError::Capture(e.to_string()))?;
            Ok(true)
        }
        ScreenStep::LiveReplay => {
            tracing::info!("Live Replay: base under attack, waiting for defense to finish...");
            Ok(false)
        }
        ScreenStep::StarBonusPage => {
            if img.map_or(false, is_bb_post_battle_modal_green_btn) {
                tap_if_calibrated(emulator, "Builder Base post-battle/bonus page", (470, 628, 140, 40)).await
            } else if img.map_or(false, is_star_bonus_page_bb) {
                tap_if_calibrated(emulator, "Builder Base Star Bonus page", (465, 533, 150, 50)).await
            } else {
                tap_if_calibrated(emulator, "Star Bonus page", cfg.star_bonus_page_ok).await
            }
        }
        ScreenStep::Logo => {
            tracing::info!("Loading: Supercell logo...");
            Ok(false)
        }
        ScreenStep::Loading => {
            tracing::info!("Loading: progress bar...");
            Ok(false)
        }
        ScreenStep::Unknown => {
            tracing::warn!("Loading: unknown screen, waiting...");
            Ok(false)
        }
    }
}

/// Wait until `detect_screen_in_context` reports `target`, capturing periodically.
pub async fn wait_for_screen_step_in_context(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    target: ScreenStep,
    ctx: ScreenContext,
    timeout: Duration,
) -> Result<Image> {
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + timeout;
    let interval = Duration::from_millis(150);

    loop {
        deadline += crate::control::check_control().await?;
        let img = capture_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;
        if detect_screen_in_context(&analyzer, &img, cfg, ctx) == target {
            return Ok(img);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(XbeModError::Capture(format!(
                "timed out waiting for {:?} ({} ms)",
                target,
                timeout.as_millis()
            )));
        }
        deadline += crate::control::sleep_control(interval).await?;
    }
}

/// Poll every 500ms until [`is_forge_window`] detects `forge_window.png` inside `(500, 125, 90, 60)`,
/// returning `Ok(Some(img))` when visible or `Ok(None)` on timeout.
pub async fn wait_for_forge_window(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<Option<Image>> {
    let interval = Duration::from_millis(500);
    let mut deadline = tokio::time::Instant::now() + timeout;

    loop {
        deadline += crate::control::check_control().await?;
        let img = capture_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;
        if is_forge_window(&img, cfg) {
            return Ok(Some(img));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        deadline += crate::control::sleep_control(interval).await?;
    }
}

/// Wait until `detect_screen` reports `target`, capturing periodically.
pub async fn wait_for_screen_step(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    target: ScreenStep,
    timeout: Duration,
) -> Result<Image> {
    wait_for_screen_step_in_context(
        emulator,
        capture,
        screenshot_path,
        cfg,
        target,
        ScreenContext::All,
        timeout,
    )
    .await
}

/// Outcome of [`wait_for_main_kind`] responsive polling.
#[derive(Debug, Clone)]
pub struct WaitMainKindOutcome {
    /// Captured image once `target` `MainKind` appeared; `None` if `timeout` elapsed.
    pub matched_image: Option<Image>,
    /// Last `ScreenStep` observed (useful to decide whether to retry tapping the boat).
    pub last_step: ScreenStep,
    /// Last `MainKind` observed when `last_step == ScreenStep::MainScreen`.
    pub last_kind: MainKind,
    /// Last captured frame.
    pub last_image: Image,
}

/// Poll responsively every ~200ms until `check_main_screen` detects `target`
/// (`MainKind::Normal` or `MainKind::Builder`), or until `timeout` elapses.
pub async fn wait_for_main_kind(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    target: MainKind,
    timeout: Duration,
) -> Result<WaitMainKindOutcome> {
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + timeout;
    let interval = Duration::from_millis(200);

    loop {
        deadline += crate::control::check_control().await?;
        let img = capture_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;

        let last_kind = check_main_screen(&analyzer, &img, cfg).unwrap_or(MainKind::Unknown);
        let last_step = if last_kind != MainKind::Unknown {
            ScreenStep::MainScreen
        } else {
            detect_screen(&analyzer, &img, cfg)
        };

        if last_kind == target {
            return Ok(WaitMainKindOutcome {
                matched_image: Some(img.clone()),
                last_step,
                last_kind,
                last_image: img,
            });
        }

        if tokio::time::Instant::now() >= deadline {
            return Ok(WaitMainKindOutcome {
                matched_image: None,
                last_step,
                last_kind,
                last_image: img,
            });
        }

        deadline += crate::control::sleep_control(interval).await?;
    }
}

async fn wait_for_pixel_point(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    point: PixelPoint,
    tolerance: u8,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + timeout;
    let interval = Duration::from_millis(150);

    loop {
        deadline += crate::control::check_control().await?;
        let img = capture_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;
        if analyzer.color_at(&img, point.x, point.y, point.color, tolerance) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(XbeModError::Capture(format!(
                "timed out waiting for {} pixel ({},{})={} ({} ms)",
                label,
                point.x,
                point.y,
                hex(point.color),
                timeout.as_millis()
            )));
        }
        deadline += crate::control::sleep_control(interval).await?;
    }
}

/// Open the Profile/Settings modal (from MainScreen) and wait until it is open.
pub async fn open_profile_modal(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(emulator, capture, screenshot_path).await?;
    match detect_screen(&analyzer, &img, cfg) {
        ScreenStep::SettingsModal => return Ok(()),
        ScreenStep::SupercellIdDrawer => {
            if dismiss_screen_step(emulator, ScreenStep::SupercellIdDrawer, cfg).await? {
                wait_for_screen_step(
                    emulator,
                    capture,
                    screenshot_path,
                    cfg,
                    ScreenStep::SettingsModal,
                    timeout,
                )
                .await?;
                return Ok(());
            }
            return Err(XbeModError::Capture(
                "SupercellIdDrawer open and supercell_drawer_close not calibrated".to_string(),
            ));
        }
        ScreenStep::MainScreen => {
            tap_rect_random(emulator, cfg.profile_btn)
                .await
                .map_err(|e| XbeModError::Capture(e.to_string()))?;
            wait_for_screen_step(
                emulator,
                capture,
                screenshot_path,
                cfg,
                ScreenStep::SettingsModal,
                timeout,
            )
            .await?;
            Ok(())
        }
        other => Err(XbeModError::Capture(format!(
            "open_profile_modal: expected MainScreen or SettingsModal, got {:?}",
            other
        ))),
    }
}

/// Open the Profile/Settings modal and ensure the `My Profile` tab is active.
pub async fn open_my_profile_tab(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    open_profile_modal(emulator, capture, screenshot_path, cfg, timeout).await?;
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(emulator, capture, screenshot_path).await?;
    const PROFILE_TAB_CLICK_RECT: Rect = (95, 85, 120, 50);
    if cfg.profile_tab.is_calibrated()
        && !analyzer.color_at(
            &img,
            cfg.profile_tab.x,
            cfg.profile_tab.y,
            cfg.profile_tab.color,
            cfg.tolerance,
        )
    {
        tap_rect_random(emulator, PROFILE_TAB_CLICK_RECT)
            .await
            .map_err(|e| XbeModError::Capture(e.to_string()))?;
        crate::control::sleep_control(Duration::from_millis(350)).await?;
    }
    Ok(())
}

/// Open the Profile/Settings modal and ensure the Settings tab is active.
pub async fn open_settings_tab(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    open_profile_modal(emulator, capture, screenshot_path, cfg, timeout).await?;
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(emulator, capture, screenshot_path).await?;
    if cfg.settings_tab.is_calibrated()
        && !analyzer.color_at(
            &img,
            cfg.settings_tab.x,
            cfg.settings_tab.y,
            cfg.settings_tab.color,
            cfg.tolerance,
        )
    {
        emulator
            .tap(cfg.settings_tab.x as i32, cfg.settings_tab.y as i32)
            .await?;
    }
    Ok(())
}

/// Open the Supercell ID account list drawer (via Settings tab -> Switch Account).
pub async fn open_supercell_id_drawer(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let img = capture_screen(emulator, capture, screenshot_path).await?;
    if detect_screen(&analyzer, &img, cfg) == ScreenStep::SupercellIdDrawer {
        return Ok(());
    }

    open_settings_tab(emulator, capture, screenshot_path, cfg, timeout).await?;

    if cfg.switch_account_btn.is_calibrated() {
        wait_for_pixel_point(
            emulator,
            capture,
            screenshot_path,
            cfg.switch_account_btn,
            cfg.tolerance,
            timeout,
            "switch_account_btn",
        )
        .await?;
    }

    emulator
        .tap(
            cfg.switch_account_btn.x as i32,
            cfg.switch_account_btn.y as i32,
        )
        .await?;

    wait_for_screen_step(
        emulator,
        capture,
        screenshot_path,
        cfg,
        ScreenStep::SupercellIdDrawer,
        timeout,
    )
    .await?;

    Ok(())
}

/// Wait until a Main Screen (`Normal` or `Builder`) is reached:
/// - `check_main_screen` -> returns immediately on hit (with 900ms settle check after obstacles).
/// - `check_obstacles` -> dismisses active obstacles, waits on `Logo`/`Loading`, and on persistent
///   `Unknown` taps safe click-away `(300, 20, 500, 60)` before giving up at `MAX_OBSTACLE_ATTEMPTS`.
pub async fn wait_main_screen_kind(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<MainKind> {
    let analyzer = ColorAnalyzer::new();
    let mut deadline = tokio::time::Instant::now() + timeout;
    let interval = Duration::from_millis(900);
    let mut saw_non_main = false;
    let mut saw_reward_chain = false;
    let mut saved_unknown_problem_crop = false;
    let mut obstacle_attempts = 0usize;
    let mut unknown_streak = 0usize;
    let mut live_replay_waited = Duration::ZERO;
    const MAX_LIVE_REPLAY_WAIT: Duration = Duration::from_secs(240);

    loop {
        deadline += crate::control::check_control().await?;
        let img = capture_screen(emulator, capture, screenshot_path).await?;
        deadline += crate::control::check_control().await?;
        let check = check_screen(&analyzer, &img, cfg);

        if let ScreenCheck::Main(mut kind) = check {
            unknown_streak = 0;
            if saw_non_main {
                let confirm_wait = if saw_reward_chain {
                    Duration::from_millis(2200)
                } else {
                    Duration::from_millis(900)
                };
                deadline += crate::control::sleep_control(confirm_wait).await?;
                let confirm_img = capture_screen(emulator, capture, screenshot_path).await?;
                match check_screen(&analyzer, &confirm_img, cfg) {
                    ScreenCheck::Main(confirmed_kind) => {
                        kind = confirmed_kind;
                    }
                    ScreenCheck::Obstacle(confirm_step) => {
                        tracing::info!(
                            "MainScreen appeared briefly then covered by {:?}; dismissing first...",
                            confirm_step
                        );
                        if matches!(
                            confirm_step,
                            ScreenStep::ChestPage
                                | ScreenStep::ChestPageCollect
                                | ScreenStep::HoggyBank
                                | ScreenStep::HoggyBankCollect
                                | ScreenStep::CardUnpack
                                | ScreenStep::CardUnpackCollect
                                | ScreenStep::StarBonusPage
                                | ScreenStep::SnackPack
                                | ScreenStep::SnackPackCollect
                        ) {
                            saw_reward_chain = true;
                        }
                        if matches!(
                            confirm_step,
                            ScreenStep::Logo | ScreenStep::Loading | ScreenStep::LiveReplay
                        ) {
                            obstacle_attempts = 0;
                        } else {
                            obstacle_attempts += 1;
                        }
                        if confirm_step == ScreenStep::Problem {
                            match handle_problem_popup(emulator, &confirm_img, cfg, !saved_unknown_problem_crop).await? {
                                ProblemAction::WaitedCooldown(d) => {
                                    deadline += d;
                                    saved_unknown_problem_crop = false;
                                }
                                ProblemAction::Idle => saved_unknown_problem_crop = true,
                                ProblemAction::Tapped => saved_unknown_problem_crop = false,
                            }
                        } else {
                            dismiss_screen_step_with_image(emulator, confirm_step, Some(&confirm_img), cfg).await?;
                        }
                        if obstacle_attempts >= MAX_OBSTACLE_ATTEMPTS {
                            let dbg_file = stuck_obstacle_debug_filename();
                            save_screen_debug_overlay_as(&analyzer, &confirm_img, cfg, ScreenCheck::Obstacle(confirm_step), &dbg_file);
                            return Err(XbeModError::Capture(format!(
                                "OBSTACLE_STUCK: gagal mencapai MainScreen setelah {}x obstacle ({:?}); lihat {}/{}",
                                obstacle_attempts, confirm_step, VISION_DEBUG_DIR, dbg_file
                            )));
                        }
                        deadline += crate::control::sleep_control(interval).await?;
                        continue;
                    }
                    ScreenCheck::Unknown => {
                        unknown_streak += 1;
                        obstacle_attempts += 1;
                        if xbemod_common::debug_flags().is_image() {
                            save_screen_debug_overlay(&analyzer, &confirm_img, cfg, ScreenCheck::Unknown);
                        }
                        if obstacle_attempts >= MAX_OBSTACLE_ATTEMPTS {
                            let dbg_file = stuck_obstacle_debug_filename();
                            save_screen_debug_overlay_as(&analyzer, &confirm_img, cfg, ScreenCheck::Unknown, &dbg_file);
                            return Err(XbeModError::Capture(format!(
                                "OBSTACLE_STUCK: screen tetap Unknown setelah {}x percobaan; lihat {}/{}",
                                obstacle_attempts, VISION_DEBUG_DIR, dbg_file
                            )));
                        }
                        deadline += crate::control::sleep_control(Duration::from_millis(1200)).await?;
                        continue;
                    }
                }
            }
            match kind {
                MainKind::Normal => tracing::info!("Main screen detected (normal village); ready."),
                MainKind::Builder => tracing::info!("Main screen detected (builder base); ready."),
                MainKind::Unknown => tracing::info!("Main screen detected (kind unknown); ready."),
            }
            return Ok(kind);
        }

        saw_non_main = true;
        match check {
            ScreenCheck::Obstacle(step) => {
                unknown_streak = 0;
                if step == ScreenStep::LiveReplay {
                    obstacle_attempts = 0;
                    saved_unknown_problem_crop = false;
                    if live_replay_waited == Duration::ZERO
                        || (live_replay_waited.as_secs() % 15 == 0)
                    {
                        tracing::info!(
                            "Live Replay detected: base under attack, waiting to finish ({}s/{}s)...",
                            live_replay_waited.as_secs(),
                            MAX_LIVE_REPLAY_WAIT.as_secs()
                        );
                    }
                    if live_replay_waited < MAX_LIVE_REPLAY_WAIT {
                        let wait_step = Duration::from_secs(3);
                        let slept = crate::control::sleep_control(wait_step).await?;
                        live_replay_waited += wait_step;
                        deadline += wait_step + slept;
                        continue;
                    }
                    tracing::warn!(
                        "Live Replay exceeded wait limit {}s; continuing normal timeout check",
                        MAX_LIVE_REPLAY_WAIT.as_secs()
                    );
                } else if matches!(step, ScreenStep::Logo | ScreenStep::Loading) {
                    obstacle_attempts = 0;
                    saved_unknown_problem_crop = false;
                    dismiss_screen_step_with_image(emulator, step, Some(&img), cfg).await?;
                } else if step == ScreenStep::Problem {
                    match handle_problem_popup(emulator, &img, cfg, !saved_unknown_problem_crop).await? {
                        ProblemAction::WaitedCooldown(d) => {
                            deadline += d;
                            saved_unknown_problem_crop = false;
                        }
                        ProblemAction::Idle => {
                            saved_unknown_problem_crop = true;
                            obstacle_attempts += 1;
                        }
                        ProblemAction::Tapped => {
                            saved_unknown_problem_crop = false;
                            obstacle_attempts += 1;
                        }
                    }
                } else {
                    if matches!(
                        step,
                        ScreenStep::ChestPage
                            | ScreenStep::ChestPageCollect
                            | ScreenStep::HoggyBank
                            | ScreenStep::HoggyBankCollect
                            | ScreenStep::CardUnpack
                            | ScreenStep::CardUnpackCollect
                            | ScreenStep::StarBonusPage
                            | ScreenStep::SnackPack
                            | ScreenStep::SnackPackCollect
                    ) {
                        saw_reward_chain = true;
                    }
                    saved_unknown_problem_crop = false;
                    let acted = dismiss_screen_step_with_image(emulator, step, Some(&img), cfg).await?;
                    if !(step == ScreenStep::BattleCardChoice && !acted)
                        && !(step == ScreenStep::Clouds && !acted)
                    {
                        obstacle_attempts += 1;
                    }
                }
            }
            ScreenCheck::Unknown => {
                saved_unknown_problem_crop = false;
                unknown_streak += 1;
                obstacle_attempts += 1;
                if xbemod_common::debug_flags().is_image() {
                    save_screen_debug_overlay(&analyzer, &img, cfg, ScreenCheck::Unknown);
                }
                if unknown_streak <= 2 {
                    tracing::info!(
                        "Unknown screen (streak={}, attempt={}/{}); waiting 1.5s for transition/animation...",
                        unknown_streak, obstacle_attempts, MAX_OBSTACLE_ATTEMPTS
                    );
                    deadline += crate::control::check_control().await?;
                    if obstacle_attempts < MAX_OBSTACLE_ATTEMPTS {
                        deadline += crate::control::sleep_control(Duration::from_millis(1500)).await?;
                        continue;
                    }
                } else {
                    if unknown_streak % 3 == 0
                        && emulator.dismiss_emulator_ads().await.unwrap_or(false)
                    {
                        deadline += crate::control::sleep_control(Duration::from_millis(800)).await?;
                        continue;
                    }
                    tracing::warn!(
                        "Unknown screen persisten (streak={}, attempt={}/{}); tap safe click-away {:?}...",
                        unknown_streak, obstacle_attempts, MAX_OBSTACLE_ATTEMPTS, UNKNOWN_SAFE_CLICK_RECT
                    );
                    let _ = tap_rect_random(emulator, UNKNOWN_SAFE_CLICK_RECT).await;
                    deadline += crate::control::check_control().await?;
                    if obstacle_attempts < MAX_OBSTACLE_ATTEMPTS {
                        deadline += crate::control::sleep_control(Duration::from_millis(1500)).await?;
                        continue;
                    }
                }
            }
            ScreenCheck::Main(_) => unreachable!(),
        }

        if obstacle_attempts >= MAX_OBSTACLE_ATTEMPTS {
            let dbg_file = stuck_obstacle_debug_filename();
            save_screen_debug_overlay_as(&analyzer, &img, cfg, check, &dbg_file);
            return Err(XbeModError::Capture(format!(
                "OBSTACLE_STUCK: gagal mencapai MainScreen setelah {}x obstacle/unknown ({:?}); cek {}/{}",
                obstacle_attempts, check, VISION_DEBUG_DIR, dbg_file
            )));
        }

        deadline += crate::control::check_control().await?;
        if tokio::time::Instant::now() >= deadline {
            let dbg_file = stuck_obstacle_debug_filename();
            save_screen_debug_overlay_as(&analyzer, &img, cfg, check, &dbg_file);
            return Err(XbeModError::Capture(format!(
                "timed out waiting for main screen ({}s); cek {}/{}",
                timeout.as_secs(), VISION_DEBUG_DIR, dbg_file
            )));
        }
        deadline += crate::control::sleep_control(interval).await?;
    }
}

/// Wait until the main screen is reached, dismissing known popups/modals along the way.
pub async fn wait_main_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    wait_main_screen_kind(emulator, capture, screenshot_path, cfg, timeout)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_vision::ImageBuf;

    fn img_with(points: &[PixelPoint]) -> Image {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        for p in points {
            if p.is_calibrated() {
                img.put_pixel(p.x, p.y, p.color);
            }
        }
        img
    }

    fn img_main_village(cfg: &CoCScreenConfig) -> Image {
        let mut img = img_with(&cfg.main);
        img.put_pixel(cfg.main_top_right.x, cfg.main_top_right.y, cfg.main_top_right.color);
        img.put_pixel(cfg.main_bottom_right.x, cfg.main_bottom_right.y, cfg.main_bottom_right.color);
        for p in &cfg.main_village_attack {
            img.put_pixel(p.x, p.y, p.color);
        }
        img
    }

    fn img_builder_base(cfg: &CoCScreenConfig) -> Image {
        let mut img = img_with(&cfg.main);
        img.put_pixel(cfg.main_top_right.x, cfg.main_top_right.y, cfg.main_top_right.color);
        img.put_pixel(cfg.main_bottom_right.x, cfg.main_bottom_right.y, cfg.main_bottom_right.color);
        for p in &cfg.main_village_attack {
            img.put_pixel(p.x, p.y, p.color);
        }
        for p in &cfg.builder_base_attack {
            img.put_pixel(p.x, p.y, p.color);
        }
        img
    }

    fn synthetic_cfg() -> CoCScreenConfig {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        cfg
    }

    #[test]
    fn detect_each_stage() {
        let cfg = synthetic_cfg();

        let analyzer = ColorAnalyzer::new();

        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.logo), &cfg), ScreenStep::Logo);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.loading), &cfg), ScreenStep::Loading);
        assert_eq!(check_main_screen(&analyzer, &img_main_village(&cfg), &cfg), Some(MainKind::Normal));
        assert_eq!(check_main_screen(&analyzer, &img_builder_base(&cfg), &cfg), Some(MainKind::Builder));
        assert_eq!(detect_screen(&analyzer, &img_main_village(&cfg), &cfg), ScreenStep::MainScreen);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.update_available), &cfg), ScreenStep::UpdateAvailable);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.welcome), &cfg), ScreenStep::Welcome);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.goldpass), &cfg), ScreenStep::GoldPass);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.settings_modal), &cfg), ScreenStep::SettingsModal);

        // Regression: SettingsModal with red [1] badge on Supercell ID Open button (935,155)
        // must detect SettingsModal without colliding with GoldPass or DonateWindow.
        let mut settings_with_badge = img_with(&cfg.settings_modal);
        settings_with_badge.put_pixel(935, 155, Rgba([0xFF, 0x10, 0x10, 255]));
        settings_with_badge.put_pixel(952, 136, Rgba([0x5D, 0x55, 0x52, 255]));
        settings_with_badge.put_pixel(421, 60, Rgba([0x14, 0x19, 0x0A, 255]));
        settings_with_badge.put_pixel(421, 695, Rgba([0x18, 0x1E, 0x0B, 255]));
        assert_eq!(
            detect_screen(&analyzer, &settings_with_badge, &cfg),
            ScreenStep::SettingsModal
        );
        assert_eq!(
            matching_screens(&analyzer, &settings_with_badge, &cfg),
            vec![ScreenStep::SettingsModal]
        );
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.snackpack), &cfg), ScreenStep::SnackPack);
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.snackpack_collect), &cfg),
            ScreenStep::SnackPackCollect
        );
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.problem), &cfg), ScreenStep::Problem);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.problem_pie), &cfg), ScreenStep::Problem);
        assert_eq!(detect_screen(&analyzer, &img_with(&cfg.chestpage), &cfg), ScreenStep::ChestPage);
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.chestpage_collect), &cfg),
            ScreenStep::ChestPageCollect
        );

        let mut chest_both = img_with(&cfg.chestpage);
        for p in &cfg.chestpage_collect {
            chest_both.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &chest_both, &cfg), ScreenStep::ChestPageCollect);

        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.settings_modal), &cfg),
            ScreenStep::SettingsModal
        );

        // Dark profile header pixels (which match `problem`) must not hijack `SettingsModal`.
        let mut profile_dark_over_settings = img_with(&cfg.settings_modal);
        profile_dark_over_settings.put_pixel(335, 305, Rgba([0x11, 0x0D, 0x0D, 255]));
        profile_dark_over_settings.put_pixel(750, 305, Rgba([0x0F, 0x0C, 0x0A, 255]));
        assert_eq!(
            detect_screen(&analyzer, &profile_dark_over_settings, &cfg),
            ScreenStep::SettingsModal
        );

        // Problem popup over dimmed background must beat `DonateWindow` dark pixels.
        let mut problem_over_dimmed = img_with(&cfg.problem_pie);
        problem_over_dimmed.put_pixel(421, 60, Rgba([0x0C, 0x11, 0x0A, 255]));
        problem_over_dimmed.put_pixel(421, 695, Rgba([0x12, 0x12, 0x0C, 255]));
        assert_eq!(
            detect_screen(&analyzer, &problem_over_dimmed, &cfg),
            ScreenStep::Problem
        );

        // SupercellIdDrawer must take priority even if SettingsModal pixel is still visible.
        let mut sc_over_settings = img_with(&cfg.settings_modal);
        for p in &cfg.supercell_drawer {
            if p.is_calibrated() {
                sc_over_settings.put_pixel(p.x, p.y, p.color);
            }
        }
        assert_eq!(
            detect_screen(&analyzer, &sc_over_settings, &cfg),
            ScreenStep::SupercellIdDrawer
        );

        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.builder_menu), &cfg),
            ScreenStep::BuilderMenu
        );

        // UpgradeWindow must take priority over BuilderMenu.
        let mut upgrade_over_builder = img_with(&cfg.builder_menu);
        for p in &cfg.upgrade_window {
            upgrade_over_builder.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(
            detect_screen(&analyzer, &upgrade_over_builder, &cfg),
            ScreenStep::UpgradeWindow
        );

        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.chat_drawer), &cfg),
            ScreenStep::ChatDrawer
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.request_window), &cfg),
            ScreenStep::RequestWindow
        );

        // Uncalibrated badge returns None; calibrated badge returns Some(true/false).
        let mut uncal_cfg = cfg.clone();
        uncal_cfg.chat_new_badge = [PixelPoint::todo(0, 0), PixelPoint::todo(0, 0)];
        assert_eq!(has_new_chat_badge(&analyzer, &img_with(&uncal_cfg.main), &uncal_cfg), None);
        let mut badge_cfg = cfg.clone();
        badge_cfg.chat_new_badge = [
            PixelPoint::rgb(92, 355, 0xC9, 0x19, 0x36), //C91936
            PixelPoint::todo(0, 0),
        ];
        badge_cfg.donate_window = [
            PixelPoint::rgb(540, 120, 0x86, 0x79, 0x73),
            PixelPoint::todo(0, 0),
        ];
        assert_eq!(has_new_chat_badge(&analyzer, &img_with(&cfg.main), &badge_cfg), Some(false));
        assert_eq!(
            has_new_chat_badge(&analyzer, &img_with(&badge_cfg.chat_new_badge), &badge_cfg),
            Some(true)
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&badge_cfg.donate_window), &badge_cfg),
            ScreenStep::DonateWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.left_chat_popup), &cfg),
            ScreenStep::LeftChatPopup
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.left_chat_popup_gatcha), &cfg),
            ScreenStep::LeftChatPopupGatcha
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.globalchat_drawer), &cfg),
            ScreenStep::GlobalChatDrawer
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.shop_window), &cfg),
            ScreenStep::ShopWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.shop_window_bb), &cfg),
            ScreenStep::ShopWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.battle_card_choice), &cfg),
            ScreenStep::BattleCardChoice
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.battle_card_choice_victory), &cfg),
            ScreenStep::BattleCardChoice
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.attack_page), &cfg),
            ScreenStep::AttackPage
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.return_home), &cfg),
            ScreenStep::ReturnHome
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.post_defense), &cfg),
            ScreenStep::PostDefense
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.star_bonus_page), &cfg),
            ScreenStep::StarBonusPage
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.event_window), &cfg),
            ScreenStep::EventWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.dailychallenge_window), &cfg),
            ScreenStep::DailyChallengeWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.boost_supertroop_window), &cfg),
            ScreenStep::BoostSupertroopWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.trader_window), &cfg),
            ScreenStep::TraderWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.clangames_window), &cfg),
            ScreenStep::ClanGamesWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.multiplayer_window), &cfg),
            ScreenStep::MultiplayerWindow
        );
        assert_eq!(
            detect_screen(
                &analyzer,
                &img_with(&[
                    PixelPoint::rgb(290, 560, 0x9D, 0x9D, 0x9D),
                    cfg.multiplayer_window[1],
                ]),
                &cfg
            ),
            ScreenStep::MultiplayerWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.army_overview_window), &cfg),
            ScreenStep::ArmyOverviewWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.start_attack_window), &cfg),
            ScreenStep::StartAttackWindow
        );
        assert_eq!(
            detect_screen(&analyzer, &img_with(&cfg.magic_item_window), &cfg),
            ScreenStep::MagicItemWindow
        );

        let mut mode_cfg = cfg.clone();
        mode_cfg.main_mode = PixelPoint::rgb(1060, 60, 0xB8, 0x30, 0xD1);
        mode_cfg.builder_mode = PixelPoint::rgb(1060, 60, 0xA7, 0x44, 0xF5);
        let mut main_img = img_with(&mode_cfg.main);
        main_img.put_pixel(mode_cfg.main_mode.x, mode_cfg.main_mode.y, mode_cfg.main_mode.color);
        assert_eq!(detect_main_kind(&analyzer, &main_img, &mode_cfg), MainKind::Normal);

        let mut builder_img = img_with(&mode_cfg.main);
        builder_img.put_pixel(mode_cfg.builder_mode.x, mode_cfg.builder_mode.y, mode_cfg.builder_mode.color);
        assert_eq!(detect_main_kind(&analyzer, &builder_img, &mode_cfg), MainKind::Builder);

        let unknown = ImageBuf::from_pixel(1080, 760, Rgba([1, 2, 3, 255]));
        assert_eq!(detect_screen(&analyzer, &unknown, &cfg), ScreenStep::Unknown);
    }

    #[test]
    fn uncalibrated_placeholders_never_match() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let all_black = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        assert!(!is_battle_card_choice(&analyzer, &all_black, &cfg));
        assert!(!is_army_overview_window(&analyzer, &all_black, &cfg));
        assert_eq!(detect_screen(&analyzer, &all_black, &cfg), ScreenStep::Unknown);
    }

    #[test]
    fn tolerance_allows_drift() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let mut img = img_main_village(&cfg);
        for p in &cfg.main {
            let c = p.color;
            img.put_pixel(p.x, p.y, Rgba([c[0].saturating_add(5), c[1], c[2], 255]));
        }
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::MainScreen);

        // BuilderMenu over MainScreen must NOT pass check_main_screen and must fall into check_obstacles.
        let mut main_with_builder_menu = img_main_village(&cfg);
        for p in &cfg.builder_menu {
            main_with_builder_menu.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(check_main_screen(&analyzer, &main_with_builder_menu, &cfg), None);
        assert_eq!(check_obstacles(&analyzer, &main_with_builder_menu, &cfg), ScreenStep::BuilderMenu);

        // ChatDrawer with brownish/dark pixels near problem_pie must detect ChatDrawer without colliding with Problem.
        let mut chat_img = img_with(&cfg.chat_drawer);
        chat_img.put_pixel(355, 305, Rgba([0x34, 0x30, 0x2E, 255]));
        chat_img.put_pixel(750, 305, Rgba([0x53, 0x36, 0x34, 255]));
        assert_eq!(check_obstacles(&analyzer, &chat_img, &cfg), ScreenStep::ChatDrawer);
        assert_eq!(matching_screens(&analyzer, &chat_img, &cfg), vec![ScreenStep::ChatDrawer]);
    }

    #[test]
    fn attack_page_not_hijacked_by_globalchat_scenery_pixels() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let mut img = img_with(&cfg.attack_page);
        for p in &cfg.globalchat_drawer {
            img.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::AttackPage);
    }

    #[test]
    fn screen_context_filters_non_relevant_stages() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let chat = img_with(&cfg.globalchat_drawer);
        assert_eq!(
            detect_screen_in_context(&analyzer, &chat, &cfg, ScreenContext::Attack),
            ScreenStep::Unknown
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &chat, &cfg, ScreenContext::ClanChat),
            ScreenStep::GlobalChatDrawer
        );
        let atk = img_with(&cfg.attack_page);
        assert_eq!(
            detect_screen_in_context(&analyzer, &atk, &cfg, ScreenContext::Attack),
            ScreenStep::AttackPage
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &atk, &cfg, ScreenContext::ClanChat),
            ScreenStep::Unknown
        );
    }

    #[test]
    fn live_replay_detected_via_template_only() {
        let mut cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([90, 120, 70, 255]));
        assert!(!is_live_replay(&img, &cfg));

        let Some(tmpl) = loaded_screen_templates().get("live_replay") else {
            return;
        };
        let (rx, ry, _, _) = screen_template_roi("live_replay").unwrap();
        for ty in 0..tmpl.image.height() {
            for tx in 0..tmpl.image.width() {
                let p = *tmpl.image.get_pixel(tx, ty);
                img.put_pixel(rx as u32 + tx, ry as u32 + ty, p);
            }
        }

        // Disabled when use_screen_templates = false
        assert!(!is_live_replay(&img, &cfg));
        cfg.use_screen_templates = true;
        assert!(is_live_replay(&img, &cfg));
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::LiveReplay);
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Village),
            ScreenStep::LiveReplay
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Attack),
            ScreenStep::Unknown
        );
    }

    #[test]
    fn star_bonus_page_bb_detected_with_blue_panel_and_green_okay() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 70, 55, 255]));
        assert!(!is_star_bonus_page_bb(&img));

        for y in 250u32..360 {
            for x in 180u32..340 {
                img.put_pixel(x, y, Rgba([36, 57, 161, 255]));
            }
            for x in 720u32..860 {
                img.put_pixel(x, y, Rgba([36, 57, 161, 255]));
            }
        }
        for y in 160u32..200 {
            for x in 420u32..660 {
                img.put_pixel(x, y, Rgba([245, 245, 245, 255]));
            }
        }
        for y in 532u32..586 {
            for x in 462u32..618 {
                img.put_pixel(x, y, Rgba([160, 220, 95, 255]));
            }
        }

        assert!(is_star_bonus_page_bb(&img));
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::StarBonusPage);
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Village),
            ScreenStep::StarBonusPage
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Attack),
            ScreenStep::Unknown
        );
    }

    #[test]
    fn upgrade_window_bb_lab_detected_and_has_separate_roi() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([40, 70, 55, 255]));
        for p in &cfg.upgrade_window_bb_lab {
            img.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::UpgradeWindow);
        assert_eq!(
            screen_template_roi("upgrade_window_bb_lab"),
            Some((925, 615, 70, 60))
        );
        assert_eq!(
            screen_template_roi("upgrade_window_bb"),
            Some((890, 75, 60, 60))
        );
    }

    #[test]
    fn battle_card_choice_variants_have_separate_rois() {
        let mid_roi = screen_template_roi("battle_card_choice").unwrap();
        let vic_roi = screen_template_roi("battle_card_choice_victory").unwrap();
        assert_ne!(mid_roi, vic_roi);
        assert!(vic_roi.1 > mid_roi.1);
    }

    #[test]
    fn verify_template_in_rect_matches_pattern_and_rejects_blank() {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([20, 20, 20, 255]));
        let mut patch = ImageBuf::from_pixel(30, 30, Rgba([40, 40, 40, 255]));
        for y in 6..24u32 {
            for x in 6..24u32 {
                let c = if (x + y) % 2 == 0 {
                    Rgba([230, 60, 40, 255])
                } else {
                    Rgba([255, 220, 80, 255])
                };
                patch.put_pixel(x, y, c);
                img.put_pixel(10 + x, 590 + y, c);
            }
        }
        let tmpl = Template::from_image(patch).with_scales(vec![1.0]);
        let roi = screen_template_roi("attack_page").unwrap();
        assert!(verify_template_in_rect(&img, &tmpl, roi, 0.85, "attack_page"));

        let blank = ImageBuf::from_pixel(1080, 760, Rgba([20, 20, 20, 255]));
        assert!(!verify_template_in_rect(&blank, &tmpl, roi, 0.85, "attack_page"));
    }

    #[test]
    fn middle_builder_tunnel_roi_matches_spec() {
        assert_eq!(
            screen_template_roi("middle_builder_tunnel"),
            Some((175, 260, 560, 350))
        );
    }

    #[test]
    fn detect_village_edit_mode_bb_and_main_and_rois() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();

        let bb_img = img_with(&cfg.village_edit_mode_bb);
        assert_eq!(detect_screen(&analyzer, &bb_img, &cfg), ScreenStep::VillageEditModeBb);
        assert_eq!(screen_template_roi("village_edit_mode_bb"), Some((560, 10, 85, 75)));
        assert_eq!(cfg.village_edit_mode_bb_close, (1010, 25, 40, 40));

        let main_img = img_with(&cfg.village_edit_mode_main);
        assert_eq!(detect_screen(&analyzer, &main_img, &cfg), ScreenStep::VillageEditModeMain);
        assert_eq!(screen_template_roi("village_edit_mode_main"), Some((300, 675, 100, 70)));
        assert_eq!(cfg.village_edit_mode_main_close, (1010, 25, 40, 40));
    }

    #[test]
    fn detect_raid_weekend_result_and_roi() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let img = img_with(&cfg.raid_weekend_result);
        assert_eq!(
            screen_template_roi("raid_weekend_result"),
            Some((80, 380, 70, 60))
        );
        assert_eq!(
            detect_screen(&analyzer, &img, &cfg),
            ScreenStep::RaidWeekendResult
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Village),
            ScreenStep::RaidWeekendResult
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Attack),
            ScreenStep::Unknown
        );
        assert_eq!(cfg.raid_weekend_result_ok, (965, 45, 40, 40));
    }

    #[test]
    fn detect_welcomback_reward_and_roi() {
        let cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();
        let img = img_with(&cfg.welcomback_reward);
        assert_eq!(
            screen_template_roi("welcomback_reward"),
            Some((600, 120, 60, 50))
        );
        assert_eq!(
            detect_screen(&analyzer, &img, &cfg),
            ScreenStep::WelcombackReward
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Village),
            ScreenStep::WelcombackReward
        );
        assert_eq!(
            detect_screen_in_context(&analyzer, &img, &cfg, ScreenContext::Attack),
            ScreenStep::Unknown
        );
        assert_eq!(cfg.welcomback_reward_close, (935, 120, 40, 40));
        assert_eq!(cfg.welcomback_reward_claim_rect, (100, 280, 830, 300));
    }

    #[test]
    fn dailychallenge_beats_post_defense_and_live_replay() {
        let mut cfg = synthetic_cfg();
        let analyzer = ColorAnalyzer::new();

        // DailyChallenge pixels + matching post_defense pixels must resolve to DailyChallengeWindow.
        let mut img = img_with(&cfg.dailychallenge_window);
        for p in &cfg.post_defense {
            img.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::DailyChallengeWindow);

        // Even if live_replay template happens to match on top, DailyChallengeWindow must win.
        if let (Some(dc_tmpl), Some(lr_tmpl)) = (
            loaded_screen_templates().get("dailychallenge_window"),
            loaded_screen_templates().get("live_replay"),
        ) {
            let (dx, dy) = (24i32, 30i32);
            for ty in 0..dc_tmpl.image.height() {
                for tx in 0..dc_tmpl.image.width() {
                    img.put_pixel(dx as u32 + tx, dy as u32 + ty, *dc_tmpl.image.get_pixel(tx, ty));
                }
            }
            let (rx, ry, _, _) = screen_template_roi("live_replay").unwrap();
            for ty in 0..lr_tmpl.image.height() {
                for tx in 0..lr_tmpl.image.width() {
                    img.put_pixel(rx as u32 + tx, ry as u32 + ty, *lr_tmpl.image.get_pixel(tx, ty));
                }
            }
            cfg.use_screen_templates = true;
            assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::DailyChallengeWindow);
        }
    }

    #[test]
    fn problem_kind_name_mapping() {
        assert_eq!(problem_kind_from_template_name("update"), Some(ProblemKind::Update));
        assert_eq!(problem_kind_from_template_name("update_required_2"), Some(ProblemKind::Update));
        assert_eq!(problem_kind_from_template_name("another_device"), Some(ProblemKind::AnotherDevice));
        assert_eq!(problem_kind_from_template_name("anyone_there"), Some(ProblemKind::AnyoneThere));
        assert_eq!(problem_kind_from_template_name("anyone_here"), Some(ProblemKind::AnyoneThere));
        assert_eq!(problem_kind_from_template_name("connection_lost"), Some(ProblemKind::ConnectionLost));
        assert_eq!(problem_kind_from_template_name("out_of_sync"), Some(ProblemKind::OutOfSync));
        assert_eq!(problem_kind_from_template_name("reload"), Some(ProblemKind::Dismissible));
        assert_eq!(problem_kind_from_template_name("review"), Some(ProblemKind::RateReview));
        assert_eq!(problem_kind_from_template_name("rate_review"), Some(ProblemKind::RateReview));
        assert_eq!(problem_kind_from_template_name("random_other"), None);
    }

    #[test]
    fn problem_classify_uncalibrated_rect_is_unknown() {
        let cfg = CoCScreenConfig::default();
        let img = ImageBuf::from_pixel(1080, 760, Rgba([0x1C, 0x1B, 0x1B, 255]));
        let cls = classify_problem_kind(&img, &cfg);
        assert_eq!(cls.kind, ProblemKind::Unknown);
    }

    #[test]
    fn problem_classify_cropped_template_matches_exact_kind() {
        let tmp = std::env::temp_dir().join(format!(
            "xbemod_problem_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([0x1C, 0x1B, 0x1B, 255]));
        for y in 300u32..340u32 {
            for x in 400u32..480u32 {
                let v = (((x - 400) * 13 + (y - 300) * 29) % 256) as u8;
                img.put_pixel(x, y, Rgba([v, 255u8.wrapping_sub(v), v / 2, 255]));
            }
        }
        let crop = crop_problem_image(&img, (400, 300, 80, 40)).unwrap();
        crop.save(tmp.join("update.png")).unwrap();

        let mut cfg = CoCScreenConfig::default();
        cfg.problem_crop_rect = (400, 300, 80, 40);

        let cls = classify_problem_kind_in_dir(&img, &cfg, &tmp);
        assert_eq!(cls.kind, ProblemKind::Update);
        assert!(cls.confidence >= cfg.problem_match_confidence);

        let blank = ImageBuf::from_pixel(1080, 760, Rgba([0x1C, 0x1B, 0x1B, 255]));
        let cls_blank = classify_problem_kind_in_dir(&blank, &cfg, &tmp);
        assert_eq!(cls_blank.kind, ProblemKind::Unknown);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn main_kind_shield_template_detection() {
        let tmp = std::env::temp_dir().join(format!(
            "xbemod_shield_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let mut tmpl_img = ImageBuf::from_pixel(18, 12, Rgba([0, 0, 0, 255]));
        for y in 0..12u32 {
            for x in 0..18u32 {
                let r = (((x * 19 + y * 31) % 200) + 30) as u8;
                let g = (((x * 11 + y * 43) % 200) + 30) as u8;
                let b = (((x * 23 + y * 17) % 200) + 30) as u8;
                tmpl_img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
        tmpl_img.save(tmp.join("shield.png")).unwrap();

        let cfg = CoCScreenConfig::default();
        let analyzer = ColorAnalyzer::new();

        // Row 4 (< TH7)
        let mut row4 = img_with(&cfg.main);
        image::imageops::overlay(&mut row4, &tmpl_img, 1045, 152);
        assert_eq!(detect_main_kind_in_dir(&analyzer, &row4, &cfg, &tmp), MainKind::Normal);

        // Row 5 (>= TH7)
        let mut row5 = img_with(&cfg.main);
        image::imageops::overlay(&mut row5, &tmpl_img, 1045, 198);
        assert_eq!(detect_main_kind_in_dir(&analyzer, &row5, &cfg, &tmp), MainKind::Normal);

        // Builder Base (no shield in ROI, fallback to builder_base_attack)
        let mut builder = img_with(&cfg.main);
        for p in &cfg.builder_base_attack {
            builder.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_main_kind_in_dir(&analyzer, &builder, &cfg, &tmp), MainKind::Builder);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod surrender_and_bb_bonus_tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn confirm_surrender_matches_main_and_bb_dimmed_bg_without_break_shield_false_positive() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();

        // Main Village dimmed Surrender
        let mut mv = RgbaImage::from_pixel(1080, 760, Rgba([10, 10, 10, 255]));
        mv.put_pixel(660, 495, Rgba([0x6D, 0xBC, 0x20, 255]));
        mv.put_pixel(405, 495, Rgba([0xDB, 0x4F, 0x22, 255]));
        mv.put_pixel(24, 610, Rgba([0x68, 0x07, 0x07, 255]));
        mv.put_pixel(1065, 31, Rgba([0x80, 0x80, 0x1F, 255]));
        assert_eq!(
            detect_screen_in_context(&analyzer, &mv, &cfg, ScreenContext::Attack),
            ScreenStep::ConfirmSurrenderWindow
        );

        // Builder Base dimmed Surrender
        let mut bb = RgbaImage::from_pixel(1080, 760, Rgba([11, 25, 23, 255]));
        bb.put_pixel(660, 495, Rgba([0x6D, 0xBC, 0x20, 255]));
        bb.put_pixel(405, 495, Rgba([0xDB, 0x4F, 0x22, 255]));
        bb.put_pixel(24, 570, Rgba([0x77, 0x2F, 0x30, 255]));
        assert_eq!(
            detect_screen_in_context(&analyzer, &bb, &cfg, ScreenContext::Attack),
            ScreenStep::ConfirmSurrenderWindow
        );

        // Break Shield (no dimmed End Battle button) stays OkCancelPage
        let mut brk = RgbaImage::from_pixel(1080, 760, Rgba([20, 30, 40, 255]));
        brk.put_pixel(660, 495, Rgba([0x6D, 0xBC, 0x20, 255]));
        brk.put_pixel(405, 495, Rgba([0xDB, 0x4F, 0x22, 255]));
        assert_eq!(
            detect_screen_in_context(&analyzer, &brk, &cfg, ScreenContext::Attack),
            ScreenStep::OkCancelPage
        );
    }

    #[test]
    fn bb_post_battle_modal_green_btn_detects_lower_button_with_black_bar() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();

        let mut img = RgbaImage::from_pixel(1080, 760, Rgba([22, 36, 73, 255]));
        for y in 690..760 {
            for x in 0..1080 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        for y in 625..670 {
            for x in 460..620 {
                img.put_pixel(x, y, Rgba([0x8B, 0xD4, 0x3B, 255]));
            }
        }
        assert!(is_bb_post_battle_modal_green_btn(&img));
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::StarBonusPage);
    }

    #[test]
    fn detects_bb_attack_page_and_bb_return_home() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();

        let mut atk = RgbaImage::from_pixel(1080, 760, Rgba([30, 40, 30, 255]));
        for y in 556..584 {
            for x in 22..132 {
                atk.put_pixel(x, y, Rgba([0xD0, 0x0D, 0x0D, 255]));
            }
        }
        atk.put_pixel(30, 580, Rgba([0xCF, 0x0D, 0x0D, 255]));
        atk.put_pixel(566, 51, Rgba([0xFF, 0xFF, 0xFF, 255]));
        assert_eq!(detect_screen(&analyzer, &atk, &cfg), ScreenStep::AttackPageBb);

        let mut rh = RgbaImage::from_pixel(1080, 760, Rgba([20, 25, 35, 255]));
        for y in 648..692 {
            for x in 430..580 {
                rh.put_pixel(x, y, Rgba([0x6D, 0xBB, 0x20, 255]));
            }
        }
        rh.put_pixel(470, 645, Rgba([0x88, 0xD4, 0x3B, 255]));
        rh.put_pixel(786, 470, Rgba([0xFF, 0xDB, 0x47, 255]));
        assert_eq!(detect_screen(&analyzer, &rh, &cfg), ScreenStep::ReturnHomeBb);

        // Fallback path when BB stage pixels are uncalibrated.
        let mut cfg_fb = cfg;
        cfg_fb.attack_page_bb = [PixelPoint::todo(0, 0); 2];
        cfg_fb.return_home_bb = [PixelPoint::todo(0, 0); 2];

        let mut atk_fb = RgbaImage::from_pixel(1080, 760, Rgba([30, 40, 30, 255]));
        for y in 556..584 {
            for x in 22..132 {
                atk_fb.put_pixel(x, y, Rgba([0xD0, 0x0D, 0x0D, 255]));
            }
        }
        assert_eq!(detect_screen(&analyzer, &atk_fb, &cfg_fb), ScreenStep::AttackPageBb);

        let mut rh_fb = RgbaImage::from_pixel(1080, 760, Rgba([20, 25, 35, 255]));
        for y in 648..692 {
            for x in 430..580 {
                rh_fb.put_pixel(x, y, Rgba([0x6D, 0xBB, 0x20, 255]));
            }
        }
        assert_eq!(detect_screen(&analyzer, &rh_fb, &cfg_fb), ScreenStep::ReturnHomeBb);
    }

    #[test]
    fn return_home_bb_does_not_collide_with_star_bonus() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();

        let mut rh = RgbaImage::from_pixel(1080, 760, Rgba([22, 36, 73, 255]));
        for y in 690..760 {
            for x in 0..1080 {
                rh.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        for y in 625..670 {
            for x in 460..620 {
                rh.put_pixel(x, y, Rgba([0x8B, 0xD4, 0x3B, 255]));
            }
        }
        rh.put_pixel(470, 645, Rgba([0x8B, 0xD4, 0x3B, 255]));
        rh.put_pixel(786, 470, Rgba([0xFF, 0xDB, 0x47, 255]));

        assert_eq!(detect_screen(&analyzer, &rh, &cfg), ScreenStep::ReturnHomeBb);
        let hits = matching_screens(&analyzer, &rh, &cfg);
        assert!(hits.contains(&ScreenStep::ReturnHomeBb));
        assert!(!hits.contains(&ScreenStep::StarBonusPage));
    }

    #[test]
    fn hoggy_bank_and_card_unpack_detected_with_collect_priority() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();
        let make_img = |pts: &[PixelPoint]| {
            let mut img = RgbaImage::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
            for p in pts {
                img.put_pixel(p.x, p.y, p.color);
            }
            img
        };

        assert_eq!(detect_screen(&analyzer, &make_img(&cfg.hoggy_bank), &cfg), ScreenStep::HoggyBank);
        assert_eq!(detect_screen(&analyzer, &make_img(&cfg.hoggy_bank_collect), &cfg), ScreenStep::HoggyBankCollect);
        let mut hb_both = make_img(&cfg.hoggy_bank);
        for p in &cfg.hoggy_bank_collect {
            hb_both.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &hb_both, &cfg), ScreenStep::HoggyBankCollect);

        assert_eq!(detect_screen(&analyzer, &make_img(&cfg.card_unpack), &cfg), ScreenStep::CardUnpack);
        assert_eq!(detect_screen(&analyzer, &make_img(&cfg.card_unpack_collect), &cfg), ScreenStep::CardUnpackCollect);
        let mut cu_both = make_img(&cfg.card_unpack);
        for p in &cfg.card_unpack_collect {
            cu_both.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &cu_both, &cfg), ScreenStep::CardUnpackCollect);
    }

    #[test]
    fn clouds_detected_without_post_defense_or_left_chat_popup_collision() {
        let mut cfg = CoCScreenConfig::default();
        cfg.use_screen_templates = false;
        let analyzer = ColorAnalyzer::new();

        // 1. Clouds only (no Return Home button yet)
        let mut img_only = RgbaImage::from_pixel(1080, 760, Rgba([0xFF, 0xFF, 0xFF, 255]));
        assert_eq!(detect_screen(&analyzer, &img_only, &cfg), ScreenStep::Clouds);
        assert!(!is_clouds_return_home_visible(&analyzer, &img_only, &cfg));
        assert_eq!(
            matching_screens(&analyzer, &img_only, &cfg),
            vec![ScreenStep::Clouds]
        );

        // 2. Clouds with Return Home button visible
        img_only.put_pixel(25, 640, Rgba([0xD7, 0xCB, 0x9F, 255]));
        img_only.put_pixel(120, 640, Rgba([0xD7, 0xCB, 0x9F, 255]));
        assert_eq!(detect_screen(&analyzer, &img_only, &cfg), ScreenStep::Clouds);
        assert!(is_clouds_return_home_visible(&analyzer, &img_only, &cfg));
        assert_eq!(
            detect_screen_in_context(&analyzer, &img_only, &cfg, ScreenContext::Attack),
            ScreenStep::Clouds
        );
        assert_eq!(
            matching_screens(&analyzer, &img_only, &cfg),
            vec![ScreenStep::Clouds]
        );
    }
}

// --- Clan Capital Screen Detectors & Helpers ---

pub const CLAN_CAPITAL_MEDAL_ROI: Rect = (1010, 75, 65, 60);
pub const CLAN_CAPITAL_RETURN_HOME_ROI: Rect = (25, 640, 94, 95);
pub const CAPITAL_RAID_RETURN_ROI: Rect = (25, 640, 94, 95);
pub const ATTACK_PAGE_CAPITAL_SURRENDER_ROI: Rect = (20, 585, 115, 35);
pub const RETURN_MAP_CAPITAL_ROI: Rect = (460, 630, 160, 55);
pub const NEXT_RAID_CAPITAL_ROI: Rect = (565, 240, 100, 75);

fn resolve_capital_template(file: &str) -> PathBuf {
    let local = Path::new("assets").join("templates").join("capital").join(file);
    if xbemod_vision::assets::exists(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("templates")
            .join("capital")
            .join(file)
    }
}

fn loaded_capital_medal_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_capital_template("cc_medal.png")).ok()).as_ref()
}


fn loaded_capital_return_to_capital_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_capital_template("return_to_capital.png")).ok()).as_ref()
}

fn resolve_screen_template(file: &str) -> PathBuf {
    let local = Path::new("assets").join("templates").join("screens").join(file);
    if xbemod_vision::assets::exists(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("templates")
            .join("screens")
            .join(file)
    }
}

fn loaded_capital_end_battle_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_screen_template("attack_page.png")).ok()).as_ref()
}

fn loaded_capital_surrender_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_screen_template("attack_page_surrender.png")).ok()).as_ref()
}

fn loaded_capital_return_map_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_capital_template("return_map_capital.png")).ok()).as_ref()
}

pub fn is_clan_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> bool {
    let pxs = [PixelPoint::rgb(81, 651, 0xB8, 0x48, 0x27), PixelPoint::rgb(1040, 35, 0xB7, 0x19, 0xE0)];
    if !all_match(analyzer, img, &pxs, 35) { return false; }
    let Some(tmpl) = loaded_capital_medal_template() else { return false; };
    verify_template_in_rect(img, tmpl, CLAN_CAPITAL_MEDAL_ROI, 0.80, "cc_medal")
}

pub fn probe_clan_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> (bool, bool, Option<f32>) {
    let pxs = [PixelPoint::rgb(81, 651, 0xB8, 0x48, 0x27), PixelPoint::rgb(1040, 35, 0xB7, 0x19, 0xE0)];
    let ok0 = analyzer.color_at(img, pxs[0].x, pxs[0].y, pxs[0].color, 35);
    let ok1 = analyzer.color_at(img, pxs[1].x, pxs[1].y, pxs[1].color, 35);
    let conf = loaded_capital_medal_template().and_then(|t| {
        TemplateMatcher { min_confidence: 0.0, ..Default::default() }
            .find_best_region(img, t, (CLAN_CAPITAL_MEDAL_ROI.0, CLAN_CAPITAL_MEDAL_ROI.1, CLAN_CAPITAL_MEDAL_ROI.0 + CLAN_CAPITAL_MEDAL_ROI.2 as i32, CLAN_CAPITAL_MEDAL_ROI.1 + CLAN_CAPITAL_MEDAL_ROI.3 as i32))
            .map(|m| m.confidence)
    });
    (ok0, ok1, conf)
}

pub fn is_capital_raid_map(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> bool {
    let pxs = [PixelPoint::rgb(230, 75, 0x94, 0x6F, 0x67), PixelPoint::rgb(810, 75, 0x94, 0x6F, 0x67)];
    if !all_match(analyzer, img, &pxs, 35) { return false; }
    let Some(tmpl) = loaded_capital_return_to_capital_template() else { return false; };
    verify_template_in_rect(img, tmpl, CAPITAL_RAID_RETURN_ROI, 0.80, "return_to_capital")
}

pub fn probe_capital_raid_map(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> (bool, bool, Option<f32>) {
    let pxs = [PixelPoint::rgb(230, 75, 0x94, 0x6F, 0x67), PixelPoint::rgb(810, 75, 0x94, 0x6F, 0x67)];
    let ok0 = analyzer.color_at(img, pxs[0].x, pxs[0].y, pxs[0].color, 35);
    let ok1 = analyzer.color_at(img, pxs[1].x, pxs[1].y, pxs[1].color, 35);
    let conf = loaded_capital_return_to_capital_template().and_then(|t| {
        TemplateMatcher { min_confidence: 0.0, ..Default::default() }
            .find_best_region(img, t, (CAPITAL_RAID_RETURN_ROI.0, CAPITAL_RAID_RETURN_ROI.1, CAPITAL_RAID_RETURN_ROI.0 + CAPITAL_RAID_RETURN_ROI.2 as i32, CAPITAL_RAID_RETURN_ROI.1 + CAPITAL_RAID_RETURN_ROI.3 as i32))
            .map(|m| m.confidence)
    });
    (ok0, ok1, conf)
}

pub fn is_attack_page_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> bool {
    let pxs = [PixelPoint::rgb(29, 121, 0xAA, 0x0C, 0xD3), PixelPoint::rgb(1044, 99, 0x92, 0xB3, 0xCC)];
    if !all_match(analyzer, img, &pxs, 35) { return false; }
    let end_ok = loaded_capital_end_battle_template()
        .map(|tmpl| verify_template_in_rect(img, tmpl, ATTACK_PAGE_CAPITAL_SURRENDER_ROI, 0.80, "attack_page"))
        .unwrap_or(false);
    if end_ok {
        return true;
    }
    loaded_capital_surrender_template()
        .map(|tmpl| verify_template_in_rect(img, tmpl, ATTACK_PAGE_CAPITAL_SURRENDER_ROI, 0.80, "attack_page_surrender"))
        .unwrap_or(false)
}

pub fn probe_attack_page_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> (bool, bool, Option<f32>) {
    let pxs = [PixelPoint::rgb(29, 121, 0xAA, 0x0C, 0xD3), PixelPoint::rgb(1044, 99, 0x92, 0xB3, 0xCC)];
    let ok0 = analyzer.color_at(img, pxs[0].x, pxs[0].y, pxs[0].color, 35);
    let ok1 = analyzer.color_at(img, pxs[1].x, pxs[1].y, pxs[1].color, 35);
    let region = (
        ATTACK_PAGE_CAPITAL_SURRENDER_ROI.0,
        ATTACK_PAGE_CAPITAL_SURRENDER_ROI.1,
        ATTACK_PAGE_CAPITAL_SURRENDER_ROI.0 + ATTACK_PAGE_CAPITAL_SURRENDER_ROI.2 as i32,
        ATTACK_PAGE_CAPITAL_SURRENDER_ROI.1 + ATTACK_PAGE_CAPITAL_SURRENDER_ROI.3 as i32,
    );
    let matcher = TemplateMatcher { min_confidence: 0.0, ..Default::default() };
    let end_conf = loaded_capital_end_battle_template()
        .and_then(|t| matcher.find_best_region(img, t, region).map(|m| m.confidence));
    let sur_conf = loaded_capital_surrender_template()
        .and_then(|t| matcher.find_best_region(img, t, region).map(|m| m.confidence));
    let best_conf = match (end_conf, sur_conf) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    (ok0, ok1, best_conf)
}

pub fn is_return_map_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> bool {
    let pxs = [PixelPoint::rgb(60, 710, 0x00, 0x00, 0x00), PixelPoint::rgb(1035, 365, 0x00, 0x00, 0x00)];
    if !all_match(analyzer, img, &pxs, 35) { return false; }
    let Some(tmpl) = loaded_capital_return_map_template() else { return false; };
    verify_template_in_rect(img, tmpl, RETURN_MAP_CAPITAL_ROI, 0.80, "return_map_capital")
}

pub fn probe_return_map_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> (bool, bool, Option<f32>) {
    let pxs = [PixelPoint::rgb(60, 710, 0x00, 0x00, 0x00), PixelPoint::rgb(1035, 365, 0x00, 0x00, 0x00)];
    let ok0 = analyzer.color_at(img, pxs[0].x, pxs[0].y, pxs[0].color, 35);
    let ok1 = analyzer.color_at(img, pxs[1].x, pxs[1].y, pxs[1].color, 35);
    let conf = loaded_capital_return_map_template().and_then(|t| {
        TemplateMatcher { min_confidence: 0.0, ..Default::default() }
            .find_best_region(img, t, (RETURN_MAP_CAPITAL_ROI.0, RETURN_MAP_CAPITAL_ROI.1, RETURN_MAP_CAPITAL_ROI.0 + RETURN_MAP_CAPITAL_ROI.2 as i32, RETURN_MAP_CAPITAL_ROI.1 + RETURN_MAP_CAPITAL_ROI.3 as i32))
            .map(|m| m.confidence)
    });
    (ok0, ok1, conf)
}

fn loaded_capital_next_raid_template() -> Option<&'static Template> {
    static TMPL: OnceLock<Option<Template>> = OnceLock::new();
    TMPL.get_or_init(|| Template::load(&resolve_capital_template("next_raid_capital.png")).ok()).as_ref()
}

pub fn is_next_raid_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> bool {
    let pxs = [PixelPoint::rgb(540, 686, 0x8B, 0xD4, 0x3B), PixelPoint::rgb(540, 300, 0xB8, 0x2F, 0x2E)];
    if !all_match(analyzer, img, &pxs, 35) { return false; }
    let Some(tmpl) = loaded_capital_next_raid_template() else { return false; };
    verify_template_in_rect(img, tmpl, NEXT_RAID_CAPITAL_ROI, 0.80, "next_raid_capital")
}

pub fn probe_next_raid_capital(analyzer: &ColorAnalyzer, img: &Image, _cfg: &CoCScreenConfig) -> (bool, bool, Option<f32>) {
    let pxs = [PixelPoint::rgb(540, 686, 0x8B, 0xD4, 0x3B), PixelPoint::rgb(540, 300, 0xB8, 0x2F, 0x2E)];
    let ok0 = analyzer.color_at(img, pxs[0].x, pxs[0].y, pxs[0].color, 35);
    let ok1 = analyzer.color_at(img, pxs[1].x, pxs[1].y, pxs[1].color, 35);
    let conf = loaded_capital_next_raid_template().and_then(|t| {
        TemplateMatcher { min_confidence: 0.0, ..Default::default() }
            .find_best_region(img, t, (NEXT_RAID_CAPITAL_ROI.0, NEXT_RAID_CAPITAL_ROI.1, NEXT_RAID_CAPITAL_ROI.0 + NEXT_RAID_CAPITAL_ROI.2 as i32, NEXT_RAID_CAPITAL_ROI.1 + NEXT_RAID_CAPITAL_ROI.3 as i32))
            .map(|m| m.confidence)
    });
    (ok0, ok1, conf)
}
