//! Strongly-typed data models untuk modul Auto-Upgrade.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use xbemod_vision::Template;

/// Jenis sumber daya yang dipakai untuk upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceType {
    Gold,
    Elixir,
    DarkElixir,
    Gem,
    Unknown,
}

/// Kategori prioritas upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeCategory {
    Common,
    HeroPriority,
    Priority,
    RushTH,
    Essential,
    EssentialDisabled,
    OtherDefense,
}

/// Skor upgrade (nilai atau dinonaktifkan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UpgradeScore {
    Value(u32),
    Disabled,
}

/// Kandidat upgrade yang siap dievaluasi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeCandidate {
    pub resource: ResourceType,
    pub click_x: i32,
    pub click_y: i32,
    pub anchor_y: i32,
    pub name: String,
    pub cost: u32,
    pub score: UpgradeScore,
    pub category: UpgradeCategory,
}

/// State sesi auto-upgrade.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeSession {
    pub gear_up_done: bool,
    pub found_new_upgrade: bool,
}

/// Konfigurasi Auto-Upgrade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoUpgradeConfig {
    pub enabled: bool,
    pub test_mode: bool,
    pub town_hall_level: u8,
    pub chk_rush_th: bool,
    pub upgrade_other_defenses: bool,
    pub hero_priority: bool,
    pub use_wall_reserve_builder: bool,
    pub upgrade_wall_save_builder: bool,
    pub hero_reserved_builder: i32,
    pub use_builder_potion: bool,
    pub use_hero_books: bool,
    pub hero_min_upgrade_days: u32,
    pub smart_min_gold: u64,
    pub smart_min_elixir: u64,
    pub smart_min_dark: u64,
    pub ignore_gold: bool,
    pub ignore_elixir: bool,
    pub ignore_dark: bool,
    pub ignored_upgrades: HashSet<String>,
    pub essential_upgrades: Vec<(String, bool)>,
    pub other_defenses: Vec<String>,
}

impl Default for AutoUpgradeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            test_mode: false,
            town_hall_level: 0,
            chk_rush_th: false,
            upgrade_other_defenses: false,
            hero_priority: true,
            use_wall_reserve_builder: false,
            upgrade_wall_save_builder: false,
            hero_reserved_builder: 0,
            use_builder_potion: false,
            use_hero_books: false,
            hero_min_upgrade_days: 0,
            smart_min_gold: 0,
            smart_min_elixir: 0,
            smart_min_dark: 0,
            ignore_gold: false,
            ignore_elixir: false,
            ignore_dark: false,
            ignored_upgrades: HashSet::new(),
            essential_upgrades: Vec::new(),
            other_defenses: Vec::new(),
        }
    }
}

/// ROI relative untuk OCR biaya & ikon sumber daya per baris (relatif terhadap m.y corner).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceCostOcrConfig {
    /// Offset (dx, dy, w, h) ikon gold relatif m.y
    pub gold_icon: (i32, i32, u32, u32),
    /// Offset (dx, dy, w, h) teks cost gold
    pub gold_cost: (i32, i32, u32, u32),
    /// Offset (dx, dy, w, h) ikon elixir
    pub elixir_icon: (i32, i32, u32, u32),
    /// Offset (dx, dy, w, h) teks cost elixir
    pub elixir_cost: (i32, i32, u32, u32),
    /// Offset (dx, dy, w, h) ikon dark elixir
    pub dark_icon: (i32, i32, u32, u32),
    /// Offset (dx, dy, w, h) teks cost dark
    pub dark_cost: (i32, i32, u32, u32),
}

impl Default for ResourceCostOcrConfig {
    fn default() -> Self {
        Self {
            gold_icon: (1042, 29, 26, 24),
            gold_cost: (925, 30, 118, 22),
            elixir_icon: (1042, 29, 26, 24),
            elixir_cost: (925, 30, 118, 22),
            dark_icon: (1042, 29, 26, 24),
            dark_cost: (925, 30, 118, 22),
        }
    }
}

