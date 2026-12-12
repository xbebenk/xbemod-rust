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
    pub new_badge: Option<Template>,
    pub upgrade_button: Option<Template>,
    pub confirm_button: Option<Template>,
    pub cancel_button: Option<Template>,
    pub th_warning: Option<Template>,
    pub hero_hall: Option<Template>,
    pub magic_items: Option<Template>,
    pub apprentice_badge: Option<Template>,
    pub keep_assign: Option<Template>,
    pub builder_potion: Option<Template>,
    pub magic_items_use: Option<Template>,
    pub magic_items_use_confirm: Option<Template>,
    pub apprentice_available: Option<Template>,
    pub apprentice_assign: Option<Template>,
    pub least_time_d: Option<Template>,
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
                    tracing::warn!("auto_upgrade: gagal muat {}: {}", path.display(), e);
                    None
                }
            }
        };

        assets.menu = load_one("menu/upgrade_icon.png");
        assets.gear_badge = load_one("menu/gear_badge.png");
        assets.new_badge = load_one("menu/new_badge.png");
        assets.upgrade_button = load_one("menu/upgrade_button.png");
        assets.confirm_button = load_one("dialogs/confirm_button.png");
        assets.cancel_button = load_one("dialogs/cancel_button.png");
        assets.th_warning = load_one("dialogs/th_warning.png");
        //assets.hero_hall = load_one("dialogs/hero_hall.png");
        assets.magic_items = load_one("menu/magic_items_btn.png");
        assets.apprentice_badge = load_one("dialogs/apprentice_badge.png");
        //assets.keep_assign = load_one("dialogs/keep_assign.png");
        assets.builder_potion = load_one("dialogs/builder_potion_img.png");
        assets.magic_items_use = load_one("dialogs/magic_items_use.png");
        assets.magic_items_use_confirm = load_one("dialogs/magic_items_use_confirm.png");
        assets.apprentice_available = load_one("dialogs/apprentice_available.png");
        assets.apprentice_assign = load_one("dialogs/apprentice_assign.png");
        assets.least_time_d = load_one("menu/least_time_d.png");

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
            if let Some(t) = load_one(rel) {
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