//! Village size measurement: find stone + tree, measure distance, compute zoom factor.
//! Calibrated for 1080x760 @ 160 DPI with fallback for unknown sceneries during attack.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use xbemod_vision::{Image, Template, TemplateMatcher};

/// Stone search region untuk layar 1080x760 (x_start, y_start, x_end, y_end)
pub const STONE_REGION: (i32, i32, i32, i32) = (0, 380, 420, 700);
/// Tree search region untuk layar 1080x760 (x_start, y_start, x_end, y_end)
pub const TREE_REGION: (i32, i32, i32, i32) = (380, 0, 1080, 280);

/// Skala default resolusi 1080x760 terhadap referensi lama 860x732 (diukur dari DS: 675.36 / 592.24).
pub const DEFAULT_RES_SCALE: f32 = 675.36 / 592.24;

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
    SceneryRef { code: "DM", name: "Classic Meteor", stone2tree_dist: 656.92, diamond_left: 135, diamond_right: 922, diamond_top: 51, diamond_bottom: 651, calibrated_1080: true },
    SceneryRef { code: "CS", name: "Classic Skeleton", stone2tree_dist: 567.0, diamond_left: 82, diamond_right: 766, diamond_top: 53, diamond_bottom: 575, calibrated_1080: false },
    SceneryRef { code: "JS", name: "Jungle", stone2tree_dist: 634.09, diamond_left: 128, diamond_right: 936, diamond_top: 67, diamond_bottom: 661, calibrated_1080: true },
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
    SceneryRef { code: "MA", name: "Mash A-Rama", stone2tree_dist: 620.15, diamond_left: 60, diamond_right: 796, diamond_top: 45, diamond_bottom: 599, calibrated_1080: false },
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
    SceneryRef { code: "EG", name: "Egypt", stone2tree_dist: 580.20, diamond_left: 96, diamond_right: 765, diamond_top: 104, diamond_bottom: 603, calibrated_1080: false },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanScope {
    /// Hanya scenery gratis bawaan CoC (Classic, Jungle, Magic, Builder Base) untuk desa sendiri.
    HomeVillage,
    /// Seluruh 58 scenery (dipakai saat attack mencari base lawan).
    AllSceneries,
}

const HOME_SCENERIES: &[&str] = &["DS", "DM", "CS", "JS", "MS", "BL", "BH"];

#[derive(Debug, Clone, Default)]
pub struct StoneResult {
    pub scenery: String,
    pub x: i32,
    pub y: i32,
    pub confidence: f32,
    pub template: String,
    /// Posisi referensi (saat base ter-center, zoom 1.0) dari hint nama file.
    pub reference: Option<(i32, i32)>,
}

#[derive(Debug, Clone, Default)]
pub struct TreeResult {
    pub x: i32,
    pub y: i32,
    pub confidence: f32,
    pub template: String,
}

#[derive(Debug, Clone, Default)]
pub struct VillageSizeResult {
    pub scenery: String,
    pub size: f32,
    pub zoom: f32,
    pub stone: StoneResult,
    pub tree: TreeResult,
    /// Batas DiamondInner (left, right, top, bottom) dari tabel referensi scenery.
    pub diamond: Option<(i32, i32, i32, i32)>,
}

fn load_templates(
    dir: &Path,
    prefix: &str,
    scope: ScanScope,
) -> Vec<(String, Option<(i32, i32)>, Template, f32)> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("load_templates: cannot read {}: {}", dir.display(), e);
            return out;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let Some(rest) = stem.strip_prefix(prefix) else { continue };

        let main_part = rest.split('_').next().unwrap_or("");
        let parts: Vec<&str> = main_part.split('-').collect();
        let code: String = parts
            .first()
            .unwrap_or(&"")
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if code.is_empty() {
            continue;
        }

        // Filter hanya scenery gratis jika mode HomeVillage
        if scope == ScanScope::HomeVillage && !HOME_SCENERIES.contains(&code.as_str()) {
            continue;
        }

        let hint_pos = if parts.len() >= 3 {
            match (parts[1].parse::<i32>(), parts[2].parse::<i32>()) {
                (Ok(hx), Ok(hy)) => Some((hx, hy)),
                _ => None,
            }
        } else {
            None
        };

        let conf = stem
            .rsplit('_')
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .map(|v| v as f32 / 100.0)
            .unwrap_or(0.85);

        match Template::load(&path) {
            Ok(tmpl) => out.push((code, hint_pos, tmpl, conf)),
            Err(e) => tracing::warn!("load_templates: failed to load {}: {}", path.display(), e),
        }
    }

    // Prioritaskan Classic -> Jungle & Magic -> Builder Base -> Lainnya
    out.sort_by_key(|(code, _, _, _)| match code.as_str() {
        "DS" | "DM" => 0,
        "JS" | "MS" => 1,
        "CS" | "BL" | "BH" => 2,
        _ => 3,
    });
    out
}

