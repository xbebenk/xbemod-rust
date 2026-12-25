//! Reusable modern egui widgets, badges, navigation items, and config editors.

use eframe::egui::{self, Color32, CursorIcon, Margin, RichText, Rounding, Sense, Stroke, Vec2};
use egui_phosphor::regular as icons;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::theme::{
    ACCENT, ACCENT_HOVER, BG_CARD, BG_CONTROL, BG_HOVER, BORDER_STRONG, BORDER_SUBTLE, DANGER,
    INFO, SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};

/// Elevated card container with icon header, optional subtitle, and subtle divider.
pub fn section_card(
    ui: &mut egui::Ui,
    icon: &str,
    title: &str,
    subtitle: Option<&str>,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(11.0, 9.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let avail_w = ui.available_width();
            let gap = ui.spacing().item_spacing.x;
            let title_w = ui.fonts(|f| {
                f.layout_no_wrap(title.to_string(), egui::FontId::proportional(13.0), TEXT_PRIMARY)
                    .size()
                    .x
            });
            let icon_w = if icon.is_empty() {
                0.0
            } else {
                ui.fonts(|f| {
                    f.layout_no_wrap(icon.to_string(), egui::FontId::proportional(13.5), ACCENT_HOVER)
                        .size()
                        .x
                        + gap
                })
            };
            let sub_same_row = subtitle.and_then(|sub| {
                let sub_w = ui.fonts(|f| {
                    f.layout_no_wrap(sub.to_string(), egui::FontId::proportional(10.5), TEXT_MUTED)
                        .size()
                        .x
                });
                if icon_w + title_w + 18.0 + sub_w <= avail_w {
                    Some(sub)
                } else {
                    None
                }
            });

            if let Some(sub) = sub_same_row {
                ui.horizontal(|ui| {
                    if !icon.is_empty() {
                        ui.label(RichText::new(icon).size(13.5).color(ACCENT_HOVER));
                    }
                    ui.label(RichText::new(title).size(13.0).strong().color(TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(sub).size(10.5).color(TEXT_MUTED));
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if !icon.is_empty() {
                        ui.label(RichText::new(icon).size(13.5).color(ACCENT_HOVER));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(title).size(13.0).strong().color(TEXT_PRIMARY),
                        )
                        .wrap(),
                    );
                });
                if let Some(sub) = subtitle {
                    ui.add(
                        egui::Label::new(RichText::new(sub).size(10.5).color(TEXT_MUTED)).wrap(),
                    );
                }
            }
            ui.add_space(2.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, BORDER_SUBTLE));
            ui.add_space(5.0);
            add(ui);
        });
    ui.add_space(6.0);
}

/// Compact KPI summary tile for the Dashboard top strip.
pub fn kpi_tile(ui: &mut egui::Ui, icon: &str, label: &str, value: &str, accent: Color32) {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(7.0))
        .inner_margin(Margin::symmetric(9.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(32.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).size(12.0).color(accent));
                ui.add(egui::Label::new(RichText::new(label).size(10.5).color(TEXT_MUTED)).truncate());
            });
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(RichText::new(value).size(13.0).strong().color(TEXT_PRIMARY))
                    .truncate(),
            )
            .on_hover_text(value);
        });
}

/// Data item for `responsive_kpi_strip`.
pub struct KpiItem<'a> {
    pub icon: &'a str,
    pub label: &'a str,
    pub value: String,
    pub accent: Color32,
}

