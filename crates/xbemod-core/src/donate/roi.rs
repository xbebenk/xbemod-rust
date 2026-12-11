//! ROI & swipe coordinates for Clan Chat Request & Donate (1080x760 MuMu).

use crate::helpers::image_search::RectBounds;

/// Coordinates inside the opened Clan Chat drawer and Donate popup (1080x760).
#[derive(Debug, Clone)]
pub struct DonateRoiConfig {
    /// Search region inside ChatDrawer for green "Donate" buttons.
    pub donate_btn_search_rect: RectBounds,
    /// Search region inside ChatDrawer for "Request" / "RequestMade" button.
    pub request_btn_search_rect: RectBounds,
    /// Search region inside the Request popup for the green "Send" button.
    pub send_request_btn_rect: RectBounds,
    /// Search region for the first-time "I Understand" chat notice button.
    pub i_understand_rect: RectBounds,
    /// Search region for the green scroll-up arrow inside ChatDrawer.
    pub chat_scroll_up_rect: RectBounds,
    /// Search region for the green scroll-down arrow inside ChatDrawer.
    pub chat_scroll_down_rect: RectBounds,
    /// Swipe `(x1, y1, x2, y2, duration_ms)` to scroll chat down toward older requests.
    pub chat_swipe_older: (i32, i32, i32, i32, u32),
    /// Vertical strip `(x1, y1, x2, y2)` to locate `donate_window_anchor.png` (fixed X, sliding Y).
    pub donate_window_anchor_rect: RectBounds,
    /// Fallback outside tap `(x, y)` if re-tapping the Donate button fails to close DonateWindow.
    pub fallback_donate_close_tap: (i32, i32),
}

impl Default for DonateRoiConfig {
    fn default() -> Self {
        Self {
            donate_btn_search_rect: (240, 75, 455, 650),
            request_btn_search_rect: (230, 585, 455, 750),
            send_request_btn_rect: (440, 350, 840, 670),
            i_understand_rect: (30, 360, 440, 620),
            chat_scroll_up_rect: (360, 45, 455, 140),
            chat_scroll_down_rect: (360, 540, 455, 670),
            chat_swipe_older: (230, 220, 230, 520, 500),
            donate_window_anchor_rect: (450, 20, 510, 740),
            fallback_donate_close_tap: (100, 100),
        }
    }
}