fn match_with_hint(
    matcher: &TemplateMatcher,
    screen: &Image,
    tmpl: &Template,
    hint: Option<(i32, i32)>,
    full_region: (i32, i32, i32, i32),
    expected_conf: f32,
) -> Option<xbemod_vision::Match> {
    if let Some((hx, hy)) = hint {
        let pad = 60;
        let (tw, th) = tmpl.image.dimensions();
        let local_region = (
            (hx - pad).max(full_region.0),
            (hy - pad).max(full_region.1),
            (hx + tw as i32 + pad).min(full_region.2),
            (hy + th as i32 + pad).min(full_region.3),
        );
        if let Some(m) = matcher.find_best_region(screen, tmpl, local_region) {
            if m.confidence >= expected_conf {
                return Some(m);
            }
        }
    }
    matcher.find_best_region(screen, tmpl, full_region)
}

/// Cari batu untuk desa sendiri (hanya 7 scenery gratis: Classic, Jungle, Magic, Builder Base).
pub fn find_stone(screen: &Image) -> StoneResult {
    find_stone_with_scope(screen, ScanScope::HomeVillage)
}

/// Cari batu dengan cakupan tertentu (`HomeVillage` atau `AllSceneries` saat attack).
pub fn find_stone_with_scope(screen: &Image, scope: ScanScope) -> StoneResult {
    let base = Path::new("assets").join("templates").join("villagesize");
    let stones = load_templates(&base.join("stone"), "stone", scope);
    tracing::info!("find_stone ({:?}): loaded {} stone templates", scope, stones.len());
    if stones.is_empty() {
        return StoneResult::default();
    }

    // Simpan hasil crop area pencarian agar mudah dicek secara visual
    let (x0, y0, x1, y1) = STONE_REGION;
    let crop = image::imageops::crop_imm(
        screen,
        x0 as u32,
        y0 as u32,
        (x1 - x0) as u32,
        (y1 - y0) as u32,
    )
    .to_image();
    let dbg = Path::new("Logs").join("village_crops");
    let _ = std::fs::create_dir_all(&dbg);
    let _ = crop.save(dbg.join("stone_region.png"));

    let matcher = TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    };

    let mut best: Option<StoneResult> = None;
    for (code, hint_pos, tmpl, expected_conf) in &stones {
        match match_with_hint(&matcher, screen, tmpl, *hint_pos, STONE_REGION, *expected_conf) {
            Some(m) => {
                let (cx, cy) = m.center();
                if m.confidence >= *expected_conf {
                    tracing::info!(
                        "find_stone: [MATCH] {} -> ({},{}) conf={:.3} >= expected {:.2}",
                        code, cx, cy, m.confidence, expected_conf
                    );
                    let better = best.as_ref().map_or(true, |b| m.confidence > b.confidence);
                    if better {
                        best = Some(StoneResult {
                            scenery: code.clone(),
                            x: cx,
                            y: cy,
                            confidence: m.confidence,
                            template: code.clone(),
                            reference: *hint_pos,
                        });
                    }
                    if m.confidence >= (*expected_conf + 0.03).min(0.97) {
                        break;
                    }
                } else {
                    // Cetak di level INFO saat debugging agar langsung terlihat kenapa gagal!
                    tracing::info!(
                        "find_stone: [SKIP]  {} -> ({},{}) conf={:.3} < expected {:.2}",
                        code, cx, cy, m.confidence, expected_conf
                    );
                }
            }
            None => {
                tracing::info!("find_stone: [NONE]  {} -> ditolak pre-filter / di luar region", code);
            }
        }
    }

    best.unwrap_or_default()
}