/// ROI terpusat (1080x760) untuk auto-upgrade.
/// SEMUA KOORDINAT PLACEHOLDER — PERLU KALIBRASI MANUAL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoUpgradeRoiConfig {
    /// Pixel cek warna oranye tombol Builder di main screen (x, y).
    pub builder_btn_pixel: (i32, i32),
    /// Warna oranye tombol Builder (0xFCC610).
    pub builder_btn_orange: (u8, u8, u8, u8),
    /// Pixel X merah di pojok kanan atas menu builder (x, y).
    pub builder_close_pixel: (i32, i32),
    /// Warna X merah tutup menu builder (0xD0151A).
    pub builder_close_red: (u8, u8, u8, u8),
    /// Pencarian corner anchor (x0,y0,x1,y1).
    pub corner_search: (i32, i32, i32, i32),
    /// Crop nama upgrade (x,y,w,h) — y akan ditambah m.y + NAME_CROP_OFFSET_Y.
    pub name_crop: (i32, i32, u32, u32),
    /// OCR biaya & ikon resource per baris (relative to m.y).
    pub resource_cost: ResourceCostOcrConfig,
    /// Badge Gear (relative to m.y) — (x, y_offset, w, h).
    pub gear_badge: (i32, i32, u32, u32),
    /// Badge New (relative to m.y) — (x, y_offset, w, h).
    pub new_badge: (i32, i32, u32, u32),
    /// Titik klik baris upgrade (relative to m.y) — (x, y_offset).
    pub row_click: (i32, i32),
    /// Tombol Upgrade di popup konfirmasi (x,y,w,h).
    pub upgrade_btn: (i32, i32, u32, u32),
    /// Tombol Konfirmasi (x,y,w,h).
    pub confirm_btn: (i32, i32, u32, u32),
    /// Tombol Batal (x,y,w,h).
    pub cancel_btn: (i32, i32, u32, u32),
    /// Dialog peringatan TH (x,y,w,h).
    pub th_warning: (i32, i32, u32, u32),
    /// Deteksi gem terbuka (x,y) single pixel.
    pub gem_open: (i32, i32),
    /// Tombol Builder utama di main screen (x,y).
    pub builder_btn: (i32, i32),
    /// Badge Goblin Builder hijau (x,y) single pixel.
    pub goblin_badge: (i32, i32),
    /// Topi Goblin Builder ke-2 oranye (x,y) single pixel.
    pub goblin_hat_2nd: (i32, i32),
    /// Progress bar builder teratas untuk apprentice (x,y,w,h).
    pub apprentice_progress: (i32, i32, u32, u32),
    /// Posisi klik badge apprentice di builder menu (x,y).
    pub apprentice_badge_pos: (i32, i32),
    /// Posisi klik "Keep Assign" (x,y).
    pub keep_assign_pos: (i32, i32),
    /// Tombol Magic Items (x,y).
    pub magic_items_btn: (i32, i32),
    /// Tombol Builder Potion (x,y).
    pub builder_potion_btn: (i32, i32),
    /// Region Hero Hall upgrade window (x,y,w,h).
    pub hero_hall_upgrade_region: (i32, i32, u32, u32),
    /// Warna Goblin hijau (0xCBE953).
    pub goblin_green: (u8, u8, u8, u8),
    /// Warna topi Goblin oranye (0xD79146).
    pub goblin_hat_orange: (u8, u8, u8, u8),
    /// Warna hijau apprentice progress (0x6FB131).
    pub apprentice_green: (u8, u8, u8, u8),
    /// Toleransi warna pixel check.
    pub tolerance: u8,
    /// Region ikon Builder Apprentice di menu builder (x, y, w, h).
    pub apprentice_icon_region: (i32, i32, u32, u32),
    /// Region teks/indikator "Available" Apprentice (x, y, w, h).
    pub apprentice_available_region: (i32, i32, u32, u32),
    /// Pixel cek window Builder Apprentice / Helper Hut terbuka (x, y).
    pub apprentice_window_pixel: (i32, i32),
    /// Warna window Builder Apprentice (0x635550).
    pub apprentice_window_color: (u8, u8, u8, u8),
    /// Region tombol Assign Apprentice di dalam Helper Hut (x, y, w, h).
    pub apprentice_assign_region: (i32, i32, u32, u32),
    /// Pixel cek tombol Confirm hijau muncul (x, y).
    pub apprentice_confirm_pixel: (i32, i32),
    /// Warna tombol Confirm Apprentice hijau (0x8BD43A).
    pub apprentice_confirm_green: (u8, u8, u8, u8),
    /// Rect tombol Confirm Apprentice untuk klik acak (x, y, w, h).
    pub apprentice_confirm_btn: (i32, i32, u32, u32),
    /// Koordinat swipe scroll daftar builder: (x, y_start, y_end).
    pub list_swipe: (i32, i32, i32),
}

