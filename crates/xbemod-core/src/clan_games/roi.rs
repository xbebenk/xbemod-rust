//! Screen ROIs and template directory paths for Clan Games (`1080x760 @ 160 dpi`).
//!
//! Coordinates are intentionally gated behind `calibrated = false` until live
//! screenshots are captured on the 22nd (Running) and 28th (RewardWindow).

/// Relative template directory for Clan Games UI buttons/markers.
pub const CG_UI_TEMPLATES_DIR: &str = "assets/templates/clan_games/ui";
/// Relative template directory for Clan Games challenge tile icons (`<ID>_*.png`).
pub const CG_CHALLENGE_TEMPLATES_DIR: &str = "assets/templates/clan_games/challenges";
/// Relative template directory for Clan Games reward icons.
pub const CG_REWARD_TEMPLATES_DIR: &str = "assets/templates/clan_games/rewards";

/// Calibrated ROIs for Clan Games automation (`1080x760 @ 160 dpi`).
#[derive(Debug, Clone)]
pub struct ClanGamesRoiConfig {
    /// Safety guard: must only be set to `true` after verifying coordinates and templates
    /// against real `1080x760 @ 160 dpi` screenshots.
    pub calibrated: bool,
    /// Main Village search area for the Clan Games caravan.
    pub caravan_rect: (i32, i32, u32, u32),
    /// Window close button (X) coordinate.
    pub close_btn: (i32, i32),
    /// Region containing the personal score OCR (`score/limit`).
    pub score_rect: (i32, i32, u32, u32),
    /// Region containing the remaining event time OCR.
    pub time_remain_rect: (i32, i32, u32, u32),
    /// Challenge board scan area containing visible tiles (rows 1-2).
    pub board_rect: (i32, i32, u32, u32),
    /// Row 3 scan area after scrolling down (`y` starts at 350).
    pub row3_rect: (i32, i32, u32, u32),
    /// Region containing the `Challenge Cooldown` popup title marker.
    pub cooldown_title_rect: (i32, i32, u32, u32),
    /// Green OK button inside `ConfirmAttackWindow` (shared by Trash confirmation).
    pub confirm_ok_btn: (i32, i32),
    /// Yellow border pixel on slot 1 indicating an active challenge (`#EBC841`).
    pub active_slot1_pixel: (i32, i32, [u8; 3]),
    /// Red border pixel on slot 1 indicating a failed challenge (`#EB2B26`).
    pub failed_slot1_pixel: (i32, i32, [u8; 3]),
    /// Active challenge slot 1 tap area.
    pub active_slot1_rect: (i32, i32, u32, u32),
    /// Search area for the red Trash button on an active challenge popup.
    pub trash_btn_rect: (i32, i32, u32, u32),
    /// Challenge description area containing `multiplayer.png` / `builder.png`.
    pub desc_village_rect: (i32, i32, u32, u32),
    /// Bottom-right Home/BB popup ROI covering both InProgress and Completed states.
    pub challenge_progress_rect: (i32, i32, u32, u32),
    /// Search area for the green Start button after clicking a challenge tile.
    pub start_btn_rect: (i32, i32, u32, u32),
    /// Tile point OCR rect offset (dx, dy, w, h) relative to start_btn center.
    pub start_point_offset: (i32, i32, u32, u32),
    /// Tile time OCR rect offset (dx, dy, w, h) relative to start_btn center.
    pub start_time_offset: (i32, i32, u32, u32),
    /// Description village marker rect offset (dx, dy, w, h) relative to start_btn center.
    pub start_desc_offset: (i32, i32, u32, u32),
    /// Vertical scroll drag on the challenge board (start_x, start_y, end_x, end_y)
    /// to reveal row 3. Reward window needs NO swipe (all tiers fit horizontally).
    pub board_scroll_drag: (i32, i32, i32, i32),
    /// Horizontal drag is intentionally unused for rewards; kept out of config by design.
    /// Top-left origins of the 4x2 visible challenge slots.
    pub slot_xs: [u32; 4],
    pub slot_ys: [u32; 2],
    pub slot_size: (u32, u32),
}

impl Default for ClanGamesRoiConfig {
    fn default() -> Self {
        Self {
            calibrated: true,
            caravan_rect: (200, 0, 250, 180),
            close_btn: (1035, 65),
            score_rect: (69, 660, 185, 20),
            time_remain_rect: (87, 580, 127, 37),
            board_rect: (370, 165, 620, 330),
            row3_rect: (370, 350, 620, 150),
            cooldown_title_rect: (705, 185, 60, 45),
            confirm_ok_btn: (660, 495),
            active_slot1_pixel: (425, 330, [0xEB, 0xC8, 0x41]),
            failed_slot1_pixel: (425, 330, [0xEB, 0x2B, 0x26]),
            active_slot1_rect: (370, 165, 120, 155),
            trash_btn_rect: (710, 310, 245, 75),
            desc_village_rect: (540, 200, 360, 75),
            challenge_progress_rect: (705, 435, 375, 185),
            start_btn_rect: (300, 315, 700, 250),
            start_point_offset: (-242, -40, 60, 22),
            start_time_offset: (-242, 8, 60, 22),
            start_desc_offset: (-285, -165, 360, 75),
            board_scroll_drag: (320, 510, 320, 300),
            slot_xs: [0, 0, 0, 0],
            slot_ys: [0, 0],
            slot_size: (0, 0),
        }
    }
}