//! Own Town Hall level detection & TH-dependent wall cap helper.

use crate::bot::Bot;
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, detect_main_kind, detect_screen, MainKind, ScreenStep};
use crate::village::scenery::{is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::{Path, PathBuf};
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const TOWNHALL_TEMPLATES_DIR: &str = "assets/templates/smartfarm/townhall";
pub const TOWNHALL_MIN_CONFIDENCE: f32 = 0.78;

#[derive(Debug, Clone, PartialEq)]
pub struct OwnThMatch {
    pub level: u8,
    pub confidence: f32,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
    pub scenery: String,
    pub diamond: (i32, i32, i32, i32),
}

pub const fn max_wall_for_th(th_level: u8) -> u8 {
    match th_level {
        0 | 1 => 0,
        2..=8 => th_level,
        9..=19 => th_level + 1,
        _ => 20,
    }
}

pub fn parse_th_level_from_stem(stem: &str) -> Option<u8> {
    let lower = stem.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("th")?.trim_start_matches(['_', '-']);
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let lvl: u8 = digits.parse().ok()?;
    (1..=19).contains(&lvl).then_some(lvl)
}

fn load_townhall_templates(dir: &Path) -> Vec<(u8, String, Template)> {
    if !xbemod_vision::assets::is_dir(dir) {
        return Vec::new();
    }
    let Ok(mut entries) = xbemod_vision::assets::list_files(dir) else {
        return Vec::new();
    };
    entries.sort();
    let mut out = Vec::new();
    for p in entries {
        if !p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")).unwrap_or(false) {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let Some(level) = parse_th_level_from_stem(stem) else { continue; };
        let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or(stem).to_string();
        match Template::load(&p) {
            Ok(t) => out.push((level, file_name, t.with_scales(vec![1.0]))),
            Err(e) => tracing::warn!("townhall: gagal load {}: {}", p.display(), e),
        }
    }
    out
}

pub fn detect_own_th_from_image(img: &Image, diamond_hint: Option<(i32, i32, i32, i32)>, save_debug: bool) -> Option<OwnThMatch> {
    detect_own_th_in_dir(img, diamond_hint, Path::new(TOWNHALL_TEMPLATES_DIR), TOWNHALL_MIN_CONFIDENCE, save_debug)
}

pub fn detect_own_th_in_dir(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    templates_dir: &Path,
    min_confidence: f32,
    save_debug: bool,
) -> Option<OwnThMatch> {
    let (diamond, scenery) = match diamond_hint {
        Some(d) => (d, String::new()),
        None => {
            let vs = get_village_size_with_scope(img, ScanScope::AllSceneries);
            (vs.diamond.unwrap_or((99, 903, 59, 672)), vs.scenery)
        }
    };
    let region = (
        diamond.0.max(0),
        diamond.2.max(0),
        diamond.1.min(img.width() as i32),
        diamond.3.min(img.height() as i32),
    );
    if region.2 <= region.0 || region.3 <= region.1 {
        return None;
    }
    let templates = load_townhall_templates(templates_dir);
    if templates.is_empty() {
        tracing::warn!("detect_own_th: tidak ada template TH_*.png di {}", templates_dir.display());
        return None;
    }
    let matcher = TemplateMatcher { min_confidence, scales: vec![1.0], ..Default::default() };
    let mut best: Option<OwnThMatch> = None;
    for (level, file_name, tmpl) in &templates {
        let (tw, th) = tmpl.image.dimensions();
        if tw > (region.2 - region.0) as u32 || th > (region.3 - region.1) as u32 { continue; }
        for m in matcher.find_all_region(img, tmpl, region) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) { continue; }
            if best.as_ref().map_or(true, |cur| m.confidence > cur.confidence) {
                best = Some(OwnThMatch {
                    level: *level,
                    confidence: m.confidence,
                    center: (cx, cy),
                    rect: (m.x, m.y, m.w, m.h),
                    template_name: file_name.clone(),
                    scenery: scenery.clone(),
                    diamond,
                });
            }
        }
    }
    if save_debug {
        let dbg_dir = PathBuf::from("Logs").join("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let _ = img.save(dbg_dir.join("own_th_raw.png"));
        let mut ov = img.clone();
        draw_rect(&mut ov, region.0, region.1, (region.2 - region.0) as u32, (region.3 - region.1) as u32, (0, 220, 255, 255), 2);
        if let Some(ref hit) = best {
            draw_rect(&mut ov, hit.rect.0, hit.rect.1, hit.rect.2, hit.rect.3, (0, 255, 0, 255), 3);
        }
        let _ = ov.save(dbg_dir.join("own_th_overlay.png"));
    }
    best
}

