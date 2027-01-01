//! Template assets untuk Auto-Upgrade.

use std::collections::HashMap;
use std::path::PathBuf;
use xbemod_vision::Template;

use crate::auto_upgrade::models::ResourceType;

/// Kumpulan template auto-upgrade yang dimuat dari disk.
///
/// File `.png` yang hilang dilewati (log warning), tidak panic.
#[derive(Default)]
pub struct AutoUpgradeAssets {
    pub base: PathBuf,
    pub menu: Option<Template>,
    pub resources: HashMap<ResourceType, Template>,
    pub dialogs: HashMap<String, Template>,
    // Optional badges / buttons / dialogs
    pub gear_badge: Option<Template>,
    pub new_badges: Vec<Template>,
    pub goblin_builders: Vec<Template>,
    pub upgrade_button: Option<Template>,
    pub confirm_button: Option<Template>,
    pub cancel_button: Option<Template>,
    pub th_warning: Option<Template>,
    pub hero_hall: Option<Template>,
    pub magic_items: Option<Template>,
    pub apprentice_badge: Option<Template>,
    pub lab_assistant_badge: Option<Template>,
    pub keep_assign: Option<Template>,
    pub builder_potion: Option<Template>,
    pub research_potion: Option<Template>,
    pub research_potion_used: Option<Template>,
    pub magic_items_use: Option<Template>,
    pub magic_items_use_confirm: Option<Template>,
    pub apprentice_available: Option<Template>,
    pub apprentice_assign: Option<Template>,
    pub least_time_d: Option<Template>,
    pub res_shiny_ore: Option<Template>,
    pub res_glowy_ore: Option<Template>,
    pub res_starry_ore: Option<Template>,
    pub tab_buildings: Option<Template>,
    pub tab_lab: Option<Template>,
    pub tab_blacksmith: Option<Template>,
    pub tab_pet_house: Option<Template>,
    pub sec_suggested: Option<Template>,
    pub sec_other: Option<Template>,
    pub sec_equipped: Option<Template>,
    pub sec_unequipped: Option<Template>,
    pub sec_assigned: Option<Template>,
    pub sec_unassigned: Option<Template>,
    pub wall_up_gold: Option<Template>,
    pub wall_up_elix: Option<Template>,
    pub wall_upgrade_more: Option<Template>,
    pub wall_add_wall_1: Option<Template>,
    pub wall_add_wall_10: Option<Template>,
    pub wall_confirm_gold: Option<Template>,
    pub wall_confirm_elix: Option<Template>,
    pub wall_okay: Option<Template>,
}

