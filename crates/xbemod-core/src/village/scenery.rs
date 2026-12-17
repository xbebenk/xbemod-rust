//! Scenery reference table, 1080x760 calibration, and village diamond geometry.

/// Skala default resolusi 1080x760 terhadap referensi lama 860x732 (diukur dari DS: 675.36 / 592.24).
pub const DEFAULT_RES_SCALE: f32 = 675.36 / 592.24;

pub(crate) const NORMAL_SCENERIES: &[&str] = &["DS", "DM", "CS", "JS", "MS"];
pub(crate) const HOME_SCENERIES: &[&str] = &["DS", "DM", "CS", "JS", "MS", "BL", "BH"];
pub(crate) const BUILDER_SCENERIES: &[&str] = &["BL", "BH"];

#[derive(Debug, Clone, Copy)]
pub struct SceneryRef {
    pub code: &'static str,
    pub name: &'static str,
    pub stone2tree_dist: f32,
    pub diamond_left: i32,
    pub diamond_right: i32,
    pub diamond_top: i32,
    pub diamond_bottom: i32,
    pub calibrated_1080: bool,
}

pub const VILLAGE_REF_SIZE: &[SceneryRef] = &[
    SceneryRef { code: "DS", name: "Classic", stone2tree_dist: 692.03, diamond_left: 120, diamond_right: 942, diamond_top: 61, diamond_bottom: 678, calibrated_1080: true },
    SceneryRef { code: "DM", name: "Classic Meteor", stone2tree_dist: 732.01, diamond_left: 119, diamond_right: 961, diamond_top: 41, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CS", name: "Classic Skeleton", stone2tree_dist: 729.81, diamond_left: 109, diamond_right: 942, diamond_top: 49, diamond_bottom: 677, calibrated_1080: true },
    SceneryRef { code: "JS", name: "Jungle", stone2tree_dist: 655.46, diamond_left: 131, diamond_right: 955, diamond_top: 47, diamond_bottom: 666, calibrated_1080: true },
    SceneryRef { code: "MS", name: "Magic", stone2tree_dist: 643.62, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "BL", name: "BuilderBase Lower", stone2tree_dist: 758.89, diamond_left: 154, diamond_right: 917, diamond_top: 69, diamond_bottom: 638, calibrated_1080: true },
    SceneryRef { code: "BH", name: "BuilderBase Higher", stone2tree_dist: 689.77, diamond_left: 190, diamond_right: 947, diamond_top: 74, diamond_bottom: 635, calibrated_1080: true },
    SceneryRef { code: "CC", name: "Clashy Construction", stone2tree_dist: 654.84, diamond_left: 131, diamond_right: 956, diamond_top: 46, diamond_bottom: 667, calibrated_1080: true },
    SceneryRef { code: "PC", name: "Pirate", stone2tree_dist: 626.54, diamond_left: 129, diamond_right: 955, diamond_top: 47, diamond_bottom: 668, calibrated_1080: true },
    SceneryRef { code: "TW", name: "Toy Workshop", stone2tree_dist: 679.17, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "EW", name: "Winter", stone2tree_dist: 698.09, diamond_left: 132, diamond_right: 953, diamond_top: 46, diamond_bottom: 670, calibrated_1080: true },
    SceneryRef { code: "DD", name: "Dark Days", stone2tree_dist: 732.97, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "HM", name: "Hog Mountain", stone2tree_dist: 703.95, diamond_left: 132, diamond_right: 953, diamond_top: 46, diamond_bottom: 670, calibrated_1080: true },
    SceneryRef { code: "EP", name: "Epic Jungle", stone2tree_dist: 678.85, diamond_left: 129, diamond_right: 957, diamond_top: 46, diamond_bottom: 667, calibrated_1080: true },
    SceneryRef { code: "9C", name: "9th Clashivery", stone2tree_dist: 683.12, diamond_left: 129, diamond_right: 957, diamond_top: 46, diamond_bottom: 667, calibrated_1080: true },
    SceneryRef { code: "PG", name: "Pumpkin Graveyard", stone2tree_dist: 687.55, diamond_left: 129, diamond_right: 957, diamond_top: 46, diamond_bottom: 667, calibrated_1080: true },
    SceneryRef { code: "SD", name: "Snow Day", stone2tree_dist: 689.22, diamond_left: 126, diamond_right: 960, diamond_top: 43, diamond_bottom: 671, calibrated_1080: true },
    SceneryRef { code: "TM", name: "Tiger Mountain", stone2tree_dist: 696.47, diamond_left: 126, diamond_right: 960, diamond_top: 43, diamond_bottom: 671, calibrated_1080: true },
    SceneryRef { code: "PR", name: "Primal", stone2tree_dist: 683.60, diamond_left: 123, diamond_right: 958, diamond_top: 56, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "SH", name: "Shadow", stone2tree_dist: 705.22, diamond_left: 123, diamond_right: 958, diamond_top: 56, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "RY", name: "Royal", stone2tree_dist: 689.96, diamond_left: 123, diamond_right: 958, diamond_top: 56, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "SM", name: "Summer", stone2tree_dist: 683.12, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CA", name: "Clash A-Rama", stone2tree_dist: 709.70, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "MA", name: "Mash A-Rama", stone2tree_dist: 671.74, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "PS", name: "Pixel", stone2tree_dist: 699.21, diamond_left: 126, diamond_right: 960, diamond_top: 43, diamond_bottom: 671, calibrated_1080: true },
    SceneryRef { code: "DE", name: "Dragon Escape", stone2tree_dist: 763.63, diamond_left: 119, diamond_right: 961, diamond_top: 41, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "10", name: "10th Clasivery", stone2tree_dist: 663.67, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CF", name: "Clash Fest", stone2tree_dist: 645.82, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "SP", name: "Spooky", stone2tree_dist: 663.80, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "W1", name: "Scenery1", stone2tree_dist: 631.32, diamond_left: 119, diamond_right: 960, diamond_top: 56, diamond_bottom: 678, calibrated_1080: true },
    SceneryRef { code: "W2", name: "Scenery2", stone2tree_dist: 648.19, diamond_left: 152, diamond_right: 924, diamond_top: 71, diamond_bottom: 647, calibrated_1080: true },
    SceneryRef { code: "W3", name: "Scenery3", stone2tree_dist: 657.60, diamond_left: 142, diamond_right: 940, diamond_top: 71, diamond_bottom: 665, calibrated_1080: true },
    SceneryRef { code: "W4", name: "Scenery4", stone2tree_dist: 684.47, diamond_left: 155, diamond_right: 927, diamond_top: 71, diamond_bottom: 656, calibrated_1080: true },
    SceneryRef { code: "JL", name: "Jolly", stone2tree_dist: 666.04, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "MT", name: "Magic Theatre", stone2tree_dist: 676.57, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "PT", name: "Painter", stone2tree_dist: 725.82, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "DA", name: "Dark Ages", stone2tree_dist: 677.84, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "BC", name: "Book of Clash", stone2tree_dist: 639.74, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "EM", name: "Epic Magic", stone2tree_dist: 662.90, diamond_left: 119, diamond_right: 961, diamond_top: 40, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "FS", name: "Future", stone2tree_dist: 629.61, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "DP", name: "Dragon Palace", stone2tree_dist: 691.55, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "GH", name: "Ghost", stone2tree_dist: 642.40, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "GB", name: "GingerBread", stone2tree_dist: 666.20, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "DO", name: "Deep Dark Ocean", stone2tree_dist: 661.47, diamond_left: 128, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "HP", name: "Heavenly Place", stone2tree_dist: 642.44, diamond_left: 119, diamond_right: 961, diamond_top: 41, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "SC", name: "Space", stone2tree_dist: 694.00, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "TD", name: "Tang Dynasty", stone2tree_dist: 728.54, diamond_left: 128, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CH", name: "Chess", stone2tree_dist: 735.61, diamond_left: 119, diamond_right: 961, diamond_top: 42, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "GC", name: "Goblin Cave", stone2tree_dist: 681.06, diamond_left: 119, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "WW", name: "Wild West", stone2tree_dist: 689.00, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "WL", name: "Waste Land", stone2tree_dist: 657.06, diamond_left: 119, diamond_right: 961, diamond_top: 41, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "FH", name: "Year Of Fire Horse", stone2tree_dist: 692.87, diamond_left: 128, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CO", name: "Cosmic", stone2tree_dist: 734.15, diamond_left: 119, diamond_right: 961, diamond_top: 41, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "AF", name: "Anime Fury", stone2tree_dist: 776.76, diamond_left: 128, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CV", name: "13th-Clash-A-Versary", stone2tree_dist: 654.86, diamond_left: 128, diamond_right: 961, diamond_top: 44, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "HS", name: "High Seas", stone2tree_dist: 672.32, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "CR", name: "Cross Over", stone2tree_dist: 712.83, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "EG", name: "Egypt", stone2tree_dist: 685.53, diamond_left: 119, diamond_right: 961, diamond_top: 43, diamond_bottom: 669, calibrated_1080: true },
    SceneryRef { code: "FB", name: "Football", stone2tree_dist: 653.62, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CGS", name: "Clash Games Stadium", stone2tree_dist: 653.62, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "DOO", name: "Doomed", stone2tree_dist: 762.05, diamond_left: 134, diamond_right: 967, diamond_top: 45, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "JU", name: "Justice", stone2tree_dist: 645.80, diamond_left: 134, diamond_right: 967, diamond_top: 45, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "FI", name: "Fire and Ice", stone2tree_dist: 692.72, diamond_left: 134, diamond_right: 967, diamond_top: 45, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "ML", name: "Military", stone2tree_dist: 673.19, diamond_left: 125, diamond_right: 969, diamond_top: 46, diamond_bottom: 677, calibrated_1080: true },
    SceneryRef { code: "CM", name: "Clashamania", stone2tree_dist: 768.78, diamond_left: 134, diamond_right: 967, diamond_top: 50, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CY", name: "Cyber", stone2tree_dist: 678.12, diamond_left: 134, diamond_right: 967, diamond_top: 50, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "FA", name: "Frost Age", stone2tree_dist: 760.61, diamond_left: 134, diamond_right: 967, diamond_top: 50, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "DN", name: "Desert Night", stone2tree_dist: 696.46, diamond_left: 134, diamond_right: 967, diamond_top: 50, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SOC", name: "Sound of Clash", stone2tree_dist: 774.89, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SK", name: "Skeleton Kingdom", stone2tree_dist: 693.20, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "GA", name: "Glory Arena", stone2tree_dist: 660.11, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "BO", name: "Barbarian Odyssey", stone2tree_dist: 635.75, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "AQ", name: "Awesome Quest", stone2tree_dist: 600.00, diamond_left: 105, diamond_right: 842, diamond_top: 38, diamond_bottom: 587, calibrated_1080: false },
    SceneryRef { code: "MIB", name: "Money in the Bank", stone2tree_dist: 633.91, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CP", name: "Cosmic Portal", stone2tree_dist: 667.65, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "TF", name: "Titan Foundry", stone2tree_dist: 754.21, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "WH", name: "Winter Hunt", stone2tree_dist: 681.45, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "DDK", name: "Deep Dark", stone2tree_dist: 660.75, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "GT", name: "Great Tang", stone2tree_dist: 812.63, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SSP", name: "Space Ship", stone2tree_dist: 653.40, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CC1", name: "Cybercity", stone2tree_dist: 666.01, diamond_left: 134, diamond_right: 967, diamond_top: 47, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CC2", name: "Cybercity 2", stone2tree_dist: 670.79, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CC3", name: "Cybercity 3", stone2tree_dist: 668.08, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "HMK", name: "Heavenly Monkey", stone2tree_dist: 737.60, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "FCS", name: "Forbidden City Spring Blossom", stone2tree_dist: 646.62, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "FCN", name: "Forbidden City Night Show", stone2tree_dist: 647.62, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SF", name: "Starsea Fortress", stone2tree_dist: 704.59, diamond_left: 134, diamond_right: 967, diamond_top: 52, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "RC", name: "Red Cliffs", stone2tree_dist: 680.66, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "IB", name: "Inkbrush", stone2tree_dist: 699.37, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SOS", name: "Shadow of Spring", stone2tree_dist: 719.27, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "SPD", name: "Spring Dawn", stone2tree_dist: 696.47, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "IR1", name: "Immortal Realm", stone2tree_dist: 742.00, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "IR2", name: "Immortal Realm 2", stone2tree_dist: 751.38, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "CD", name: "Clash of Dragons", stone2tree_dist: 725.70, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "YS", name: "Year of the Snake", stone2tree_dist: 725.60, diamond_left: 134, diamond_right: 967, diamond_top: 51, diamond_bottom: 676, calibrated_1080: true },
];

pub fn get_scenery_ref(code: &str) -> Option<&'static SceneryRef> {
    VILLAGE_REF_SIZE.iter().find(|r| r.code.eq_ignore_ascii_case(code))
}

/// Ambil nilai referensi yang sudah disesuaikan untuk resolusi 1080x760.
pub fn resolve_ref_1080(r: &SceneryRef) -> (f32, (i32, i32, i32, i32)) {
    let scale = if r.calibrated_1080 { 1.0 } else { DEFAULT_RES_SCALE };
    let dist = r.stone2tree_dist * scale;
    let diamond = (
        (r.diamond_left as f32 * scale).round() as i32,
        (r.diamond_right as f32 * scale).round() as i32,
        (r.diamond_top as f32 * scale).round() as i32,
        (r.diamond_bottom as f32 * scale).round() as i32,
    );
    (dist, diamond)
}

/// Sesuaikan koordinat hint referensi stone (dari nama file) ke skala 1080x760.
pub fn resolve_stone_ref_1080(r: &SceneryRef, ref_pos: (i32, i32)) -> (i32, i32) {
    let scale = if r.calibrated_1080 { 1.0 } else { DEFAULT_RES_SCALE };
    (
        (ref_pos.0 as f32 * scale).round() as i32,
        (ref_pos.1 as f32 * scale).round() as i32,
    )
}

/// Format label scenery lengkap: `CODE (Name) [cal_1080=true/false]`.
pub fn format_scenery_tag(code: &str) -> String {
    match get_scenery_ref(code) {
        Some(r) => format!("{} ({}) [cal_1080={}]", r.code, r.name, r.calibrated_1080),
        None => format!("{} (Unknown) [cal_1080=n/a]", code),
    }
}

/// Hitung diamond secara dinamis mengikuti posisi stone realtime, reference stone, dan zoom.
pub fn compute_dynamic_diamond(
    r: &SceneryRef,
    stone_pos: (i32, i32),
    ref_stone_pos: Option<(i32, i32)>,
    zoom: f32,
) -> (i32, i32, i32, i32) {
    let (_, (ref_left, ref_right, ref_top, ref_bottom)) = resolve_ref_1080(r);
    match ref_stone_pos {
        Some((ref_sx, ref_sy)) => {
            let scale = if r.calibrated_1080 { 1.0 } else { DEFAULT_RES_SCALE };
            let sx = ref_sx as f32 * scale;
            let sy = ref_sy as f32 * scale;
            let l = (stone_pos.0 as f32 + (ref_left as f32 - sx) * zoom).round() as i32;
            let ri = (stone_pos.0 as f32 + (ref_right as f32 - sx) * zoom).round() as i32;
            let t = (stone_pos.1 as f32 + (ref_top as f32 - sy) * zoom).round() as i32;
            let b = (stone_pos.1 as f32 + (ref_bottom as f32 - sy) * zoom).round() as i32;
            (l, ri, t, b)
        }
        None => (ref_left, ref_right, ref_top, ref_bottom),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanScope {
    /// Hanya 5 scenery gratis bawaan Normal Village (DS, DM, CS, JS, MS).
    NormalVillage,
    /// Hanya scenery gratis bawaan CoC (Classic, Jungle, Magic, Builder Base) untuk desa sendiri.
    HomeVillage,
    /// Khusus Builder Base (BL & BH).
    BuilderBase,
    /// Seluruh 58 scenery (dipakai saat attack mencari base lawan).
    AllSceneries,
}

/// Perluas diamond keluar sejauh `tiles` (grid CoC = 44x44 tile) untuk area deploy attack.
pub fn expand_diamond_tiles(diamond: (i32, i32, i32, i32), tiles: f32) -> (i32, i32, i32, i32) {
    let (l, r, t, b) = diamond;
    let pad_x = (((r - l) as f32 / 44.0) * tiles).round() as i32;
    let pad_y = (((b - t) as f32 / 44.0) * tiles).round() as i32;
    (l - pad_x, r + pad_x, t - pad_y, b + pad_y)
}

/// Pusat belah ketupat `(left, right, top, bottom)` -> titik tengah.
pub(crate) fn diamond_center(d: (i32, i32, i32, i32)) -> (i32, i32) {
    ((d.0 + d.1) / 2, (d.2 + d.3) / 2)
}

/// Uji apakah titik `(x, y)` berada di dalam diamond (rotated) yang diberikan sebagai
/// bounding box `(left, right, top, bottom)`. Menolak sudut-sudut bbox.
pub fn is_inside_diamond(x: i32, y: i32, diamond: (i32, i32, i32, i32)) -> bool {
    let (l, r, t, b) = diamond;
    let cx = (l + r) as f32 / 2.0;
    let cy = (t + b) as f32 / 2.0;
    let hw = (r - l) as f32 / 2.0;
    let hh = (b - t) as f32 / 2.0;
    if hw <= 0.0 || hh <= 0.0 {
        return false;
    }
    ((x as f32 - cx).abs() / hw) + ((y as f32 - cy).abs() / hh) <= 1.0
}

#[cfg(test)]
mod tests {
    use super::is_inside_diamond;

    #[test]
    fn diamond_center_inside() {
        assert!(is_inside_diamond(50, 50, (0, 100, 0, 100)));
    }

    #[test]
    fn diamond_far_outside() {
        assert!(!is_inside_diamond(1000, 1000, (0, 100, 0, 100)));
    }

    #[test]
    fn diamond_bbox_corner_rejected() {
        assert!(!is_inside_diamond(0, 0, (0, 100, 0, 100)));
    }
}