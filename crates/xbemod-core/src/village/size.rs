//! Village size measurement: pair stone + tree, compute zoom factor & diamond bounds.

use crate::village::objects::{find_stone_candidates_with_scope, find_tree, StoneResult, TreeResult};
use crate::village::scenery::{compute_dynamic_diamond, get_scenery_ref, resolve_ref_1080, ScanScope};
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

/// Hitung ukuran desa sendiri (memakai `ScanScope::HomeVillage` agar super cepat).
pub fn get_village_size(screen: &Image) -> VillageSizeResult {
    let res = get_village_size_with_scope(screen, ScanScope::HomeVillage);
    if res.scenery == "DS_FALLBACK" { return get_village_size_with_scope(screen, ScanScope::AllSceneries); }
    res
}

/// Hitung ukuran desa (stone + tree + rasio zoom + batas DiamondInner 1080x760).
/// Jika scenery tidak ditemukan saat `AllSceneries` (attack), otomatis fallback ke Classic (`DS`)
/// dan menyimpan screenshot ke `Logs/unknown_sceneries/` untuk bahan template baru.
pub fn get_village_size_with_scope(screen: &Image, scope: ScanScope) -> VillageSizeResult {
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

    if let Some((left, right, top, bottom)) = vs.diamond {
        let mid_x = (left + right) / 2;
        let mid_y = (top + bottom) / 2;
        let green = image::Rgba([0, 255, 0, 255]);

        draw_line(&mut canvas, mid_x, top, right, mid_y, green);
        draw_line(&mut canvas, right, mid_y, mid_x, bottom, green);
        draw_line(&mut canvas, mid_x, bottom, left, mid_y, green);
        draw_line(&mut canvas, left, mid_y, mid_x, top, green);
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