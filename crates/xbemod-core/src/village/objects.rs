//! Village landmark detection: find stone & tree templates by scenery scope.

use crate::village::scenery::{get_scenery_ref, ScanScope, BUILDER_SCENERIES, HOME_SCENERIES, NORMAL_SCENERIES, VILLAGE_REF_SIZE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use xbemod_vision::{Image, Template, TemplateMatcher};

fn resolve_villagesize_dir() -> PathBuf {
    let local = Path::new("assets").join("templates").join("villagesize");
    if xbemod_vision::assets::is_dir(&local) {
        local
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets")
            .join("templates")
            .join("villagesize")
    }
}

/// Stone search region untuk layar 1080x760 (x_start, y_start, x_end, y_end)
pub const STONE_REGION: (i32, i32, i32, i32) = (0, 380, 420, 700);
/// Tree search region untuk layar 1080x760 (x_start, y_start, x_end, y_end)
pub const TREE_REGION: (i32, i32, i32, i32) = (380, 0, 1080, 280);

/// Tolak koordinat di pojok kiri-bawah HUD (tombol Attack! pada MainScreen / sudut AttackBar).
#[inline]
pub fn is_hud_corner_false_positive(x: i32, y: i32) -> bool {
    x < 140 && y > 600
}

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
    /// Posisi referensi (saat base ter-center, zoom 1.0) dari hint nama file.
    pub reference: Option<(i32, i32)>,
}

fn load_templates(
    dir: &Path,
    prefix: &str,
    scope: ScanScope,
) -> Vec<(String, Option<(i32, i32)>, Template, f32)> {
    let mut out = Vec::new();
    let entries = match xbemod_vision::assets::list_files(dir) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("load_templates: cannot read {}: {}", dir.display(), e);
            return out;
        }
    };
    for path in entries {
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

        match scope {
            ScanScope::NormalVillage if !NORMAL_SCENERIES.contains(&code.as_str()) => continue,
            ScanScope::HomeVillage if !HOME_SCENERIES.contains(&code.as_str()) => continue,
            ScanScope::BuilderBase if !BUILDER_SCENERIES.contains(&code.as_str()) => continue,
            _ => {}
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

    out.sort_by_key(|(code, _, _, _)| match code.as_str() {
        "DS" | "DM" => 0,
        "JS" | "MS" => 1,
        "CS" | "BL" | "BH" => 2,
        _ => 3,
    });
    out
}

const FALLBACK_SCALES: [f32; 6] = [0.93, 0.96, 1.04, 0.90, 1.07, 1.10];
const FALLBACK_TOP_K: usize = 5;

fn scale_template_bilinear(tmpl: &Template, scale: f32) -> Template {
    let (w, h) = tmpl.image.dimensions();
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(&tmpl.image, nw, nh, image::imageops::FilterType::Triangle);
    Template::from_image(resized).with_scales(vec![1.0])
}

fn match_with_hint_cached(
    matcher: &TemplateMatcher,
    screen: &Image,
    full_cache: &xbemod_vision::template::RegionCache,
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
            if m.confidence >= expected_conf { return Some(m); }
        }
    }
    matcher.find_best_cached(full_cache, tmpl)
}

fn match_fallback_scales_cached(
    matcher: &TemplateMatcher,
    full_cache: &xbemod_vision::template::RegionCache,
    tmpl: &Template,
) -> Option<xbemod_vision::Match> {
    let mut best: Option<xbemod_vision::Match> = None;
    for &sc in &FALLBACK_SCALES {
        let scaled = scale_template_bilinear(tmpl, sc);
        if let Some(mut m) = matcher.find_best_cached(full_cache, &scaled) {
            m.scale = sc;
            if best.as_ref().map_or(true, |b| m.confidence > b.confidence) { best = Some(m); }
        }
    }
    best
}

pub fn find_stone(screen: &Image) -> StoneResult {
    find_stone_with_scope(screen, ScanScope::HomeVillage)
}

