//! Scenery reference table, 1080x760 calibration, and village diamond geometry.

/// Skala default resolusi 1080x760 terhadap referensi lama 860x732 (diukur dari DS: 675.36 / 592.24).
pub const DEFAULT_RES_SCALE: f32 = 675.36 / 592.24;

pub(crate) const HOME_SCENERIES: &[&str] = &["DS", "DM", "CS", "JS", "MS", "BL", "BH"];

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
    SceneryRef { code: "DS", name: "Classic", stone2tree_dist: 675.36, diamond_left: 99, diamond_right: 903, diamond_top: 59, diamond_bottom: 672, calibrated_1080: true },
    SceneryRef { code: "DM", name: "Classic Meteor", stone2tree_dist: 711.10, diamond_left: 124, diamond_right: 953, diamond_top: 50, diamond_bottom: 668, calibrated_1080: true },
    SceneryRef { code: "CS", name: "Classic Skeleton", stone2tree_dist: 685.92, diamond_left: 136, diamond_right: 942, diamond_top: 59, diamond_bottom: 664, calibrated_1080: true },
    SceneryRef { code: "JS", name: "Jungle", stone2tree_dist: 663.29, diamond_left: 129, diamond_right: 968, diamond_top: 36, diamond_bottom: 676, calibrated_1080: true },
    SceneryRef { code: "MS", name: "Magic", stone2tree_dist: 553.95, diamond_left: 69, diamond_right: 781, diamond_top: 57, diamond_bottom: 590, calibrated_1080: false },
    SceneryRef { code: "BL", name: "BuilderBase Lower", stone2tree_dist: 578.83, diamond_left: 135, diamond_right: 742, diamond_top: 116, diamond_bottom: 567, calibrated_1080: false },
    SceneryRef { code: "BH", name: "BuilderBase Higher", stone2tree_dist: 561.42, diamond_left: 114, diamond_right: 720, diamond_top: 93, diamond_bottom: 543, calibrated_1080: false },
    SceneryRef { code: "CC", name: "Clashy Construction", stone2tree_dist: 642.40, diamond_left: 50, diamond_right: 811, diamond_top: 60, diamond_bottom: 636, calibrated_1080: false },
    SceneryRef { code: "PC", name: "Pirate", stone2tree_dist: 598.68, diamond_left: 50, diamond_right: 812, diamond_top: 63, diamond_bottom: 634, calibrated_1080: false },
    SceneryRef { code: "TW", name: "Toy Workshop", stone2tree_dist: 552.0, diamond_left: 80, diamond_right: 810, diamond_top: 101, diamond_bottom: 605, calibrated_1080: false },
    SceneryRef { code: "EW", name: "Winter", stone2tree_dist: 576.41, diamond_left: 68, diamond_right: 794, diamond_top: 61, diamond_bottom: 607, calibrated_1080: false },
    SceneryRef { code: "DD", name: "Dark Days", stone2tree_dist: 658.61, diamond_left: 66, diamond_right: 797, diamond_top: 49, diamond_bottom: 594, calibrated_1080: false },
    SceneryRef { code: "HM", name: "Hog Mountain", stone2tree_dist: 637.4, diamond_left: 52, diamond_right: 810, diamond_top: 62, diamond_bottom: 636, calibrated_1080: false },
    SceneryRef { code: "EP", name: "Epic Jungle", stone2tree_dist: 636.8, diamond_left: 45, diamond_right: 815, diamond_top: 60, diamond_bottom: 636, calibrated_1080: false },
    SceneryRef { code: "9C", name: "9th Clashivery", stone2tree_dist: 617.21, diamond_left: 76, diamond_right: 803, diamond_top: 64, diamond_bottom: 611, calibrated_1080: false },
    SceneryRef { code: "PG", name: "Pumpkin Graveyard", stone2tree_dist: 567.01, diamond_left: 94, diamond_right: 784, diamond_top: 58, diamond_bottom: 581, calibrated_1080: false },
    SceneryRef { code: "SD", name: "Snow Day", stone2tree_dist: 569.2, diamond_left: 84, diamond_right: 789, diamond_top: 58, diamond_bottom: 584, calibrated_1080: false },
    SceneryRef { code: "TM", name: "Tiger Mountain", stone2tree_dist: 616.0, diamond_left: 74, diamond_right: 805, diamond_top: 45, diamond_bottom: 594, calibrated_1080: false },
    SceneryRef { code: "PR", name: "Primal", stone2tree_dist: 580.41, diamond_left: 74, diamond_right: 803, diamond_top: 64, diamond_bottom: 613, calibrated_1080: false },
    SceneryRef { code: "SH", name: "Shadow", stone2tree_dist: 598.40, diamond_left: 81, diamond_right: 790, diamond_top: 61, diamond_bottom: 592, calibrated_1080: false },
    SceneryRef { code: "RY", name: "Royal", stone2tree_dist: 610.20, diamond_left: 57, diamond_right: 799, diamond_top: 48, diamond_bottom: 603, calibrated_1080: false },
    SceneryRef { code: "SM", name: "Summer", stone2tree_dist: 576.93, diamond_left: 82, diamond_right: 788, diamond_top: 52, diamond_bottom: 580, calibrated_1080: false },
    SceneryRef { code: "CA", name: "Clash A-Rama", stone2tree_dist: 619.0, diamond_left: 59, diamond_right: 785, diamond_top: 57, diamond_bottom: 598, calibrated_1080: false },
    SceneryRef { code: "MA", name: "Mash A-Rama", stone2tree_dist: 690.98, diamond_left: 130, diamond_right: 961, diamond_top: 59, diamond_bottom: 681, calibrated_1080: true },
    SceneryRef { code: "PS", name: "Pixel", stone2tree_dist: 617.0, diamond_left: 56, diamond_right: 796, diamond_top: 61, diamond_bottom: 618, calibrated_1080: false },
    SceneryRef { code: "DE", name: "Dragon Escape", stone2tree_dist: 681.68, diamond_left: 40, diamond_right: 768, diamond_top: 81, diamond_bottom: 627, calibrated_1080: false },
    SceneryRef { code: "10", name: "10th Clasivery", stone2tree_dist: 561.0, diamond_left: 92, diamond_right: 791, diamond_top: 47, diamond_bottom: 570, calibrated_1080: false },
    SceneryRef { code: "CF", name: "Clash Fest", stone2tree_dist: 575.08, diamond_left: 68, diamond_right: 808, diamond_top: 48, diamond_bottom: 598, calibrated_1080: false },
    SceneryRef { code: "SP", name: "Spooky", stone2tree_dist: 574.60, diamond_left: 78, diamond_right: 781, diamond_top: 58, diamond_bottom: 582, calibrated_1080: false },
    SceneryRef { code: "W1", name: "Scenery1", stone2tree_dist: 553.3, diamond_left: 61, diamond_right: 813, diamond_top: 55, diamond_bottom: 619, calibrated_1080: false },
    SceneryRef { code: "W2", name: "Scenery2", stone2tree_dist: 619.29, diamond_left: 61, diamond_right: 796, diamond_top: 64, diamond_bottom: 607, calibrated_1080: false },
    SceneryRef { code: "W3", name: "Scenery3", stone2tree_dist: 585.42, diamond_left: 63, diamond_right: 765, diamond_top: 49, diamond_bottom: 578, calibrated_1080: false },
    SceneryRef { code: "W4", name: "Scenery4", stone2tree_dist: 606.35, diamond_left: 64, diamond_right: 767, diamond_top: 44, diamond_bottom: 573, calibrated_1080: false },
    SceneryRef { code: "JL", name: "Jolly", stone2tree_dist: 543.76, diamond_left: 86, diamond_right: 762, diamond_top: 93, diamond_bottom: 602, calibrated_1080: false },
    SceneryRef { code: "MT", name: "Magic Theatre", stone2tree_dist: 549.18, diamond_left: 78, diamond_right: 777, diamond_top: 103, diamond_bottom: 626, calibrated_1080: false },
    SceneryRef { code: "PT", name: "Painter", stone2tree_dist: 538.82, diamond_left: 69, diamond_right: 800, diamond_top: 56, diamond_bottom: 603, calibrated_1080: false },
    SceneryRef { code: "DA", name: "Dark Ages", stone2tree_dist: 581.83, diamond_left: 78, diamond_right: 775, diamond_top: 109, diamond_bottom: 627, calibrated_1080: false },
    SceneryRef { code: "BC", name: "Book of Clash", stone2tree_dist: 532.42, diamond_left: 77, diamond_right: 773, diamond_top: 105, diamond_bottom: 626, calibrated_1080: false },
    SceneryRef { code: "EM", name: "Epic Magic", stone2tree_dist: 624.48, diamond_left: 41, diamond_right: 818, diamond_top: 34, diamond_bottom: 615, calibrated_1080: false },
    SceneryRef { code: "FS", name: "Future", stone2tree_dist: 604.51, diamond_left: 65, diamond_right: 793, diamond_top: 57, diamond_bottom: 604, calibrated_1080: false },
    SceneryRef { code: "DP", name: "Dragon Palace", stone2tree_dist: 626.14, diamond_left: 49, diamond_right: 797, diamond_top: 58, diamond_bottom: 614, calibrated_1080: false },
    SceneryRef { code: "GH", name: "Ghost", stone2tree_dist: 584.01, diamond_left: 59, diamond_right: 797, diamond_top: 55, diamond_bottom: 603, calibrated_1080: false },
    SceneryRef { code: "GB", name: "GingerBread", stone2tree_dist: 630.72, diamond_left: 53, diamond_right: 800, diamond_top: 54, diamond_bottom: 611, calibrated_1080: false },
    SceneryRef { code: "DO", name: "Deep Dark Ocean", stone2tree_dist: 620.68, diamond_left: 84, diamond_right: 802, diamond_top: 57, diamond_bottom: 596, calibrated_1080: false },
    SceneryRef { code: "HP", name: "Heavenly Place", stone2tree_dist: 633.73, diamond_left: 59, diamond_right: 808, diamond_top: 63, diamond_bottom: 624, calibrated_1080: false },
    SceneryRef { code: "SC", name: "Space", stone2tree_dist: 571.85, diamond_left: 73, diamond_right: 778, diamond_top: 61, diamond_bottom: 588, calibrated_1080: false },
    SceneryRef { code: "TD", name: "Tang Dynasty", stone2tree_dist: 579.24, diamond_left: 69, diamond_right: 778, diamond_top: 57, diamond_bottom: 588, calibrated_1080: false },
    SceneryRef { code: "CH", name: "Chess", stone2tree_dist: 643.24, diamond_left: 63, diamond_right: 793, diamond_top: 49, diamond_bottom: 601, calibrated_1080: false },
    SceneryRef { code: "GC", name: "Goblin Cave", stone2tree_dist: 590.33, diamond_left: 57, diamond_right: 786, diamond_top: 41, diamond_bottom: 577, calibrated_1080: false },
    SceneryRef { code: "WW", name: "Wild West", stone2tree_dist: 607.48, diamond_left: 51, diamond_right: 799, diamond_top: 41, diamond_bottom: 603, calibrated_1080: false },
    SceneryRef { code: "WL", name: "Waste Land", stone2tree_dist: 581.80, diamond_left: 72, diamond_right: 791, diamond_top: 55, diamond_bottom: 595, calibrated_1080: false },
    SceneryRef { code: "FH", name: "Year Of Fire Horse", stone2tree_dist: 624.88, diamond_left: 61, diamond_right: 792, diamond_top: 49, diamond_bottom: 596, calibrated_1080: false },
    SceneryRef { code: "CO", name: "Cosmic", stone2tree_dist: 616.84, diamond_left: 61, diamond_right: 785, diamond_top: 65, diamond_bottom: 610, calibrated_1080: false },
    SceneryRef { code: "AF", name: "Anime Fury", stone2tree_dist: 634.20, diamond_left: 75, diamond_right: 805, diamond_top: 56, diamond_bottom: 602, calibrated_1080: false },
    SceneryRef { code: "CV", name: "13th-Clash-A-Versary", stone2tree_dist: 596.00, diamond_left: 59, diamond_right: 795, diamond_top: 43, diamond_bottom: 596, calibrated_1080: false },
    SceneryRef { code: "HS", name: "High Seas", stone2tree_dist: 607.15, diamond_left: 66, diamond_right: 796, diamond_top: 55, diamond_bottom: 595, calibrated_1080: false },
    SceneryRef { code: "CR", name: "Cross Over", stone2tree_dist: 626.88, diamond_left: 65, diamond_right: 790, diamond_top: 55, diamond_bottom: 595, calibrated_1080: false },
    SceneryRef { code: "EG", name: "Egypt", stone2tree_dist: 672.03, diamond_left: 130, diamond_right: 942, diamond_top: 70, diamond_bottom: 683, calibrated_1080: true },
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
    /// Hanya scenery gratis bawaan CoC (Classic, Jungle, Magic, Builder Base) untuk desa sendiri.
    HomeVillage,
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