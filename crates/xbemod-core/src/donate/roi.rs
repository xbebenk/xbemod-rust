//! ROI & swipe coordinates for Clan Chat Request & Donate (1080x760 MuMu).

use crate::helpers::image_search::{Rect, RectBounds};

/// Coordinates inside the opened Clan Chat drawer and Donate popup (1080x760).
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
        }
    }
}