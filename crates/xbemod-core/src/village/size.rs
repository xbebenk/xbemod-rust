//! Village size measurement: pair stone + tree, compute zoom factor & diamond bounds.

use crate::village::objects::{
    find_stone_candidates_probe, find_stone_candidates_strict_with_scope,
    find_stone_candidates_with_scope, find_tree, find_tree_with_probe, StoneResult, TreeResult,
};
use crate::helpers::pixels::{
    draw_filled_rect_alpha, draw_line, draw_rect, draw_text_5x7, measure_text_5x7,
};
use crate::village::scenery::{
    compute_dynamic_diamond, expand_diamond_tiles, format_scenery_tag, get_scenery_ref,
    resolve_ref_1080, resolve_stone_ref_1080, ScanScope,
};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use xbemod_vision::Image;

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

impl VillageSizeResult {
    /// True jika stone dan tree sama-sama terukur (bukan `DS_FALLBACK` dan bukan `TREE_MISS`).
    pub fn is_measured(&self) -> bool {
        self.scenery != "DS_FALLBACK" && !self.tree.template.is_empty() && self.diamond.is_some()
    }
}

/// Hitung ukuran desa sendiri (memakai `ScanScope::HomeVillage` ketat agar super cepat).
pub fn get_village_size(screen: &Image) -> VillageSizeResult {
    let res = get_village_size_inner(screen, ScanScope::HomeVillage, true, false);
    if res.scenery == "DS_FALLBACK" {
        return get_village_size_inner(screen, ScanScope::AllSceneries, true, false);
    }
    res
}

/// Hitung ukuran desa sendiri di seluruh scenery secara ketat (tanpa menyimpan `unknown_sceneries`).
pub fn get_village_size_strict_all(screen: &Image) -> VillageSizeResult {
    get_village_size_inner(screen, ScanScope::AllSceneries, true, false)
}

/// Hitung ukuran desa (stone + tree + rasio zoom + batas DiamondInner 1080x760).
/// Jika scenery tidak ditemukan saat `AllSceneries` (attack), otomatis fallback ke Classic (`DS`)
/// dan menyimpan screenshot ke `Logs/unknown_sceneries/` untuk bahan template baru.
pub fn get_village_size_with_scope(screen: &Image, scope: ScanScope) -> VillageSizeResult {
    get_village_size_inner(
        screen,
        scope,
        scope != ScanScope::AllSceneries,
        scope == ScanScope::AllSceneries,
    )
}