impl Default for AutoUpgradeRoiConfig {
    fn default() -> Self {
        Self {
            builder_btn_pixel: (1046, 646),
            builder_btn_orange: (0xF9, 0xCD, 0x0D, 255),
            builder_btn: (1055, 685),
            builder_close_pixel: (1054, 42),
            builder_close_red: (0xCF, 0x1B, 0x24, 255),
            corner_search: (1030, 40, 1080, 720), //area cari corner badge
            name_crop: (730, 8, 190, 26), //area membaca nama 
            resource_cost: ResourceCostOcrConfig::default(), //baca cost dan typecost
            gear_badge: (725, 35, 50, 22),
            new_badge: (725, 35, 50, 22),
            row_click: (850, 28),
            // Tombol Upgrade hijau di dalam popup upgrade (pusat di 786, 635; ukuran 120x50 -> 726, 610)
            upgrade_btn: (695, 605, 185, 70),
            // Dipakai hanya jika muncul dialog konfirmasi tambahan (misal "Before you upgrade" Town Hall)
            confirm_btn: (540, 620, 120, 50),
            cancel_btn: (1035, 10, 40, 40), //red x (close builder menu)
            th_warning: (340, 180, 400, 140),
            gem_open: (540, 300),
            goblin_badge: (995, 620),
            goblin_hat_2nd: (950, 700),
            apprentice_badge_pos: (880, 200),
            magic_items_btn: (800, 650),
            builder_potion_btn: (750, 550),
            hero_hall_upgrade_region: (340, 180, 400, 200),
            goblin_green: (0xCB, 0xE9, 0x53, 255),
            goblin_hat_orange: (0xD7, 0x91, 0x46, 255),
            tolerance: 20,
            // Ref MyBot 860x732: (507, 71), warna 0x6FB131, tol 20
            apprentice_progress: (669, 75, 40, 20),
            apprentice_green: (0x83, 0xCC, 0x38, 255),
            // Ref MyBot 860x732: (450, 200, 495, 245) -> w=45, h=45
            apprentice_icon_region: (600, 230, 60, 60),
            // Ref MyBot 860x732: (425, 220, 450, 230) -> w=25, h=10
            apprentice_available_region: (550, 240, 100, 100),
            // Ref MyBot 860x732: (830, 130), warna 0x635550
            apprentice_window_pixel: (1014, 102),
            apprentice_window_color: (0xE8, 0x21, 0x25, 255),
            // Ref MyBot 860x732: (720, 270, 810, 310) -> w=90, h=40
            apprentice_assign_region: (905, 280, 115, 60),
            // Ref MyBot 860x732: (430, 525), warna 0x8BD43A
            apprentice_confirm_pixel: (545, 595),
            apprentice_confirm_green: (0x8B, 0xD4, 0x3B, 255),
            // Ref MyBot 860x732: (250, 421)
            keep_assign_pos: (325, 480),
            // Ref MyBot 860x732: klik (430, 520)
            apprentice_confirm_btn: (410, 530, 270, 95),
            // Di dalam panel builder (x=850, geser dari y=580 ke y=250)
            list_swipe: (850, 580, 250),
        }
    }
}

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
    pub apprentice_available: Option<Template>,
    pub apprentice_assign: Option<Template>,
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
        assets.upgrade_button = load_one("dialogs/upgrade_button.png");
        assets.confirm_button = load_one("dialogs/confirm_button.png");
        assets.cancel_button = load_one("dialogs/cancel_button.png");
        assets.th_warning = load_one("dialogs/th_warning.png");
        assets.hero_hall = load_one("dialogs/hero_hall.png");
        assets.magic_items = load_one("dialogs/magic_items.png");
        assets.apprentice_badge = load_one("dialogs/apprentice_badge.png");
        assets.keep_assign = load_one("dialogs/keep_assign.png");
        assets.builder_potion = load_one("dialogs/builder_potion.png");
        assets.apprentice_available = load_one("dialogs/apprentice_available.png");
        assets.apprentice_assign = load_one("dialogs/apprentice_assign.png");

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