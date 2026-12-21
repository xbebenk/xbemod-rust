//! Settings tab & Upgrades tab UI covering all BotConfig fields.

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icons;
use xbemod_common::InputMode;

use crate::app::ConfigApp;
use crate::theme::{DANGER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets;

const KNOWN_LAB_UNITS: &[(&str, &[&str])] = &[
    ("Elixir Troops", &[
        "Barbarian", "Archer", "Giant", "Goblin", "Wall Breaker", "Balloon",
        "Wizard", "Healer", "Dragon", "P.E.K.K.A", "Baby Dragon", "Miner",
        "Electro Dragon", "Yeti", "Dragon Rider", "Electro Titan", "Root Rider",
        "Thrower",
    ]),
    ("Dark Troops", &[
        "Minion", "Hog Rider", "Valkyrie", "Golem", "Witch", "Lava Hound",
        "Bowler", "Ice Golem", "Headhunter", "Apprentice Warden", "Druid", "Furnace",
    ]),
    ("Elixir Spells", &[
        "Lightning Spell", "Healing Spell", "Rage Spell", "Jump Spell",
        "Freeze Spell", "Clone Spell", "Invisibility Spell", "Recall Spell",
        "Revive Spell",
    ]),
    ("Dark Spells", &[
        "Poison Spell", "Earthquake Spell", "Haste Spell", "Skeleton Spell",
        "Bat Spell", "Overgrowth Spell", "Ice Block Spell", "Angry Spell",
    ]),
    ("Siege Machines", &[
        "Wall Wrecker", "Battle Blimp", "Stone Slammer", "Siege Barracks",
        "Log Launcher", "Flame Flinger", "Battle Drill", "Troop Launcher",
    ]),
];

const KNOWN_EQUIPMENTS: &[(&str, &[&str])] = &[
    ("Barbarian King", &[
        "Barbarian Puppet", "Rage Vial", "Earthquake Boots", "Vampstache",
        "Giant Gauntlet", "Spiky Ball", "Snake Bracelet",
    ]),
    ("Archer Queen", &[
        "Archer Puppet", "Invisibility Vial", "Giant Arrow", "Healer Puppet",
        "Frozen Arrow", "Magic Mirror", "Action Figure",
    ]),
    ("Minion Prince", &[
        "Henchmen Puppet", "Dark Orb", "Metal Pants", "Noble Iron",
    ]),
    ("Grand Warden", &[
        "Eternal Tome", "Life Gem", "Rage Gem", "Healing Tome",
        "Fireball", "Lavaloon Puppet",
    ]),
    ("Royal Champion", &[
        "Royal Gem", "Seeking Shield", "Hog Rider Puppet", "Haste Vial",
        "Rocket Spear", "Electro Boots",
    ]),
];

const KNOWN_PETS: &[&str] = &[
    "L.A.S.S.I",
    "Electro Owl",
    "Mighty Yak",
    "Unicorn",
    "Frosty",
    "Diggy",
    "Poison Lizard",
    "Phoenix",
    "Spirit Fox",
    "Angry Jelly",
    "Sneezy",
];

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
                widgets::responsive_columns_2_or_1(
                    ui,
                    self,
                    380.0,
                    |s, ui| {
                        s.card_upgrade_core(ui);
                    },
                    |s, ui| {
                        s.card_upgrade_reserves(ui);
                        s.card_upgrade_walls(ui);
                        s.card_upgrade_lab(ui);
                        s.card_upgrade_blacksmith(ui);
                        s.card_upgrade_pets(ui);
                    },
                );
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
                                    .range(0..=18)
                                    .prefix("TH "),
                            )
                            .on_hover_text("Terisi otomatis saat start via template TH_5..18 (nilai manual jadi fallback jika template belum ada).");
                            ui.label(
                                RichText::new("(Auto-detect / fallback)")
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.end_row();

                        ui.label(RichText::new("Stay at TH").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.stay_at_th_level)
                                    .range(0..=18)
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
                    ui.horizontal_wrapped(|ui| {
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

                ui.horizontal_wrapped(|ui| {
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
                    if ui
                        .button("Defaults")
                        .on_hover_text("Tambahkan default ignore (Collectors/Drill & semua Traps)")
                        .clicked()
                    {
                        for &item in &xbemod_common::DEFAULT_IGNORED_UPGRADES {
                            if !s
                                .config
                                .upgrade
                                .ignored_upgrades
                                .iter()
                                .any(|x| x.eq_ignore_ascii_case(item))
                            {
                                s.config.upgrade.ignored_upgrades.push(item.to_string());
                            }
                        }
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
                ui.add_space(6.0);
                egui::Grid::new("upgrade_walls_resources_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.walls.use_gold,
                            "Use Gold",
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Min Gold").color(TEXT_SECONDARY));
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.walls.min_gold)
                                    .range(0..=50_000_000)
                                    .speed(10_000.0),
                            );
                        });
                        ui.end_row();

                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.walls.use_elixir,
                            "Use Elixir",
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Min Elixir").color(TEXT_SECONDARY));
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.walls.min_elixir)
                                    .range(0..=50_000_000)
                                    .speed(10_000.0),
                            );
                        });
                        ui.end_row();
                    });
                ui.add_space(6.0);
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
                let th_src = s.config.upgrade.town_hall_level;
                if th_src > 0 {
                    s.config.upgrade.walls.max_level =
                        xbemod_core::village::townhall::max_wall_for_th(th_src);
                }
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.walls.max_level)
                                .range(0..=20)
                                .prefix("Max Level: "),
                        );
                        let hint = if th_src > 0 {
                            format!("(Auto dari TH{})", th_src)
                        } else {
                            "(Auto saat own-TH terdeteksi)".to_string()
                        };
                        ui.label(RichText::new(hint).small().color(TEXT_MUTED));
                    });
                });
            },
        );
    }

    fn grouped_priority_picker(
        ui: &mut egui::Ui,
        id: &str,
        list: &mut Vec<String>,
        drafts: &mut std::collections::HashMap<String, String>,
        groups: &[(&str, &[&str])],
        default_pick: &str,
    ) {
        let picker = drafts
            .entry(format!("{}_picker", id))
            .or_insert_with(|| default_pick.to_string());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_source(format!("{}_combo", id))
                .selected_text(picker.as_str())
                .show_ui(ui, |ui| {
                    for (cat, items) in groups {
                        ui.label(RichText::new(*cat).small().strong().color(TEXT_MUTED));
                        for &item in *items {
                            ui.selectable_value(picker, item.to_string(), item);
                        }
                        ui.separator();
                    }
                });
            let exists = list.iter().any(|x| x.eq_ignore_ascii_case(picker));
            if ui
                .add_enabled(!exists, egui::Button::new(format!("{}  Add", icons::PLUS)))
                .clicked()
            {
                list.push(picker.clone());
            }
            if !list.is_empty() && ui.button(RichText::new("Clear").color(DANGER)).clicked() {
                list.clear();
            }
        });
    }

    fn card_upgrade_lab(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::LIGHTNING,
            "Laboratory (Army Upgrades)",
            Some("Tab 2: Troops, Spells & Siege Machines (Anti-Goblin guard aktif)"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.lab.enabled,
                    "Auto-upgrade Lab",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.lab.upgrade_any,
                    "Fallback: Upgrade Suggested / Any",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Urutan: (1) Priority List di bawah -> (2) Suggested upgrades -> Other upgrades (jika fallback aktif).",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Lab Priority Order").color(TEXT_SECONDARY));
                Self::grouped_priority_picker(
                    ui,
                    "lab_priority",
                    &mut s.config.upgrade.lab.priority,
                    &mut s.list_drafts,
                    KNOWN_LAB_UNITS,
                    "Dragon",
                );
                ui.add_space(4.0);
                widgets::string_list_editor(
                    ui,
                    "lab_priority",
                    &mut s.config.upgrade.lab.priority,
                    &mut s.list_drafts,
                    "Troop / Spell / Siege name",
                    &[],
                );
            },
        );
    }

    fn card_upgrade_blacksmith(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::HAMMER,
            "Blacksmith (Hero Equipment)",
            Some("Tab 3: Hero Equipment & Ore reserve"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.enabled,
                    "Auto-upgrade Equipment",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.prioritize_equipped,
                    "Prioritize Equipped (Tier 2)",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.upgrade_any,
                    "Fallback: Upgrade Any (Tier 3)",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Urutan prioritas: (1) Priority List -> (2) Equipped pada Hero (jika toggle aktif) -> (3) Unequipped/Any (jika fallback aktif).",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Keep Min Ore (Cadangan Pribadi)")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                egui::Grid::new("blacksmith_min_ore_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Min Shiny Ore").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_shiny_ore)
                                .range(0..=100_000)
                                .speed(50.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Glowy Ore").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_glowy_ore)
                                .range(0..=20_000)
                                .speed(10.0),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Min Starry Ore").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_starry_ore)
                                .range(0..=5_000)
                                .speed(5.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(8.0);
                ui.label(RichText::new("Equipment Priority Order").color(TEXT_SECONDARY));
                Self::grouped_priority_picker(
                    ui,
                    "blacksmith_priority",
                    &mut s.config.upgrade.blacksmith.priority,
                    &mut s.list_drafts,
                    KNOWN_EQUIPMENTS,
                    "Spiky Ball",
                );
                ui.add_space(4.0);
                widgets::string_list_editor(
                    ui,
                    "blacksmith_priority",
                    &mut s.config.upgrade.blacksmith.priority,
                    &mut s.list_drafts,
                    "Equipment name",
                    &[],
                );
            },
        );
    }

    fn card_upgrade_pets(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SPARKLE,
            "Pet House (Hero Pets)",
            Some("Tab 4: Hero Pets (TH14+, Anti-Goblin guard aktif)"),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.enabled,
                    "Auto-upgrade Pets",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.prioritize_assigned,
                    "Prioritize Assigned Pets (Tier 2)",
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.upgrade_any,
                    "Fallback: Upgrade Any (Tier 3)",
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Urutan prioritas: (1) Priority List -> (2) Assigned Pets (jika toggle aktif) -> (3) Unassigned/Any (jika fallback aktif).",
                        )
                        .small()
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Pet Priority Order").color(TEXT_SECONDARY));
                let pet_groups = [("Hero Pets", KNOWN_PETS)];
                Self::grouped_priority_picker(
                    ui,
                    "pet_priority",
                    &mut s.config.upgrade.pet_house.priority,
                    &mut s.list_drafts,
                    &pet_groups,
                    "Phoenix",
                );
                ui.add_space(4.0);
                widgets::string_list_editor(
                    ui,
                    "pet_priority",
                    &mut s.config.upgrade.pet_house.priority,
                    &mut s.list_drafts,
                    "Pet name",
                    &[],
                );
            },
        );
    }
    pub(crate) fn attack_search_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                widgets::responsive_columns_2_or_1(
                    ui,
                    self,
                    380.0,
                    |s, ui| {
                        s.card_halt_attack(ui);
                        s.card_search_filters(ui);
                    },
                    |s, ui| {
                        s.card_strategy_army(ui);
                        s.card_end_battle(ui);
                    },
                );
            });
        });
    }

    pub(crate) fn donate_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                widgets::responsive_columns_2_or_1(
                    ui,
                    self,
                    360.0,
                    |s, ui| s.card_request_cc(ui),
                    |s, ui| s.card_donate_cc(ui),
                );
            });
        });
    }

    pub(crate) fn general_accounts_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                widgets::responsive_columns_2_or_1(
                    ui,
                    self,
                    380.0,
                    |s, ui| {
                        s.card_general_identity(ui);
                        s.card_capture_touch(ui);
                        s.card_path_overrides(ui);
                    },
                    |s, ui| {
                        s.card_multi_account(ui);
                        s.card_shared_prefs(ui);
                    },
                );
            });
        });
    }

    pub(crate) fn notify_advanced_tab(&mut self, ui: &mut egui::Ui) {
        let locked = self.running;
        self.lock_notice_if_running(ui);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            widgets::responsive_columns_2_or_1(
                ui,
                self,
                380.0,
                |s, ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        s.settings_notify(ui);
                    });
                },
                |s, ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        s.settings_advanced(ui);
                    });
                    s.settings_adb_tools(ui);
                },
            );
        });
    }

    fn card_general_identity(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SLIDERS,
            "General",
            Some("Profile & emulator identity"),
            |s, ui| {
                egui::Grid::new("settings_general_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Active Profile").color(TEXT_SECONDARY));
                        let active_name = s
                            .profile
                            .as_ref()
                            .map(|p| p.name.clone())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| s.config.general.profile_name.clone());
                        ui.label(RichText::new(&active_name).strong().color(TEXT_PRIMARY));
                        ui.end_row();

                        ui.label(RichText::new("Emulator").color(TEXT_SECONDARY));
                        let emu_label = if s.config.general.emulator.eq_ignore_ascii_case("MuMu") {
                            "MuMu"
                        } else if xbemod_emulator::is_bluestacks_emulator(&s.config.general.emulator) {
                            "BlueStacks5"
                        } else {
                            &s.config.general.emulator
                        };
                        egui::ComboBox::from_id_source("general_emulator")
                            .selected_text(emu_label)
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
                        ui.end_row();

                        ui.label(RichText::new("Instance").color(TEXT_SECONDARY));
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut s.config.general.instance)
                                    .desired_width(96.0),
                            )
                            .on_hover_text("MuMu index (0, 1, ...) or BlueStacks5 instance (Pie64, BS5-Pie64, 0, ...)");
                        if resp.changed() {
                            s.emu.instance = s.config.general.instance.clone();
                        }
                        ui.end_row();

                        ui.label(RichText::new("Game Language").color(TEXT_SECONDARY));
                        ui.label(
                            RichText::new("English (Required for OCR/vision)")
                                .size(12.5)
                                .color(TEXT_MUTED),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Package Name").color(TEXT_SECONDARY));
                        let pkg_label = match s.config.general.package_name.as_str() {
                            "" | "com.supercell.clashofclans" => "Clash of Clans",
                            "cc.clashofmagic.s1" => "Clash of Magic S1",
                            other => other,
                        };
                        egui::ComboBox::from_id_source("general_package_name")
                            .selected_text(pkg_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.package_name,
                                    "com.supercell.clashofclans".to_string(),
                                    "Clash of Clans (com.supercell.clashofclans)",
                                );
                                ui.selectable_value(
                                    &mut s.config.general.package_name,
                                    "cc.clashofmagic.s1".to_string(),
                                    "Clash of Magic S1 (cc.clashofmagic.s1)",
                                );
                            })
                            .response
                            .on_hover_text(&s.config.general.package_name);
                        ui.end_row();
                    });
            },
        );
    }

    fn card_capture_touch(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::CPU,
            "Capture & Touch Backend",
            Some("Frame capture & input injection"),
            |s, ui| {
                let capture_display = |mode: &str| -> &'static str {
                    if mode.eq_ignore_ascii_case("SharedFolder") {
                        "Shared Folder (File)"
                    } else {
                        "ADB Memory Stream (Default)"
                    }
                };

                egui::Grid::new("settings_backend_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Capture Backend").color(TEXT_SECONDARY));
                        egui::ComboBox::new("background_mode", "")
                            .selected_text(capture_display(&s.config.general.background_mode))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "Adb".to_string(),
                                    "ADB Memory Stream (Default)",
                                );
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "SharedFolder".to_string(),
                                    "Shared Folder (File)",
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

                ui.add_space(4.0);
                let is_shared = s
                    .config
                    .general
                    .background_mode
                    .eq_ignore_ascii_case("SharedFolder");
                let cap_hint = if is_shared {
                    "Emulator writes screenshot.png into the emulator shared folder for bot reading."
                } else {
                    "Streams frames directly into RAM via ADB (no disk writes, recommended)."
                };
                ui.label(RichText::new(cap_hint).size(11.5).color(TEXT_MUTED));

                ui.add_space(6.0);
                ui.add_enabled_ui(is_shared, |ui| {
                    widgets::optional_path_edit(
                        ui,
                        "Shared Folder:",
                        &mut s.config.general.shared_folder_path,
                        "Auto-detect if empty",
                    );
                });
            },
        );
    }

    fn card_path_overrides(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::FOLDER,
            "Executable Path Overrides",
            Some("Leave blank for auto-detection"),
            |s, ui| {
                let w = (ui.available_width() - 100.0).clamp(100.0, 210.0);
                egui::Grid::new("settings_paths_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Install Dir").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.install_dir)
                                .desired_width(w)
                                .hint_text("Auto-detect if empty"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("ADB Path").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.adb_path)
                                .desired_width(w)
                                .hint_text("Auto-detect if empty"),
                        );
                        ui.end_row();
                    });
            },
        );
    }

    fn card_multi_account(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::ARROWS_CLOCKWISE,
            "Multi-Account Rotation",
            Some("Name your Supercell ID slots (1-16) & set rotation order"),
            |s, ui| {
                ui.label(
                    RichText::new(
                        "1 Profile = 1 Emulator Instance. Add your Supercell ID slots in \
                         rotation order and give each slot an optional nickname so you can \
                         tell them apart easily.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Start from").color(TEXT_SECONDARY));
                    let selected_label = match s.config.general.start_account {
                        Some(acc) => s.config.general.account_label(acc),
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
                                let lbl = s.config.general.account_label(acc);
                                ui.selectable_value(
                                    &mut s.config.general.start_account,
                                    Some(acc),
                                    lbl,
                                );
                            }
                        });
                });

                ui.add_space(4.0);
                let note = match s.config.general.start_account {
                    Some(acc) => format!(
                        "Startup: switches to {} first before running routines.",
                        s.config.general.account_label(acc)
                    ),
                    None => "Startup: begins on whichever account is currently open on screen."
                        .to_string(),
                };
                ui.label(RichText::new(note).size(11.5).italics().color(TEXT_MUTED));
                ui.add_space(10.0);

                // Action bar: + Add Account & Clear
                let next_free_slot = (1..=16)
                    .find(|slot| !s.config.general.switch_accounts.contains(slot));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            next_free_slot.is_some(),
                            egui::Button::new(format!("{}  Add Account", icons::PLUS)),
                        )
                        .on_hover_text("Add next available Supercell ID slot to rotation")
                        .clicked()
                    {
                        if let Some(slot) = next_free_slot {
                            s.config.general.switch_accounts.push(slot);
                        }
                    }

                    if !s.config.general.switch_accounts.is_empty()
                        && ui.button("Clear All").clicked()
                    {
                        s.config.general.switch_accounts.clear();
                        s.config.general.start_account = None;
                    }
                });
                ui.add_space(8.0);

                if s.config.general.switch_accounts.is_empty() {
                    ui.label(
                        RichText::new(
                            "No accounts in rotation yet. Click '+ Add Account' above and add \
                             at least 2 accounts to enable multi-account switching.",
                        )
                        .size(12.0)
                        .italics()
                        .color(TEXT_MUTED),
                    );
                } else {
                    let count = s.config.general.switch_accounts.len();
                    let snapshot = s.config.general.switch_accounts.clone();
                    let name_ids: Vec<egui::Id> = snapshot
                        .iter()
                        .map(|&slot| egui::Id::new(("acc_name_input", slot)))
                        .collect();
                    if let Some(cur_idx) = ui
                        .ctx()
                        .memory(|m| m.focused())
                        .and_then(|fid| name_ids.iter().position(|&id| id == fid))
                    {
                        if ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
                            let prev_idx = (cur_idx + count - 1) % count;
                            ui.ctx().memory_mut(|m| m.request_focus(name_ids[prev_idx]));
                        } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                            let next_idx = (cur_idx + 1) % count;
                            ui.ctx().memory_mut(|m| m.request_focus(name_ids[next_idx]));
                        }
                    }
                    let mut move_up: Option<usize> = None;
                    let mut move_down: Option<usize> = None;
                    let mut remove_idx: Option<usize> = None;
                    let mut slot_change: Option<(usize, u32, u32)> = None;

                    for (idx, &slot) in snapshot.iter().enumerate() {
                        ui.push_id(("acc_row", slot), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.spacing_mut().button_padding = egui::vec2(4.0, 2.0);
                                ui.add_sized(
                                    [28.0, 22.0],
                                    egui::Label::new(
                                        RichText::new(format!("#{:>2}", idx + 1))
                                            .monospace()
                                            .strong()
                                            .color(TEXT_SECONDARY),
                                    ),
                                );

                                let mut chosen = slot;
                                egui::ComboBox::from_id_source(("acc_slot", slot))
                                    .width(74.0)
                                    .selected_text(format!("Slot #{}", slot))
                                    .show_ui(ui, |ui| {
                                        for cand in 1..=16 {
                                            let in_use_elsewhere = cand != slot
                                                && snapshot.contains(&cand);
                                            if !in_use_elsewhere {
                                                ui.selectable_value(
                                                    &mut chosen,
                                                    cand,
                                                    format!("Slot #{}", cand),
                                                );
                                            }
                                        }
                                    });
                                if chosen != slot {
                                    slot_change = Some((idx, slot, chosen));
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_sized(
                                                [24.0, 24.0],
                                                egui::Button::new(
                                                    RichText::new("✕").color(DANGER),
                                                )
                                                .small(),
                                            )
                                            .on_hover_text("Remove from rotation")
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        ui.add_enabled_ui(idx + 1 < count, |ui| {
                                            if ui
                                                .add_sized([24.0, 24.0], egui::Button::new("▼").small())
                                                .on_hover_text("Move down")
                                                .clicked()
                                            {
                                                move_down = Some(idx);
                                            }
                                        });
                                        ui.add_enabled_ui(idx > 0, |ui| {
                                            if ui
                                                .add_sized([24.0, 24.0], egui::Button::new("▲").small())
                                                .on_hover_text("Move up")
                                                .clicked()
                                            {
                                                move_up = Some(idx);
                                            }
                                        });

                                        let mut name_buf = s
                                            .config
                                            .general
                                            .account_name(slot)
                                            .unwrap_or("")
                                            .to_string();
                                        let name_w = ui.available_width().max(70.0);
                                        let name_id = name_ids[idx];
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut name_buf)
                                                .id(name_id)
                                                .desired_width(name_w)
                                                .hint_text(format!(
                                                    "Nickname (Slot {})",
                                                    slot
                                                )),
                                        );
                                        if resp.changed() {
                                            s.config.general.set_account_name(slot, &name_buf);
                                        }
                                    },
                                );
                            });
                        });
                    }

                    if let Some((idx, old_slot, new_slot)) = slot_change {
                        s.config.general.switch_accounts[idx] = new_slot;
                        if s.config.general.start_account == Some(old_slot) {
                            s.config.general.start_account = Some(new_slot);
                        }
                        if s.config.general.account_name(new_slot).is_none() {
                            if let Some(old_name) =
                                s.config.general.account_name(old_slot).map(|n| n.to_string())
                            {
                                s.config.general.set_account_name(new_slot, &old_name);
                                s.config.general.set_account_name(old_slot, "");
                            }
                        }
                    }
                    if let Some(idx) = move_up {
                        s.config.general.switch_accounts.swap(idx - 1, idx);
                    }
                    if let Some(idx) = move_down {
                        s.config.general.switch_accounts.swap(idx, idx + 1);
                    }
                    if let Some(idx) = remove_idx {
                        let removed = s.config.general.switch_accounts.remove(idx);
                        if s.config.general.start_account == Some(removed) {
                            s.config.general.start_account = None;
                        }
                    }
                }

                ui.add_space(8.0);
                let list = &s.config.general.switch_accounts;
                let summary = if list.is_empty() {
                    "Rotation: Disabled".to_string()
                } else if list.len() == 1 {
                    format!(
                        "Rotation: Disabled (only {} — add 1 more account)",
                        s.config.general.account_label(list[0])
                    )
                } else {
                    let order: Vec<String> = list
                        .iter()
                        .map(|a| s.config.general.account_label(*a))
                        .collect();
                    format!("Order: {}", order.join(" -> "))
                };
                ui.add(
                    egui::Label::new(RichText::new(summary).size(12.0).color(TEXT_SECONDARY))
                        .wrap(),
                );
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

                ui.label(
                    RichText::new("Hero Ability Delays (after drop)")
                        .size(12.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                {
                    let hd = &mut s.config.attack.hero_delays;
                    egui::Grid::new("hero_ability_delays_grid")
                        .num_columns(4)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("King").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.king).range(1..=60).suffix("s"));
                            ui.label(RichText::new("Queen").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.queen).range(1..=60).suffix("s"));
                            ui.end_row();

                            ui.label(RichText::new("Warden").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.warden).range(1..=60).suffix("s"));
                            ui.label(RichText::new("Champion").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.champion).range(1..=60).suffix("s"));
                            ui.end_row();

                            ui.label(RichText::new("Minion Prince").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.minion_prince).range(1..=60).suffix("s"));
                            ui.label(RichText::new("Dragon Duke").color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.duke).range(1..=60).suffix("s"));
                            ui.end_row();
                        });
                }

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

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Saved Army Training")
                            .size(12.5)
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.label(RichText::new("(Belum siap / Coming soon)").small().color(TEXT_MUTED));
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    s.config.attack.use_saved_army = false;
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.attack.use_saved_army,
                        "Use Saved Army",
                    );
                    ui.add_space(6.0);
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

                        ui.label(RichText::new("Min Gold + Elixir").color(TEXT_SECONDARY))
                            .on_hover_text("0 = nonaktif; cek (Gold + Elixir) >= nilai ini. Set Min Gold & Min Elixir = 0 jika ingin filter murni dari total G+E.");
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_gold_plus_elixir)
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
                            "All EBO options (0/0/0 Loot, No Loot Change, 1/2 Stars, Damage %, and Own Storage Full) are calibrated for 1080x760.",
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
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Interval:").color(TEXT_SECONDARY));
                    ui.add(
                        egui::DragValue::new(&mut s.config.donate.request_interval_secs)
                            .range(30..=3600)
                            .suffix(" s"),
                    );
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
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
            "Discord Notifications (Optional)",
            Some("Webhook alerts & AttackLoot screenshots"),
            |s, ui| {
                let w = (ui.available_width() - 155.0).clamp(140.0, 340.0);
                egui::Grid::new("settings_notify_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Discord Webhook").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.discord_webhook)
                                .desired_width(w)
                                .hint_text("https://discord.com/api/webhooks/..."),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Discord User ID").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.discord_user_id)
                                .desired_width(w.min(220.0))
                                .hint_text("Opsional: 123456789012345678 (untuk ping @mention)"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Loot Summary (min)").color(TEXT_SECONDARY));
                        ui.add(
                            egui::DragValue::new(&mut s.config.notify.loot_summary_interval_mins)
                                .range(0..=1440)
                                .speed(1)
                                .suffix(" min"),
                        );
                        ui.end_row();


                    });
                ui.add_space(6.0);
                ui.checkbox(
                    &mut s.config.notify.discord_attach_screenshot,
                    "Attach screenshot PNG pada AttackLoot & alert (BotError / UpdateRequired / ManualAction)",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can_test = !s.notify_test_pending
                        && !s.config.notify.discord_webhook.trim().is_empty();
                    let label = if s.notify_test_pending {
                        "Testing..."
                    } else {
                        "Test Discord"
                    };
                    if ui.add_enabled(can_test, egui::Button::new(label)).clicked() {
                        s.trigger_discord_test();
                    }
                    if !s.notify_test_status.is_empty() {
                        let color = if s.notify_test_err {
                            egui::Color32::from_rgb(248, 113, 113)
                        } else if s.notify_test_pending {
                            TEXT_MUTED
                        } else {
                            egui::Color32::from_rgb(74, 222, 128)
                        };
                        ui.label(RichText::new(&s.notify_test_status).small().color(color));
                    }
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Catatan: Loot Summary 0 min = hanya dikirim saat bot berhenti. Simpan config setelah edit.")
                        .small()
                        .color(TEXT_MUTED),
                );
            },
        );

        self.card_with_icon(ui, icons::SPARKLE, "Notification Events", None, |s, ui| {
            ui.label(
                RichText::new("Kosongkan daftar untuk mengaktifkan semua event secara otomatis.")
                    .small()
                    .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            widgets::string_list_editor(
                ui,
                "notify_events",
                &mut s.config.notify.events,
                &mut s.list_drafts,
                "Event name",
                xbemod_core::notify::ALL_EVENT_NAMES,
            );
        });
    }

    fn settings_advanced(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::EYE,
            "Vision & Confidence",
            Some("Template matching threshold (Donate & Vision Tester)"),
            |s, ui| {
                ui.horizontal(|ui| {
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
                &mut s.config.general.auto_launch,
                "Auto-launch emulator instance if not running",
            );
            ui.add_space(4.0);
            widgets::toggle_switch(
                ui,
                &mut s.config.advanced.debug_images,
                "Save debug screenshots (Profiles/<profile>/Logs/)"
            );
            ui.add_space(4.0);
            widgets::toggle_switch(ui, &mut s.config.advanced.headless, "Hide emulator when bot start");
            ui.add_space(4.0);
            widgets::toggle_switch(
                ui,
                &mut s.config.advanced.multi_instance,
                "Allow multi-instance",
            );
        });
    }

    fn card_shared_prefs(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::USER,
            "Supercell ID Data (shared_prefs)",
            Some("Pull backup akun dari MuMu atau push shared_prefs (butuh Root ON di MuMu)"),
            |s, ui| {
                ui.label(
                    RichText::new(
                        "Folder target berisi file .xml akun Supercell ID (mis. storage.xml, storage_new.xml). \
                         Bisa arahkan ke backup MyBot.run atau folder profile default.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Folder").color(TEXT_SECONDARY));
                    let w = (ui.available_width() - 185.0).max(120.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut s.prefs_dir_input)
                            .desired_width(w)
                            .hint_text("Profiles/<name>/shared_prefs"),
                    );
                    if ui
                        .button("Profile")
                        .on_hover_text("Reset ke folder Profiles/<profile>/shared_prefs")
                        .clicked()
                    {
                        s.reset_prefs_dir_to_profile();
                    }
                    if ui
                        .button(format!("{} Open", icons::FOLDER))
                        .on_hover_text("Buka folder di Windows Explorer")
                        .clicked()
                    {
                        s.open_prefs_folder();
                    }
                });

                ui.add_space(6.0);
                ui.checkbox(
                    &mut s.prefs_relaunch,
                    "Launch Clash of Clans automatically after Push",
                );
                ui.add_space(6.0);

                ui.add_enabled_ui(!s.prefs_pending, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if widgets::cta_button(
                            ui,
                            icons::ARROW_DOWN,
                            "Pull from MuMu",
                            crate::theme::ACCENT,
                        )
                        .clicked()
                        {
                            s.start_shared_prefs_op(false);
                        }
                        if widgets::cta_button(
                            ui,
                            icons::ARROW_UP,
                            "Push to MuMu",
                            crate::theme::SUCCESS_SOLID,
                        )
                        .clicked()
                        {
                            s.start_shared_prefs_op(true);
                        }
                        if s.prefs_pending {
                            ui.spinner();
                        }
                    });
                });

                if !s.prefs_status.is_empty() {
                    ui.add_space(8.0);
                    let col = if s.prefs_status_err {
                        crate::theme::DANGER_SOLID
                    } else {
                        TEXT_SECONDARY
                    };
                    egui::Frame::none()
                        .fill(crate::theme::BG_INPUT)
                        .stroke(egui::Stroke::new(1.0_f32, crate::theme::BORDER_SUBTLE))
                        .rounding(egui::Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&s.prefs_status)
                                    .monospace()
                                    .size(12.0)
                                    .color(col),
                            );
                        });
                }
            },
        );
    }

    fn settings_adb_tools(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::TERMINAL_WINDOW,
            "ADB & Diagnostics",
            Some("Buka terminal interaktif adb shell ke instance MuMu aktif (bisa dipakai saat bot running)"),
            |s, ui| {
                let port = xbemod_emulator::adb_server_port();
                let inst = if s.emu.instance.trim().is_empty() {
                    "?".to_string()
                } else {
                    s.emu.instance.trim().to_string()
                };
                ui.horizontal_wrapped(|ui| {
                    if widgets::cta_button(
                        ui,
                        icons::TERMINAL_WINDOW,
                        "Open ADB Shell",
                        crate::theme::ACCENT,
                    )
                    .clicked()
                    {
                        s.open_adb_shell();
                    }
                    ui.label(
                        RichText::new(format!("Instance #{}  |  ADB server port: {}", inst, port))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                });

                if !s.adb_shell_status.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(crate::theme::BG_INPUT)
                        .stroke(egui::Stroke::new(1.0_f32, crate::theme::BORDER_SUBTLE))
                        .rounding(egui::Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&s.adb_shell_status)
                                    .monospace()
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                }
            },
        );
    }
}