/// Kumpulkan kandidat batu dengan confidence >= `min_conf`, urut tertinggi, maksimal `top_n`.
/// Dipakai untuk deteksi pasangan stone+tree (bukan hanya best stone).
pub fn find_stone_candidates_with_scope(
    screen: &Image,
    scope: ScanScope,
    min_conf: f32,
    top_n: usize,
) -> Vec<StoneResult> {
    let base = Path::new("assets").join("templates").join("villagesize");
    let stones = load_templates(&base.join("stone"), "stone", scope);
    if stones.is_empty() {
        return Vec::new();
    }

    let matcher = TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    };

    let mut all: Vec<StoneResult> = Vec::new();
    for (code, hint_pos, tmpl, expected_conf) in &stones {
        if let Some(m) = match_with_hint(&matcher, screen, tmpl, *hint_pos, STONE_REGION, *expected_conf) {
            // Kandidat memakai ambang absolut (bukan per-template expected) agar DS/DM/CS terbawa.
            if m.confidence >= min_conf {
                let (cx, cy) = m.center();
                tracing::info!(
                    "find_stone_candidates: [CAND] {} -> ({},{}) conf={:.3}",
                    code, cx, cy, m.confidence
                );
                all.push(StoneResult {
                    scenery: code.clone(),
                    x: cx,
                    y: cy,
                    confidence: m.confidence,
                    template: code.clone(),
                    reference: *hint_pos,
                });
            }
        }
    }

    all.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal));
    all.truncate(top_n);
    all
}

/// Versi HomeVillage dari `find_stone_candidates_with_scope`.
pub fn find_stone_candidates(screen: &Image, min_conf: f32, top_n: usize) -> Vec<StoneResult> {
    find_stone_candidates_with_scope(screen, ScanScope::HomeVillage, min_conf, top_n)
}

pub fn find_tree(screen: &Image, scenery: &str) -> TreeResult {
    let base = Path::new("assets").join("templates").join("villagesize");
    let trees = load_templates(&base.join("tree"), "tree", ScanScope::AllSceneries);

    // Simpan crop area pencarian tree untuk pengecekan visual
    let (x0, y0, x1, y1) = TREE_REGION;
    let crop = image::imageops::crop_imm(
        screen,
        x0 as u32,
        y0 as u32,
        (x1 - x0) as u32,
        (y1 - y0) as u32,
    )
    .to_image();
    let dbg = Path::new("Logs").join("village_crops");
    let _ = std::fs::create_dir_all(&dbg);
    let _ = crop.save(dbg.join("tree_region.png"));

    let matcher = TemplateMatcher {
        min_confidence: 0.0,
        ..Default::default()
    };

    let mut best: Option<TreeResult> = None;
    for (code, hint_pos, tmpl, expected_conf) in &trees {
        if code != scenery {
            continue;
        }
        match match_with_hint(&matcher, screen, tmpl, *hint_pos, TREE_REGION, *expected_conf) {
            Some(m) => {
                let (cx, cy) = m.center();
                if m.confidence >= *expected_conf {
                    tracing::info!(
                        "find_tree: [MATCH] {} -> ({},{}) conf={:.3} >= expected {:.2}",
                        code, cx, cy, m.confidence, expected_conf
                    );
                    let better = best.as_ref().map_or(true, |b| m.confidence > b.confidence);
                    if better {
                        best = Some(TreeResult {
                            x: cx,
                            y: cy,
                            confidence: m.confidence,
                            template: code.clone(),
                        });
                    }
                    if m.confidence >= (*expected_conf + 0.03).min(0.97) {
                        break;
                    }
                } else {
                    tracing::info!(
                        "find_tree: [SKIP]  {} -> ({},{}) conf={:.3} < expected {:.2}",
                        code, cx, cy, m.confidence, expected_conf
                    );
                }
            }
            None => {
                tracing::info!("find_tree: [NONE]  {} -> ditolak pre-filter / di luar region", code);
            }
        }
    }

    best.unwrap_or_default()
}


/// Hitung ukuran desa sendiri (memakai `ScanScope::HomeVillage` agar super cepat).
pub fn get_village_size(screen: &Image) -> VillageSizeResult {
    get_village_size_with_scope(screen, ScanScope::HomeVillage)
}