pub fn find_stone_with_scope(screen: &Image, scope: ScanScope) -> StoneResult {
    let base = resolve_villagesize_dir();
    let stones = load_templates(&base.join("stone"), "stone", scope);
    tracing::info!("find_stone ({:?}): loaded {} stone templates", scope, stones.len());
    if stones.is_empty() { return StoneResult::default(); }

    let (x0, y0, x1, y1) = STONE_REGION;
    let crop = image::imageops::crop_imm(screen, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
    let dbg = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dbg);
    let _ = crop.save(dbg.join("stone_region.png"));

    let Some(full_cache) = TemplateMatcher::prepare_region_cache(screen, STONE_REGION) else {
        return StoneResult::default();
    };
    let matcher = TemplateMatcher { min_confidence: 0.0, ..Default::default() };

    let mut best: Option<StoneResult> = None;
    let mut skipped: Vec<(usize, xbemod_vision::Match)> = Vec::new();
    for (idx, (code, hint_pos, tmpl, expected_conf)) in stones.iter().enumerate() {
        match match_with_hint_cached(&matcher, screen, &full_cache, tmpl, *hint_pos, STONE_REGION, *expected_conf) {
            Some(m) => {
                let (cx, cy) = m.center();
                if is_hud_corner_false_positive(cx, cy) {
                    tracing::debug!("find_stone: [HUD-SKIP] {} -> ({},{}) conf={:.3}", code, cx, cy, m.confidence);
                } else if m.confidence >= *expected_conf {
                    tracing::info!("find_stone: [MATCH] {} -> ({},{}) conf={:.3} >= expected {:.2}", code, cx, cy, m.confidence, expected_conf);
                    if best.as_ref().map_or(true, |b| m.confidence > b.confidence) {
                        best = Some(StoneResult { scenery: code.clone(), x: cx, y: cy, confidence: m.confidence, template: code.clone(), reference: *hint_pos });
                    }
                    if m.confidence >= (*expected_conf + 0.03).min(0.97) { break; }
                } else {
                    tracing::info!("find_stone: [SKIP]  {} -> ({},{}) conf={:.3} < expected {:.2}", code, cx, cy, m.confidence, expected_conf);
                    skipped.push((idx, m));
                }
            }
            None => tracing::info!("find_stone: [NONE]  {} -> ditolak pre-filter / di luar region", code),
        }
    }
    if let Some(res) = best { return res; }

    if !skipped.is_empty() {
        skipped.sort_by(|a, b| b.1.confidence.total_cmp(&a.1.confidence));
        skipped.truncate(FALLBACK_TOP_K);
        let top_desc: Vec<String> = skipped.iter().map(|(i, m)| format!("{}({:.3})", stones[*i].0, m.confidence)).collect();
        tracing::info!("find_stone: fallback multi-scale Top-{} {:?}...", skipped.len(), top_desc);
        let mut scaled_best: Option<StoneResult> = None;
        for (idx, _) in skipped {
            let (code, hint_pos, tmpl, expected_conf) = &stones[idx];
            if let Some(m) = match_fallback_scales_cached(&matcher, &full_cache, tmpl) {
                let (cx, cy) = m.center();
                if is_hud_corner_false_positive(cx, cy) {
                    continue;
                }
                if m.confidence >= *expected_conf {
                    tracing::info!("find_stone: [MATCH-SCALE] {} scale={:.2} -> ({},{}) conf={:.3} >= expected {:.2}", code, m.scale, cx, cy, m.confidence, expected_conf);
                    if scaled_best.as_ref().map_or(true, |b| m.confidence > b.confidence) {
                        scaled_best = Some(StoneResult { scenery: code.clone(), x: cx, y: cy, confidence: m.confidence, template: code.clone(), reference: *hint_pos });
                    }
                } else {
                    tracing::info!("find_stone: [SKIP-SCALE]  {} best_scale={:.2} -> ({},{}) conf={:.3} < expected {:.2}", code, m.scale, cx, cy, m.confidence, expected_conf);
                }
            }
        }
        if let Some(res) = scaled_best { return res; }
    }
    StoneResult::default()
}
pub fn find_stone_candidates_with_scope(screen: &Image, scope: ScanScope, min_conf: f32, top_n: usize) -> Vec<StoneResult> {
    let respect_expected = matches!(scope, ScanScope::NormalVillage | ScanScope::HomeVillage | ScanScope::BuilderBase);
    find_stone_candidates_with_options(screen, scope, min_conf, top_n, respect_expected)
}

