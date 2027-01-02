//! ROI & swipe coordinates for Clan Chat Request & Donate (1080x760 MuMu).

use crate::helpers::image_search::{rect_bounds, Rect, RectBounds};

/// Coordinates inside the opened Clan Chat drawer, RequestWindow, EditRequest, and Donate popup (1080x760).
#[derive(Debug, Clone)]
pub struct DonateRoiConfig {
    /// Search region inside ChatDrawer for green "Donate" buttons.
    pub donate_btn_search_rect: RectBounds,
    /// Search region inside ChatDrawer for "Request" / "RequestMade" button.
    pub request_btn_search_rect: RectBounds,
    /// Search region inside the Request popup for the green "Send" button template.
    pub send_request_btn_rect: RectBounds,
    /// Click area `(x, y, w, h)` for tapping the green "Send" button after scan matches.
    pub send_request_click_rect: Rect,
    /// Search region for the first-time "I Understand" chat notice button.
    pub i_understand_rect: RectBounds,
    /// Search region for the green scroll-up arrow inside ChatDrawer.
    pub chat_scroll_up_rect: RectBounds,
    /// Search region for the green scroll-down arrow inside ChatDrawer.
    pub chat_scroll_down_rect: RectBounds,
    /// Swipe `(x1, y1, x2, y2, duration_ms)` fallback only when scroll templates are missing.
    pub chat_swipe_older: (i32, i32, i32, i32, u32),
    /// Vertical strip `(x1, y1, x2, y2)` to locate `donate_window_anchor.png` (fixed X, sliding Y).
    pub donate_window_anchor_rect: RectBounds,
    /// Fallback outside tap `(x, y)` if re-tapping the Donate button fails to close DonateWindow.
    pub fallback_donate_close_tap: (i32, i32),

    // --- Request Reinforcements & Edit Request (1080x760) ---
    /// Troop capacity text ROI (`cur/max`) in Request Reinforcements popup.
    pub req_win_troop_cap_rect: Rect,
    /// Spell capacity text ROI (`cur/max`) in Request Reinforcements popup.
    pub req_win_spell_cap_rect: Rect,
    /// Siege capacity text ROI (`cur/max`) in Request Reinforcements popup.
    pub req_win_siege_cap_rect: Rect,
    /// Active requested unit slots strip in Request Reinforcements popup.
    pub req_win_slots_rect: Rect,
    /// Combined header strip ROI for Troop/Spell/Siege capacities (`cur/max`) in Request Reinforcements popup.
    pub req_win_cap_strip_rect: Rect,
    /// Combined horizontal strip ROI for `x_amount.png` anchors and `Nx` quantity OCR in Request Reinforcements popup.
    pub req_win_qty_strip_rect: Rect,
    /// Combined horizontal strip ROI for unit card portraits in Request Reinforcements popup.
    pub req_win_icons_strip_rect: Rect,
    /// Search region for the pencil/Edit button in Request Reinforcements popup.
    pub req_win_edit_btn_rect: RectBounds,

    /// Troop capacity text ROI (`cur/max`) in Edit Request popup.
    pub edit_troop_cap_rect: Rect,
    /// Spell capacity text ROI (`cur/max`) in Edit Request popup.
    pub edit_spell_cap_rect: Rect,
    /// Siege capacity text ROI (`cur/max`) in Edit Request popup.
    pub edit_siege_cap_rect: Rect,
    /// Top selected slots row inside Edit Request popup.
    pub edit_selected_slots_rect: Rect,
    /// Reference ROI of the `Nx` qty badge on slot #1 inside Edit Request popup.
    pub edit_slot1_qty_rect: Rect,
    /// Horizontal-scrollable 2x8 unit picker grid inside Edit Request popup.
    pub edit_picker_rect: Rect,
    /// Search bounds for the green Confirm button inside Edit Request popup.
    pub edit_confirm_btn_rect: RectBounds,
    /// Horizontal swipe `(x1, y1, x2, y2, duration_ms)` via `click_drag` to advance Edit Request picker pages.
    pub edit_picker_swipe: (i32, i32, i32, i32, u32),
}

impl Default for DonateRoiConfig {
    fn default() -> Self {
        Self {
            donate_btn_search_rect: (240, 175, 430, 680),
            request_btn_search_rect: (340, 700, 420, 750),
            send_request_btn_rect: (630, 475, 720, 550),
            send_request_click_rect: (580, 475, 200, 70),
            i_understand_rect: (90, 325, 350, 465),
            chat_scroll_up_rect: (340, 50, 420, 100),
            chat_scroll_down_rect: (340, 650, 420, 700),
            chat_swipe_older: (230, 220, 230, 520, 500),
            donate_window_anchor_rect: (450, 20, 510, 740),
            fallback_donate_close_tap: (100, 100),

            req_win_troop_cap_rect: (354, 161, 70, 17),
            req_win_spell_cap_rect: (494, 161, 41, 17),
            req_win_siege_cap_rect: (608, 161, 40, 16),
            req_win_slots_rect: (287, 222, 470, 84),
            req_win_cap_strip_rect: (333, 155, 343, 34),
            req_win_qty_strip_rect: (287, 196, 470, 26),
            req_win_icons_strip_rect: (287, 222, 470, 90),
            req_win_edit_btn_rect: rect_bounds((747, 148, 48, 43)),

            edit_troop_cap_rect: (247, 108, 69, 17),
            edit_spell_cap_rect: (386, 108, 41, 17),
            edit_siege_cap_rect: (501, 107, 39, 17),
            edit_selected_slots_rect: (180, 154, 720, 110),
            edit_slot1_qty_rect: (199, 155, 50, 17),
            edit_picker_rect: (177, 296, 720, 230),
            edit_confirm_btn_rect: rect_bounds((708, 573, 185, 70)),
            edit_picker_swipe: (680, 400, 100, 400, 600),
        }
    }
}