/// Hitung ukuran desa (stone + tree + rasio zoom + batas DiamondInner 1080x760).
/// Jika scenery tidak ditemukan saat `AllSceneries` (attack), otomatis fallback ke Classic (`DS`)
/// dan menyimpan screenshot ke `Logs/unknown_sceneries/` untuk bahan template baru.
pub fn get_village_size_with_scope(screen: &Image, scope: ScanScope) -> VillageSizeResult {
    // Deteksi pasangan stone+tree: ambil Top-3 kandidat batu (conf >= 0.85), lalu
    // pilih scenery pertama yang pohonnya juga ketemu.
    let candidates = find_stone_candidates_with_scope(screen, scope, 0.85, 3);

    if candidates.is_empty() {
        if scope == ScanScope::AllSceneries {
            let dbg = Path::new("Logs").join("unknown_sceneries");
            let _ = std::fs::create_dir_all(&dbg);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path = dbg.join(format!("unknown_{}.png", ts));
            if let Err(e) = screen.save(&path) {
                tracing::warn!("get_village_size: gagal simpan unknown scenery: {}", e);
            } else {
                tracing::warn!(
                    "get_village_size: scenery tidak dikenali saat attack, disimpan ke {}",
                    path.display()
                );
            }
        }

        // Fallback aman ke Classic (DS) di 1080x760 agar attack tetap berjalan lancar
        let (fallback_dist, fallback_diamond) = get_scenery_ref("DS")
            .map(resolve_ref_1080)
            .unwrap_or((675.36, (99, 903, 59, 672)));

        return VillageSizeResult {
            scenery: "DS_FALLBACK".to_string(),
            size: fallback_dist,
            zoom: 1.0,
            stone: StoneResult::default(),
            tree: TreeResult::default(),
            diamond: Some(fallback_diamond),
        };
    }

    // Coba tiap kandidat batu; pilih yang pohonnya berhasil ditemukan.
    for stone in &candidates {
        let tree = find_tree(screen, &stone.scenery);
        if tree.template.is_empty() {
            tracing::info!(
                "get_village_size: kandidat {} (stone conf={:.3}) pohon tidak ketemu, coba berikutnya",
                stone.scenery, stone.confidence
            );
            continue;
        }

        let resolved = get_scenery_ref(&stone.scenery).map(resolve_ref_1080);
        let dx = (tree.x - stone.x) as f32;
        let dy = (tree.y - stone.y) as f32;
        let measured_distance = (dx * dx + dy * dy).sqrt();

        let (reference_distance, diamond) = match resolved {
            Some((dist, d)) => (dist, Some(d)),
            None => (measured_distance, None),
        };

        let zoom = if reference_distance > 0.0 {
            measured_distance / reference_distance
        } else {
            1.0
        };

        let res = VillageSizeResult {
            scenery: stone.scenery.clone(),
            size: measured_distance,
            zoom,
            stone: stone.clone(),
            tree,
            diamond,
        };
        tracing::info!(
            "get_village_size: PASANGAN stone+tree scenery={} size={:.2} zoom={:.3}",
            res.scenery, res.size, res.zoom
        );
        save_village_debug_image(screen, &res);
        return res;
    }

    // Tidak ada pasangan: pakai kandidat teratas dengan fallback jarak referensi.
    let stone = candidates[0].clone();
    let resolved = get_scenery_ref(&stone.scenery).map(resolve_ref_1080);
    let (fallback_dist, fallback_diamond) = resolved.unwrap_or((675.36, (99, 903, 59, 672)));
    VillageSizeResult {
        scenery: stone.scenery.clone(),
        size: fallback_dist,
        zoom: 1.0,
        stone,
        tree: TreeResult::default(),
        diamond: Some(fallback_diamond),
    }
}

/// Pusat belah ketupat (left,right,top,bottom) -> titik tengah.
fn diamond_center(d: (i32, i32, i32, i32)) -> (i32, i32) {
    ((d.0 + d.1) / 2, (d.2 + d.3) / 2)
}

/// Uji apakah titik (x,y) berada di dalam diamond (rotated) yang diberikan sebagai
/// bounding box `(left,right,top,bottom)`. Menolak sudut-sudut bbox.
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

/// Preset pinch-in (zoom-out) statis yang di-push sekali ke device.
#[derive(Debug, Clone, Copy)]
pub enum ZoomPreset {
    /// Langkah besar (saat stone belum terdeteksi).
    Coarse,
    /// Langkah halus (saat sudah terdeteksi tapi zoom masih > zmax).
    Fine,
}