pub fn find_stone_candidates_strict_with_scope(screen: &Image, scope: ScanScope, min_conf: f32, top_n: usize) -> Vec<StoneResult> {
    find_stone_candidates_with_options(screen, scope, min_conf, top_n, true)
}

fn find_stone_candidates_with_options(
    screen: &Image,
    scope: ScanScope,
    min_conf: f32,
    top_n: usize,
    respect_expected_conf: bool,
) -> Vec<StoneResult> {
    let base = resolve_villagesize_dir();
    let stones = load_templates(&base.join("stone"), "stone", scope);
    if stones.is_empty() { return Vec::new(); }
    let Some(full_cache) = TemplateMatcher::prepare_region_cache(screen, STONE_REGION) else { return Vec::new(); };
    let matcher = TemplateMatcher { min_confidence: 0.0, ..Default::default() };

    let mut has_expected = false;
    let mut raw_hits: Vec<(usize, xbemod_vision::Match)> = Vec::with_capacity(stones.len());
    for (idx, (code, hint_pos, tmpl, expected_conf)) in stones.iter().enumerate() {
        if let Some(m) = match_with_hint_cached(&matcher, screen, &full_cache, tmpl, *hint_pos, STONE_REGION, *expected_conf) {
            let (cx, cy) = m.center();
            if is_hud_corner_false_positive(cx, cy) {
                tracing::debug!("find_stone_candidates: [HUD-SKIP] {} -> ({},{}) conf={:.3}", code, cx, cy, m.confidence);
                continue;
            }
            if m.confidence >= *expected_conf { has_expected = true; }
            let req = if respect_expected_conf { min_conf.max(*expected_conf) } else { min_conf };
            if m.confidence >= req {
                tracing::info!("find_stone_candidates: [CAND] {} -> ({},{}) conf={:.3}", code, cx, cy, m.confidence);
            }
            raw_hits.push((idx, m));
        }
    }
    if !has_expected && !raw_hits.is_empty() {
        raw_hits.sort_by(|a, b| b.1.confidence.total_cmp(&a.1.confidence));
        let top_indices: Vec<usize> = raw_hits.iter().take(FALLBACK_TOP_K).map(|(i, _)| *i).collect();
        for idx in top_indices {
            let (code, _, tmpl, _) = &stones[idx];
            if let Some(sm) = match_fallback_scales_cached(&matcher, &full_cache, tmpl) {
                let (cx, cy) = sm.center();
                if is_hud_corner_false_positive(cx, cy) {
                    continue;
                }
                if let Some((_, cur)) = raw_hits.iter_mut().find(|(i, _)| *i == idx) {
                    if sm.confidence > cur.confidence {
                        tracing::info!("find_stone_candidates: [SCALE] {} scale={:.2} -> ({},{}) conf={:.3} (was {:.3})", code, sm.scale, cx, cy, sm.confidence, cur.confidence);
                        *cur = sm;
                    }
                }
            }
        }
    }
    let mut all: Vec<StoneResult> = raw_hits
        .into_iter()
        .filter(|(idx, m)| {
            let (cx, cy) = m.center();
            if is_hud_corner_false_positive(cx, cy) {
                return false;
            }
            let req = if respect_expected_conf {
                min_conf.max(stones[*idx].3)
            } else {
                min_conf
            };
            m.confidence >= req
        })
        .map(|(idx, m)| {
            let (cx, cy) = m.center();
            let (code, hint_pos, _, _) = &stones[idx];
            StoneResult { scenery: code.clone(), x: cx, y: cy, confidence: m.confidence, template: code.clone(), reference: *hint_pos }
        })
        .collect();
    all.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    all.truncate(top_n);
    all
}

