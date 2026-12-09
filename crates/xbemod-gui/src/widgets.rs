//! Reusable egui editor widgets for Vec<String>, HashMap, and Option fields.

use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;

/// Edit an optional String where empty text maps to None.
pub fn optional_string_edit(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<String>,
    hint: &str,
) {
    let mut text = value.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(label);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(260.0)
                .hint_text(hint),
        );
        if resp.changed() {
            *value = if text.is_empty() { None } else { Some(text) };
        }
        if value.is_some() && ui.button("Clear").clicked() {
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
        ui.label(label);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(260.0)
                .hint_text(hint),
        );
        if resp.changed() {
            *value = if text.is_empty() {
                None
            } else {
                Some(PathBuf::from(text))
            };
        }
        if value.is_some() && ui.button("Clear").clicked() {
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
        ui.label("<empty>");
    } else {
        let len = items.len();
        for (i, item) in items.iter_mut().enumerate() {
            ui.push_id((id, i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", i + 1));
                    ui.add(egui::TextEdit::singleline(item).desired_width(200.0));
                    if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                        move_up = Some(i);
                    }
                    if ui
                        .add_enabled(i + 1 < len, egui::Button::new("Down"))
                        .clicked()
                    {
                        move_down = Some(i);
                    }
                    if ui.button("Remove").clicked() {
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

    ui.add_space(4.0);
    let draft = drafts.entry(id.to_string()).or_default();
    ui.push_id((id, "add"), |ui| {
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(200.0)
                    .hint_text(hint),
            );
            let enter = resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
            if (ui.button("Add").clicked() || enter) && !draft.trim().is_empty() {
                items.push(draft.trim().to_string());
                draft.clear();
            }
        });
    });

    if !presets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Presets:");
            for preset in presets {
                if ui.small_button(format!("+ {}", preset)).clicked()
                    && !items.iter().any(|x| x == preset)
                {
                    items.push((*preset).to_string());
                }
            }
        });
    }
}

/// Editable HashMap<String, u32> rendered in stable sorted key order.
pub fn map_u32_editor(
    ui: &mut egui::Ui,
    id: &str,
    map: &mut HashMap<String, u32>,
    key_drafts: &mut HashMap<String, String>,
    val_drafts: &mut HashMap<String, u32>,
    key_hint: &str,
) {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();

    let mut remove_key: Option<String> = None;
    if keys.is_empty() {
        ui.label("<empty>");
    } else {
        for key in &keys {
            if let Some(val) = map.get_mut(key) {
                ui.push_id((id, key), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}:", key));
                        ui.add(egui::DragValue::new(val).range(0..=999));
                        if ui.button("Remove").clicked() {
                            remove_key = Some(key.clone());
                        }
                    });
                });
            }
        }
    }
    if let Some(k) = remove_key {
        map.remove(&k);
    }

    ui.add_space(4.0);
    let key_draft = key_drafts.entry(id.to_string()).or_default();
    let val_draft = val_drafts.entry(id.to_string()).or_insert(1);
    ui.push_id((id, "add_map_u32"), |ui| {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(key_draft)
                    .desired_width(150.0)
                    .hint_text(key_hint),
            );
            ui.add(egui::DragValue::new(val_draft).range(0..=999).prefix("Qty: "));
            if ui.button("Add / Set").clicked() && !key_draft.trim().is_empty() {
                map.insert(key_draft.trim().to_string(), *val_draft);
                key_draft.clear();
            }
        });
    });
}

/// Editable HashMap<String, bool> rendered in stable sorted key order.
pub fn map_bool_editor(
    ui: &mut egui::Ui,
    id: &str,
    map: &mut HashMap<String, bool>,
    key_drafts: &mut HashMap<String, String>,
    val_drafts: &mut HashMap<String, bool>,
    key_hint: &str,
) {
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();

    let mut remove_key: Option<String> = None;
    if keys.is_empty() {
        ui.label("<empty>");
    } else {
        for key in &keys {
            if let Some(val) = map.get_mut(key) {
                ui.push_id((id, key), |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(val, key);
                        if ui.button("Remove").clicked() {
                            remove_key = Some(key.clone());
                        }
                    });
                });
            }
        }
    }
    if let Some(k) = remove_key {
        map.remove(&k);
    }

    ui.add_space(4.0);
    let key_draft = key_drafts.entry(id.to_string()).or_default();
    let val_draft = val_drafts.entry(id.to_string()).or_insert(true);
    ui.push_id((id, "add_map_bool"), |ui| {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(key_draft)
                    .desired_width(150.0)
                    .hint_text(key_hint),
            );
            ui.checkbox(val_draft, "Enabled");
            if ui.button("Add / Set").clicked() && !key_draft.trim().is_empty() {
                map.insert(key_draft.trim().to_string(), *val_draft);
                key_draft.clear();
            }
        });
    });
}