fn get_village_size_inner(
    screen: &Image,
    scope: ScanScope,
    strict_stone_conf: bool,
    save_unknown: bool,
) -> VillageSizeResult {
    let candidates = if strict_stone_conf {
        find_stone_candidates_strict_with_scope(screen, scope, 0.85, 3)
    } else {
        find_stone_candidates_with_scope(screen, scope, 0.85, 3)
    };

    if candidates.is_empty() {
        if save_unknown {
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

    for stone in &candidates {
        let tree = find_tree(screen, &stone.scenery);
        if tree.template.is_empty() {
            tracing::info!(
                "get_village_size: kandidat {} (stone conf={:.3}) pohon tidak ketemu, coba berikutnya",
                stone.scenery, stone.confidence
            );
            continue;
        }

        let scenery_ref = get_scenery_ref(&stone.scenery);
        let dx = (tree.x - stone.x) as f32;
        let dy = (tree.y - stone.y) as f32;
        let measured_distance = (dx * dx + dy * dy).sqrt();

        let reference_distance = match scenery_ref {
            Some(r) => resolve_ref_1080(r).0,
            None => measured_distance,
        };

        let zoom = if reference_distance > 0.0 {
            measured_distance / reference_distance
        } else {
            1.0
        };
        let diamond = scenery_ref.map(|r| compute_dynamic_diamond(r, (stone.x, stone.y), stone.reference, zoom));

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

    let stone = candidates[0].clone();
    let scenery_ref = get_scenery_ref(&stone.scenery);
    let (fallback_dist, fallback_diamond) = match scenery_ref {
        Some(r) => (
            resolve_ref_1080(r).0,
            compute_dynamic_diamond(r, (stone.x, stone.y), stone.reference, 1.0),
        ),
        None => (675.36, (99, 903, 59, 672)),
    };
    VillageSizeResult {
        scenery: stone.scenery.clone(),
        size: fallback_dist,
        zoom: 1.0,
        stone,
        tree: TreeResult::default(),
        diamond: Some(fallback_diamond),
    }
}

/// Diagnostik ukuran base enemy pada AttackPage (`ScanScope::AllSceneries`),
/// menampilkan top kandidat stone + tree probe (termasuk yang di bawah threshold)
/// dan selalu menyimpan overlay ke `Logs/village_crops/village_debug.png`.
fn fmt_opt_pos(pos: Option<(i32, i32)>) -> String {
    match pos {
        Some((x, y)) => format!("({},{})", x, y),
        None => "(?,?)".to_string(),
    }
}

fn resolved_ref_pos(scenery: &str, raw_ref: Option<(i32, i32)>) -> Option<(i32, i32)> {
    match (raw_ref, get_scenery_ref(scenery)) {
        (Some(pos), Some(r)) => Some(resolve_stone_ref_1080(r, pos)),
        (Some(pos), None) => Some(pos),
        (None, _) => None,
    }
}

pub fn inspect_enemy_base_size(screen: &Image) -> String {
    let vs = get_village_size_with_scope(screen, ScanScope::AllSceneries);
    if vs.tree.template.is_empty() || vs.scenery == "DS_FALLBACK" {
        save_village_debug_image(screen, &vs);
    }

    let top_stones = find_stone_candidates_probe(screen, ScanScope::AllSceneries, 0.70, 5);
    let top_desc: Vec<String> = top_stones
        .iter()
        .map(|(st, exp)| format!("{}:{:.3}/{:.2}@({},{})", st.scenery, st.confidence, exp, st.x, st.y))
        .collect();

    let ref_size = get_scenery_ref(&vs.scenery)
        .map(|r| resolve_ref_1080(r).0)
        .unwrap_or(vs.size);
    let deploy_diamond = vs.diamond.map(|d| expand_diamond_tiles(d, 1.5));
    let stone_ref = resolved_ref_pos(&vs.scenery, vs.stone.reference);
    let tree_ref = resolved_ref_pos(&vs.scenery, vs.tree.reference);

    if !vs.tree.template.is_empty() && vs.scenery != "DS_FALLBACK" {
        let tag = format_scenery_tag(&vs.scenery);
        return format!(
            "EnemySize -> OK {} | stone ref {} -> found ({},{}) [{:.3}] | tree ref {} -> found ({},{}) [{:.3}] | villagesize={:.2} (ref={:.2}, zoom={:.3}) | diamond={:?} deploy={:?} | top_stones={:?} | saved Logs/village_crops/village_debug.png",
            tag,
            fmt_opt_pos(stone_ref),
            vs.stone.x,
            vs.stone.y,
            vs.stone.confidence,
            fmt_opt_pos(tree_ref),
            vs.tree.x,
            vs.tree.y,
            vs.tree.confidence,
            vs.size,
            ref_size,
            vs.zoom,
            vs.diamond,
            deploy_diamond,
            top_desc
        );
    }

    if vs.scenery != "DS_FALLBACK" {
        let tag = format_scenery_tag(&vs.scenery);
        let (_, tree_probe) = find_tree_with_probe(screen, &vs.scenery);
        let probe_txt = match tree_probe {
            Some((tx, ty, conf, exp, sc)) => format!("{:.3}/{:.2}@({},{}) scale={:.2}", conf, exp, tx, ty, sc),
            None => "NONE".to_string(),
        };
        return format!(
            "EnemySize -> TREE_MISS {} | stone ref {} -> found ({},{}) [{:.3}] | tree_probe={} | villagesize=ref({:.2}) | diamond={:?} deploy={:?} | top_stones={:?} | saved Logs/village_crops/village_debug.png",
            tag,
            fmt_opt_pos(stone_ref),
            vs.stone.x,
            vs.stone.y,
            vs.stone.confidence,
            probe_txt,
            ref_size,
            vs.diamond,
            deploy_diamond,
            top_desc
        );
    }

    let first_tree_probe = if let Some((st, _)) = top_stones.first() {
        let (_, tp) = find_tree_with_probe(screen, &st.scenery);
        match tp {
            Some((tx, ty, conf, exp, sc)) => format!("{} tree={:.3}/{:.2}@({},{}) scale={:.2}", st.scenery, conf, exp, tx, ty, sc),
            None => format!("{} tree=NONE", st.scenery),
        }
    } else {
        "NONE".to_string()
    };

    format!(
        "EnemySize -> DS_FALLBACK (stone < 0.85) | villagesize=fallback({:.2}) | top_stones={:?} | best_tree_probe={} | saved Logs/village_crops/village_debug.png",
        vs.size, top_desc, first_tree_probe
    )
}

/// Gambar garis belah ketupat DiamondInner (hijau), deploy area 1.5 tile (biru muda),
/// ref & found titik stone/tree, dan label info semi-transparan di pojok kanan bawah
/// lalu simpan ke `Logs/village_crops/village_debug.png`.
pub fn save_village_debug_image(screen: &Image, vs: &VillageSizeResult) {
    let mut canvas = screen.clone();

    fn draw_diamond(canvas: &mut Image, d: (i32, i32, i32, i32), color: (u8, u8, u8, u8), thick: i32) {
        let (left, right, top, bottom) = d;
        let mid_x = (left + right) / 2;
        let mid_y = (top + bottom) / 2;
        draw_line(canvas, (mid_x, top), (right, mid_y), color, thick);
        draw_line(canvas, (right, mid_y), (mid_x, bottom), color, thick);
        draw_line(canvas, (mid_x, bottom), (left, mid_y), color, thick);
        draw_line(canvas, (left, mid_y), (mid_x, top), color, thick);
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

    if let Some(d) = vs.diamond {
        let deploy_d = expand_diamond_tiles(d, 1.5);
        draw_diamond(&mut canvas, deploy_d, (160, 200, 255, 255), 1);
        draw_diamond(&mut canvas, d, (0, 255, 0, 255), 2);
    }

    let stone_ref = resolved_ref_pos(&vs.scenery, vs.stone.reference);
    let tree_ref = resolved_ref_pos(&vs.scenery, vs.tree.reference);
    if let Some((rx, ry)) = stone_ref {
        draw_rect(&mut canvas, rx - 5, ry - 5, 11, 11, (255, 165, 0, 255), 1);
    }
    if let Some((rx, ry)) = tree_ref {
        draw_rect(&mut canvas, rx - 5, ry - 5, 11, 11, (100, 220, 255, 255), 1);
    }

    if vs.stone.confidence > 0.0 {
        draw_dot(&mut canvas, vs.stone.x, vs.stone.y, image::Rgba([255, 0, 0, 255]));
    }
    if vs.tree.confidence > 0.0 {
        draw_dot(&mut canvas, vs.tree.x, vs.tree.y, image::Rgba([0, 120, 255, 255]));
    }
    if vs.stone.confidence > 0.0 && vs.tree.confidence > 0.0 {
        draw_line(
            &mut canvas,
            (vs.stone.x, vs.stone.y),
            (vs.tree.x, vs.tree.y),
            (255, 220, 0, 255),
            2,
        );
    }

    // Label info semi-transparan di pojok kanan bawah (tidak menutupi area scan stone/tree)
    let scenery_line = match get_scenery_ref(&vs.scenery) {
        Some(r) => format!("{} ({}) CAL={}", r.code, r.name, r.calibrated_1080),
        None => vs.scenery.clone(),
    };
    let ref_size = get_scenery_ref(&vs.scenery)
        .map(|r| resolve_ref_1080(r).0)
        .unwrap_or(vs.size);
    let size_line = format!("SIZE: {:.2} / REF {:.2}  ZOOM: {:.3}", vs.size, ref_size, vs.zoom);
    let stone_str = if vs.stone.confidence > 0.0 {
        format!("ST {}->({},{})", fmt_opt_pos(stone_ref), vs.stone.x, vs.stone.y)
    } else {
        "ST NONE".to_string()
    };
    let tree_str = if vs.tree.confidence > 0.0 {
        format!("TR {}->({},{})", fmt_opt_pos(tree_ref), vs.tree.x, vs.tree.y)
    } else {
        "TR NONE".to_string()
    };
    let coord_line = format!("{}  {}", stone_str, tree_str);

    let scale = 2;
    let pad_x = 10;
    let pad_y = 8;
    let line_gap = 6;
    let lines = [
        (scenery_line, (255, 225, 90, 255)),
        (size_line, (240, 248, 255, 255)),
        (coord_line, (180, 230, 255, 255)),
    ];
    let mut max_w = 0i32;
    let mut line_h = 14i32;
    for (txt, _) in &lines {
        let (tw, th) = measure_text_5x7(txt, scale);
        max_w = max_w.max(tw);
        line_h = th;
    }
    let box_w = max_w + pad_x * 2;
    let box_h = pad_y * 2 + (lines.len() as i32) * line_h + ((lines.len() as i32 - 1) * line_gap);
    let (iw, ih) = canvas.dimensions();
    let box_x = (iw as i32 - box_w - 8).max(0);
    let box_y = (ih as i32 - box_h - 8).max(0);

    draw_filled_rect_alpha(&mut canvas, box_x, box_y, box_w as u32, box_h as u32, (12, 16, 24, 210));
    draw_rect(&mut canvas, box_x, box_y, box_w as u32, box_h as u32, (100, 160, 240, 255), 1);

    let mut ty = box_y + pad_y;
    for (txt, col) in &lines {
        draw_text_5x7(&mut canvas, box_x + pad_x, ty, txt, scale, *col);
        ty += line_h + line_gap;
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