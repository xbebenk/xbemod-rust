//! Village landmark detection: find stone & tree templates by scenery scope.

use crate::village::scenery::{get_scenery_ref, ScanScope, HOME_SCENERIES, VILLAGE_REF_SIZE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use xbemod_vision::{Image, Template, TemplateMatcher};

fn resolve_villagesize_dir() -> PathBuf {
    let local = Path::new("assets").join("templates").join("villagesize");
    if local.exists() {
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
    let base = resolve_villagesize_dir();
    let stones = load_templates(&base.join("stone"), "stone", scope);
    tracing::info!("find_stone ({:?}): loaded {} stone templates", scope, stones.len());
    if stones.is_empty() {
        return StoneResult::default();
    }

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
pub fn find_stone_candidates_with_scope(
    screen: &Image,
    scope: ScanScope,
    min_conf: f32,
    top_n: usize,
) -> Vec<StoneResult> {
    let base = resolve_villagesize_dir();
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
    let base = resolve_villagesize_dir();
    let trees = load_templates(&base.join("tree"), "tree", ScanScope::AllSceneries);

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
#[derive(Debug, Clone, Default)]
pub struct SceneryAuditReport {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub stone_hints: HashMap<String, Vec<(Option<(i32, i32)>, String)>>,
    pub tree_hints: HashMap<String, Vec<(Option<(i32, i32)>, String)>>,
}

fn scan_hint_dir(dir: &Path, prefix: &str) -> HashMap<String, Vec<(Option<(i32, i32)>, String)>> {
    let mut map: HashMap<String, Vec<(Option<(i32, i32)>, String)>> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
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
            errors.push(format!("[{}] ({}) file stone tidak ditemukan", r.code, r.name));
        }
        if trees.map_or(true, |v| v.is_empty()) {
            errors.push(format!("[{}] ({}) file tree tidak ditemukan", r.code, r.name));
        }

        if r.calibrated_1080 {
            if r.diamond_right < 880 {
                errors.push(format!(
                    "[{}] ({}) calibrated_1080=true tapi diamond_right={} masih tampak skala 860x732 (< 880)",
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
                            if pos.0 < 175 {
                                errors.push(format!(
                                    "[{}] ({}) calibrated_1080=true tapi {} masih koordinat lama (sx={} < 175)",
                                    r.code, r.name, fname, pos.0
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
                            if pos.0 < 680 {
                                errors.push(format!(
                                    "[{}] ({}) calibrated_1080=true tapi {} masih koordinat lama (tx={} < 680)",
                                    r.code, r.name, fname, pos.0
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