impl AutoUpgradeAssets {
    /// Muat semua template dari `base`. File hilang -> warn & lewati.
    pub fn load(base: &std::path::Path) -> Self {
        let mut assets = Self {
            base: base.to_path_buf(),
            ..Default::default()
        };

        let load_one = |rel: &str| -> Option<Template> {
            let path = base.join(rel);
            match Template::load(&path) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!("auto_upgrade: failed to load {}: {}", path.display(), e);
                    None
                }
            }
        };

        let load_opt = |rel: &str| -> Option<Template> {
            let path = base.join(rel);
            if xbemod_vision::assets::exists(&path) {
                Template::load(&path).ok()
            } else {
                None
            }
        };

        assets.menu = load_one("menu/upgrade_icon.png");
        assets.gear_badge = load_opt("menu/gear_badge.png");
        let menu_dir = base.join("menu");
        if let Ok(entries) = xbemod_vision::assets::list_files(&menu_dir) {
            let mut new_paths: Vec<PathBuf> = entries
                .into_iter()
                .filter(|p| {
                    let is_png = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("png"))
                        .unwrap_or(false);
                    let is_new = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase().starts_with("new"))
                        .unwrap_or(false);
                    is_png && is_new
                })
                .collect();
            new_paths.sort();
            for path in new_paths {
                match Template::load(&path) {
                    Ok(t) => assets.new_badges.push(t),
                    Err(e) => {
                        tracing::warn!("auto_upgrade: failed to load {}: {}", path.display(), e);
                    }
                }
            }
        }
        if assets.new_badges.is_empty() {
            if let Some(t) = load_one("menu/new_badge.png") {
                assets.new_badges.push(t);
            }
        }
        if let Ok(entries) = xbemod_vision::assets::list_files(&menu_dir) {
            let mut goblin_paths: Vec<PathBuf> = entries
                .into_iter()
                .filter(|p| {
                    let is_png = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("png"))
                        .unwrap_or(false);
                    let is_goblin = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase().starts_with("goblin_builder"))
                        .unwrap_or(false);
                    is_png && is_goblin
                })
                .collect();
            goblin_paths.sort();
            for path in goblin_paths {
                match Template::load(&path) {
                    Ok(t) => assets.goblin_builders.push(t),
                    Err(e) => {
                        tracing::warn!("auto_upgrade: failed to load {}: {}", path.display(), e);
                    }
                }
            }
        }
        assets.upgrade_button = load_one("menu/upgrade_button.png");
        assets.confirm_button = load_opt("dialogs/confirm_button.png");
        assets.cancel_button = load_opt("dialogs/cancel_button.png");
        assets.th_warning = load_one("dialogs/th_warning.png");
        //assets.hero_hall = load_one("dialogs/hero_hall.png");
        assets.magic_items = load_one("menu/magic_items_btn.png");
        assets.apprentice_badge = load_one("dialogs/apprentice_badge.png");
        assets.lab_assistant_badge = load_opt("dialogs/lab_assistant_badge.png");
        //assets.keep_assign = load_one("dialogs/keep_assign.png");
        assets.builder_potion = load_one("dialogs/builder_potion_img.png");
        assets.research_potion = load_one("dialogs/research_potion_img.png");
        assets.research_potion_used = load_opt("dialogs/research_potion_used.png");
        assets.magic_items_use = load_one("dialogs/magic_items_use.png");
        assets.magic_items_use_confirm = load_one("dialogs/magic_items_use_confirm.png");
        assets.apprentice_available = load_one("dialogs/apprentice_available.png");
        assets.apprentice_assign = load_one("dialogs/apprentice_assign.png");
        assets.least_time_d = load_one("menu/least_time_d.png");

        let load_opt = |rel: &str| -> Option<Template> {
            let path = base.join(rel);
            if xbemod_vision::assets::exists(&path) {
                Template::load(&path).ok()
            } else {
                None
            }
        };
        assets.res_shiny_ore = load_opt("resources/res_shiny_ore.png");
        assets.res_glowy_ore = load_opt("resources/res_glowy_ore.png");
        assets.res_starry_ore = load_opt("resources/res_starry_ore.png");
        assets.tab_buildings = load_opt("menu/tab_buildings.png");
        assets.tab_lab = load_opt("menu/tab_lab.png");
        assets.tab_blacksmith = load_opt("menu/tab_blacksmith.png");
        assets.tab_pet_house = load_opt("menu/tab_pet_house.png");
        assets.sec_suggested = load_opt("menu/sec_suggested.png");
        assets.sec_other = load_opt("menu/sec_other.png");
        assets.sec_equipped = load_opt("menu/sec_equipped.png");
        assets.sec_unequipped = load_opt("menu/sec_unequipped.png");
        assets.sec_assigned = load_opt("menu/sec_assigned.png");
        assets.sec_unassigned = load_opt("menu/sec_unassigned.png");
        assets.wall_up_gold = load_opt("walls/up_with_gold.png");
        assets.wall_up_elix = load_opt("walls/up_with_elix.png");
        assets.wall_upgrade_more = load_opt("walls/upgrade_more.png");
        assets.wall_add_wall_1 = load_opt("walls/add_wall_1.png");
        assets.wall_add_wall_10 = load_opt("walls/add_wall_10.png");
        assets.wall_confirm_gold = load_opt("walls/confirm_gold.png");
        assets.wall_confirm_elix = load_opt("walls/confirm_elix.png");
        assets.wall_okay = load_opt("walls/upgrade_wall_okay.png");

        let res_files = [
            (ResourceType::Gold, "resources/res_gold.png"),
            (ResourceType::Elixir, "resources/res_elixir.png"),
            (ResourceType::DarkElixir, "resources/res_dark.png"),
            (ResourceType::Gem, "resources/res_gem.png"),
        ];
        for (rt, rel) in res_files {
            if let Some(t) = load_one(rel) {
                assets.resources.insert(rt, t);
            }
        }

        let dialog_files = [
            ("max_level", "dialogs/dialog_max_level.png"),
            ("not_enough", "dialogs/dialog_not_enough.png"),
            ("hero_upgrade", "dialogs/dialog_hero_upgrade.png"),
            ("wall", "dialogs/dialog_wall.png"),
        ];
        for (key, rel) in dialog_files {
            if let Some(t) = load_opt(rel) {
                assets.dialogs.insert(key.to_string(), t);
            }
        }

        assets
    }

    /// Ambil template menu (bila tersedia).
    pub fn menu_template(&self) -> Option<&Template> {
        self.menu.as_ref()
    }
}