pub fn find_stone_candidates(screen: &Image, min_conf: f32, top_n: usize) -> Vec<StoneResult> {
    find_stone_candidates_with_scope(screen, ScanScope::HomeVillage, min_conf, top_n)
}

/// Diagnostik stone probe: kembalikan `(StoneResult, expected_conf)` tanpa memotong di threshold tinggi.
pub fn find_stone_candidates_probe(
    screen: &Image,
    scope: ScanScope,
    min_conf: f32,
    top_n: usize,
) -> Vec<(StoneResult, f32)> {
    let base = resolve_villagesize_dir();
    let stones = load_templates(&base.join("stone"), "stone", scope);
    if stones.is_empty() { return Vec::new(); }
    let Some(full_cache) = TemplateMatcher::prepare_region_cache(screen, STONE_REGION) else { return Vec::new(); };
    let matcher = TemplateMatcher { min_confidence: 0.0, ..Default::default() };

    let mut raw_hits: Vec<(usize, xbemod_vision::Match)> = Vec::with_capacity(stones.len());
    for (idx, (_code, hint_pos, tmpl, expected_conf)) in stones.iter().enumerate() {
        if let Some(m) = match_with_hint_cached(&matcher, screen, &full_cache, tmpl, *hint_pos, STONE_REGION, *expected_conf) {
            let (cx, cy) = m.center();
            if !is_hud_corner_false_positive(cx, cy) {
                raw_hits.push((idx, m));
            }
        }
    }
    raw_hits.sort_by(|a, b| b.1.confidence.total_cmp(&a.1.confidence));
    let top_indices: Vec<usize> = raw_hits.iter().take(FALLBACK_TOP_K).map(|(i, _)| *i).collect();
    for idx in top_indices {
        let (_, _, tmpl, expected_conf) = &stones[idx];
        let need_scale = raw_hits
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, m)| m.confidence < *expected_conf)
            .unwrap_or(false);
        if need_scale {
            if let Some(sm) = match_fallback_scales_cached(&matcher, &full_cache, tmpl) {
                let (cx, cy) = sm.center();
                if !is_hud_corner_false_positive(cx, cy) {
                    if let Some((_, cur)) = raw_hits.iter_mut().find(|(i, _)| *i == idx) {
                        if sm.confidence > cur.confidence {
                            *cur = sm;
                        }
                    }
                }
            }
        }
    }
    let mut all: Vec<(StoneResult, f32)> = raw_hits
        .into_iter()
        .filter(|(_, m)| m.confidence >= min_conf)
        .map(|(idx, m)| {
            let (cx, cy) = m.center();
            let (code, hint_pos, _, expected_conf) = &stones[idx];
            (
                StoneResult {
                    scenery: code.clone(),
                    x: cx,
                    y: cy,
                    confidence: m.confidence,
                    template: code.clone(),
                    reference: *hint_pos,
                },
                *expected_conf,
            )
        })
        .collect();
    all.sort_by(|a, b| b.0.confidence.total_cmp(&a.0.confidence));
    all.truncate(top_n);
    all
}

pub fn find_tree(screen: &Image, scenery: &str) -> TreeResult {
    find_tree_with_probe(screen, scenery).0
}

