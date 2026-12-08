//! Image search and template matching utilities.

use xbemod_vision::{Image, Template, TemplateMatcher};

/// Rectangle type alias: (x, y, width, height)
pub type Rect = (i32, i32, u32, u32);
/// Rectangle bounds: (x1, y1, x2, y2)
pub type RectBounds = (i32, i32, i32, i32);

/// Get center point of a rectangle (x, y, w, h).
#[inline]
pub fn rect_center(rect: Rect) -> (i32, i32) {
    (rect.0 + rect.2 as i32 / 2, rect.1 + rect.3 as i32 / 2)
}

/// Convert rectangle (x, y, w, h) to bounds (x1, y1, x2, y2).
#[inline]
pub fn rect_bounds(rect: Rect) -> RectBounds {
    (rect.0, rect.1, rect.0 + rect.2 as i32, rect.1 + rect.3 as i32)
}

/// Match template within a rectangular region at scale 1.0.
/// Returns the best match if confidence >= min_confidence.
#[inline]
pub fn match_in_rect(
    screen: &Image,
    template: &Template,
    region: RectBounds,
    min_confidence: f32,
) -> Option<xbemod_vision::Match> {
    let matcher = TemplateMatcher {
        scales: vec![1.0],
        min_confidence,
        ..Default::default()
    };
    matcher.find_best_region(screen, template, region)
}

/// Match template anywhere on screen at scale 1.0 with given confidence.
#[inline]
pub fn match_anywhere(
    screen: &Image,
    template: &Template,
    min_confidence: f32,
) -> Option<xbemod_vision::Match> {
    let matcher = TemplateMatcher {
        scales: vec![1.0],
        min_confidence,
        ..Default::default()
    };
    matcher.find_best(screen, template)
}