pub async fn detect_own_th_level(bot: &mut Bot, save_debug: bool) -> Result<Option<OwnThMatch>> {
    let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let step = detect_screen(&analyzer, &img, &bot.screen_cfg);
    if step != ScreenStep::MainScreen {
        tracing::warn!("detect_own_th_level: butuh MainScreen, terbaca {:?}", step);
        return Ok(None);
    }
    let kind = detect_main_kind(&analyzer, &img, &bot.screen_cfg);
    if kind != MainKind::Normal {
        tracing::warn!("detect_own_th_level: butuh MainKind::Normal, terbaca {:?}", kind);
        return Ok(None);
    }
    let hit = detect_own_th_from_image(&img, bot.village_diamond, save_debug);
    if let Some(ref h) = hit {
        if bot.village_diamond.is_none() {
            bot.village_diamond = Some(h.diamond);
        }
        bot.auto_upgrade_config.town_hall_level = h.level;
        bot.auto_upgrade_config.walls.max_level = max_wall_for_th(h.level);
        if let Ok(mut t) = bot.telemetry.lock() {
            t.town_hall_level = Some(h.level);
        }
        tracing::info!(
            "Own Town Hall terdeteksi: TH{} (conf={:.2}, tmpl={}, pos=({},{}), max_wall={})",
            h.level, h.confidence, h.template_name, h.center.0, h.center.1, bot.auto_upgrade_config.walls.max_level
        );
    } else {
        tracing::info!("Own Town Hall tidak cocok dengan template (tetap pakai TH={})", bot.auto_upgrade_config.town_hall_level);
    }
    Ok(hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    #[test]
    fn wall_cap_formula_matches_spec() {
        assert_eq!(max_wall_for_th(0), 0);
        assert_eq!(max_wall_for_th(1), 0);
        for th in 2..=8 { assert_eq!(max_wall_for_th(th), th); }
        assert_eq!(max_wall_for_th(9), 10);
        assert_eq!(max_wall_for_th(15), 16);
        assert_eq!(max_wall_for_th(16), 17);
        assert_eq!(max_wall_for_th(17), 18);
        assert_eq!(max_wall_for_th(18), 19);
        assert_eq!(max_wall_for_th(19), 20);
    }

    #[test]
    fn stem_parser_handles_variants() {
        assert_eq!(parse_th_level_from_stem("TH_5"), Some(5));
        assert_eq!(parse_th_level_from_stem("TH_16"), Some(16));
        assert_eq!(parse_th_level_from_stem("TH_18_2"), Some(18));
        assert_eq!(parse_th_level_from_stem("th14"), Some(14));
        assert_eq!(parse_th_level_from_stem("GoldMine_15"), None);
        assert_eq!(parse_th_level_from_stem("TH_99"), None);
    }

    #[test]
    fn detects_highest_confidence_th_inside_diamond() {
        let tmp = std::env::temp_dir().join(format!("xbemod_th_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([15, 25, 15, 255]));
        for y in 350u32..390u32 {
            for x in 500u32..540u32 {
                let r = (((x - 500) * 19 + (y - 350) * 7) % 256) as u8;
                let g = (((x - 500) * 31 + (y - 350) * 13) % 256) as u8;
                let b = (((x - 500) * 11 + (y - 350) * 23) % 256) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
        image::imageops::crop_imm(&img, 500, 350, 40, 40).to_image().save(tmp.join("TH_17.png")).unwrap();
        let mut th15 = ImageBuf::from_pixel(40, 40, Rgba([200, 40, 200, 255]));
        th15.put_pixel(10, 10, Rgba([10, 200, 10, 255]));
        th15.save(tmp.join("TH_15.png")).unwrap();
        let hit = detect_own_th_in_dir(&img, Some((99, 903, 59, 672)), &tmp, 0.85, false).expect("TH_17 should match");
        assert_eq!(hit.level, 17);
        assert_eq!(hit.template_name, "TH_17.png");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}