/// Render KPI tiles in a responsive multi-column strip (`allowed_cols` sorted descending, e.g. `&[4, 2, 1]`).
pub fn responsive_kpi_strip(
    ui: &mut egui::Ui,
    min_tile_width: f32,
    allowed_cols: &[usize],
    items: &[KpiItem<'_>],
) {
    let avail = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let cols_count = allowed_cols
        .iter()
        .copied()
        .find(|&n| n <= 1 || avail >= (n as f32) * min_tile_width + ((n - 1) as f32) * gap)
        .unwrap_or(1)
        .max(1);

    if cols_count == 1 {
        for (idx, it) in items.iter().enumerate() {
            if idx > 0 {
                ui.add_space(4.0);
            }
            kpi_tile(ui, it.icon, it.label, &it.value, it.accent);
        }
        return;
    }

    for (row_idx, chunk) in items.chunks(cols_count).enumerate() {
        if row_idx > 0 {
            ui.add_space(5.0);
        }
        ui.columns(cols_count, |cols| {
            for (c_idx, it) in chunk.iter().enumerate() {
                kpi_tile(&mut cols[c_idx], it.icon, it.label, &it.value, it.accent);
            }
        });
    }
}

/// Render 2 equal 50/50 columns when `available_width >= min_col_width * 2 + gap`,
/// automatically stacking into 1 full-width column on narrower windows.
pub fn responsive_columns_2_or_1<T>(
    ui: &mut egui::Ui,
    ctx: &mut T,
    min_col_width: f32,
    left: impl FnOnce(&mut T, &mut egui::Ui),
    right: impl FnOnce(&mut T, &mut egui::Ui),
) {
    let gap = ui.spacing().item_spacing.x;
    if ui.available_width() >= min_col_width * 2.0 + gap {
        ui.columns(2, |cols| {
            left(ctx, &mut cols[0]);
            right(ctx, &mut cols[1]);
        });
    } else {
        left(ctx, ui);
        right(ctx, ui);
    }
}

/// Full-width sidebar navigation button with active indicator bar and optional count badge.
pub fn nav_button(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    badge: Option<&str>,
    selected: bool,
) -> egui::Response {
    nav_button_ex(ui, icon, label, badge, selected, false)
}

/// Sidebar navigation button supporting expanded and icon-only collapsed modes.
pub fn nav_button_ex(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    badge: Option<&str>,
    selected: bool,
    collapsed: bool,
) -> egui::Response {
    let desired = Vec2::new(ui.available_width(), 28.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let bg = if selected {
            ACCENT.linear_multiply(0.18)
        } else if resp.hovered() {
            BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);

        if selected {
            ui.painter().rect_stroke(
                rect,
                Rounding::same(6.0),
                Stroke::new(1.0_f32, ACCENT.linear_multiply(0.4)),
            );
            let bar = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 3.0, rect.center().y),
                Vec2::new(3.0, 14.0),
            );
            ui.painter().rect_filled(bar, Rounding::same(2.0), ACCENT_HOVER);
        }

        let icon_color = if selected {
            ACCENT_HOVER
        } else if resp.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        let text_color = if selected {
            TEXT_PRIMARY
        } else if resp.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };

        let icon_galley = ui.painter().layout_no_wrap(
            icon.to_string(),
            egui::FontId::proportional(if collapsed { 17.0 } else { 15.0 }),
            icon_color,
        );
        let icon_x = if collapsed {
            rect.center().x - icon_galley.size().x * 0.5
        } else {
            rect.left() + 14.0
        };
        ui.painter().galley(
            egui::pos2(icon_x, rect.center().y - icon_galley.size().y * 0.5),
            icon_galley,
            icon_color,
        );

        if collapsed {
            if badge.is_some() {
                ui.painter().circle_filled(
                    egui::pos2(rect.right() - 7.0, rect.top() + 8.0),
                    3.5,
                    if selected { ACCENT_HOVER } else { INFO },
                );
            }
        } else {
            let text_galley = ui.painter().layout_no_wrap(
                label.to_string(),
                egui::FontId::proportional(13.5),
                text_color,
            );
            ui.painter().galley(
                egui::pos2(rect.left() + 38.0, rect.center().y - text_galley.size().y * 0.5),
                text_galley,
                text_color,
            );

            if let Some(b) = badge {
                let badge_galley = ui.painter().layout_no_wrap(
                    b.to_string(),
                    egui::FontId::proportional(11.0),
                    if selected { TEXT_PRIMARY } else { TEXT_SECONDARY },
                );
                let bw = (badge_galley.size().x + 12.0).max(22.0);
                let bh = 18.0;
                let brect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - bw * 0.5 - 8.0, rect.center().y),
                    Vec2::new(bw, bh),
                );
                let bfill = if selected {
                    ACCENT.linear_multiply(0.35)
                } else {
                    BG_CONTROL
                };
                ui.painter().rect_filled(brect, Rounding::same(9.0), bfill);
                ui.painter().galley(
                    egui::pos2(
                        brect.center().x - badge_galley.size().x * 0.5,
                        brect.center().y - badge_galley.size().y * 0.5,
                    ),
                    badge_galley,
                    TEXT_PRIMARY,
                );
            }
        }
    }

    resp
}

