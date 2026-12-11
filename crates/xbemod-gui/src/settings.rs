//! Settings tab & Upgrades tab UI covering all BotConfig fields.

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icons;
use xbemod_common::InputMode;

use crate::app::ConfigApp;
use crate::theme::{DANGER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets;

const KNOWN_UPGRADE_BUILDINGS: &[(&str, &[&str])] = &[
    ("Town Hall & Core", &[
        "Town Hall",
        "Clan Castle",
        "Laboratory",
        "Spell Factory",
        "Dark Spell Factory",
        "Barracks",
        "Dark Barracks",
        "Army Camp",
        "Workshop",
        "Blacksmith",
        "Pet House",
        "Hero Hall",
    ]),
    ("Resources & Storage", &[
        "Gold Mine",
        "Elixir Collector",
        "Dark Elixir Drill",
        "Gold Storage",
        "Elixir Storage",
        "Dark Elixir Storage",
    ]),
    ("Defenses", &[
        "Cannon",
        "Archer Tower",
        "Mortar",
        "Air Defense",
        "Wizard Tower",
        "Air Sweeper",
        "Hidden Tesla",
        "Bomb Tower",
        "X-Bow",
        "Inferno Tower",
        "Eagle Artillery",
        "Scattershot",
        "Builder's Hut",
        "Spell Tower",
        "Monolith",
        "Multi-Archer Tower",
        "Ricochet Cannon",
        "Firespitter",
        "Multi-Gear Tower",
        "Revenge Tower",
        "Super Wizard Tower",
    ]),
    ("Traps", &[
        "Bomb",
        "Spring Trap",
        "Giant Bomb",
        "Air Bomb",
        "Seeking Air Mine",
        "Skeleton Trap",
        "Tornado Trap",
        "Giga Bomb",
    ]),
];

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
                ui.columns(2, |cols| {
                    self.card_upgrade_core(&mut cols[0]);
                    self.card_upgrade_reserves(&mut cols[1]);
                    self.card_upgrade_walls(&mut cols[1]);
                    self.card_upgrade_lab_pets(&mut cols[1]);
                });
            });
        });
    }

    fn card_upgrade_core(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SLIDERS,
            "Auto-Upgrade & Mode",
            Some("Core auto-upgrade, heroes, ignored buildings & resource filter"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.enabled,
                    "Enable Auto-Upgrade",
                );
                ui.add_space(8.0);

                egui::Grid::new("upgrade_core_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Upgrade Mode").color(TEXT_SECONDARY));
                        let mode_label = if s.config.upgrade.chk_rush_th {
                            "Rush TH (Offense & Heroes)"
                        } else {
                            "Priority (Balanced)"
                        };
                        egui::ComboBox::new("upgrade_mode", "")
                            .selected_text(mode_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.upgrade.chk_rush_th,
                                    false,
                                    "Priority (Balanced)",
                                );
                                ui.selectable_value(
                                    &mut s.config.upgrade.chk_rush_th,
                                    true,
                                    "Rush TH (Offense & Heroes)",
                                );
                            });
                        ui.end_row();

                        ui.label(RichText::new("TH Level").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.town_hall_level)
                                    .range(0..=17)
                                    .prefix("TH "),
                            )
                            .on_hover_text("Dipakai Builder Apprentice (>= TH9) dan batas Stay at TH (manual sampai deteksi TH otomatis jadi).");
                            ui.label(
                                RichText::new("(Apprentice >=9 & Stay TH)")
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.end_row();

                        ui.label(RichText::new("Stay at TH").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.stay_at_th_level)
                                    .range(0..=17)
                                    .prefix("Max TH "),
                            )
                            .on_hover_text("Skip upgrade Town Hall jika TH Level >= nilai ini (0 = bebas).");
                            let cap_txt = if s.config.upgrade.stay_at_th_level == 0 {
                                "(0 = bebas up TH)"
                            } else {
                                "(Skip TH jika >= batas)"
                            };
                            ui.label(RichText::new(cap_txt).small().color(TEXT_MUTED));
                        });
                        ui.end_row();
                    });

                ui.add_space(4.0);
                let mode_hint = if s.config.upgrade.chk_rush_th {
                    "Mode Rush TH: Fokus Hero, Workshop, Blacksmith, Spell Factory, Barracks (skip bangunan Essential lain)."
                } else {
                    "Mode Priority: Fokus Lab, Barracks, CC, Pet House, Storage, Army, TH, lalu bangunan Essential."
                };
                ui.add(egui::Label::new(RichText::new(mode_hint).small().color(TEXT_MUTED)).wrap());

                ui.add_space(8.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.hero_priority,
                    "Hero Priority",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new("Dahulukan upgrade Hero di atas bangunan biasa.")
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.upgrade_other_defenses,
                    "Other Defenses",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new("Prioritaskan defense (Cannon, Archer Tower, Mortar, X-Bow, Inferno, dll) di atas bangunan biasa.")
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.use_builder_potion,
                    "Use Builder Potion",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new("Aktifkan Builder Potion jika 0 builder bebas & sisa waktu upgrade tercepat > 1 hari.")
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Hero Books").size(12.5).strong().color(TEXT_SECONDARY));
                    ui.label(RichText::new("(Belum bisa dipakai)").small().color(TEXT_MUTED));
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.use_hero_books,
                            "Use Hero Books",
                        );
                        ui.add_space(12.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.hero_min_upgrade_days)
                                .range(0..=30)
                                .prefix("Min Days: "),
                        );
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Ignored Upgrades (Exact CoC Building)")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let picker = s
                    .list_drafts
                    .entry("ignored_upgrades_picker".to_string())
                    .or_insert_with(|| "Mortar".to_string());

                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_source("ignored_building_picker")
                        .selected_text(picker.as_str())
                        .show_ui(ui, |ui| {
                            for (cat, items) in KNOWN_UPGRADE_BUILDINGS {
                                ui.label(RichText::new(*cat).small().strong().color(TEXT_MUTED));
                                for &b in *items {
                                    ui.selectable_value(picker, b.to_string(), b);
                                }
                                ui.separator();
                            }
                        });
                    let already = s
                        .config
                        .upgrade
                        .ignored_upgrades
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(picker));
                    if ui
                        .add_enabled(!already, egui::Button::new(format!("{}  Add", icons::PLUS)))
                        .clicked()
                    {
                        s.config.upgrade.ignored_upgrades.push(picker.clone());
                    }
                    if !s.config.upgrade.ignored_upgrades.is_empty()
                        && ui
                            .button(RichText::new("Clear").color(DANGER))
                            .clicked()
                    {
                        s.config.upgrade.ignored_upgrades.clear();
                    }
                });

                ui.add_space(6.0);
                if s.config.upgrade.ignored_upgrades.is_empty() {
                    ui.label(RichText::new("No buildings ignored.").italics().color(TEXT_MUTED));
                } else {
                    let mut remove_idx: Option<usize> = None;
                    for (i, item) in s.config.upgrade.ignored_upgrades.iter().enumerate() {
                        ui.push_id(("ignored_row", i), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("#{:<2}", i + 1))
                                        .monospace()
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                                ui.label(RichText::new(item).color(TEXT_PRIMARY));
                                if ui
                                    .button(RichText::new(icons::TRASH).color(DANGER))
                                    .on_hover_text("Remove")
                                    .clicked()
                                {
                                    remove_idx = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = remove_idx {
                        s.config.upgrade.ignored_upgrades.remove(i);
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Heroes (Disable untuk skip)")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(ui, &mut s.config.upgrade.heroes.king, "Barbarian King");
                    ui.add_space(12.0);
                    widgets::toggle_switch(ui, &mut s.config.upgrade.heroes.queen, "Archer Queen");
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(ui, &mut s.config.upgrade.heroes.warden, "Grand Warden");
                    ui.add_space(12.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.heroes.champion,
                        "Royal Champion",
                    );
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Ignore Resource")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(ui, &mut s.config.upgrade.ignore_gold, "Ignore Gold");
                    ui.add_space(12.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.ignore_elixir,
                        "Ignore Elixir",
                    );
                    ui.add_space(12.0);
                    widgets::toggle_switch(ui, &mut s.config.upgrade.ignore_dark, "Ignore Dark");
                });
            },
        );
    }

    fn card_upgrade_reserves(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Builder Reserves & Min Resources",
            Some("Hero builder reserve & regular building resource floor"),
            |s, ui| {
                egui::Grid::new("upgrade_reserves_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Hero Reserved").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.hero_reserved_builder)
                                .range(0..=6)
                                .suffix(" builder"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Gold").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_gold)
                                .range(0..=50_000_000)
                                .speed(10_000.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Elixir").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_elixir)
                                .range(0..=50_000_000)
                                .speed(10_000.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Min Gold/Elixir berlaku untuk bangunan biasa (bypass: Town Hall, Heroes, Barracks, Laboratory).",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            },
        );
    }

    fn card_upgrade_walls(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Wall Upgrade",
            Some("Wall auto-upgrade & builder reserve rules"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.walls.enabled,
                    "Auto-upgrade Walls",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.upgrade_wall_save_builder,
                    "Save 1 Builder for Walls",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.use_wall_reserve_builder,
                    "Use Wall Reserve Builder",
                );
                ui.add_space(6.0);
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.walls.max_level)
                                .range(1..=20)
                                .prefix("Max Level: "),
                        );
                        ui.label(
                            RichText::new("(Perlu deteksi TH sendiri)").small().color(TEXT_MUTED),
                        );
                    });
                });
            },
        );
    }

    fn card_upgrade_lab_pets(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::LIGHTNING,
            "Laboratory & Pet House",
            Some("Belum siap / Coming soon"),
            |s, ui| {
                ui.add_enabled_ui(false, |ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.lab.enabled,
                        "Auto-upgrade Lab",
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new("Lab Priority Order").color(TEXT_SECONDARY));
                    widgets::string_list_editor(
                        ui,
                        "lab_priority",
                        &mut s.config.upgrade.lab.priority,
                        &mut s.list_drafts,
                        "Troop / Spell name",
                        &["Barbarian", "Archer", "Balloon", "Dragon", "Lightning"],
                    );

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.pet_house.enabled,
                        "Auto-upgrade Pets",
                    );
                });
            },
        );
    }
    pub(crate) fn attack_search_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                ui.columns(2, |cols| {
                    self.card_halt_attack(&mut cols[0]);
                    self.card_strategy_army(&mut cols[1]);
                });
                ui.columns(2, |cols| {
                    self.card_search_filters(&mut cols[0]);
                    self.card_end_battle(&mut cols[1]);
                });
            });
        });
    }

    pub(crate) fn donate_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                ui.columns(2, |cols| {
                    self.card_request_cc(&mut cols[0]);
                    self.card_donate_cc(&mut cols[1]);
                });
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

    fn card_halt_attack(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Halt Attack (Storage Full)",
            Some("Stop/skip when own resource bars are full"),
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
                let active = s.config.search.halt_attack_when != HaltAttackWhen::Disabled;
                let action_label = |a: HaltAttackAction| match a {
                    HaltAttackAction::SkipAttack => "Skip Attack (continue other tasks)",
                    HaltAttackAction::ExcludeFromSwitch => {
                        "Exclude Account from Switch (multi-account)"
                    }
                    HaltAttackAction::StopBot => "Stop Bot (single-account only)",
                };

                egui::Grid::new("halt_attack_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Halt Attack If").color(TEXT_SECONDARY));
                        egui::ComboBox::new("halt_attack_when", "")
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
                        ui.end_row();

                        ui.label(RichText::new("When Full").color(TEXT_SECONDARY));
                        ui.add_enabled_ui(active, |ui| {
                            egui::ComboBox::new("halt_attack_action", "")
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
                        });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.add_enabled_ui(active, |ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.search.skip_collect_when_full,
                        "Skip Collect Resources when storage is full",
                    );
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "If Auto-Upgrade is enabled, upgrades run first before halting. Calibrate via Vision Tester -> Test Main Storage.",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            },
        );
    }

    fn card_strategy_army(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SWORD,
            "Strategy & Army",
            Some("Attack algorithm, SmartZap & saved army"),
            |s, ui| {
                egui::Grid::new("attack_strategy_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Strategy").color(TEXT_SECONDARY));
                        egui::ComboBox::new("attack_strategy", "")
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
                            });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                widgets::optional_string_edit(
                    ui,
                    "CSV File:",
                    &mut s.config.attack.csv_file,
                    "Path to CSV script (strategy == CSV)",
                );

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                widgets::toggle_switch(
                    ui,
                    &mut s.config.attack.smart_zap,
                    "SmartZap (46-49% Lightning rescue)",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Zaps low-HP targets at 0 stars (46-49%) to push 50% 1-star win.",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                widgets::toggle_switch(
                    ui,
                    &mut s.config.attack.use_saved_army,
                    "Use Saved Army (placeholder)",
                );
                ui.add_space(6.0);
                ui.add_enabled_ui(s.config.attack.use_saved_army, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Army Slot:").color(TEXT_SECONDARY));
                        egui::ComboBox::from_id_source("saved_army_slot")
                            .selected_text(format!("Army {}", s.config.attack.saved_army_slot))
                            .show_ui(ui, |ui| {
                                for slot in 1u8..=3 {
                                    ui.selectable_value(
                                        &mut s.config.attack.saved_army_slot,
                                        slot,
                                        format!("Army {}", slot),
                                    );
                                }
                            });
                    });
                });
            },
        );
    }

    fn card_search_filters(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::MAGNIFYING_GLASS,
            "Village Search & Filters",
            Some("Search, loot/TH filters & dead base"),
            |s, ui| {
                widgets::toggle_switch(ui, &mut s.config.search.enabled, "Search Enabled");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Max searches:").color(TEXT_SECONDARY));
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.max_searches)
                            .range(1..=500),
                    );
                    ui.add_space(12.0);
                    ui.label(RichText::new("Attacks/cycle:").color(TEXT_SECONDARY));
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.attacks_per_cycle)
                            .range(1..=10)
                            .suffix("x"),
                    );
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Resource Filters")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);

                egui::Grid::new("search_filters_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Min Gold").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_gold)
                                .speed(1000.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Elixir").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_elixir)
                                .speed(1000.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Dark Elixir").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_dark_elixir)
                                .speed(50.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Dead Base Detection")
                            .size(12.5)
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.label(RichText::new("(Belum siap / Coming soon)").small().color(TEXT_MUTED));
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    s.config.search.dead_base.enabled = false;
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.search.dead_base.enabled,
                        "Dead Base Detection Enabled",
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.dead_base.elixir_threshold_k)
                            .prefix("Elixir Threshold: ")
                            .suffix("k"),
                    );
                });
            },
        );
    }

    fn card_end_battle(&mut self, ui: &mut egui::Ui) {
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
                    ui.add_space(8.0);
                    ui.add_enabled(
                        eb.stop_on_no_loot_change,
                        egui::DragValue::new(&mut eb.no_loot_change_secs)
                            .range(3..=120)
                            .prefix("Wait: ")
                            .suffix(" s"),
                    );
                });
                ui.add_space(4.0);
                widgets::toggle_switch(ui, &mut eb.stop_on_one_star, "Stop at 1 Star");
                ui.add_space(4.0);
                widgets::toggle_switch(ui, &mut eb.stop_on_two_stars, "Stop at 2 Stars");
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_when_storage_full,
                    "Stop when own storage full",
                );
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
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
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
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Note: Loot 0 & No Loot Change work immediately. Stars, %, and Storage Full activate once calibrated in roi.rs.",
                        )
                        .size(11.5)
                        .italics()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            },
        );
    }

    fn card_request_cc(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            "Request Clan Castle",
            Some("Automatic CC troop request"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.request_enabled,
                    "Enable Request CC",
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Interval:").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.donate.request_interval_secs)
                                .range(30..=3600)
                                .suffix(" s"),
                        );
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Request composition editor belum aktif; saat ini mengirim request CC aktif.",
                            )
                            .small()
                            .color(TEXT_MUTED),
                        )
                        .wrap(),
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
            },
        );
    }

    fn card_donate_cc(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::USER,
            "Donate Clan Castle",
            Some("Quick donate when chat badge detected or alongside Request CC"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.donate_enabled,
                    "Enable Donate",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Min Elixir to Donate:").color(TEXT_SECONDARY));
                    ui.add_enabled(
                        s.config.donate.donate_enabled,
                        egui::DragValue::new(&mut s.config.donate.min_elixir_to_donate)
                            .range(0..=50_000_000)
                            .speed(10_000.0),
                    );
                    if s.config.donate.min_elixir_to_donate == 0 {
                        ui.label(RichText::new("(0 = no limit)").small().color(TEXT_MUTED));
                    }
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Cek badge merah di MainScreen tanpa cooldown; jika ada badge, donate dulu baru request. Scroll chat otomatis pakai tombol scroll.",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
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

