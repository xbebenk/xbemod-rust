//! ROI (Region of Interest) configuration untuk Auto-Upgrade.

use serde::{Deserialize, Serialize};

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
            gold_cost: (885, 30, 160, 22),
            elixir_icon: (1042, 29, 26, 24),
            elixir_cost: (885, 30, 160, 22),
            dark_icon: (1042, 29, 26, 24),
            dark_cost: (885, 30, 160, 22),
        }
    }
}

/// ROI terpusat (1080x760) untuk auto-upgrade.
/// Centralized 1080x760 ROIs and pixel anchors for Auto-Upgrade (Buildings, Lab, Blacksmith, Pet House, Builder Potion, Apprentice).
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
    /// Area aman di luar drawer/overlay untuk menutup animasi dimmed (x,y,w,h).
    #[serde(default = "default_modal_click_away_rect")]
    pub modal_click_away_rect: (i32, i32, u32, u32),
    /// Tombol Batal (x,y,w,h).
    pub cancel_btn: (i32, i32, u32, u32),
    /// Dialog peringatan TH (x,y,w,h).
    pub th_warning: (i32, i32, u32, u32),
    /// Deteksi gem terbuka (x,y) single pixel.
    pub gem_open: (i32, i32),
    /// Tombol Builder utama di main screen (x,y).
    pub builder_btn_rect: (i32, i32, u32, u32),
    /// Badge Goblin Builder hijau (x,y) single pixel (fallback bila template kosong).
    pub goblin_badge: (i32, i32),
    /// Topi Goblin Builder ke-2 oranye (x,y) single pixel.
    pub goblin_hat_2nd: (i32, i32),
    /// ROI template `goblin_builder*.png` untuk Builder di MainScreen.
    pub goblin_builder_main_roi: (i32, i32, u32, u32),
    /// ROI template `goblin_builder*.png` untuk Builder di BuilderMenu.
    pub goblin_builder_menu_roi: (i32, i32, u32, u32),
    /// ROI template `goblin_builder*.png` untuk Laboratory di MainScreen.
    pub goblin_lab_main_roi: (i32, i32, u32, u32),
    /// ROI template `goblin_builder*.png` untuk Laboratory di BuilderMenu.
    pub goblin_lab_menu_roi: (i32, i32, u32, u32),
    /// Progress bar builder teratas untuk apprentice (x,y,w,h).
    pub apprentice_progress: (i32, i32, u32, u32),
    /// Posisi klik badge apprentice di builder menu (x,y).
    pub apprentice_badge_pos: (i32, i32),
    /// Posisi klik "Keep Assign" (x,y).
    pub keep_assign_pos: (i32, i32),
    /// Region tombol Magic Items (backpack di sebelah BuilderMenu) (x,y,w,h).
    pub magic_items_btn_region: (i32, i32, u32, u32),
    /// Region daftar potion di window Magic Items untuk scan builder_potion_img.png (x,y,w,h).
    pub magic_items_potion_region: (i32, i32, u32, u32),
    /// Region tombol Use pada detail window Builder Potion (x,y,w,h).
    pub magic_items_use_region: (i32, i32, u32, u32),
    /// Region tombol konfirmasi Use Builder Potion setelah klik Use (x,y,w,h).
    pub magic_items_use_confirm_region: (i32, i32, u32, u32),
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
    /// Region teks waktu pada progress bar upgrade baris ke-1 (x, y, w, h).
    pub least_upgrade_time: (i32, i32, u32, u32),
    /// Koordinat tap 4 tab bawah Builder Menu: Buildings, Lab, Blacksmith, Pet House.
    pub tab_buildings: (i32, i32, u32, u32),
    pub tab_lab: (i32, i32, u32, u32),
    pub tab_blacksmith: (i32, i32, u32, u32),
    pub tab_pet_house: (i32, i32, u32, u32),
    /// Region judul header tab Builder Menu di atas kanan (x, y, w, h).
    pub drawer_header_title: (i32, i32, u32, u32),
    /// Area daftar kartu/section di dalam Builder Menu (x0, y0, x1, y1).
    pub drawer_list_bounds: (i32, i32, i32, i32),
    /// Strip cek progress bar hijau baris paling atas (anti-Goblin untuk Lab & Pet House).
    pub top_progress_bar_region: (i32, i32, u32, u32),
    /// HUD resource yang bergeser ke kiri saat Builder Menu terbuka (x, y, w, h).
    pub drawer_gold_hud: (i32, i32, u32, u32),
    pub drawer_elixir_hud: (i32, i32, u32, u32),
    pub drawer_dark_hud: (i32, i32, u32, u32),
    pub drawer_has_dark_pixel: (i32, i32),
    /// HUD Ore yang bergeser ke kiri saat tab Blacksmith terbuka (x, y, w, h).
    pub drawer_shiny_hud: (i32, i32, u32, u32),
    pub drawer_glowy_hud: (i32, i32, u32, u32),
    pub drawer_starry_hud: (i32, i32, u32, u32),
    /// Crop X nama kartu 2 ikon (Blacksmith & Pet House): (x, w).
    pub name_crop_two_icon: (i32, u32),
    /// ROI bar aksi bawah map untuk scan `up_with_gold`, `up_with_elix`, `upgrade_more`, `add_wall`.
    #[serde(default = "default_wall_action_bar_roi")]
    pub wall_action_bar_roi: (i32, i32, u32, u32),
    /// ROI tombol konfirmasi `confirm_gold` / `confirm_elix` di Upgrade Window.
    #[serde(default = "default_wall_confirm_roi")]
    pub wall_confirm_roi: (i32, i32, u32, u32),
    /// ROI tombol OK `upgrade_wall_okay` pada dialog konfirmasi multi-wall.
    #[serde(default = "default_wall_okay_roi")]
    pub wall_okay_roi: (i32, i32, u32, u32),
}