/// Pill button used for sub-navigation tabs inside Settings.
pub fn subtab_pill(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let text = if icon.is_empty() {
        label.to_string()
    } else {
        format!("{}  {}", icon, label)
    };
    let fill = if selected {
        ACCENT.linear_multiply(0.24)
    } else {
        BG_CONTROL
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, ACCENT.linear_multiply(0.75))
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };
    let color = if selected { TEXT_PRIMARY } else { TEXT_SECONDARY };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
        ui.spacing_mut().interact_size.y = 20.0;
        ui.add(
            egui::Button::new(RichText::new(text).size(11.0).color(color))
                .fill(fill)
                .stroke(stroke)
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(0.0, 20.0)),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
    })
    .inner
}

/// Colored pill status badge.
pub fn status_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.linear_multiply(0.14))
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.45)))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(9.0, 2.5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(color));
        });
}

/// Colored pill badge for log severity levels.
pub fn level_badge(ui: &mut egui::Ui, level: &str) {
    let color = match level {
        "ERROR" => DANGER,
        "WARN" => WARNING,
        "INFO" => INFO,
        _ => TEXT_MUTED,
    };
    egui::Frame::none()
        .fill(color.linear_multiply(0.14))
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.35)))
        .rounding(Rounding::same(5.0))
        .inner_margin(Margin::symmetric(6.0, 1.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{:<5}", level))
                    .size(11.0)
                    .monospace()
                    .strong()
                    .color(color),
            );
        });
}

/// High-contrast solid CTA button (Start / Stop / Save).
pub fn cta_button(ui: &mut egui::Ui, icon: &str, label: &str, fill: Color32) -> egui::Response {
    let text = if icon.is_empty() {
        label.to_string()
    } else {
        format!("{}  {}", icon, label)
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(13.0).strong().color(Color32::WHITE))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(fill.r().saturating_add(32), fill.g().saturating_add(32), fill.b().saturating_add(32))))
            .rounding(Rounding::same(7.0)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
}

/// Smooth animated toggle switch with label.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    ui.horizontal(|ui| {
        let desired = Vec2::new(36.0, 20.0);
        let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        let how_on = ui.ctx().animate_bool(resp.id, *on);
        if ui.is_rect_visible(rect) {
            let bg = if *on {
                ACCENT
            } else if resp.hovered() {
                BG_HOVER
            } else {
                BG_CONTROL
            };
            let border = if *on { ACCENT_HOVER } else { BORDER_STRONG };
            let r = rect.height() * 0.5;
            ui.painter().rect_filled(rect, Rounding::same(r), bg);
            ui.painter().rect_stroke(rect, Rounding::same(r), Stroke::new(1.0_f32, border));

            let x_min = rect.left() + r;
            let x_max = rect.right() - r;
            let circle_x = egui::lerp(x_min..=x_max, how_on);
            ui.painter().circle_filled(
                egui::pos2(circle_x, rect.center().y),
                r - 3.0,
                if *on { Color32::WHITE } else { TEXT_SECONDARY },
            );
        }
        if !label.is_empty() {
            let lbl = ui
                .add(egui::Label::new(RichText::new(label).color(TEXT_PRIMARY)).sense(Sense::click()))
                .on_hover_cursor(CursorIcon::PointingHand);
            if lbl.clicked() {
                *on = !*on;
                resp.mark_changed();
            }
        }
        resp
    })
    .inner
}

/// Key-value row meant to be called inside an `egui::Grid`.
pub fn kv_row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.label(RichText::new(key).color(TEXT_MUTED));
    ui.add(egui::Label::new(RichText::new(value).color(TEXT_PRIMARY)).wrap());
    ui.end_row();
}

