//! Settings tab & Upgrades tab UI covering all BotConfig fields.

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icons;
use xbemod_common::InputMode;

use crate::app::ConfigApp;
use crate::theme::{DANGER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::widgets;

const KNOWN_LAB_UNITS: &[(&str, &[&str])] = &[
    ("settings.upgrades.cat_elixir_troops", &[
        "Barbarian", "Archer", "Giant", "Goblin", "Wall Breaker", "Balloon",
        "Wizard", "Healer", "Dragon", "P.E.K.K.A", "Baby Dragon", "Miner",
        "Electro Dragon", "Yeti", "Dragon Rider", "Electro Titan", "Root Rider",
        "Thrower",
    ]),
    ("settings.upgrades.cat_dark_troops", &[
        "Minion", "Hog Rider", "Valkyrie", "Golem", "Witch", "Lava Hound",
        "Bowler", "Ice Golem", "Headhunter", "Apprentice Warden", "Druid", "Furnace",
    ]),
    ("settings.upgrades.cat_elixir_spells", &[
        "Lightning Spell", "Healing Spell", "Rage Spell", "Jump Spell",
        "Freeze Spell", "Clone Spell", "Invisibility Spell", "Recall Spell",
        "Revive Spell",
    ]),
    ("settings.upgrades.cat_dark_spells", &[
        "Poison Spell", "Earthquake Spell", "Haste Spell", "Skeleton Spell",
        "Bat Spell", "Overgrowth Spell", "Ice Block Spell", "Angry Spell",
    ]),
    ("settings.upgrades.cat_siege_machines", &[
        "Wall Wrecker", "Battle Blimp", "Stone Slammer", "Siege Barracks",
        "Log Launcher", "Flame Flinger", "Battle Drill", "Troop Launcher",
    ]),
];

const KNOWN_EQUIPMENTS: &[(&str, &[&str])] = &[
    ("Barbarian King", &[
        "Barbarian Puppet", "Rage Vial", "Earthquake Boots", "Vampstache",
        "Giant Gauntlet", "Spiky Ball", "Snake Bracelet", "Stick Horse",
        "Blizzard Axe",
    ]),
    ("Archer Queen", &[
        "Archer Puppet", "Invisibility Vial", "Giant Arrow", "Healer Puppet",
        "Frozen Arrow", "Magic Mirror", "Action Figure", "Monolith Arrow",
    ]),
    ("Minion Prince", &[
        "Henchmen Puppet", "Dark Orb", "Metal Pants", "Noble Iron",
        "Dark Crown", "Meteor Staff", "Portal Pendant",
    ]),
    ("Grand Warden", &[
        "Eternal Tome", "Life Gem", "Rage Gem", "Healing Tome",
        "Fireball", "Lavaloon Puppet", "Heroic Torch",
    ]),
    ("Royal Champion", &[
        "Royal Gem", "Seeking Shield", "Hog Rider Puppet", "Haste Vial",
        "Rocket Spear", "Electro Boots", "Frost Flake",
    ]),
    ("Dragon Duke", &[
        "Fire Heart", "Flame Blower", "Stun Blaster", "Electro Fangs",
        "Rocket Backpack", "Revenge Deck",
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
    ("settings.upgrades.cat_th_core", &[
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
    ("settings.upgrades.cat_resources_storage", &[
        "Gold Mine",
        "Elixir Collector",
        "Dark Elixir Drill",
        "Gold Storage",
        "Elixir Storage",
        "Dark Elixir Storage",
    ]),
    ("settings.upgrades.cat_defenses", &[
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
    ("settings.upgrades.cat_traps", &[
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
    pub(crate) fn lock_notice_if_running(&self, ui: &mut egui::Ui) {
        if self.running {
            ui.horizontal(|ui| {
                crate::widgets::status_badge(
                    ui,
                    xbemod_common::tr("settings.upgrades.locked_badge"),
                    crate::theme::WARNING,
                );
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.locked_notice"))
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
                    366.0,
                    |s, ui| {
                        s.card_upgrade_core(ui);
                        s.card_capital_contribute(ui);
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
            xbemod_common::tr("settings.upgrades.core_title"),
            Some(xbemod_common::tr("settings.upgrades.core_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.enabled,
                    xbemod_common::tr("settings.upgrades.enable_auto_upgrade"),
                );
                ui.add_space(8.0);

                egui::Grid::new("upgrade_core_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.upgrade_mode"))
                                .color(TEXT_SECONDARY),
                        );
                        let mode_label = if s.config.upgrade.chk_rush_th {
                            xbemod_common::tr("settings.upgrades.mode_rush_th")
                        } else {
                            xbemod_common::tr("settings.upgrades.mode_priority")
                        };
                        egui::ComboBox::new("upgrade_mode", "")
                            .selected_text(mode_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.upgrade.chk_rush_th,
                                    false,
                                    xbemod_common::tr("settings.upgrades.mode_priority"),
                                );
                                ui.selectable_value(
                                    &mut s.config.upgrade.chk_rush_th,
                                    true,
                                    xbemod_common::tr("settings.upgrades.mode_rush_th"),
                                );
                            });
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.th_level"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.town_hall_level)
                                    .range(0..=19)
                                    .prefix("TH "),
                            )
                            .on_hover_text(xbemod_common::tr("settings.upgrades.th_level_hint"));
                            ui.label(
                                RichText::new(xbemod_common::tr("settings.upgrades.th_auto_fallback"))
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.stay_at_th"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut s.config.upgrade.stay_at_th_level)
                                    .range(0..=19)
                                    .prefix("Max TH "),
                            )
                            .on_hover_text(xbemod_common::tr("settings.upgrades.stay_at_th_hint"));
                            let cap_txt = if s.config.upgrade.stay_at_th_level == 0 {
                                xbemod_common::tr("settings.upgrades.stay_at_th_free")
                            } else {
                                xbemod_common::tr("settings.upgrades.stay_at_th_cap")
                            };
                            ui.label(RichText::new(cap_txt).small().color(TEXT_MUTED));
                        });
                        ui.end_row();
                    });

                ui.add_space(4.0);
                let mode_hint = if s.config.upgrade.chk_rush_th {
                    xbemod_common::tr("settings.upgrades.mode_rush_desc")
                } else {
                    xbemod_common::tr("settings.upgrades.mode_priority_desc")
                };
                ui.add(egui::Label::new(RichText::new(mode_hint).small().color(TEXT_MUTED)).wrap());

                ui.add_space(8.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.hero_priority,
                    xbemod_common::tr("settings.upgrades.hero_priority"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.hero_priority_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.upgrade_other_defenses,
                    xbemod_common::tr("settings.upgrades.other_defenses"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.other_defenses_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.use_builder_potion,
                    xbemod_common::tr("settings.upgrades.use_builder_potion"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.use_builder_potion_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.use_lab_potion,
                    xbemod_common::tr("settings.upgrades.use_lab_potion"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.use_lab_potion_desc"))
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
                        RichText::new(xbemod_common::tr("settings.upgrades.hero_books"))
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.upgrades.not_usable_yet"))
                            .small()
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.use_hero_books,
                            xbemod_common::tr("settings.upgrades.use_hero_books"),
                        );
                        ui.add_space(12.0);
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.hero_min_upgrade_days)
                                .range(0..=30)
                                .prefix(xbemod_common::tr("settings.upgrades.min_days_prefix")),
                        );
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.ignored_title"))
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
                                ui.label(
                                    RichText::new(xbemod_common::tr(cat))
                                        .small()
                                        .strong()
                                        .color(TEXT_MUTED),
                                );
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
                        .add_enabled(
                            !already,
                            egui::Button::new(format!("{}  {}", icons::PLUS, xbemod_common::tr("common.add"))),
                        )
                        .clicked()
                    {
                        s.config.upgrade.ignored_upgrades.push(picker.clone());
                    }
                    if ui
                        .button(xbemod_common::tr("settings.upgrades.defaults_btn"))
                        .on_hover_text(xbemod_common::tr("settings.upgrades.defaults_hint"))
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
                            .button(RichText::new(xbemod_common::tr("common.clear")).color(DANGER))
                            .clicked()
                    {
                        s.config.upgrade.ignored_upgrades.clear();
                    }
                });

                ui.add_space(6.0);
                if s.config.upgrade.ignored_upgrades.is_empty() {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.upgrades.no_ignored"))
                            .italics()
                            .color(TEXT_MUTED),
                    );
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
                                    .on_hover_text(xbemod_common::tr("common.remove"))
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
                    RichText::new(xbemod_common::tr("settings.upgrades.heroes_section"))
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
                    RichText::new(xbemod_common::tr("settings.upgrades.ignore_resource"))
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.ignore_gold,
                        xbemod_common::tr("settings.upgrades.ignore_gold"),
                    );
                    ui.add_space(12.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.ignore_elixir,
                        xbemod_common::tr("settings.upgrades.ignore_elixir"),
                    );
                    ui.add_space(12.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.upgrade.ignore_dark,
                        xbemod_common::tr("settings.upgrades.ignore_dark"),
                    );
                });
            },
        );
    }

    fn card_upgrade_reserves(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            xbemod_common::tr("settings.upgrades.reserves_title"),
            Some(xbemod_common::tr("settings.upgrades.reserves_sub")),
            |s, ui| {
                egui::Grid::new("upgrade_reserves_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.hero_reserved"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.hero_reserved_builder)
                                .range(0..=6)
                                .suffix(xbemod_common::tr("settings.upgrades.builder_suffix")),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.min_gold"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.smart_min_gold)
                                .range(0..=50_000_000)
                                .speed(10_000.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.min_elixir"))
                                .color(TEXT_SECONDARY),
                        );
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
                        RichText::new(xbemod_common::tr("settings.upgrades.reserves_desc"))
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
            xbemod_common::tr("settings.upgrades.walls_title"),
            Some(xbemod_common::tr("settings.upgrades.walls_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.walls.enabled,
                    xbemod_common::tr("settings.upgrades.walls_enable"),
                );
                ui.add_space(6.0);
                egui::Grid::new("upgrade_walls_resources_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        widgets::toggle_switch(
                            ui,
                            &mut s.config.upgrade.walls.use_gold,
                            xbemod_common::tr("settings.upgrades.use_gold"),
                        );
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(xbemod_common::tr("settings.upgrades.min_gold"))
                                    .color(TEXT_SECONDARY),
                            );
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
                            xbemod_common::tr("settings.upgrades.use_elixir"),
                        );
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(xbemod_common::tr("settings.upgrades.min_elixir"))
                                    .color(TEXT_SECONDARY),
                            );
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
                    xbemod_common::tr("settings.upgrades.save_wall_builder"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.use_wall_reserve_builder,
                    xbemod_common::tr("settings.upgrades.use_wall_reserve"),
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
                                .prefix(xbemod_common::tr("settings.upgrades.max_level_prefix")),
                        );
                        let hint = if th_src > 0 {
                            xbemod_common::tr_fmt(
                                "settings.upgrades.walls_auto_th",
                                &[("th", &th_src.to_string())],
                            )
                        } else {
                            xbemod_common::tr("settings.upgrades.walls_auto_detect").to_string()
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
                        let cat_label = if cat.starts_with("settings.") {
                            xbemod_common::tr_lang(xbemod_common::current_language(), match *cat {
                                "settings.upgrades.cat_elixir_troops" => "settings.upgrades.cat_elixir_troops",
                                "settings.upgrades.cat_dark_troops" => "settings.upgrades.cat_dark_troops",
                                "settings.upgrades.cat_elixir_spells" => "settings.upgrades.cat_elixir_spells",
                                "settings.upgrades.cat_dark_spells" => "settings.upgrades.cat_dark_spells",
                                "settings.upgrades.cat_siege_machines" => "settings.upgrades.cat_siege_machines",
                                "settings.upgrades.cat_th_core" => "settings.upgrades.cat_th_core",
                                "settings.upgrades.cat_resources_storage" => "settings.upgrades.cat_resources_storage",
                                "settings.upgrades.cat_defenses" => "settings.upgrades.cat_defenses",
                                "settings.upgrades.cat_traps" => "settings.upgrades.cat_traps",
                                "settings.upgrades.cat_hero_pets" => "settings.upgrades.cat_hero_pets",
                                _ => "settings.upgrades.cat_hero_pets",
                            })
                        } else {
                            *cat
                        };
                        ui.label(RichText::new(cat_label).small().strong().color(TEXT_MUTED));
                        for &item in *items {
                            ui.selectable_value(picker, item.to_string(), item);
                        }
                        ui.separator();
                    }
                });
            let exists = list.iter().any(|x| x.eq_ignore_ascii_case(picker));
            if ui
                .add_enabled(
                    !exists,
                    egui::Button::new(format!("{}  {}", icons::PLUS, xbemod_common::tr("common.add"))),
                )
                .clicked()
            {
                list.push(picker.clone());
            }
            if !list.is_empty()
                && ui
                    .button(RichText::new(xbemod_common::tr("common.clear")).color(DANGER))
                    .clicked()
            {
                list.clear();
            }
        });
    }

    fn card_upgrade_lab(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::LIGHTNING,
            xbemod_common::tr("settings.upgrades.lab_title"),
            Some(xbemod_common::tr("settings.upgrades.lab_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.lab.enabled,
                    xbemod_common::tr("settings.upgrades.lab_enable"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.lab.upgrade_any,
                    xbemod_common::tr("settings.upgrades.lab_upgrade_any"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.lab_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.lab_priority_label"))
                        .color(TEXT_SECONDARY),
                );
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
                    xbemod_common::tr("settings.upgrades.lab_input_hint"),
                    &[],
                );
            },
        );
    }

    fn card_upgrade_blacksmith(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::HAMMER,
            xbemod_common::tr("settings.upgrades.bs_title"),
            Some(xbemod_common::tr("settings.upgrades.bs_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.enabled,
                    xbemod_common::tr("settings.upgrades.bs_enable"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.prioritize_equipped,
                    xbemod_common::tr("settings.upgrades.bs_prioritize_equipped"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.blacksmith.upgrade_any,
                    xbemod_common::tr("settings.upgrades.bs_upgrade_any"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.bs_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(8.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.bs_keep_ore"))
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                egui::Grid::new("blacksmith_min_ore_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.bs_min_shiny"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_shiny_ore)
                                .range(0..=100_000)
                                .speed(50.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.bs_min_glowy"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_glowy_ore)
                                .range(0..=20_000)
                                .speed(10.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.upgrades.bs_min_starry"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.upgrade.blacksmith.min_starry_ore)
                                .range(0..=5_000)
                                .speed(5.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(8.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.bs_priority_label"))
                        .color(TEXT_SECONDARY),
                );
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
                    xbemod_common::tr("settings.upgrades.bs_input_hint"),
                    &[],
                );
            },
        );
    }

    fn card_upgrade_pets(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SPARKLE,
            xbemod_common::tr("settings.upgrades.pets_title"),
            Some(xbemod_common::tr("settings.upgrades.pets_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.enabled,
                    xbemod_common::tr("settings.upgrades.pets_enable"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.prioritize_assigned,
                    xbemod_common::tr("settings.upgrades.pets_prioritize_assigned"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.upgrade.pet_house.upgrade_any,
                    xbemod_common::tr("settings.upgrades.pets_upgrade_any"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.upgrades.pets_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.upgrades.pets_priority_label"))
                        .color(TEXT_SECONDARY),
                );
                let pet_groups = [("settings.upgrades.cat_hero_pets", KNOWN_PETS)];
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
                    xbemod_common::tr("settings.upgrades.pets_input_hint"),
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
                    366.0,
                    |s, ui| {
                        s.card_halt_attack(ui);
                        s.card_search_filters(ui);
                    },
                    |s, ui| {
                        s.card_strategy_army(ui);
                        s.card_end_battle(ui);
                        s.card_capital_raid(ui);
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
                    366.0,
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
                366.0,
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
            xbemod_common::tr("settings.general.title"),
            Some(xbemod_common::tr("settings.general.subtitle")),
            |s, ui| {
                egui::Grid::new("settings_general_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.active_profile"))
                                .color(TEXT_SECONDARY),
                        );
                        let active_name = s
                            .profile
                            .as_ref()
                            .map(|p| p.name.clone())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| s.config.general.profile_name.clone());
                        ui.label(RichText::new(&active_name).strong().color(TEXT_PRIMARY));
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.emulator"))
                                .color(TEXT_SECONDARY),
                        );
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

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.instance"))
                                .color(TEXT_SECONDARY),
                        );
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut s.config.general.instance)
                                    .desired_width(96.0),
                            )
                            .on_hover_text(xbemod_common::tr("settings.general.instance_hint"));
                        if resp.changed() {
                            s.emu.instance = s.config.general.instance.clone();
                        }
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.ui_language"))
                                .color(TEXT_SECONDARY),
                        );
                        let mut selected_lang = s.config.general.language;
                        egui::ComboBox::from_id_source("general_ui_language")
                            .selected_text(selected_lang.native_name())
                            .show_ui(ui, |ui| {
                                for &lang in xbemod_common::UiLanguage::ALL {
                                    ui.selectable_value(
                                        &mut selected_lang,
                                        lang,
                                        lang.native_name(),
                                    );
                                }
                            })
                            .response
                            .on_hover_text(xbemod_common::tr("settings.general.ui_language_hint"));
                        if selected_lang != s.config.general.language {
                            s.set_ui_language(selected_lang);
                        }
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.game_language"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.game_language_value"))
                                .color(TEXT_MUTED),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.general.package_name"))
                                .color(TEXT_SECONDARY),
                        );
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
            xbemod_common::tr("settings.backend.title"),
            Some(xbemod_common::tr("settings.backend.sub")),
            |s, ui| {
                let capture_display = |mode: &str| -> &'static str {
                    if mode.eq_ignore_ascii_case("SharedFolder") {
                        xbemod_common::tr("settings.backend.cap_shared")
                    } else {
                        xbemod_common::tr("settings.backend.cap_adb")
                    }
                };

                egui::Grid::new("settings_backend_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.backend.capture_backend"))
                                .color(TEXT_SECONDARY),
                        );
                        egui::ComboBox::new("background_mode", "")
                            .selected_text(capture_display(&s.config.general.background_mode))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "Adb".to_string(),
                                    xbemod_common::tr("settings.backend.cap_adb"),
                                );
                                ui.selectable_value(
                                    &mut s.config.general.background_mode,
                                    "SharedFolder".to_string(),
                                    xbemod_common::tr("settings.backend.cap_shared"),
                                );
                            });
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.backend.touch_backend"))
                                .color(TEXT_SECONDARY),
                        );
                        egui::ComboBox::new("input_mode", "")
                            .selected_text(match s.config.general.input_mode {
                                InputMode::Minitouch => xbemod_common::tr("settings.backend.touch_minitouch"),
                                InputMode::LegacyAdb => xbemod_common::tr("settings.backend.touch_legacy"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.general.input_mode,
                                    InputMode::Minitouch,
                                    xbemod_common::tr("settings.backend.touch_minitouch"),
                                );
                                ui.selectable_value(
                                    &mut s.config.general.input_mode,
                                    InputMode::LegacyAdb,
                                    xbemod_common::tr("settings.backend.touch_legacy"),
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
                    xbemod_common::tr("settings.backend.hint_shared")
                } else {
                    xbemod_common::tr("settings.backend.hint_adb")
                };
                ui.label(RichText::new(cap_hint).size(11.5).color(TEXT_MUTED));

                ui.add_space(6.0);
                ui.add_enabled_ui(is_shared, |ui| {
                    widgets::optional_path_edit(
                        ui,
                        xbemod_common::tr("settings.backend.shared_folder_label"),
                        &mut s.config.general.shared_folder_path,
                        xbemod_common::tr("settings.backend.auto_detect_hint"),
                    );
                });
            },
        );
    }

    fn card_path_overrides(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::FOLDER,
            xbemod_common::tr("settings.paths.title"),
            Some(xbemod_common::tr("settings.paths.sub")),
            |s, ui| {
                let w = (ui.available_width() - 100.0).clamp(100.0, 210.0);
                egui::Grid::new("settings_paths_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.paths.install_dir"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.install_dir)
                                .desired_width(w)
                                .hint_text(xbemod_common::tr("settings.paths.auto_detect_hint")),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.paths.adb_path"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.general.adb_path)
                                .desired_width(w)
                                .hint_text(xbemod_common::tr("settings.paths.auto_detect_hint")),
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
            xbemod_common::tr("settings.accounts.title"),
            Some(xbemod_common::tr("settings.accounts.sub")),
            |s, ui| {
                ui.label(
                    RichText::new(xbemod_common::tr("settings.accounts.desc"))
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.accounts.start_from"))
                            .color(TEXT_SECONDARY),
                    );
                    let selected_label = match s.config.general.start_account {
                        Some(acc) => s.config.general.account_label(acc),
                        None => xbemod_common::tr("settings.accounts.start_current").to_string(),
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
                                xbemod_common::tr("settings.accounts.start_current"),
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
                    Some(acc) => xbemod_common::tr_fmt(
                        "settings.accounts.startup_switch_to",
                        &[("target", &s.config.general.account_label(acc))],
                    ),
                    None => xbemod_common::tr("settings.accounts.startup_keep_current").to_string(),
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
                            egui::Button::new(format!(
                                "{}  {}",
                                icons::PLUS,
                                xbemod_common::tr("settings.accounts.add_account")
                            )),
                        )
                        .on_hover_text(xbemod_common::tr("settings.accounts.add_account_hint"))
                        .clicked()
                    {
                        if let Some(slot) = next_free_slot {
                            s.config.general.switch_accounts.push(slot);
                        }
                    }

                    if !s.config.general.switch_accounts.is_empty()
                        && ui.button(xbemod_common::tr("settings.accounts.clear_all")).clicked()
                    {
                        s.config.general.switch_accounts.clear();
                        s.config.general.disabled_accounts.clear();
                        s.config.general.start_account = None;
                    }
                });
                ui.add_space(8.0);

                if s.config.general.switch_accounts.is_empty() {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.accounts.empty_hint"))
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
                    let enabled_name_ids: Vec<egui::Id> = snapshot
                        .iter()
                        .filter(|&&slot| s.config.general.is_account_enabled(slot))
                        .map(|&slot| egui::Id::new(("acc_name_input", slot)))
                        .collect();
                    let enabled_count = enabled_name_ids.len();
                    if enabled_count > 0 {
                        if let Some(cur_idx) = ui
                            .ctx()
                            .memory(|m| m.focused())
                            .and_then(|fid| enabled_name_ids.iter().position(|&id| id == fid))
                        {
                            if ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
                                let prev_idx = (cur_idx + enabled_count - 1) % enabled_count;
                                ui.ctx().memory_mut(|m| m.request_focus(enabled_name_ids[prev_idx]));
                            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                                let next_idx = (cur_idx + 1) % enabled_count;
                                ui.ctx().memory_mut(|m| m.request_focus(enabled_name_ids[next_idx]));
                            }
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
                                let mut enabled = s.config.general.is_account_enabled(slot);
                                if ui
                                    .checkbox(&mut enabled, "")
                                    .on_hover_text(xbemod_common::tr("settings.accounts.toggle_enabled"))
                                    .changed()
                                {
                                    s.config.general.set_account_enabled(slot, enabled);
                                    if !enabled && s.config.general.start_account == Some(slot) {
                                        s.config.general.start_account = None;
                                    }
                                }

                                ui.add_sized(
                                    [28.0, 22.0],
                                    egui::Label::new(
                                        RichText::new(format!("#{:>2}", idx + 1))
                                            .monospace()
                                            .strong()
                                            .color(if enabled { TEXT_SECONDARY } else { TEXT_MUTED }),
                                    ),
                                );

                                let mut chosen = slot;
                                ui.add_enabled_ui(enabled, |ui| {
                                    egui::ComboBox::from_id_source(("acc_slot", slot))
                                        .width(74.0)
                                        .selected_text(xbemod_common::tr_fmt(
                                            "settings.accounts.slot_label",
                                            &[("slot", &slot.to_string())],
                                        ))
                                        .show_ui(ui, |ui| {
                                            for cand in 1..=16 {
                                                let in_use_elsewhere = cand != slot
                                                    && snapshot.contains(&cand);
                                                if !in_use_elsewhere {
                                                    ui.selectable_value(
                                                        &mut chosen,
                                                        cand,
                                                        xbemod_common::tr_fmt(
                                                            "settings.accounts.slot_label",
                                                            &[("slot", &cand.to_string())],
                                                        ),
                                                    );
                                                }
                                            }
                                        });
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
                                            .on_hover_text(xbemod_common::tr("settings.accounts.remove_from_rotation"))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        ui.add_enabled_ui(idx + 1 < count, |ui| {
                                            if ui
                                                .add_sized([24.0, 24.0], egui::Button::new("▼").small())
                                                .on_hover_text(xbemod_common::tr("common.move_down"))
                                                .clicked()
                                            {
                                                move_down = Some(idx);
                                            }
                                        });
                                        ui.add_enabled_ui(idx > 0, |ui| {
                                            if ui
                                                .add_sized([24.0, 24.0], egui::Button::new("▲").small())
                                                .on_hover_text(xbemod_common::tr("common.move_up"))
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
                                        ui.add_enabled_ui(enabled, |ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut name_buf)
                                                    .id(name_id)
                                                    .desired_width(name_w)
                                                    .hint_text(xbemod_common::tr_fmt(
                                                        "settings.accounts.nickname_hint",
                                                        &[("slot", &slot.to_string())],
                                                    )),
                                            );
                                            if resp.has_focus() {
                                                ui.ctx().memory_mut(|m| {
                                                    m.set_focus_lock_filter(
                                                        name_id,
                                                        egui::EventFilter {
                                                            tab: true,
                                                            ..Default::default()
                                                        },
                                                    );
                                                });
                                            }
                                            if resp.changed() {
                                                s.config.general.set_account_name(slot, &name_buf);
                                            }
                                        });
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
                        if !s.config.general.is_account_enabled(old_slot) {
                            s.config.general.set_account_enabled(old_slot, true);
                            s.config.general.set_account_enabled(new_slot, false);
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
                        s.config.general.set_account_enabled(removed, true);
                        if s.config.general.start_account == Some(removed) {
                            s.config.general.start_account = None;
                        }
                    }
                }

                ui.add_space(8.0);
                let active_list = s.config.general.active_switch_accounts();
                let disabled_count = s
                    .config
                    .general
                    .switch_accounts
                    .len()
                    .saturating_sub(active_list.len());
                let mut summary = if active_list.is_empty() {
                    xbemod_common::tr("settings.accounts.summary_disabled").to_string()
                } else if active_list.len() == 1 {
                    xbemod_common::tr_fmt(
                        "settings.accounts.summary_one",
                        &[("label", &s.config.general.account_label(active_list[0]))],
                    )
                } else {
                    let order: Vec<String> = active_list
                        .iter()
                        .map(|a| s.config.general.account_label(*a))
                        .collect();
                    xbemod_common::tr_fmt(
                        "settings.accounts.summary_order",
                        &[("order", &order.join(" -> "))],
                    )
                };
                if disabled_count > 0 {
                    summary.push_str(&xbemod_common::tr_fmt(
                        "settings.accounts.summary_disabled_suffix",
                        &[("count", &disabled_count.to_string())],
                    ));
                }
                ui.add(
                    egui::Label::new(RichText::new(summary).color(TEXT_SECONDARY))
                        .wrap(),
                );
            },
        );
    }

    fn card_capital_contribute(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::HAMMER,
            xbemod_common::tr("village.capital_contribute_title"),
            Some(xbemod_common::tr("village.capital_contribute_sub")),
            |s, ui| {
                ui.horizontal_wrapped(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.village.clan_capital_contribute,
                        xbemod_common::tr("village.contribute_cc_gold"),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(xbemod_common::tr("village.min_cc_gold_to_upgrade"))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_enabled(
                        s.config.village.clan_capital_contribute,
                        egui::DragValue::new(&mut s.config.village.min_cc_gold_to_upgrade)
                            .range(0..=35000)
                            .speed(100),
                    );
                });
                ui.add_space(6.0);
                ui.add_enabled_ui(s.config.village.clan_capital_contribute, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("village.cc_exclude_label"))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                        if ui
                            .small_button(xbemod_common::tr("village.cc_exclude_reset"))
                            .clicked()
                        {
                            s.config.village.clan_capital_exclude =
                                xbemod_common::config::default_capital_exclude_buildings();
                        }
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut s.config.village.clan_capital_exclude)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text(xbemod_common::tr("village.cc_exclude_hint")),
                    );
                });
            },
        );
    }

    fn card_capital_raid(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SWORD,
            xbemod_common::tr("village.capital_title"),
            Some(xbemod_common::tr("village.capital_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.village.capital_attack_enabled,
                    xbemod_common::tr("village.capital_attack"),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("village.check_interval"))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::DragValue::new(&mut s.config.village.capital_attack_interval_secs)
                            .speed(60.0)
                            .suffix(" s"),
                    );
                    if s.config.village.capital_attack_interval_secs < 60 {
                        s.config.village.capital_attack_interval_secs = 60;
                    }
                    ui.label(
                        RichText::new(xbemod_common::tr("village.capital_interval_hint"))
                            .small()
                            .color(TEXT_MUTED),
                    );
                });
            },
        );
    }

    fn card_halt_attack(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::SHIELD,
            xbemod_common::tr("settings.halt.title"),
            Some(xbemod_common::tr("settings.halt.sub")),
            |s, ui| {
                use xbemod_common::{HaltAttackAction, HaltAttackWhen};

                let when_label = |w: HaltAttackWhen| match w {
                    HaltAttackWhen::Disabled => xbemod_common::tr("settings.halt.when_disabled"),
                    HaltAttackWhen::GoldFull => xbemod_common::tr("settings.halt.when_gold"),
                    HaltAttackWhen::ElixirFull => xbemod_common::tr("settings.halt.when_elixir"),
                    HaltAttackWhen::DarkFull => xbemod_common::tr("settings.halt.when_dark"),
                    HaltAttackWhen::GoldAndElixirFull => xbemod_common::tr("settings.halt.when_gold_elixir"),
                    HaltAttackWhen::AllFull => xbemod_common::tr("settings.halt.when_all"),
                    HaltAttackWhen::AnyFull => xbemod_common::tr("settings.halt.when_any"),
                };
                let active = s.config.search.halt_attack_when != HaltAttackWhen::Disabled;
                let action_label = |a: HaltAttackAction| match a {
                    HaltAttackAction::SkipAttack => xbemod_common::tr("settings.halt.act_skip"),
                    HaltAttackAction::ExcludeFromSwitch => xbemod_common::tr("settings.halt.act_exclude"),
                    HaltAttackAction::StopBot => xbemod_common::tr("settings.halt.act_stop"),
                };

                egui::Grid::new("halt_attack_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.halt.halt_if"))
                                .color(TEXT_SECONDARY),
                        );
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

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.halt.when_full"))
                                .color(TEXT_SECONDARY),
                        );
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
                        xbemod_common::tr("settings.halt.skip_collect"),
                    );
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.halt.hint"))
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
            xbemod_common::tr("settings.strategy.title"),
            Some(xbemod_common::tr("settings.strategy.sub")),
            |s, ui| {
                egui::Grid::new("attack_strategy_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.strategy.strategy"))
                                .color(TEXT_SECONDARY),
                        );
                        let strat_label = if s.config.attack.strategy == "CSV" {
                            xbemod_common::tr("settings.strategy.csv_attack")
                        } else {
                            xbemod_common::tr("settings.strategy.smart_farm")
                        };
                        egui::ComboBox::new("attack_strategy", "")
                            .selected_text(strat_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.attack.strategy,
                                    "SmartFarm".to_string(),
                                    xbemod_common::tr("settings.strategy.smart_farm"),
                                );
                                ui.selectable_value(
                                    &mut s.config.attack.strategy,
                                    "CSV".to_string(),
                                    xbemod_common::tr("settings.strategy.csv_attack"),
                                );
                            });
                        ui.end_row();
                    });

                if s.config.attack.strategy == "CSV" {
                    let csv_dir = xbemod_core::attack_csv::ensure_csv_attack_dir_and_sample();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.strategy.csv_file"))
                                .color(TEXT_SECONDARY),
                        );
                        let selected_lbl = s
                            .config
                            .attack
                            .csv_file
                            .as_deref()
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(|p| {
                                std::path::Path::new(p)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(p)
                                    .to_string()
                            })
                            .unwrap_or_else(|| xbemod_common::tr("settings.strategy.csv_none").to_string());
                        egui::ComboBox::new("attack_csv_file_combo", "")
                            .selected_text(selected_lbl)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut s.config.attack.csv_file,
                                    None,
                                    xbemod_common::tr("settings.strategy.csv_none"),
                                );
                                let mut scripts: Vec<(String, String)> = std::fs::read_dir(&csv_dir)
                                    .ok()
                                    .into_iter()
                                    .flatten()
                                    .flatten()
                                    .filter_map(|e| {
                                        let p = e.path();
                                        if !p.is_file() {
                                            return None;
                                        }
                                        let ext = p.extension()?.to_str()?;
                                        if !ext.eq_ignore_ascii_case("csv") {
                                            return None;
                                        }
                                        let name = p.file_name()?.to_str()?.to_string();
                                        let rel = format!(
                                            "{}/{}",
                                            xbemod_core::attack_csv::CSV_ATTACK_DIR,
                                            name
                                        );
                                        Some((name, rel))
                                    })
                                    .collect();
                                scripts.sort_by(|a, b| a.0.cmp(&b.0));
                                if scripts.is_empty() {
                                    ui.weak(xbemod_common::tr("settings.strategy.csv_empty"));
                                } else {
                                    for (name, rel) in scripts {
                                        ui.selectable_value(
                                            &mut s.config.attack.csv_file,
                                            Some(rel),
                                            name,
                                        );
                                    }
                                }
                            })
                            .response
                            .on_hover_text(xbemod_common::tr("settings.strategy.csv_hint"));

                        if ui
                            .button(icons::FOLDER_OPEN)
                            .on_hover_text(xbemod_common::tr("settings.strategy.csv_open_dir"))
                            .clicked()
                        {
                            let _ = std::process::Command::new("explorer.exe")
                                .arg(&csv_dir)
                                .spawn();
                        }
                    });
                    ui.weak(xbemod_common::tr("settings.strategy.csv_dir_note"));
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.label(
                    RichText::new(xbemod_common::tr("settings.strategy.hero_delays"))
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
                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.king")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.king).range(1..=60).suffix("s"));
                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.queen")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.queen).range(1..=60).suffix("s"));
                            ui.end_row();

                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.warden")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.warden).range(1..=60).suffix("s"));
                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.champion")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.champion).range(1..=60).suffix("s"));
                            ui.end_row();

                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.minion_prince")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.minion_prince).range(1..=60).suffix("s"));
                            ui.label(RichText::new(xbemod_common::tr("settings.strategy.dragon_duke")).color(TEXT_SECONDARY));
                            ui.add(egui::DragValue::new(&mut hd.duke).range(1..=60).suffix("s"));
                            ui.end_row();
                        });
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.strategy.preferred_siege"))
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    let current_label = xbemod_core::attack::siege::SIEGE_CATALOG
                        .iter()
                        .find(|(stem, _)| {
                            stem.eq_ignore_ascii_case(s.config.attack.preferred_siege.trim())
                        })
                        .map(|(_, label)| label.to_string())
                        .unwrap_or_else(|| {
                            xbemod_common::tr("settings.strategy.preferred_siege_auto").to_string()
                        });
                    egui::ComboBox::from_id_source("preferred_siege_combo")
                        .selected_text(current_label)
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    s.config.attack.preferred_siege.trim().is_empty(),
                                    xbemod_common::tr("settings.strategy.preferred_siege_auto"),
                                )
                                .clicked()
                            {
                                s.config.attack.preferred_siege.clear();
                            }
                            for &(stem, label) in xbemod_core::attack::siege::SIEGE_CATALOG {
                                let selected =
                                    s.config.attack.preferred_siege.eq_ignore_ascii_case(stem);
                                if ui.selectable_label(selected, label).clicked() {
                                    s.config.attack.preferred_siege = stem.to_string();
                                }
                            }
                        });
                });
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.strategy.preferred_siege_desc"))
                            .small()
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                ui.add_space(6.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.attack.smart_zap,
                    xbemod_common::tr("settings.strategy.smart_zap"),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.strategy.smart_zap_desc"))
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
                        RichText::new(xbemod_common::tr("settings.strategy.saved_army"))
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.strategy.coming_soon"))
                            .small()
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    s.config.attack.use_saved_army = false;
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.attack.use_saved_army,
                        xbemod_common::tr("settings.strategy.use_saved_army"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.strategy.army_slot"))
                                .color(TEXT_SECONDARY),
                        );
                        egui::ComboBox::from_id_source("saved_army_slot")
                            .selected_text(xbemod_common::tr_fmt(
                                "settings.strategy.army_slot_val",
                                &[("slot", &s.config.attack.saved_army_slot.to_string())],
                            ))
                            .show_ui(ui, |ui| {
                                for slot in 1u8..=3 {
                                    ui.selectable_value(
                                        &mut s.config.attack.saved_army_slot,
                                        slot,
                                        xbemod_common::tr_fmt(
                                            "settings.strategy.army_slot_val",
                                            &[("slot", &slot.to_string())],
                                        ),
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
            xbemod_common::tr("settings.search.title"),
            Some(xbemod_common::tr("settings.search.sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.search.enabled,
                    xbemod_common::tr("settings.search.enabled"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.search.max_searches"))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.max_searches)
                            .range(1..=500),
                    );
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.search.attacks_per_cycle"))
                            .color(TEXT_SECONDARY),
                    );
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
                    RichText::new(xbemod_common::tr("settings.search.resource_filters"))
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);

                egui::Grid::new("search_filters_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.search.min_gold"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_gold)
                                .speed(1000.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.search.min_elixir"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_elixir)
                                .speed(1000.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.search.min_gold_elixir"))
                                .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(xbemod_common::tr("settings.search.min_gold_elixir_hint"));
                        ui.add(
                            egui::DragValue::new(&mut s.config.search.filters.min_gold_plus_elixir)
                                .speed(1000.0),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.search.min_dark"))
                                .color(TEXT_SECONDARY),
                        );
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
                        RichText::new(xbemod_common::tr("settings.search.dead_base_title"))
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.strategy.coming_soon"))
                            .small()
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(false, |ui| {
                    s.config.search.dead_base.enabled = false;
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.search.dead_base.enabled,
                        xbemod_common::tr("settings.search.dead_base_enabled"),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::DragValue::new(&mut s.config.search.dead_base.elixir_threshold_k)
                            .prefix(xbemod_common::tr("settings.search.elixir_threshold"))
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
            xbemod_common::tr("settings.ebo.title"),
            Some(xbemod_common::tr("settings.ebo.sub")),
            |s, ui| {
                let eb = &mut s.config.attack.end_battle;
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_when_loot_zero,
                    xbemod_common::tr("settings.ebo.stop_loot_zero"),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut eb.stop_on_no_loot_change,
                        xbemod_common::tr("settings.ebo.stop_no_loot_change"),
                    );
                    ui.add_space(8.0);
                    ui.add_enabled(
                        eb.stop_on_no_loot_change,
                        egui::DragValue::new(&mut eb.no_loot_change_secs)
                            .range(3..=120)
                            .prefix(xbemod_common::tr("settings.ebo.wait_prefix"))
                            .suffix(" s"),
                    );
                });
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_on_one_star,
                    xbemod_common::tr("settings.ebo.stop_one_star"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_on_two_stars,
                    xbemod_common::tr("settings.ebo.stop_two_stars"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut eb.stop_when_storage_full,
                    xbemod_common::tr("settings.ebo.stop_storage_full"),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut eb.stop_on_pct_above,
                        xbemod_common::tr("settings.ebo.stop_pct_above"),
                    );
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
                        xbemod_common::tr("settings.ebo.stop_no_pct_change"),
                    );
                    ui.add_space(8.0);
                    ui.add_enabled(
                        eb.stop_on_pct_no_change,
                        egui::DragValue::new(&mut eb.pct_no_change_secs)
                            .range(3..=120)
                            .prefix(xbemod_common::tr("settings.ebo.wait_prefix"))
                            .suffix(" s"),
                    );
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.ebo.calibrated_note"))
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
            xbemod_common::tr("settings.donate.req_title"),
            Some(xbemod_common::tr("settings.donate.req_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.request_enabled,
                    xbemod_common::tr("settings.donate.req_enable"),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.donate.request_enabled, |ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.donate.request_specific_enabled,
                        xbemod_common::tr("settings.donate.req_specific_enable"),
                    );
                    ui.add_space(4.0);
                    ui.add_enabled_ui(s.config.donate.request_specific_enabled, |ui| {
                    use xbemod_core::donate::request::{
                        all_requestable_units, format_request_spec_entry, parse_request_spec_entry,
                        UnitCategory,
                    };

                    ui.add(
                        egui::Label::new(
                            RichText::new(xbemod_common::tr("settings.donate.req_note"))
                                .small()
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);

                    let all_units = all_requestable_units();
                    let mut troop_entries: Vec<(String, Option<u32>, u32)> = Vec::new();
                    let mut spell_entries: Vec<(String, Option<u32>, u32)> = Vec::new();
                    let mut siege_entries: Vec<(String, Option<u32>, u32)> = Vec::new();
                    let mut unknown_entries: Vec<String> = Vec::new();

                    for raw in &s.config.donate.request_troops {
                        let t = raw.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if let Some(spec) = parse_request_spec_entry(t) {
                            let item = (spec.name, spec.count, spec.housing_space);
                            match spec.category {
                                UnitCategory::Troop => troop_entries.push(item),
                                UnitCategory::Spell => spell_entries.push(item),
                                UnitCategory::Siege => siege_entries.push(item),
                            }
                        } else {
                            unknown_entries.push(t.to_string());
                        }
                    }

                    let mut changed = false;

                    let render_cat = |ui: &mut egui::Ui,
                                      cat: UnitCategory,
                                      title_key: &'static str,
                                      cat_id: &str,
                                      default_unit: &str,
                                      entries: &mut Vec<(String, Option<u32>, u32)>,
                                      drafts: &mut std::collections::HashMap<String, String>|
                     -> bool {
                        let mut dirty = false;
                        let fixed_sp: u32 = entries
                            .iter()
                            .filter_map(|(_, cnt, sp)| cnt.map(|n| n * sp))
                            .sum();
                        let has_auto = entries.iter().any(|(_, cnt, _)| cnt.is_none());
                        let space_badge = if has_auto {
                            format!("{fixed_sp}+auto sp")
                        } else {
                            format!("{fixed_sp} sp")
                        };

                        egui::Frame::group(ui.style())
                            .inner_margin(egui::Margin::same(8.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(xbemod_common::tr(title_key))
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(space_badge)
                                                    .small()
                                                    .monospace()
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(4.0);

                                let mut move_up: Option<usize> = None;
                                let mut move_down: Option<usize> = None;
                                let mut remove_idx: Option<usize> = None;

                                if entries.is_empty() {
                                    ui.label(
                                        RichText::new(xbemod_common::tr("common.no_items"))
                                            .small()
                                            .italics()
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    let len = entries.len();
                                    for (i, (name, count, sp)) in entries.iter_mut().enumerate() {
                                        ui.push_id((cat_id, "row", i), |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("#{:<2}", i + 1))
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.label(RichText::new(name.as_str()).color(TEXT_PRIMARY));
                                                let mut qty = count.unwrap_or(0).min(55);
                                                if ui
                                                    .add(egui::DragValue::new(&mut qty).range(0..=55))
                                                    .changed()
                                                {
                                                    *count = if qty == 0 { None } else { Some(qty) };
                                                    dirty = true;
                                                }
                                                let badge = match *count {
                                                    Some(n) => format!("{}sp", n * *sp),
                                                    None => "auto".to_string(),
                                                };
                                                ui.label(
                                                    RichText::new(badge)
                                                        .small()
                                                        .monospace()
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .button(
                                                                RichText::new(icons::TRASH).color(DANGER),
                                                            )
                                                            .on_hover_text(xbemod_common::tr("common.remove"))
                                                            .clicked()
                                                        {
                                                            remove_idx = Some(i);
                                                        }
                                                        if ui
                                                            .add_enabled(
                                                                i + 1 < len,
                                                                egui::Button::new(icons::ARROW_DOWN),
                                                            )
                                                            .on_hover_text(xbemod_common::tr("common.move_down"))
                                                            .clicked()
                                                        {
                                                            move_down = Some(i);
                                                        }
                                                        if ui
                                                            .add_enabled(
                                                                i > 0,
                                                                egui::Button::new(icons::ARROW_UP),
                                                            )
                                                            .on_hover_text(xbemod_common::tr("common.move_up"))
                                                            .clicked()
                                                        {
                                                            move_up = Some(i);
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    }
                                }

                                if let Some(i) = move_up {
                                    entries.swap(i, i - 1);
                                    dirty = true;
                                } else if let Some(i) = move_down {
                                    entries.swap(i, i + 1);
                                    dirty = true;
                                } else if let Some(i) = remove_idx {
                                    entries.remove(i);
                                    dirty = true;
                                }

                                ui.add_space(4.0);
                                let filter_key = format!("{cat_id}_filter");
                                let open_key = format!("{cat_id}_open");
                                let sel_key = format!("{cat_id}_sel");
                                let qty_key = format!("{cat_id}_qty");

                                let mut filter_txt = drafts.get(&filter_key).cloned().unwrap_or_default();
                                let mut is_open = drafts
                                    .get(&open_key)
                                    .map(|v| v == "1")
                                    .unwrap_or(false);
                                let mut sel_unit = drafts
                                    .get(&sel_key)
                                    .cloned()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| default_unit.to_string());
                                let mut add_qty: u32 = drafts
                                    .get(&qty_key)
                                    .and_then(|v| v.parse::<u32>().ok())
                                    .unwrap_or(1)
                                    .min(55);

                                let q = filter_txt.trim().to_ascii_lowercase();
                                let mut cat_units: Vec<(&'static str, u32)> = all_units
                                    .iter()
                                    .filter(|(_, c, _)| *c == cat)
                                    .map(|&(n, _, sp)| (n, sp))
                                    .collect();

                                if !q.is_empty() {
                                    let mut starts: Vec<(&'static str, u32)> = Vec::new();
                                    let mut contains: Vec<(&'static str, u32)> = Vec::new();
                                    for (n, sp) in cat_units {
                                        let low = n.to_ascii_lowercase();
                                        if low.starts_with(&q) {
                                            starts.push((n, sp));
                                        } else if low.contains(&q) {
                                            contains.push((n, sp));
                                        }
                                    }
                                    starts.extend(contains);
                                    cat_units = starts;
                                    if let Some(&(first_name, _)) = cat_units.first() {
                                        sel_unit = first_name.to_string();
                                    }
                                }

                                ui.push_id((cat_id, "picker"), |ui| {
                                    ui.horizontal(|ui| {
                                        let search_resp = ui.add(
                                            egui::TextEdit::singleline(&mut filter_txt)
                                                .desired_width(140.0)
                                                .hint_text(xbemod_common::tr(
                                                    "settings.donate.req_search_hint",
                                                )),
                                        );
                                        if search_resp.gained_focus() || search_resp.changed() {
                                            is_open = true;
                                        }
                                        let toggle_lbl = if is_open { "▲" } else { "▼" };
                                        if ui.button(toggle_lbl).clicked() {
                                            is_open = !is_open;
                                        }
                                        ui.label(
                                            RichText::new(&sel_unit)
                                                .small()
                                                .strong()
                                                .color(TEXT_SECONDARY),
                                        );
                                        ui.add(egui::DragValue::new(&mut add_qty).range(0..=55));
                                        let enter_add = search_resp.lost_focus()
                                            && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                                        if (ui
                                            .button(format!(
                                                "{}  {}",
                                                icons::PLUS,
                                                xbemod_common::tr("common.add")
                                            ))
                                            .clicked()
                                            || enter_add)
                                            && !cat_units.is_empty()
                                        {
                                            let sp = cat_units
                                                .iter()
                                                .find(|&&(n, _)| n.eq_ignore_ascii_case(&sel_unit))
                                                .map(|&(_, sp)| sp)
                                                .unwrap_or(1);
                                            let cnt_opt =
                                                if add_qty == 0 { None } else { Some(add_qty) };
                                            entries.push((sel_unit.clone(), cnt_opt, sp));
                                            filter_txt.clear();
                                            is_open = false;
                                            dirty = true;
                                        }
                                    });

                                    if is_open {
                                        ui.add_space(3.0);
                                        egui::Frame::none()
                                            .fill(ui.visuals().extreme_bg_color)
                                            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                                            .inner_margin(egui::Margin::same(4.0))
                                            .show(ui, |ui| {
                                                if cat_units.is_empty() {
                                                    ui.label(
                                                        RichText::new(xbemod_common::tr("common.no_items"))
                                                            .small()
                                                            .color(TEXT_MUTED),
                                                    );
                                                } else {
                                                    egui::ScrollArea::vertical()
                                                        .id_source((cat_id, "scroll"))
                                                        .max_height(130.0)
                                                        .auto_shrink([false, true])
                                                        .show(ui, |ui| {
                                                            for &(u_name, u_sp) in &cat_units {
                                                                let selected = sel_unit
                                                                    .eq_ignore_ascii_case(u_name);
                                                                let lbl = format!("{u_name} ({u_sp} sp)");
                                                                if ui
                                                                    .selectable_label(selected, lbl)
                                                                    .clicked()
                                                                {
                                                                    sel_unit = u_name.to_string();
                                                                    filter_txt.clear();
                                                                    is_open = false;
                                                                }
                                                            }
                                                        });
                                                }
                                            });
                                    }
                                });

                                drafts.insert(filter_key, filter_txt);
                                drafts.insert(
                                    open_key,
                                    if is_open { "1".to_string() } else { "0".to_string() },
                                );
                                drafts.insert(sel_key, sel_unit);
                                drafts.insert(qty_key, add_qty.to_string());
                            });
                        dirty
                    };

                    if render_cat(
                        ui,
                        UnitCategory::Troop,
                        "settings.donate.req_cat_troops",
                        "req_cat_troop",
                        "Balloon",
                        &mut troop_entries,
                        &mut s.list_drafts,
                    ) {
                        changed = true;
                    }
                    ui.add_space(6.0);
                    if render_cat(
                        ui,
                        UnitCategory::Spell,
                        "settings.donate.req_cat_spells",
                        "req_cat_spell",
                        "RageSpell",
                        &mut spell_entries,
                        &mut s.list_drafts,
                    ) {
                        changed = true;
                    }
                    ui.add_space(6.0);
                    if render_cat(
                        ui,
                        UnitCategory::Siege,
                        "settings.donate.req_cat_siege",
                        "req_cat_siege",
                        "WallWrecker",
                        &mut siege_entries,
                        &mut s.list_drafts,
                    ) {
                        changed = true;
                    }

                    if !unknown_entries.is_empty() {
                        ui.add_space(4.0);
                        let mut drop_unk: Option<usize> = None;
                        for (idx, unk) in unknown_entries.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {unk}",
                                        xbemod_common::tr("settings.donate.req_invalid")
                                    ))
                                    .small()
                                    .color(DANGER),
                                );
                                if ui.button(RichText::new(icons::TRASH).color(DANGER)).clicked() {
                                    drop_unk = Some(idx);
                                }
                            });
                        }
                        if let Some(idx) = drop_unk {
                            unknown_entries.remove(idx);
                            changed = true;
                        }
                    }

                    if changed {
                        let mut rebuilt = Vec::new();
                        for (n, cnt, _) in troop_entries
                            .iter()
                            .chain(spell_entries.iter())
                            .chain(siege_entries.iter())
                        {
                            rebuilt.push(format_request_spec_entry(n, *cnt));
                        }
                        rebuilt.extend(unknown_entries);
                        s.config.donate.request_troops = rebuilt;
                    }
                    });
                });
            },
        );
    }

    fn card_donate_cc(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::USER,
            xbemod_common::tr("settings.donate.don_title"),
            Some(xbemod_common::tr("settings.donate.don_sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.donate.donate_enabled,
                    xbemod_common::tr("settings.donate.don_enable"),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.donate.min_elixir"))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_enabled(
                        s.config.donate.donate_enabled,
                        egui::DragValue::new(&mut s.config.donate.min_elixir_to_donate)
                            .range(0..=50_000_000)
                            .speed(10_000.0),
                    );
                    if s.config.donate.min_elixir_to_donate == 0 {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.donate.no_limit"))
                                .small()
                                .color(TEXT_MUTED),
                        );
                    }
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(xbemod_common::tr("settings.donate.don_note"))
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
            xbemod_common::tr("settings.notify.title"),
            Some(xbemod_common::tr("settings.notify.sub")),
            |s, ui| {
                let w = (ui.available_width() - 155.0).clamp(140.0, 340.0);
                egui::Grid::new("settings_notify_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.notify.webhook"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.discord_webhook)
                                .desired_width(w)
                                .hint_text("https://discord.com/api/webhooks/..."),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.notify.user_id"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut s.config.notify.discord_user_id)
                                .desired_width(w.min(220.0))
                                .hint_text(xbemod_common::tr("settings.notify.user_id_hint")),
                        );
                        ui.end_row();

                        ui.label(
                            RichText::new(xbemod_common::tr("settings.notify.loot_summary"))
                                .color(TEXT_SECONDARY),
                        );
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
                    xbemod_common::tr("settings.notify.attach_ss"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can_test = !s.notify_test_pending
                        && !s.config.notify.discord_webhook.trim().is_empty();
                    let label = if s.notify_test_pending {
                        xbemod_common::tr("settings.notify.testing")
                    } else {
                        xbemod_common::tr("settings.notify.test_discord")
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
                    RichText::new(xbemod_common::tr("settings.notify.note"))
                        .small()
                        .color(TEXT_MUTED),
                );
            },
        );

        self.card_with_icon(
            ui,
            icons::SPARKLE,
            xbemod_common::tr("settings.notify.events_title"),
            None,
            |s, ui| {
                ui.label(
                    RichText::new(xbemod_common::tr("settings.notify.events_hint"))
                        .small()
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                widgets::string_list_editor(
                    ui,
                    "notify_events",
                    &mut s.config.notify.events,
                    &mut s.list_drafts,
                    xbemod_common::tr("settings.notify.event_input_hint"),
                    xbemod_core::notify::ALL_EVENT_NAMES,
                );
            },
        );
    }

    fn settings_advanced(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::EYE,
            xbemod_common::tr("settings.advanced.vision_title"),
            Some(xbemod_common::tr("settings.advanced.vision_sub")),
            |s, ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut s.config.advanced.template_confidence)
                            .range(0.0..=1.0)
                            .speed(0.01)
                            .prefix(xbemod_common::tr("settings.advanced.template_conf")),
                    );
                });
            },
        );

        self.card_with_icon(
            ui,
            icons::WRENCH,
            xbemod_common::tr("settings.advanced.flags_title"),
            None,
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.general.auto_launch,
                    xbemod_common::tr("settings.advanced.auto_launch"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.advanced.debug_images,
                    xbemod_common::tr("settings.advanced.debug_images"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.advanced.headless,
                    xbemod_common::tr("settings.advanced.headless"),
                );
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.advanced.multi_instance,
                    xbemod_common::tr("settings.advanced.multi_instance"),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    RichText::new(xbemod_common::tr("settings.scheduler.title"))
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.scheduler.auto_start,
                        xbemod_common::tr("settings.scheduler.auto_start"),
                    );
                    ui.add_space(8.0);
                    ui.add_enabled(
                        s.config.scheduler.auto_start,
                        egui::DragValue::new(&mut s.config.scheduler.auto_start_delay_secs)
                            .range(1..=300)
                            .suffix("s"),
                    )
                    .on_hover_text(xbemod_common::tr("settings.scheduler.auto_start_delay"));
                });
                ui.add_space(4.0);
                widgets::toggle_switch(
                    ui,
                    &mut s.config.scheduler.daily_schedule_enabled,
                    xbemod_common::tr("settings.scheduler.daily_enabled"),
                );
                ui.add_enabled_ui(s.config.scheduler.daily_schedule_enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.scheduler.active_window"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_sized(
                            [56.0, 20.0],
                            egui::TextEdit::singleline(&mut s.config.scheduler.daily_active_start)
                                .hint_text("06:00"),
                        );
                        ui.label("-");
                        ui.add_sized(
                            [56.0, 20.0],
                            egui::TextEdit::singleline(&mut s.config.scheduler.daily_active_end)
                                .hint_text("23:00"),
                        );
                    });
                    ui.weak(xbemod_common::tr("settings.scheduler.daily_hint"));
                });
            },
        );

        self.card_with_icon(
            ui,
            icons::ROBOT,
            xbemod_common::tr("settings.humanize.title"),
            Some(xbemod_common::tr("settings.humanize.sub")),
            |s, ui| {
                widgets::toggle_switch(
                    ui,
                    &mut s.config.humanize.enabled,
                    xbemod_common::tr("settings.humanize.enabled"),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(s.config.humanize.enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(xbemod_common::tr("settings.humanize.jitter_pct"))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.config.humanize.timing_jitter_pct)
                                .range(0..=40)
                                .suffix("%"),
                        )
                        .on_hover_text(xbemod_common::tr("settings.humanize.jitter_tip"));
                    });
                    ui.add_space(4.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.humanize.shuffle_housekeeping,
                        xbemod_common::tr("settings.humanize.shuffle_housekeeping"),
                    );
                    ui.add_space(4.0);
                    widgets::toggle_switch(
                        ui,
                        &mut s.config.humanize.occasional_idle_pause,
                        xbemod_common::tr("settings.humanize.idle_pause"),
                    );
                });
            },
        );
    }

    fn card_shared_prefs(&mut self, ui: &mut egui::Ui) {
        self.card_with_icon(
            ui,
            icons::USER,
            xbemod_common::tr("settings.prefs.title"),
            Some(xbemod_common::tr("settings.prefs.sub")),
            |s, ui| {
                ui.label(
                    RichText::new(xbemod_common::tr("settings.prefs.desc"))
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(xbemod_common::tr("settings.prefs.folder"))
                            .color(TEXT_SECONDARY),
                    );
                    let w = (ui.available_width() - 185.0).max(120.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut s.prefs_dir_input)
                            .desired_width(w)
                            .hint_text("Profiles/<name>/shared_prefs"),
                    );
                    if ui
                        .button(xbemod_common::tr("settings.prefs.profile_btn"))
                        .on_hover_text(xbemod_common::tr("settings.prefs.profile_btn_hint"))
                        .clicked()
                    {
                        s.reset_prefs_dir_to_profile();
                    }
                    if ui
                        .button(format!("{} {}", icons::FOLDER, xbemod_common::tr("common.open")))
                        .on_hover_text(xbemod_common::tr("settings.prefs.open_btn_hint"))
                        .clicked()
                    {
                        s.open_prefs_folder();
                    }
                });

                ui.add_space(6.0);
                ui.checkbox(
                    &mut s.prefs_relaunch,
                    xbemod_common::tr("settings.prefs.relaunch"),
                );
                ui.add_space(6.0);

                ui.add_enabled_ui(!s.prefs_pending, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if widgets::cta_button(
                            ui,
                            icons::ARROW_DOWN,
                            xbemod_common::tr("settings.prefs.pull_btn"),
                            crate::theme::ACCENT,
                        )
                        .clicked()
                        {
                            s.start_shared_prefs_op(false);
                        }
                        if widgets::cta_button(
                            ui,
                            icons::ARROW_UP,
                            xbemod_common::tr("settings.prefs.push_btn"),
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
            xbemod_common::tr("settings.adb.title"),
            Some(xbemod_common::tr("settings.adb.sub")),
            |s, ui| {
                let port = if !s.config.general.adb_path.trim().is_empty() {
                    xbemod_emulator::adb_server_port_for(std::ffi::OsStr::new(
                        s.config.general.adb_path.trim(),
                    ))
                } else if xbemod_emulator::is_bluestacks_emulator(&s.config.general.emulator) {
                    xbemod_emulator::adb_server_port_for(std::ffi::OsStr::new("HD-Adb.exe"))
                } else {
                    xbemod_emulator::adb_server_port()
                };
                let inst = if s.emu.instance.trim().is_empty() {
                    "?".to_string()
                } else {
                    s.emu.instance.trim().to_string()
                };
                ui.horizontal_wrapped(|ui| {
                    if widgets::cta_button(
                        ui,
                        icons::TERMINAL_WINDOW,
                        xbemod_common::tr("settings.adb.open_shell"),
                        crate::theme::ACCENT,
                    )
                    .clicked()
                    {
                        s.open_adb_shell();
                    }
                    if ui
                        .button(format!(
                            "{}  {}",
                            icons::EYE,
                            xbemod_common::tr("settings.adb.enable_touches")
                        ))
                        .clicked()
                    {
                        s.set_show_touches(true);
                    }
                    if ui
                        .button(format!(
                            "{}  {}",
                            icons::EYE_SLASH,
                            xbemod_common::tr("settings.adb.disable_touches")
                        ))
                        .clicked()
                    {
                        s.set_show_touches(false);
                    }
                    ui.label(
                        RichText::new(xbemod_common::tr_fmt(
                            "settings.adb.info",
                            &[("inst", &inst), ("port", &port.to_string())],
                        ))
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

