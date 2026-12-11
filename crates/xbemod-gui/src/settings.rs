//! Settings tab & Upgrades tab UI covering all BotConfig fields.

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icons;
use xbemod_common::InputMode;

use crate::app::ConfigApp;
use crate::theme::{TEXT_MUTED, TEXT_SECONDARY};
use crate::widgets;

impl ConfigApp {
    fn lock_notice_if_running(&self, ui: &mut egui::Ui) {
        if self.running {
            ui.horizontal(|ui| {
                crate::widgets::status_badge(ui, "LOCKED", crate::theme::WARNING);
                ui.label(
                    RichText::new("Bot is running — stop the bot to edit configuration.")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            });
            ui.add_space(6.0);
        }
    }

    pub(crate) fn upgrades_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
            self.card_with_icon(
                ui,
                icons::SLIDERS,
                "Auto-Upgrade Controls",
                Some("Core auto-upgrade behavior, Town Hall level & potions"),
                |s, ui| {
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.enabled,
                            "Enable Auto-Upgrade",
                        );
                        ui.add_space(12.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.town_hall_level)
                                .range(0..=17)
                                .prefix("TH Level: "),
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.chk_rush_th,
                            "Rush TH",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.hero_priority,
                            "Hero Priority",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.upgrade_other_defenses,
                            "Other Defenses",
                        );
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.use_builder_potion,
                            "Use Builder Potion",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.use_hero_books,
                            "Use Hero Books",
                        );
                        ui.add_space(12.0);
                        ui.add_enabled(
                            s.config.upgrade.use_hero_books,
                            egui::DragValue::new(&mut s.config.upgrade.hero_min_upgrade_days)
                                .range(0..=30)
                                .prefix("Hero Min Days: "),
                        );
                    });
                },
            );

            self.card_with_icon(
                ui,
                icons::SHIELD,
                "Builder Reserves & Resource Limits",
                Some("Minimum resources to keep & builder reserve rules"),
                |s, ui| {
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.upgrade_wall_save_builder,
                            "Save Builder for Walls",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.use_wall_reserve_builder,
                            "Use Wall Reserve Builder",
                        );
                        ui.add_space(12.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.hero_reserved_builder)
                                .range(0..=6)
                                .prefix("Hero Reserved: "),
                        );
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_gold)
                                .range(0..=50_000_000)
                                .speed(10_000.0)
                                .prefix("Min Gold: "),
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_elixir)
                                .range(0..=50_000_000)
                                .speed(10_000.0)
                                .prefix("Min Elixir: "),
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_dark)
                                .range(0..=1_000_000)
                                .speed(1_000.0)
                                .prefix("Min Dark: "),
                        );
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.ignore_gold,
                            "Ignore Gold",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.ignore_elixir,
                            "Ignore Elixir",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.ignore_dark,
                            "Ignore Dark",
                        );
                    });
                },
            );

            self.card_with_icon(
                ui,
                icons::HAMMER,
                "Ignored Upgrades",
                Some("Buildings or hero keywords to skip"),
                |s, ui| {
                    widgets::string_list_editor(
                        ui,
                        "ignored_upgrades",
                        &mut s.config.upgrade.ignored_upgrades,
                        &mut s.list_drafts,
                        "Keyword (e.g. Wall, Mortar, Queen)",
                        &["Wall", "Barbarian", "Queen", "Warden", "Champion", "Collector", "Mine"],
                    );
                },
            );

            self.card_with_icon(
                ui,
                icons::HAMMER,
                "Building Priority Order",
                Some("Top-to-bottom upgrade preference"),
                |s, ui| {
                    widgets::string_list_editor(
                        ui,
                        "upgrade_priority",
                        &mut s.config.upgrade.priority,
                        &mut s.list_drafts,
                        "Building name (e.g. TownHall)",
                        &[
                            "TownHall",
                            "ClanCastle",
                            "Laboratory",
                            "EagleArtillery",
                            "InfernoTower",
                            "XBow",
                            "AirDefense",
                        ],
                    );
                },
            );

            self.card_with_icon(
                ui,
                icons::USER,
                "Heroes",
                Some("Enable automatic hero upgrades"),
                |s, ui| {
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.heroes.king,
                            "Barbarian King",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.heroes.queen,
                            "Archer Queen",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.heroes.warden,
                            "Grand Warden",
                        );
                        ui.add_space(12.0);
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.heroes.champion,
                            "Royal Champion",
                        );
                    });
                },
            );

            self.card_with_icon(
                ui,
                icons::SHIELD,
                "Walls",
                Some("Spend excess resources on walls"),
                |s, ui| {
                    ui.horizontal(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.walls.enabled,
                            "Auto-upgrade Walls",
                        );
                        ui.add_space(12.0);
                        ui.add_enabled(
                            s.config.upgrade.walls.enabled,
                            egui::DragValue::new(&mut s.config.upgrade.walls.max_level)
                                .range(1..=17)
                                .prefix("Max Level: "),
                        );
                    });
                },
            );

            self.card_with_icon(
                ui,
                icons::LIGHTNING,
                "Laboratory",
                Some("Troop & spell research queue"),
                |s, ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.lab.enabled,
                        "Auto-upgrade Lab",
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Lab Priority Order").color(TEXT_SECONDARY));
                    widgets::string_list_editor(
                        ui,
                        "lab_priority",
                        &mut s.config.upgrade.lab.priority,
                        &mut s.list_drafts,
                        "Troop / Spell name",
                        &["Barbarian", "Archer", "Balloon", "Dragon", "Lightning"],
                    );
                },
            );

            self.card_with_icon(
                ui,
                icons::SPARKLE,
                "Pet House",
                None,
                |s, ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.pet_house.enabled,
                        "Auto-upgrade Pets",
                    );
                },
            );
            });
        });
    }

    pub(crate) fn attack_search_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                self.settings_attack(ui);
                self.settings_search(ui);
            });
        });
    }

    pub(crate) fn donate_scheduler_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                self.settings_donate(ui);
                self.settings_scheduler(ui);
            });
        });
    }

    pub(crate) fn general_accounts_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                self.settings_general(ui);
            });
        });
    }

    pub(crate) fn notify_advanced_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                self.settings_notify(ui);
                self.settings_advanced(ui);
            });
        });
    }

    fn settings_general(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SLIDERS,
            "General",
            Some("Profile & emulator identity"),
            |s, ui| {
                egui::Grid::new("settings_general_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Profile Name").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.profile_name)
                                .desired_width(240.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Emulator").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_source("general_emulator")
                                .selected_text(&s.config.general.emulator)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut s.config.general.emulator,
                                        "MuMu".to_string(),
                                        "MuMu",
                                    );
                                    ui.selectable_value(
                                        &mut s.config.general.emulator,
                                        "BlueStacks5".to_string(),
                                        "BlueStacks5",
                                    );
                                });
                            ui.add(
                                egui::TextEdit::singleline(&mut s.config.general.emulator)
                                    .desired_width(120.0),
                            );
                        });
                        ui.end_row();

                        ui.label(RichText::new("Instance / Lang").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut s.config.general.instance)
                                    .desired_width(80.0),
                            );
                            if resp.changed() {
                                s.emu.instance = s.config.general.instance.clone();
                            }
                            ui.label(RichText::new("Language:").color(TEXT_SECONDARY));
                            ui.add(
                                egui::TextEdit::singleline(&mut s.config.general.language)
                                    .desired_width(60.0),
                            );
                        });
                        ui.end_row();

                        ui.label(RichText::new("Package Name").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.package_name)
                                .desired_width(280.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(8.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.general.auto_launch,
                    "Auto-launch emulator instance if not running",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::CPU,
            "Capture & Touch Backend",
            Some("Frame capture & input injection"),
            |s, ui| {
                egui::Grid::new("settings_backend_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Capture Backend").color(TEXT_SECONDARY));
                        egui::ComboBox::new("background_mode", "")
                            .selected_text(&s.config.general.background_mode)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "SharedFolder".to_string(),
                                    "SharedFolder",
                                );
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "Adb".to_string(),
                                    "Adb (Memory Capture)",
                                );
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "Dxgi".to_string(),
                                    "Dxgi",
                                );
                            });
                        ui.end_row();

                        ui.label(RichText::new("Touch Backend").color(TEXT_SECONDARY));
                        egui::ComboBox::new("input_mode", "")
                            .selected_text(match s.config.general.input_mode {
                                InputMode::Minitouch => "Minitouch (Daemon)",
                                InputMode::LegacyAdb => "Legacy ADB (input tap/swipe)",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.input_mode,
                                    InputMode::Minitouch,
                                    "Minitouch (Daemon)",
                                );
                                ui.selectable_value(
                                    &mut s.config.general.input_mode,
                                    InputMode::LegacyAdb,
                                    "Legacy ADB (input tap/swipe)",
                                );
                            });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                widgets::optional_path_edit(
                    ui,
                    "Shared Folder:",
                    &mut s.config.general.shared_folder_path,
                    "Auto-detect if empty",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::FOLDER,
            "Executable Path Overrides",
            Some("Leave blank for auto-detection"),
            |s, ui| {
                egui::Grid::new("settings_paths_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Install Dir").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.install_dir)
                                .desired_width(340.0)
                                .hint_text("Auto-detect if empty"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("ADB Path").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.adb_path)
                                .desired_width(340.0)
                                .hint_text("Auto-detect if empty"),
                        );
                        ui.end_row();
                    });
            },
        );

        self.card_with_icon(
            ui,
            icons::ARROWS_CLOCKWISE,
            "Multi-Account Rotation",
            Some("Rotate Supercell ID slots (1-16) at the end of each loop"),
            |s, ui| {
                ui.label(
                    RichText::new(
                        "How it works: 1 Profile = 1 Emulator Instance. Select 2 or more account \
                         slots in the exact order you want to rotate. After finishing Collect & \
                         Auto-Upgrade on one account, the bot switches to the next slot and \
                         repeats. Timers (collect/upgrade) are tracked per account, while \
                         settings are shared from this profile.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Start from account").color(TEXT_SECONDARY));
                    let selected_label = match s.config.general.start_account {
                        Some(acc) => format!("Account #{}", acc),
                        None => "Current (no initial switch)".to_string(),
                    };
                    let choices: Vec<u32> = if s.config.general.switch_accounts.is_empty() {
                        (1..=16).collect()
                    } else {
                        s.config.general.switch_accounts.clone()
                    };
                    egui::ComboBox::from_id_source("start_account_sel")
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut s.config.general.start_account,
                                None,
                                "Current (no initial switch)",
                            );
                            for acc in choices {
                                ui.selectable_value(
                                    &mut s.config.general.start_account,
                                    Some(acc),
                                    format!("Account #{}", acc),
                                );
                            }
                        });
                });
                ui.add_space(4.0);
                let note = match s.config.general.start_account {
                    Some(acc) => format!(
                        "Startup behavior: Bot will switch to Account #{} first before running routines, then continue rotation from there.",
                        acc
                    ),
                    None => "Note: Bot starts on whichever account is currently open on screen, then follows the rotation order below.".to_string(),
                };
                ui.label(RichText::new(note).size(11.5).italics().color(TEXT_MUTED));
                ui.add_space(8.0);

                egui::Grid::new("switch_accounts_grid")
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for row in 0..2 {
                            for col in 1..=8 {
                                let acc = (row * 8 + col) as u32;
                                let order_pos = s
                                    .config
                                    .general
                                    .switch_accounts
                                    .iter()
                                    .position(|&x| x == acc);
                                let selected = order_pos.is_some();
                                let label = match order_pos {
                                    Some(idx) => format!("{:>2} #{}", acc, idx + 1),
                                    None => format!("{:>2}", acc),
                                };
                                let resp = ui
                                    .add_sized(
                                        [62.0, 28.0],
                                        egui::SelectableLabel::new(
                                            selected,
                                            RichText::new(label).monospace(),
                                        ),
                                    )
                                    .on_hover_text(match order_pos {
                                        Some(idx) => format!(
                                            "Account {} — Rotation order #{}. Click to remove.",
                                            acc,
                                            idx + 1
                                        ),
                                        None => format!(
                                            "Account {} — Click to add to rotation.",
                                            acc
                                        ),
                                    });
                                if resp.clicked() {
                                    if let Some(pos) = order_pos {
                                        s.config.general.switch_accounts.remove(pos);
                                        if s.config.general.start_account == Some(acc) {
                                            s.config.general.start_account = None;
                                        }
                                    } else {
                                        s.config.general.switch_accounts.push(acc);
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let list = &s.config.general.switch_accounts;
                    let summary = if list.len() <= 1 {
                        "Rotation: Disabled (select at least 2 accounts)".to_string()
                    } else {
                        let order: Vec<String> = list.iter().map(|a| a.to_string()).collect();
                        format!("Rotation order: {}", order.join(" -> "))
                    };
                    ui.label(RichText::new(summary).color(TEXT_SECONDARY));

                    if !list.is_empty() && ui.button("Clear").clicked() {
                        s.config.general.switch_accounts.clear();
                        s.config.general.start_account = None;
                    }
                });
            },
        );
    }

    fn settings_attack(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SWORD,
            "Strategy",
            Some("Attack algorithm & CSV script"),
            |s, ui| {
                egui::ComboBox::new("attack_strategy", "Strategy")
                    .selected_text(&s.config.attack.strategy)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut s.config.attack.strategy,
                            "SmartFarm".to_string(),
                            "Smart Farm",
                        );
                        ui.selectable_value(
                            &mut s.config.attack.strategy,
                            "CSV".to_string(),
                            "CSV Attack",
                        );
                        ui.selectable_value(
                            &mut s.config.attack.strategy,
                            "RedArea".to_string(),
                            "Red Area",
                        );
                        ui.selectable_value(
                            &mut s.config.attack.strategy,
                            "SmartZap".to_string(),
                            "Smart Zap",
                        );
                    });

                ui.add_space(6.0);
                widgets::optional_string_edit(
                    ui,
                    "CSV File:",
                    &mut s.config.attack.csv_file,
                    "Path to CSV attack script (when strategy == CSV)",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::USER,
            "Troop Composition",
            None,
            |s, ui| {
                widgets::map_u32_editor(
                    ui,
                    "attack_troops",
                    &mut s.config.attack.troop_composition,
                    &mut s.list_drafts,
                    &mut s.map_u32_drafts,
                    "Troop name (e.g. Barbarian)",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::LIGHTNING,
            "Spell Usage",
            None,
            |s, ui| {
                widgets::map_bool_editor(
                    ui,
                    "attack_spells",
                    &mut s.config.attack.spell_usage,
                    &mut s.list_drafts,
                    &mut s.map_bool_drafts,
                    "Spell name (e.g. Lightning)",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Hero Usage",
            None,
            |s, ui| {
                widgets::map_bool_editor(
                    ui,
                    "attack_heroes",
                    &mut s.config.attack.hero_usage,
                    &mut s.list_drafts,
                    &mut s.map_bool_drafts,
                    "Hero name (e.g. King)",
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::CLOCK,
            "End Battle Options (EBO)",
            Some("Early exit rules during battle monitoring"),
            |s, ui| {
                let eb = &mut s.config.attack.end_battle;
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_when_loot_zero,
                    "Stop when remaining enemy loot is 0/0/0",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut eb.stop_on_no_loot_change,
                        "Stop on no loot change",
                    );
                    ui.add_space(12.0);
                    ui.add_enabled(
                        eb.stop_on_no_loot_change,
                        egui::DragValue::new(&mut eb.no_loot_change_secs)
                            .range(3..=120)
                            .prefix("Wait: ")
                            .suffix(" s"),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(ui, &mut eb.stop_on_one_star, "Stop at 1 Star");
                    ui.add_space(12.0);
                    widgets::toggle_switch(ui, &mut eb.stop_on_two_stars, "Stop at 2 Stars");
                    ui.add_space(12.0);
                    widgets::toggle_switch(
                        ui,
                        &mut eb.stop_when_storage_full,
                        "Stop when own storage full",
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut eb.stop_on_pct_above, "Stop on % >=");
                    ui.add_space(8.0);
                    ui.add_enabled(
                        eb.stop_on_pct_above,
                        egui::DragValue::new(&mut eb.pct_above_min)
                            .range(1..=100)
                            .suffix("%"),
                    );
                    ui.add_space(16.0);
                    widgets::toggle_switch(
                        ui,
                        &mut eb.stop_on_pct_no_change,
                        "Stop on no % change",
                    );
                    ui.add_space(8.0);
                    ui.add_enabled(
                        eb.stop_on_pct_no_change,
                        egui::DragValue::new(&mut eb.pct_no_change_secs)
                            .range(3..=120)
                            .prefix("Wait: ")
                            .suffix(" s"),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Note: Loot 0 & No Loot Change work immediately. Stars, %, and Storage Full activate once their pixels/ROI are calibrated in roi.rs.",
                    )
                    .size(11.5)
                    .italics()
                    .color(TEXT_MUTED),
                );
            },
        );
    }

    fn settings_search(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::MAGNIFYING_GLASS,
            "Village Search",
            None,
            |s, ui| {
                widgets::toggle_switch(ui, &mut s.config.search.enabled, "Search Enabled");
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.search.next_button_search,
                    "Click Next continuously while searching",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Attacks per cycle:");
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.attacks_per_cycle)
                            .range(1..=10)
                            .suffix("x"),
                    );
                });
            },
        );

        self.card_with_icon(
            ui,
            icons::SLIDERS,
            "Resource & Town Hall Filters",
            Some("Minimum loot & TH range"),
            |s, ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.filters.min_gold)
                            .speed(1000.0)
                            .prefix("Min Gold: "),
                    );
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.filters.min_elixir)
                            .speed(1000.0)
                            .prefix("Min Elixir: "),
                    );
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.filters.min_dark_elixir)
                            .speed(50.0)
                            .prefix("Min Dark Elixir: "),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let min_resp = ui.add(
                        egui::DragValue::new(&mut s.config.search.filters.min_th)
                            .range(1..=17)
                            .prefix("Min TH: "),
                    );
                    let max_resp = ui.add(
                        egui::DragValue::new(&mut s.config.search.filters.max_th)
                            .range(1..=17)
                            .prefix("Max TH: "),
                    );
                    if min_resp.changed()
                        && s.config.search.filters.min_th > s.config.search.filters.max_th
                    {
                        s.config.search.filters.max_th = s.config.search.filters.min_th;
                    }
                    if max_resp.changed()
                        && s.config.search.filters.max_th < s.config.search.filters.min_th
                    {
                        s.config.search.filters.min_th = s.config.search.filters.max_th;
                    }
                });
            },
        );

        self.card_with_icon(
            ui,
            icons::EYE,
            "Dead Base Detection",
            None,
            |s, ui| {
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.search.dead_base.enabled,
                        "Dead Base Detection Enabled",
                    );
                    ui.add_space(12.0);
                    ui.add_enabled(
                        s.config.search.dead_base.enabled,
                        egui::DragValue::new(&mut s.config.search.dead_base.elixir_threshold_k)
                            .prefix("Elixir Threshold: ")
                            .suffix("k"),
                    );
                });
            },
        );

        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Halt Attack (Storage Full)",
            Some("Stop/skip attacking when own home-village resource bars are full"),
            |s, ui| {
                use xbemod_common::{HaltAttackAction, HaltAttackWhen};

                let when_label = |w: HaltAttackWhen| match w {
                    HaltAttackWhen::Disabled => "Disabled (Never halt)",
                    HaltAttackWhen::GoldFull => "Gold Full",
                    HaltAttackWhen::ElixirFull => "Elixir Full",
                    HaltAttackWhen::DarkFull => "Dark Elixir Full",
                    HaltAttackWhen::GoldAndElixirFull => "Gold & Elixir Full",
                    HaltAttackWhen::AllFull => "All Storage Full",
                    HaltAttackWhen::AnyFull => "Any Storage Full",
                };
                egui::ComboBox::new("halt_attack_when", "Halt Attack If")
                    .selected_text(when_label(s.config.search.halt_attack_when))
                    .show_ui(ui, |ui| {
                        for opt in [
                            HaltAttackWhen::Disabled,
                            HaltAttackWhen::GoldFull,
                            HaltAttackWhen::ElixirFull,
                            HaltAttackWhen::DarkFull,
                            HaltAttackWhen::GoldAndElixirFull,
                            HaltAttackWhen::AllFull,
                            HaltAttackWhen::AnyFull,
                        ] {
                            ui.selectable_value(
                                &mut s.config.search.halt_attack_when,
                                opt,
                                when_label(opt),
                            );
                        }
                    });

                ui.add_space(6.0);
                let active = s.config.search.halt_attack_when != HaltAttackWhen::Disabled;
                let action_label = |a: HaltAttackAction| match a {
                    HaltAttackAction::SkipAttack => "Skip Attack (continue other tasks)",
                    HaltAttackAction::ExcludeFromSwitch => {
                        "Exclude Account from Switch (multi-account)"
                    }
                    HaltAttackAction::StopBot => "Stop Bot (single-account only)",
                };
                ui.add_enabled_ui(active, |ui| {
                    egui::ComboBox::new("halt_attack_action", "When Full Action")
                        .selected_text(action_label(s.config.search.halt_attack_action))
                        .show_ui(ui, |ui| {
                            for act in [
                                HaltAttackAction::SkipAttack,
                                HaltAttackAction::ExcludeFromSwitch,
                                HaltAttackAction::StopBot,
                            ] {
                                ui.selectable_value(
                                    &mut s.config.search.halt_attack_action,
                                    act,
                                    action_label(act),
                                );
                            }
                        });
                    ui.add_space(6.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.search.skip_collect_when_full,
                        "Skip Collect Resources when storage is full",
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "If Auto-Upgrade is enabled, upgrades run first before halting. Calibrate bars via Vision Tester -> Test Main Storage.",
                    )
                    .small()
                    .color(TEXT_SECONDARY),
                );
            },
        );
    }

    fn settings_donate(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(ui, icons::SHIELD, "Request Clan Castle", None, |s, ui| {
            ui.horizontal(|ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.request_enabled,
                    "Enable Request CC",
                );
                ui.add_space(12.0);
                ui.add_enabled(
                    s.config.donate.request_enabled,
                    egui::DragValue::new(&mut s.config.donate.request_interval_secs)
                        .range(30..=3600)
                        .suffix("s interval"),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Request text & composition editor will be added later; currently sends active CC request.")
                    .small()
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            widgets::string_list_editor(
                ui,
                "donate_request",
                &mut s.config.donate.request_troops,
                &mut s.list_drafts,
                "Troop name",
                &["Balloon", "Dragon", "ElectroDragon", "Yeti"],
            );
        });

        self.card_with_icon(
            ui,
            icons::USER,
            "Donate Clan Castle (Quick Always)",
            None,
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.donate_enabled,
                    "Enable Donate CC (always quick donate until full)",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.donate.donate_only_on_chat_badge,
                        "Only open chat when red badge detected",
                    );
                    ui.add_space(12.0);
                    ui.label(RichText::new("Fallback:").color(TEXT_SECONDARY));
                    ui.add(
                        egui::DragValue::new(&mut s.config.donate.donate_interval_secs)
                            .range(15..=600)
                            .suffix("s"),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Scrolls:").color(TEXT_SECONDARY));
                    ui.add(
                        egui::DragValue::new(&mut s.config.donate.max_chat_scrolls)
                            .range(0..=5),
                    );
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Donate Troops Priority").color(TEXT_SECONDARY));
                widgets::string_list_editor(
                    ui,
                    "donate_troops",
                    &mut s.config.donate.donate_troops,
                    &mut s.list_drafts,
                    "Troop template stem",
                    &[
                        "Archer",
                        "Barbarian",
                        "Balloon",
                        "Dragon",
                        "ElectroDragon",
                        "Yeti",
                        "Wizard",
                    ],
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Donate Spells Priority").color(TEXT_SECONDARY));
                widgets::string_list_editor(
                    ui,
                    "donate_spells",
                    &mut s.config.donate.donate_spells,
                    &mut s.list_drafts,
                    "Spell template stem",
                    &["Rage", "Freeze", "Poison", "Lightning", "Healing"],
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Donate Sieges Priority").color(TEXT_SECONDARY));
                widgets::string_list_editor(
                    ui,
                    "donate_sieges",
                    &mut s.config.donate.donate_sieges,
                    &mut s.list_drafts,
                    "Siege template stem",
                    &[
                        "StoneSlammer",
                        "SiegeBarracks",
                        "LogLauncher",
                        "BattleBlimp",
                        "WallWrecker",
                    ],
                );
            },
        );
    }

    fn settings_scheduler(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::CLOCK,
            "Boosts & Periodic Tasks",
            None,
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.scheduler.boost_barracks,
                    "Boost Barracks",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(ui, &mut s.config.scheduler.boost_heroes, "Boost Heroes");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.scheduler.clock_tower,
                        "Clock Tower Boost",
                    );
                    ui.add_space(12.0);
                    ui.add_enabled(
                        s.config.scheduler.clock_tower,
                        egui::DragValue::new(&mut s.config.scheduler.clock_tower_interval_hours)
                            .range(1..=168)
                            .prefix("Interval: ")
                            .suffix(" h"),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut s.config.scheduler.shield_check, "Shield Check");
                    ui.add_space(12.0);
                    ui.add_enabled(
                        s.config.scheduler.shield_check,
                        egui::DragValue::new(
                            &mut s.config.scheduler.shield_check_interval_minutes,
                        )
                        .range(1..=1440)
                        .prefix("Interval: ")
                        .suffix(" min"),
                    );
                });
            },
        );
    }

    fn settings_notify(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::BELL,
            "Notification Channels (Optional)",
            Some("Discord, Telegram & Pushbullet"),
            |s, ui| {
                egui::Grid::new("settings_notify_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Discord Webhook").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.discord_webhook)
                                .desired_width(340.0)
                                .hint_text("https://discord.com/api/webhooks/..."),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Telegram Bot Token").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.telegram_bot_token)
                                .desired_width(340.0)
                                .hint_text("123456:ABC-DEF..."),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Telegram Chat ID").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.telegram_chat_id)
                                .desired_width(220.0)
                                .hint_text("-100..."),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Pushbullet Token").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.pushbullet_token)
                                .desired_width(340.0)
                                .hint_text("o.xxxxxxxx"),
                        );
                        ui.end_row();
                    });
            },
        );

        self.card_with_icon(ui, icons::SPARKLE, "Notification Events", None, |s, ui| {
            widgets::string_list_editor(
                ui,
                "notify_events",
                &mut s.config.notify.events,
                &mut s.list_drafts,
                "Event name",
                &["LootSummary", "UpgradeStarted", "BotError", "BotStopped"],
            );
        });
    }

    fn settings_advanced(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::EYE,
            "Vision & Confidence",
            Some("Matching thresholds"),
            |s, ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut s.config.advanced.ocr_confidence)
                            .range(0.0..=1.0)
                            .speed(0.01)
                            .prefix("OCR Confidence: "),
                    );
                    ui.add(
                        egui::DragValue::new(&mut s.config.advanced.template_confidence)
                            .range(0.0..=1.0)
                            .speed(0.01)
                            .prefix("Template Confidence: "),
                    );
                });
            },
        );

        self.card_with_icon(ui, icons::WRENCH, "Runtime Flags", None, |s, ui| {
            widgets::toggle_switch(
                ui,
                &mut s.config.advanced.debug_images,
                "Save debug screenshots (Temp/Debug)",
            );
            ui.add_space(4.0);
            widgets::toggle_switch(ui, &mut s.config.advanced.headless, "Headless mode");
            ui.add_space(4.0);
            widgets::toggle_switch(
                ui,
                &mut s.config.advanced.multi_instance,
                "Allow multi-instance",
            );
        });
    }
}