impl ZoomPreset {
    fn file_name(self) -> &'static str {
        match self {
            ZoomPreset::Coarse => "ZoomOut.MuMu.minitouch",
            ZoomPreset::Fine => "ZoomOutFine.MuMu.minitouch",
        }
    }
}

/// Pastikan binary minitouch ada di remote; push+chmod hanya bila belum ada (sekali).
pub async fn ensure_binary(bot: &crate::Bot) {
    if bot.adb_path.as_os_str().is_empty() || bot.serial.is_empty() {
        return;
    }
    let remote_bin = "/data/local/tmp/minitouch";
    let bin_exists = tokio::process::Command::new(&bot.adb_path)
        .args(["-s", &bot.serial, "shell", "ls", remote_bin])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !bin_exists && bot.minitouch_path.exists() {
        let _ = tokio::process::Command::new(&bot.adb_path)
            .args(["-s", &bot.serial, "push"])
            .arg(&bot.minitouch_path)
            .arg(remote_bin)
            .output()
            .await;
        let _ = tokio::process::Command::new(&bot.adb_path)
            .args(["-s", &bot.serial, "shell", "chmod", "755", remote_bin])
            .output()
            .await;
        tracing::info!("converge_view: pushed minitouch binary ke {}", remote_bin);
    }
}

/// Pastikan binary + script ada di remote; push+chmod hanya bila belum ada (sekali).
pub async fn ensure_remote(bot: &crate::Bot, local: &Path, remote_name: &str) {
    if bot.adb_path.as_os_str().is_empty() || bot.serial.is_empty() {
        return;
    }
    ensure_binary(bot).await;
    let remote_script = format!("/data/local/tmp/{}", remote_name);

    // Cek script; push bila belum ada.
    let script_exists = tokio::process::Command::new(&bot.adb_path)
        .args(["-s", &bot.serial, "shell", "ls", &remote_script])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !script_exists && local.exists() {
        let _ = tokio::process::Command::new(&bot.adb_path)
            .args(["-s", &bot.serial, "push"])
            .arg(local)
            .arg(&remote_script)
            .output()
            .await;
        tracing::info!("converge_view: pushed script {} ke {}", local.display(), remote_script);
    }
}

/// PRNG xorshift64 (seed dari waktu) — tanpa crate tambahan.
fn rand_range(seed: &mut u64, lo: i32, hi: i32) -> i32 {
    if hi <= lo {
        return lo;
    }
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    let span = (hi - lo + 1) as u64;
    lo + ((x >> 33) % span) as i32
}

/// Resolusi game statis (screenshot landscape).
const GAME_WIDTH: i32 = 1080;
const GAME_HEIGHT: i32 = 760;

/// Mapping koordinat MyBot (MumuAdjustClickCoordinates): rotasi 90°, tanpa scale.
/// game (1080x760) -> device (760x1080): `dev = (GAME_HEIGHT - y, x)`.
pub fn adjust_click_coordinates(x: i32, y: i32) -> (i32, i32) {
    (GAME_HEIGHT - y, x)
}

/// Bangun script drag single-finger (device-space) dari (sx,sy) ke (ex,ey).
/// Timing MyBot: start 250, move 10, end 1000; pressure 100; loops = max(dist/15,1).
pub fn build_drag_script(sx: i32, sy: i32, ex: i32, ey: i32) -> String {
    let dist = (((ex - sx) * (ex - sx) + (ey - sy) * (ey - sy)) as f32).sqrt();
    let loops = (dist / 15.0).max(1.0) as i32;

    let mut s = String::new();
    s.push_str("r\n");
    s.push_str(&format!("d 0 {} {} 100\nc\nw 250\n", sx, sy));
    for i in 1..=loops {
        let (x, y, wait) = if i == loops {
            (ex, ey, 1000)
        } else {
            let x = sx + (ex - sx) * i / loops;
            let y = sy + (ey - sy) * i / loops;
            (x, y, 10)
        };
        s.push_str(&format!("m 0 {} {} 100\nc\nw {}\n", x, y, wait));
    }
    s.push_str("u 0\nc\nw 1000\n");
    s
}