fn default_modal_click_away_rect() -> (i32, i32, u32, u32) {
    (320, 20, 350, 10)
}

fn default_wall_action_bar_roi() -> (i32, i32, u32, u32) {
    (120, 520, 380, 180)
}

fn default_wall_confirm_roi() -> (i32, i32, u32, u32) {
    (700, 600, 180, 75)
}

fn default_wall_okay_roi() -> (i32, i32, u32, u32) {
    (570, 435, 190, 70)
}

impl Default for AutoUpgradeRoiConfig {
    fn default() -> Self {
        Self {
            builder_btn_pixel: (1046, 646),
            builder_btn_orange: (0xF9, 0xCD, 0x0D, 255),
            builder_btn_rect: (960, 640, 100, 100),
            builder_close_pixel: (1054, 42),
            builder_close_red: (0xCF, 0x1B, 0x24, 255),
            corner_search: (1030, 40, 1080, 645),
            name_crop: (730, 8, 210, 26),
            resource_cost: ResourceCostOcrConfig::default(),
            gear_badge: (725, 35, 50, 22),
            new_badge: (725, 35, 100, 30),
            row_click: (850, 28),
            upgrade_btn: (660, 585, 250, 100),
            confirm_btn: (540, 620, 120, 50),
            modal_click_away_rect: default_modal_click_away_rect(),
            cancel_btn: (1035, 10, 40, 40),
            th_warning: (340, 180, 400, 140),
            gem_open: (540, 300),
            goblin_badge: (995, 620),
            goblin_hat_2nd: (950, 700),
            goblin_builder_main_roi: (955, 575, 48, 35),
            goblin_builder_menu_roi: (680, 670, 64, 50),
            goblin_lab_main_roi: (1010, 575, 48, 35),
            goblin_lab_menu_roi: (780, 670, 64, 50),
            apprentice_badge_pos: (880, 200),
            magic_items_btn_region: (575, 690, 55, 55),
            magic_items_potion_region: (100, 265, 880, 85),
            magic_items_use_region: (635, 540, 200, 80),
            magic_items_use_confirm_region: (440, 425, 190, 80),
            hero_hall_upgrade_region: (340, 180, 400, 200),
            goblin_green: (0xCB, 0xE9, 0x53, 255),
            goblin_hat_orange: (0xD7, 0x91, 0x46, 255),
            tolerance: 20,
            apprentice_progress: (669, 75, 40, 20),
            apprentice_green: (0x83, 0xCC, 0x38, 255),
            apprentice_icon_region: (600, 230, 60, 60),
            apprentice_available_region: (550, 240, 100, 100),
            apprentice_window_pixel: (1014, 102),
            apprentice_window_color: (0xE8, 0x21, 0x25, 255),
            apprentice_assign_region: (905, 280, 115, 60),
            apprentice_confirm_pixel: (545, 595),
            apprentice_confirm_green: (0x8B, 0xD4, 0x3B, 255),
            keep_assign_pos: (325, 480),
            apprentice_confirm_btn: (410, 530, 270, 95),
            list_swipe: (850, 580, 100),
            least_upgrade_time: (990, 70, 30, 25),
            tab_buildings: (670, 680, 80, 70),
            tab_lab: (780, 680, 80, 70),
            tab_blacksmith: (890, 680, 80, 70),
            tab_pet_house: (990, 680, 80, 70),
            drawer_header_title: (750, 0, 260, 50),
            drawer_list_bounds: (668, 66, 1072, 664),
            top_progress_bar_region: (668, 74, 24, 8),
            drawer_gold_hud: (442, 24, 180, 19),
            drawer_elixir_hud: (442, 67, 180, 19),
            drawer_dark_hud: (510, 110, 112, 19),
            drawer_has_dark_pixel: (632, 121),
            drawer_shiny_hud: (442, 24, 180, 19),
            drawer_glowy_hud: (442, 67, 180, 19),
            drawer_starry_hud: (442, 110, 180, 19),
            name_crop_two_icon: (773, 190),
            wall_action_bar_roi: default_wall_action_bar_roi(),
            wall_confirm_roi: default_wall_confirm_roi(),
            wall_okay_roi: default_wall_okay_roi(),
        }
    }
}