/// Edit an optional String where empty text maps to None.
pub fn optional_string_edit(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<String>,
    hint: &str,
) {
    let mut text = value.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(TEXT_SECONDARY));
        let clear_reserve = if value.is_some() { 32.0 } else { 4.0 };
        let w = (ui.available_width() - clear_reserve).clamp(80.0, 260.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(w)
                .hint_text(hint),
        );
        if resp.changed() {
            *value = if text.is_empty() { None } else { Some(text) };
        }
        if value.is_some()
            && ui
                .button(RichText::new(icons::X).color(DANGER))
                .on_hover_text(xbemod_common::tr("common.clear"))
                .clicked()
        {
            *value = None;
        }
    });
}

/// Edit an optional PathBuf where empty text maps to None.
pub fn optional_path_edit(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<PathBuf>,
    hint: &str,
) {
    let mut text = value
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(TEXT_SECONDARY));
        let clear_reserve = if value.is_some() { 32.0 } else { 4.0 };
        let w = (ui.available_width() - clear_reserve).clamp(80.0, 260.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(w)
                .hint_text(hint),
        );
        if resp.changed() {
            *value = if text.is_empty() {
                None
            } else {
                Some(PathBuf::from(text))
            };
        }
        if value.is_some()
            && ui
                .button(RichText::new(icons::X).color(DANGER))
                .on_hover_text(xbemod_common::tr("common.clear"))
                .clicked()
        {
            *value = None;
        }
    });
}

/// Editable ordered list of strings with add, remove, and move up/down controls.
pub fn string_list_editor(
    ui: &mut egui::Ui,
    id: &str,
    items: &mut Vec<String>,
    drafts: &mut HashMap<String, String>,
    hint: &str,
    presets: &[&str],
) {
    let mut move_up: Option<usize> = None;
    let mut move_down: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;

    if items.is_empty() {
        ui.label(
            RichText::new(xbemod_common::tr("common.no_items"))
                .italics()
                .color(TEXT_MUTED),
        );
    } else {
        let len = items.len();
        for (i, item) in items.iter_mut().enumerate() {
            ui.push_id((id, i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("#{:<2}", i + 1))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                    let row_w = (ui.available_width() - 96.0).clamp(100.0, 220.0);
                    ui.add(egui::TextEdit::singleline(item).desired_width(row_w));
                    if ui
                        .add_enabled(i > 0, egui::Button::new(icons::ARROW_UP))
                        .on_hover_text(xbemod_common::tr("common.move_up"))
                        .clicked()
                    {
                        move_up = Some(i);
                    }
                    if ui
                        .add_enabled(i + 1 < len, egui::Button::new(icons::ARROW_DOWN))
                        .on_hover_text(xbemod_common::tr("common.move_down"))
                        .clicked()
                    {
                        move_down = Some(i);
                    }
                    if ui
                        .button(RichText::new(icons::TRASH).color(DANGER))
                        .on_hover_text(xbemod_common::tr("common.remove"))
                        .clicked()
                    {
                        remove_idx = Some(i);
                    }
                });
            });
        }
    }

    if let Some(i) = move_up {
        items.swap(i, i - 1);
    } else if let Some(i) = move_down {
        items.swap(i, i + 1);
    } else if let Some(i) = remove_idx {
        items.remove(i);
    }

    ui.add_space(6.0);
    let draft = drafts.entry(id.to_string()).or_default();
    ui.push_id((id, "add"), |ui| {
        ui.horizontal(|ui| {
            let draft_w = (ui.available_width() - 72.0).clamp(110.0, 220.0);
            let resp = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(draft_w)
                    .hint_text(hint),
            );
            let enter = resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
            if (ui
                .button(format!("{}  {}", icons::PLUS, xbemod_common::tr("common.add")))
                .clicked()
                || enter)
                && !draft.trim().is_empty()
            {
                items.push(draft.trim().to_string());
                draft.clear();
            }
        });
    });

    if !presets.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(xbemod_common::tr("common.quick_add"))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            for preset in presets {
                let exists = items.iter().any(|x| x == preset);
                let btn = egui::Button::new(
                    RichText::new(format!("{} {}", if exists { icons::CHECK } else { icons::PLUS }, preset))
                        .size(11.5)
                        .color(if exists { SUCCESS } else { TEXT_SECONDARY }),
                )
                .rounding(Rounding::same(12.0));
                if ui.add_enabled(!exists, btn).clicked() {
                    items.push((*preset).to_string());
                }
            }
        });
    }
}



