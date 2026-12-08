//! Modern egui theme for the xbeMod GUI.

use eframe::egui::{Color32, FontId, Rounding, Stroke, TextStyle, Visuals};

/// Apply a dark, modern theme (colors, rounding, spacing, fonts).
pub fn apply_modern_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();

    let bg_base = Color32::from_rgb(24, 24, 32);
    let bg_surface = Color32::from_rgb(32, 33, 44);
    let bg_hover = Color32::from_rgb(45, 47, 63);
    let bg_active = Color32::from_rgb(58, 61, 82);
    let border_subtle = Color32::from_rgb(52, 54, 70);
    let accent = Color32::from_rgb(99, 102, 241);

    visuals.window_fill = bg_base;
    visuals.panel_fill = bg_base;
    visuals.faint_bg_color = Color32::from_rgb(28, 29, 38);
    visuals.extreme_bg_color = Color32::from_rgb(17, 17, 23);

    visuals.window_rounding = Rounding::same(10.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, border_subtle);

    visuals.widgets.noninteractive.bg_fill = bg_base;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(180, 184, 204));
    visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

    visuals.widgets.inactive.bg_fill = bg_surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(225, 228, 240));
    visuals.widgets.inactive.rounding = Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);

    visuals.widgets.active.bg_fill = bg_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, accent);
    visuals.widgets.active.rounding = Rounding::same(6.0);

    visuals.selection.bg_fill = accent.linear_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, accent);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(14.0);

    style.text_styles.insert(TextStyle::Heading, FontId::proportional(18.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));

    ctx.set_style(style);
}