/// Drag centering halus via minitouch (stream stdin, tanpa push script tiap iterasi).
pub async fn run_drag(bot: &crate::Bot, dx: i32, dy: i32, sw: u32, sh: u32) {
    use tokio::io::AsyncWriteExt;

    ensure_binary(bot).await;
    if bot.adb_path.as_os_str().is_empty() || bot.serial.is_empty() {
        tracing::warn!("run_drag: prasyarat tidak lengkap (adb/serial)");
        return;
    }

    // Start acak ±100px sekitar pusat game (kotak 200x200), clamp.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15);
    let mut rng = seed | 1;
    let cx = sw as i32 / 2;
    let cy = sh as i32 / 2;
    let sx = (cx + rand_range(&mut rng, -100, 100)).clamp(0, sw as i32 - 1);
    let sy = (cy + rand_range(&mut rng, -100, 100)).clamp(0, sh as i32 - 1);

    // Transform game -> device (rotasi 90° MyBot) untuk start & end.
    let (dsx, dsy) = adjust_click_coordinates(sx, sy);
    let (dex, dey) = adjust_click_coordinates(sx + dx, sy + dy);

    let script = build_drag_script(dsx, dsy, dex, dey);
    tracing::debug!(
        "run_drag: game start=({},{}) delta=({},{}) -> device ({},{})->({},{})\n{}",
        sx, sy, dx, dy, dsx, dsy, dex, dey, script
    );

    let mut child = match tokio::process::Command::new(&bot.adb_path)
        .args(["-s", &bot.serial, "shell", "/data/local/tmp/minitouch", "-i"])
        .stdin(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("run_drag: gagal spawn minitouch: {}", e);
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    match child.wait().await {
        Ok(o) if o.success() => tracing::info!("run_drag: drag selesai (start={},{})", sx, sy),
        Ok(o) => tracing::warn!("run_drag: minitouch exit {}", o),
        Err(e) => tracing::warn!("run_drag: wait error: {}", e),
    }
}

/// Generic minitouch swipe: game-space start -> end, converted to device space.
/// Use this for builder menu scrolling, etc.
/// `duration_ms` is kept for API compatibility but timing is handled by minitouch script steps.
pub async fn minitouch_swipe(bot: &crate::Bot, sx: i32, sy: i32, ex: i32, ey: i32, _duration_ms: u32) {
    use tokio::io::AsyncWriteExt;

    ensure_binary(bot).await;
    if bot.adb_path.as_os_str().is_empty() || bot.serial.is_empty() {
        tracing::warn!("minitouch_swipe: prasyarat tidak lengkap (adb/serial)");
        return;
    }

    // Convert game-space (1080x760) -> device-space (760x1080) via 90° rotation
    let (dsx, dsy) = adjust_click_coordinates(sx, sy);
    let (dex, dey) = adjust_click_coordinates(ex, ey);

    let script = build_drag_script(dsx, dsy, dex, dey);
    tracing::debug!(
        "minitouch_swipe: game ({},{})->({},{}) -> device ({},{})->({},{})",
        sx, sy, ex, ey, dsx, dsy, dex, dey
    );

    let mut child = match tokio::process::Command::new(&bot.adb_path)
        .args(["-s", &bot.serial, "shell", "/data/local/tmp/minitouch", "-i"])
        .stdin(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("minitouch_swipe: gagal spawn minitouch: {}", e);
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    match child.wait().await {
        Ok(o) if o.success() => tracing::info!("minitouch_swipe: swipe selesai"),
        Ok(o) => tracing::warn!("minitouch_swipe: minitouch exit {}", o),
        Err(e) => tracing::warn!("minitouch_swipe: wait error: {}", e),
    }
}

/// Jalankan satu langkah zoom-out memakai preset statis (push sekali, pakai ulang).
async fn run_zoomout(bot: &crate::Bot, preset: ZoomPreset) {
    let name = preset.file_name();
    let local = Path::new("tools").join("minitouch").join(name);
    ensure_remote(bot, &local, name).await;

    if bot.adb_path.as_os_str().is_empty() || bot.serial.is_empty() || !local.exists() {
        tracing::warn!("run_zoomout: prasyarat tidak lengkap (adb/serial/script) untuk {:?}", preset);
        return;
    }
    let remote_script = format!("/data/local/tmp/{}", name);
    let out = tokio::process::Command::new(&bot.adb_path)
        .args(["-s", &bot.serial, "shell", "/data/local/tmp/minitouch", "-i", "-f", &remote_script])
        .output()
        .await;
    match out {
        Ok(o) if o.status.success() => {
            tracing::info!("run_zoomout: {:?} selesai", preset);
        }
        Ok(o) => {
            tracing::warn!(
                "run_zoomout: {:?} gagal ({}): {}",
                preset,
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            );
        }
        Err(e) => tracing::warn!("run_zoomout: {:?} error: {}", preset, e),
    }
}

/// Hasil konvergensi zoom + centering.
#[derive(Debug, Clone, Default)]
pub struct CenterResult {
    pub scenery: String,
    pub stone: StoneResult,
    pub zoom: f32,
    pub delta: (i32, i32),
    pub iterations: usize,
    pub centered: bool,
    pub success: bool,
    pub reason: String,
}

/// Konvergensi hybrid: zoom-out (preset pinch-in statis) + centering stone.
///
/// Sukses bila: village size terukur (stone+tree) DAN stone ter-center
/// (`|dx|,|dy| <= tol`) DAN `zmin <= zoom <= zmax`.
/// - `zoom > zmax` → lanjut zoom-out (tidak mengejar 1.0; akomodasi max zoom-out realtime).
/// - `zoom < zmin` → tolak (tanpa zoom-in) → center bila perlu lalu exit gagal.
pub async fn converge_view(
    bot: &mut crate::Bot,
    max_iters: usize,
    tol: i32,
    zmin: f32,
    zmax: f32,
    dry_run: bool,
) -> anyhow::Result<CenterResult> {
    let mut last = CenterResult::default();
    // Posisi stone sebelum drag terakhir (untuk deteksi no-move <3px).
    let mut prev_drag_from: Option<(i32, i32)> = None;

    for i in 1..=max_iters {
        bot.emulator.take_screenshot(&bot.screenshot_path).await?;
        let screen = bot.capture.capture(None).await?;
        let (sw, sh) = screen.dimensions();
        // Panggil deteksi stone+tree sekali per iterasi; stone diambil dari hasil.
        let vs = get_village_size(&screen);
        let stone = vs.stone.clone();

        // Break no-move: drag sebelumnya tidak menggeser stone (<3px) -> jangan ulang.
        if let Some((px, py)) = prev_drag_from {
            let moved = ((stone.x - px) * (stone.x - px) + (stone.y - py) * (stone.y - py)) as f32;
            if moved.sqrt() < 3.0 {
                tracing::warn!(
                    "converge_view: stone bergeser <3px setelah drag (no_move); exit iter {}",
                    i
                );
                last.iterations = i;
                last.reason = "no_move".to_string();
                return Ok(last);
            }
        }

        if stone.scenery.is_empty() {
            tracing::warn!(
                "converge_view (iter {}/{}): stone belum terdeteksi, zoom-out coarse...",
                i, max_iters
            );
            if !dry_run {
                run_zoomout(bot, ZoomPreset::Coarse).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            continue;
        }

        let reference = stone
            .reference
            .or_else(|| vs.diamond.map(diamond_center))
            .unwrap_or((stone.x, stone.y));
        let dx = reference.0 - stone.x;
        let dy = reference.1 - stone.y;
        let centered = dx.abs() <= tol && dy.abs() <= tol;

        last = CenterResult {
            scenery: stone.scenery.clone(),
            stone: stone.clone(),
            zoom: vs.zoom,
            delta: (dx, dy),
            iterations: i,
            centered,
            success: false,
            reason: String::new(),
        };

        // Belum terukur (tree tidak ketemu / size 0): center bila off, else zoom halus.
        if vs.tree.template.is_empty() || vs.size <= 0.0 {
            tracing::info!(
                "converge_view (iter {}/{}): scenery={} belum terukur (tree?); centered={} delta=({},{})",
                i, max_iters, stone.scenery, centered, dx, dy
            );
            if !dry_run {
                if !centered {
                    prev_drag_from = Some((stone.x, stone.y));
                    run_drag(bot, dx, dy, sw, sh).await;
                } else {
                    run_zoomout(bot, ZoomPreset::Fine).await;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            continue;
        }

        let z = vs.zoom;
        tracing::info!(
            "converge_view (iter {}/{}): scenery={} size={:.2} zoom={:.3} centered={} delta=({},{})",
            i, max_iters, stone.scenery, vs.size, z, centered, dx, dy
        );

        if centered && zmin <= z && z <= zmax {
            last.success = true;
            last.reason = "ok".to_string();
            tracing::info!("converge_view: SUKSES zoom={:.3} delta=({},{})", z, dx, dy);
            return Ok(last);
        }

        if z < zmin {
            tracing::warn!(
                "converge_view: undershoot zoom={:.3} < zmin={:.2}; tolak (tanpa zoom-in)",
                z, zmin
            );
            if !dry_run && !centered {
                run_drag(bot, dx, dy, sw, sh).await;
                last.centered = true;
                last.delta = (0, 0);
            }
            last.reason = "undershoot".to_string();
            return Ok(last);
        }

        // z > zmax: belum cukup zoom-out.
        if !dry_run {
            if !centered {
                prev_drag_from = Some((stone.x, stone.y));
                run_drag(bot, dx, dy, sw, sh).await;
            } else {
                run_zoomout(bot, ZoomPreset::Fine).await;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }

    if last.reason.is_empty() {
        last.reason = "no_converge".to_string();
    }
    tracing::warn!(
        "converge_view: max_iters tercapai (zoom={:.3} centered={})",
        last.zoom, last.centered
    );
    Ok(last)
}

/// Gambar garis belah ketupat DiamondInner (hijau), titik stone (merah), dan titik tree (biru)
/// lalu simpan ke `Logs/village_crops/village_debug.png`.
pub fn save_village_debug_image(screen: &Image, vs: &VillageSizeResult) {
    let mut canvas = screen.clone();

    fn draw_line(canvas: &mut Image, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: image::Rgba<u8>) {
        let (w, h) = canvas.dimensions();
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        loop {
            for oy in 0..=1 {
                for ox in 0..=1 {
                    let px = x0 + ox;
                    let py = y0 + oy;
                    if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                        canvas.put_pixel(px as u32, py as u32, color);
                    }
                }
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    fn draw_dot(canvas: &mut Image, cx: i32, cy: i32, color: image::Rgba<u8>) {
        let (w, h) = canvas.dimensions();
        for dy in -4..=4 {
            for dx in -4..=4 {
                let px = cx + dx;
                let py = cy + dy;
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    canvas.put_pixel(px as u32, py as u32, color);
                }
            }
        }
    }

    // 1. Gambar 4 sisi DiamondInner dengan warna hijau terang
    if let Some((left, right, top, bottom)) = vs.diamond {
        let mid_x = (left + right) / 2;
        let mid_y = (top + bottom) / 2;
        let green = image::Rgba([0, 255, 0, 255]);

        draw_line(&mut canvas, mid_x, top, right, mid_y, green);
        draw_line(&mut canvas, right, mid_y, mid_x, bottom, green);
        draw_line(&mut canvas, mid_x, bottom, left, mid_y, green);
        draw_line(&mut canvas, left, mid_y, mid_x, top, green);
    }

    // 2. Gambar titik Stone (merah) & Tree (biru) + garis penghubung (kuning)
    if vs.stone.confidence > 0.0 {
        draw_dot(&mut canvas, vs.stone.x, vs.stone.y, image::Rgba([255, 0, 0, 255]));
    }
    if vs.tree.confidence > 0.0 {
        draw_dot(&mut canvas, vs.tree.x, vs.tree.y, image::Rgba([0, 120, 255, 255]));
    }
    if vs.stone.confidence > 0.0 && vs.tree.confidence > 0.0 {
        draw_line(
            &mut canvas,
            vs.stone.x,
            vs.stone.y,
            vs.tree.x,
            vs.tree.y,
            image::Rgba([255, 220, 0, 255]),
        );
    }

    let dbg = Path::new("Logs").join("village_crops");
    let _ = std::fs::create_dir_all(&dbg);
    let out_path = dbg.join("village_debug.png");
    if let Err(e) = canvas.save(&out_path) {
        tracing::warn!("save_village_debug_image: gagal simpan {}: {}", out_path.display(), e);
    } else {
        tracing::info!("save_village_debug_image: disimpan ke {}", out_path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::is_inside_diamond;

    #[test]
    fn diamond_center_inside() {
        // diamond (0,100,0,100): pusat (50,50)
        assert!(is_inside_diamond(50, 50, (0, 100, 0, 100)));
    }

    #[test]
    fn diamond_far_outside() {
        assert!(!is_inside_diamond(1000, 1000, (0, 100, 0, 100)));
    }

    #[test]
    fn diamond_bbox_corner_rejected() {
        // sudut bbox (0,0) di luar diamond rotated
        assert!(!is_inside_diamond(0, 0, (0, 100, 0, 100)));
    }
}
