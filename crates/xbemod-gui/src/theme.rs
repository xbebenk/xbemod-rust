//! Modern egui theme & design tokens for the xbeMod GUI.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};

// Surface hierarchy (deepest canvas -> sidebar/chrome -> elevated card -> inputs)
pub const BG_APP: Color32 = Color32::from_rgb(13, 15, 22);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(18, 21, 30);
pub const BG_CARD: Color32 = Color32::from_rgb(25, 29, 41);
pub const BG_INPUT: Color32 = Color32::from_rgb(16, 18, 26);
pub const BG_HOVER: Color32 = Color32::from_rgb(35, 41, 58);
pub const BG_ACTIVE: Color32 = Color32::from_rgb(45, 53, 76);
pub const BG_CONTROL: Color32 = Color32::from_rgb(31, 36, 51);

// Borders
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(40, 46, 66);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(62, 71, 99);

// Typography colors
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 236, 246);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(168, 177, 200);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(110, 119, 145);

// Brand & semantic accents
pub const ACCENT: Color32 = Color32::from_rgb(99, 102, 241);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(120, 123, 250);
pub const SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);
pub const SUCCESS_SOLID: Color32 = Color32::from_rgb(22, 163, 74);
pub const WARNING: Color32 = Color32::from_rgb(251, 191, 36);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);
pub const DANGER_SOLID: Color32 = Color32::from_rgb(220, 38, 38);
pub const INFO: Color32 = Color32::from_rgb(56, 189, 248);

fn load_system_font(path: &str) -> Option<FontData> {
    std::fs::read(path).ok().map(FontData::from_owned)
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    // Prefer clean Windows UI & monospace fonts when available, keeping egui defaults as fallback.
    if let Some(segoe) = load_system_font(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("ui_sans".into(), segoe);
        if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
            fam.insert(0, "ui_sans".into());
        }
    }

    let mono_font = load_system_font(r"C:\Windows\Fonts\consola.ttf")
        .or_else(|| load_system_font(r"C:\Windows\Fonts\CascadiaMono.ttf"));
    if let Some(mono) = mono_font {
        fonts.font_data.insert("ui_mono".into(), mono);
        if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
            fam.insert(0, "ui_mono".into());
        }
    }

    // Add Phosphor regular icons as fallback in both Proportional and Monospace families.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
        fam.push("phosphor".into());
    }

    ctx.set_fonts(fonts);
}

/// Apply a dark, modern theme (fonts, icons, colors, rounding, spacing).
pub fn apply_modern_theme(ctx: &egui::Context) {
    configure_fonts(ctx);

    let mut visuals = Visuals::dark();

    visuals.window_fill = BG_CARD;
    visuals.panel_fill = BG_APP;
    visuals.faint_bg_color = BG_SIDEBAR;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.override_text_color = Some(TEXT_PRIMARY);

    visuals.window_rounding = Rounding::same(10.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(7.0);

    visuals.widgets.inactive.bg_fill = BG_CONTROL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(7.0);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(7.0);

    visuals.widgets.active.bg_fill = BG_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(7.0);

    visuals.widgets.open.bg_fill = BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.open.rounding = Rounding::same(7.0);

    visuals.selection.bg_fill = ACCENT.linear_multiply(0.32);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.window_margin = egui::Margin::same(14.0);

    style.text_styles.insert(TextStyle::Heading, FontId::proportional(17.5));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.0));

    ctx.set_style(style);
}