/// Cari tree untuk `scenery`; juga kembalikan probe terbaik `(x, y, conf, expected_conf, scale)`
/// walau di bawah `expected_conf` untuk kebutuhan Vision Tester / fine-tuning template.
pub fn find_tree_with_probe(
    screen: &Image,
    scenery: &str,
) -> (TreeResult, Option<(i32, i32, f32, f32, f32)>) {
    let base = resolve_villagesize_dir();
    let trees = load_templates(&base.join("tree"), "tree", ScanScope::AllSceneries);
    let (x0, y0, x1, y1) = TREE_REGION;
    let crop = image::imageops::crop_imm(screen, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
    let dbg = xbemod_common::logs_path("village_crops");
    let _ = std::fs::create_dir_all(&dbg);
    let _ = crop.save(dbg.join("tree_region.png"));

    let Some(full_cache) = TemplateMatcher::prepare_region_cache(screen, TREE_REGION) else {
        return (TreeResult::default(), None);
    };
    let matcher = TemplateMatcher { min_confidence: 0.0, ..Default::default() };

    let mut best: Option<TreeResult> = None;
    let mut best_probe: Option<(i32, i32, f32, f32, f32)> = None;
    let mut skipped: Vec<(usize, xbemod_vision::Match)> = Vec::new();
    for (idx, (code, hint_pos, tmpl, expected_conf)) in trees.iter().enumerate() {
        if code != scenery { continue; }
        match match_with_hint_cached(&matcher, screen, &full_cache, tmpl, *hint_pos, TREE_REGION, *expected_conf) {
            Some(m) => {
                let (cx, cy) = m.center();
                if best_probe.map_or(true, |p| m.confidence > p.2) {
                    best_probe = Some((cx, cy, m.confidence, *expected_conf, m.scale));
                }
                if m.confidence >= *expected_conf {
                    tracing::info!("find_tree: [MATCH] {} -> ({},{}) conf={:.3} >= expected {:.2}", code, cx, cy, m.confidence, expected_conf);
                    if best.as_ref().map_or(true, |b| m.confidence > b.confidence) {
                        best = Some(TreeResult { x: cx, y: cy, confidence: m.confidence, template: code.clone(), reference: *hint_pos });
                    }
                    if m.confidence >= (*expected_conf + 0.03).min(0.97) { break; }
                } else {
                    tracing::info!("find_tree: [SKIP]  {} -> ({},{}) conf={:.3} < expected {:.2}", code, cx, cy, m.confidence, expected_conf);
                    skipped.push((idx, m));
                }
            }
            None => tracing::info!("find_tree: [NONE]  {} -> ditolak pre-filter / di luar region", code),
        }
    }
    if let Some(res) = best { return (res, best_probe); }
    for (idx, _) in skipped {
        let (code, hint_pos, tmpl, expected_conf) = &trees[idx];
        if let Some(m) = match_fallback_scales_cached(&matcher, &full_cache, tmpl) {
            let (cx, cy) = m.center();
            if best_probe.map_or(true, |p| m.confidence > p.2) {
                best_probe = Some((cx, cy, m.confidence, *expected_conf, m.scale));
            }
            if m.confidence >= *expected_conf {
                tracing::info!("find_tree: [MATCH-SCALE] {} scale={:.2} -> ({},{}) conf={:.3} >= expected {:.2}", code, m.scale, cx, cy, m.confidence, expected_conf);
                return (
                    TreeResult { x: cx, y: cy, confidence: m.confidence, template: code.clone(), reference: *hint_pos },
                    best_probe,
                );
            }
            tracing::info!("find_tree: [SKIP-SCALE]  {} best_scale={:.2} -> ({},{}) conf={:.3} < expected {:.2}", code, m.scale, cx, cy, m.confidence, expected_conf);
        }
    }
    (TreeResult::default(), best_probe)
}
#[derive(Debug, Clone, Default)]
pub struct SceneryAuditReport {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub stone_hints: HashMap<String, Vec<(Option<(i32, i32)>, String)>>,
    pub tree_hints: HashMap<String, Vec<(Option<(i32, i32)>, String)>>,
}

fn scan_hint_dir(dir: &Path, prefix: &str) -> HashMap<String, Vec<(Option<(i32, i32)>, String)>> {
    let mut map: HashMap<String, Vec<(Option<(i32, i32)>, String)>> = HashMap::new();
    let Ok(entries) = xbemod_vision::assets::list_files(dir) else {
        return map;
    };
    for path in entries {
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let Some(rest) = stem.strip_prefix(prefix) else {
            continue;
        };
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
        let hint_pos = if parts.len() >= 3 {
            match (parts[1].parse::<i32>(), parts[2].parse::<i32>()) {
                (Ok(hx), Ok(hy)) => Some((hx, hy)),
                _ => None,
            }
        } else {
            None
        };
        map.entry(code).or_default().push((hint_pos, file_name));
    }
    map
}

fn in_region(pos: (i32, i32), r: (i32, i32, i32, i32)) -> bool {
    pos.0 >= r.0 && pos.0 <= r.2 && pos.1 >= r.1 && pos.1 <= r.3
}

/// Audit seluruh file template stone/tree di `assets/templates/villagesize/` terhadap `VILLAGE_REF_SIZE`.
pub fn audit_scenery_templates() -> SceneryAuditReport {
    let base = resolve_villagesize_dir();
    let stone_hints = scan_hint_dir(&base.join("stone"), "stone");
    let tree_hints = scan_hint_dir(&base.join("tree"), "tree");
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    for r in VILLAGE_REF_SIZE {
        let stones = stone_hints.get(r.code);
        let trees = tree_hints.get(r.code);

        if stones.map_or(true, |v| v.is_empty()) {
            if r.calibrated_1080 {
                errors.push(format!("[{}] ({}) file stone tidak ditemukan", r.code, r.name));
            } else {
                warnings.push(format!("[{}] ({}) placeholder belum dikalibrasi (stone belum ada)", r.code, r.name));
            }
        }
        if trees.map_or(true, |v| v.is_empty()) {
            if r.calibrated_1080 {
                errors.push(format!("[{}] ({}) file tree tidak ditemukan", r.code, r.name));
            } else {
                warnings.push(format!("[{}] ({}) placeholder belum dikalibrasi (tree belum ada)", r.code, r.name));
            }
        }

        if r.calibrated_1080 {
            if r.diamond_right < 860 {
                errors.push(format!(
                    "[{}] ({}) calibrated_1080=true tapi diamond_right={} masih tampak skala 860x732 (< 860)",
                    r.code, r.name, r.diamond_right
                ));
            }
            if let Some(st_list) = stones {
                for (hint, fname) in st_list {
                    match hint {
                        None => errors.push(format!(
                            "[{}] ({}) calibrated_1080=true tapi {} tidak punya hint -hx-hy",
                            r.code, r.name, fname
                        )),
                        Some(pos) => {
                            if !in_region(*pos, STONE_REGION) {
                                errors.push(format!(
                                    "[{}] ({}) {} hint {:?} di luar STONE_REGION {:?}",
                                    r.code, r.name, fname, pos, STONE_REGION
                                ));
                            }
                        }
                    }
                }
            }
            if let Some(tr_list) = trees {
                for (hint, fname) in tr_list {
                    match hint {
                        None => errors.push(format!(
                            "[{}] ({}) calibrated_1080=true tapi {} tidak punya hint -hx-hy",
                            r.code, r.name, fname
                        )),
                        Some(pos) => {
                            if !in_region(*pos, TREE_REGION) {
                                errors.push(format!(
                                    "[{}] ({}) {} hint {:?} di luar TREE_REGION {:?}",
                                    r.code, r.name, fname, pos, TREE_REGION
                                ));
                            }
                        }
                    }
                }
            }
            if let (Some(st_list), Some(tr_list)) = (stones, trees) {
                if let (Some((Some(sp), sf)), Some((Some(tp), tf))) = (st_list.first(), tr_list.first()) {
                    let dx = (tp.0 - sp.0) as f32;
                    let dy = (tp.1 - sp.1) as f32;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if (dist - r.stone2tree_dist).abs() > 15.0 {
                        errors.push(format!(
                            "[{}] ({}) jarak hint {} {:?} -> {} {:?} = {:.2} != stone2tree_dist {:.2}",
                            r.code, r.name, sf, sp, tf, tp, dist, r.stone2tree_dist
                        ));
                    }
                }
            }
        } else {
            if let Some(st_list) = stones {
                for (hint, fname) in st_list {
                    if let Some(pos) = hint {
                        if !in_region(*pos, STONE_REGION) {
                            warnings.push(format!(
                                "[{}] ({}) {} hint {:?} di luar STONE_REGION {:?}",
                                r.code, r.name, fname, pos, STONE_REGION
                            ));
                        }
                    }
                }
            }
            if let Some(tr_list) = trees {
                for (hint, fname) in tr_list {
                    if let Some(pos) = hint {
                        if !in_region(*pos, TREE_REGION) {
                            warnings.push(format!(
                                "[{}] ({}) {} hint {:?} di luar TREE_REGION {:?}",
                                r.code, r.name, fname, pos, TREE_REGION
                            ));
                        }
                    }
                }
            }
            if let (Some(st_list), Some(tr_list)) = (stones, trees) {
                if let (Some((Some(sp), sf)), Some((Some(tp), tf))) = (st_list.first(), tr_list.first()) {
                    let dx = (tp.0 - sp.0) as f32;
                    let dy = (tp.1 - sp.1) as f32;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if sp.0 >= 185 && tp.0 >= 690 && (dist - r.stone2tree_dist).abs() > 40.0 {
                        errors.push(format!(
                            "[{}] ({}) file {} & {} sudah tampak skala 1080x760 (dist={:.2}) tapi calibrated_1080 masih false",
                            r.code, r.name, sf, tf, dist
                        ));
                    }
                }
            }
        }
    }

    for (code, list) in &stone_hints {
        if get_scenery_ref(code).is_none() {
            for (_, fname) in list {
                errors.push(format!("[{}] file {} tidak terdaftar di VILLAGE_REF_SIZE", code, fname));
            }
        }
    }
    for (code, list) in &tree_hints {
        if get_scenery_ref(code).is_none() {
            for (_, fname) in list {
                errors.push(format!("[{}] file {} tidak terdaftar di VILLAGE_REF_SIZE", code, fname));
            }
        }
    }

    SceneryAuditReport {
        errors,
        warnings,
        stone_hints,
        tree_hints,
    }
}

/// Cek apakah satu kode scenery punya mismatch antara `scenery.rs` dan nama file stone/tree.
pub fn check_scenery_calibration(code: &str) -> Vec<String> {
    let report = audit_scenery_templates();
    let prefix = format!("[{}]", code);
    let mut issues = Vec::new();
    for e in report.errors {
        if e.starts_with(&prefix) {
            issues.push(format!("ERR: {}", e));
        }
    }
    for w in report.warnings {
        if w.starts_with(&prefix) {
            issues.push(format!("WARN: {}", w));
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::audit_scenery_templates;

    #[test]
    fn scenery_templates_consistent_with_calibrated_flags() {
        let report = audit_scenery_templates();
        assert!(
            report.errors.is_empty(),
            "Scenery template/calibration mismatch:\n{}",
            report.errors.join("\n")
        );
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    #[test]
    fn normal_and_builder_scopes_isolate_templates() {
        let dir = resolve_villagesize_dir().join("stone");
        let normal: Vec<String> = load_templates(&dir, "stone", ScanScope::NormalVillage)
            .into_iter()
            .map(|(c, _, _, _)| c)
            .collect();
        let builder: Vec<String> = load_templates(&dir, "stone", ScanScope::BuilderBase)
            .into_iter()
            .map(|(c, _, _, _)| c)
            .collect();

        assert!(!normal.is_empty());
        assert!(normal.iter().all(|c| NORMAL_SCENERIES.contains(&c.as_str())));
        assert!(!normal.iter().any(|c| c == "BL" || c == "BH" || c == "MA"));

        assert!(!builder.is_empty());
        assert!(builder.iter().all(|c| BUILDER_SCENERIES.contains(&c.as_str())));
    }
}