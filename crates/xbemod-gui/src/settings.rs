//! Settings tab & Upgrades tab UI covering all BotConfig fields.

use eframe::egui;
use xbemod_common::InputMode;

use crate::app::ConfigApp;
use crate::widgets;

const SETTINGS_TABS: &[&str] = &[
    "General",
    "Attack",
    "Search",
    "Donate",
    "Scheduler",
    "Notify",
    "Emulator",
    "Advanced",
];

impl ConfigApp {
    pub(crate) fn upgrades_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.card(ui, "Building Priority Order", |s, ui| {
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
            });

            self.card(ui, "Heroes", |s, ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut s.config.upgrade.heroes.king, "Barbarian King");
                    ui.checkbox(&mut s.config.upgrade.heroes.queen, "Archer Queen");
                    ui.checkbox(&mut s.config.upgrade.heroes.warden, "Grand Warden");
                    ui.checkbox(&mut s.config.upgrade.heroes.champion, "Royal Champion");
                });
            });

            self.card(ui, "Walls", |s, ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.config.upgrade.walls.enabled, "Auto-upgrade Walls");
                    ui.add_enabled(
                        s.config.upgrade.walls.enabled,
                        egui::DragValue::new(&mut s.config.upgrade.walls.max_level)
                            .range(1..=17)
                            .prefix("Max Level: "),
                    );
                });
            });

            self.card(ui, "Laboratory", |s, ui| {
                ui.checkbox(&mut s.config.upgrade.lab.enabled, "Auto-upgrade Lab");
                ui.add_space(4.0);
                ui.label("Lab Priority Order:");
                widgets::string_list_editor(
                    ui,
                    "lab_priority",
                    &mut s.config.upgrade.lab.priority,
                    &mut s.list_drafts,
                    "Troop / Spell name",
                    &["Barbarian", "Archer", "Balloon", "Dragon", "Lightning"],
                );
            });

            self.card(ui, "Pet House", |s, ui| {
                ui.checkbox(
                    &mut s.config.upgrade.pet_house.enabled,
                    "Auto-upgrade Pets",
                );
            });
        });
    }

    pub(crate) fn settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in SETTINGS_TABS.iter().enumerate() {
                if ui.selectable_label(self.settings_subtab == i, *name).clicked() {
                    self.settings_subtab = i;
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            match self.settings_subtab {
                0 => self.settings_general(ui),
                1 => self.settings_attack(ui),
                2 => self.settings_search(ui),
                3 => self.settings_donate(ui),
                4 => self.settings_scheduler(ui),
                5 => self.settings_notify(ui),
                6 => self.card(ui, "MuMu Emulator Controls", |s, ui| {
                    s.emulator_tab(ui);
                }),
                7 => self.settings_advanced(ui),
                _ => {}
            }
        });
    }

    fn settings_general(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "General", |s, ui| {
            ui.horizontal(|ui| {
                ui.label("Profile Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.profile_name)
                        .desired_width(200.0),
                );
            });

            ui.horizontal(|ui| {
                ui.label("Emulator:");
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

            ui.horizontal(|ui| {
                ui.label("Instance:");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.instance)
                        .desired_width(80.0),
                );
                if resp.changed() {
                    s.emu.instance = s.config.general.instance.clone();
                }
                ui.label("Language:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.language)
                        .desired_width(60.0),
                );
            });

            ui.horizontal(|ui| {
                ui.label("Package Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.package_name)
                        .desired_width(260.0),
                );
            });

            ui.checkbox(
                &mut s.config.general.auto_launch,
                "Auto-launch emulator instance if not running",
            );
        });

        self.card(ui, "Capture & Touch Backend", |s, ui| {
            egui::ComboBox::new("background_mode", "Capture Backend")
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

            widgets::optional_path_edit(
                ui,
                "Shared Folder:",
                &mut s.config.general.shared_folder_path,
                "Auto-detect if empty",
            );

            egui::ComboBox::new("input_mode", "Touch Backend")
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
        });

        self.card(ui, "Executable Path Overrides", |s, ui| {
            ui.horizontal(|ui| {
                ui.label("Install Dir:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.install_dir)
                        .desired_width(300.0)
                        .hint_text("Auto-detect if empty"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("ADB Path:  ");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.general.adb_path)
                        .desired_width(300.0)
                        .hint_text("Auto-detect if empty"),
                );
            });
        });
    }

    fn settings_attack(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Strategy", |s, ui| {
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

            widgets::optional_string_edit(
                ui,
                "CSV File:",
                &mut s.config.attack.csv_file,
                "Path to CSV attack script (when strategy == CSV)",
            );
        });

        self.card(ui, "Troop Composition", |s, ui| {
            widgets::map_u32_editor(
                ui,
                "attack_troops",
                &mut s.config.attack.troop_composition,
                &mut s.list_drafts,
                &mut s.map_u32_drafts,
                "Troop name (e.g. Barbarian)",
            );
        });

        self.card(ui, "Spell Usage", |s, ui| {
            widgets::map_bool_editor(
                ui,
                "attack_spells",
                &mut s.config.attack.spell_usage,
                &mut s.list_drafts,
                &mut s.map_bool_drafts,
                "Spell name (e.g. Lightning)",
            );
        });

        self.card(ui, "Hero Usage", |s, ui| {
            widgets::map_bool_editor(
                ui,
                "attack_heroes",
                &mut s.config.attack.hero_usage,
                &mut s.list_drafts,
                &mut s.map_bool_drafts,
                "Hero name (e.g. King)",
            );
        });
    }

    fn settings_search(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Village Search", |s, ui| {
            ui.checkbox(&mut s.config.search.enabled, "Search Enabled");
            ui.checkbox(
                &mut s.config.search.next_button_search,
                "Click Next continuously while searching",
            );
        });

        self.card(ui, "Resource & Town Hall Filters", |s, ui| {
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
        });

        self.card(ui, "Dead Base Detection", |s, ui| {
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut s.config.search.dead_base.enabled,
                    "Dead Base Detection Enabled",
                );
                ui.add_enabled(
                    s.config.search.dead_base.enabled,
                    egui::DragValue::new(&mut s.config.search.dead_base.elixir_threshold_k)
                        .prefix("Elixir Threshold: ")
                        .suffix("k"),
                );
            });
        });
    }

    fn settings_donate(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Request Troops", |s, ui| {
            widgets::string_list_editor(
                ui,
                "donate_request",
                &mut s.config.donate.request_troops,
                &mut s.list_drafts,
                "Troop name",
                &["Balloon", "Dragon", "ElectroDragon", "Yeti"],
            );
        });

        self.card(ui, "Donate Troops", |s, ui| {
            widgets::string_list_editor(
                ui,
                "donate_troops",
                &mut s.config.donate.donate_troops,
                &mut s.list_drafts,
                "Troop name",
                &["Archer", "Barbarian", "Balloon", "Wizard"],
            );
        });

        self.card(ui, "Whitelist", |s, ui| {
            widgets::string_list_editor(
                ui,
                "donate_whitelist",
                &mut s.config.donate.whitelist,
                &mut s.list_drafts,
                "Player / Keyword",
                &[],
            );
        });

        self.card(ui, "Blacklist", |s, ui| {
            widgets::string_list_editor(
                ui,
                "donate_blacklist",
                &mut s.config.donate.blacklist,
                &mut s.list_drafts,
                "Player / Keyword",
                &[],
            );
        });
    }

    fn settings_scheduler(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Boosts & Tasks", |s, ui| {
            ui.checkbox(&mut s.config.scheduler.boost_barracks, "Boost Barracks");
            ui.checkbox(&mut s.config.scheduler.boost_heroes, "Boost Heroes");
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.config.scheduler.clock_tower, "Clock Tower Boost");
                ui.add_enabled(
                    s.config.scheduler.clock_tower,
                    egui::DragValue::new(&mut s.config.scheduler.clock_tower_interval_hours)
                        .range(1..=168)
                        .prefix("Interval: ")
                        .suffix(" h"),
                );
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.config.scheduler.shield_check, "Shield Check");
                ui.add_enabled(
                    s.config.scheduler.shield_check,
                    egui::DragValue::new(&mut s.config.scheduler.shield_check_interval_minutes)
                        .range(1..=1440)
                        .prefix("Interval: ")
                        .suffix(" min"),
                );
            });
        });
    }

    fn settings_notify(&mut self, ui: &mut egui::Ui) {
        self.card(ui, "Notification Channels (Optional)", |s, ui| {
            ui.horizontal(|ui| {
                ui.label("Discord Webhook:   ");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.notify.discord_webhook)
                        .desired_width(300.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Telegram Bot Token:");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.notify.telegram_bot_token)
                        .desired_width(300.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Telegram Chat ID:  ");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.notify.telegram_chat_id)
                        .desired_width(200.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Pushbullet Token:  ");
                ui.add(
                    egui::TextEdit::singleline(&mut s.config.notify.pushbullet_token)
                        .desired_width(300.0),
                );
            });
        });

        self.card(ui, "Notification Events", |s, ui| {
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
        self.card(ui, "Vision & Confidence", |s, ui| {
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
        });

        self.card(ui, "Runtime Flags", |s, ui| {
            ui.checkbox(
                &mut s.config.advanced.debug_images,
                "Save debug screenshots (Temp/Debug)",
            );
            ui.checkbox(&mut s.config.advanced.headless, "Headless mode");
            ui.checkbox(
                &mut s.config.advanced.multi_instance,
                "Allow multi-instance",
            );
        });
    }
}
