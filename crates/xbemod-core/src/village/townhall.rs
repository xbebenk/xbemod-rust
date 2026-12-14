//! Shared Town Hall template detection (own village & enemy base) + TH-dependent wall cap helper.

use crate::bot::Bot;
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, check_main_screen, wait_main_screen_kind, MainKind};
use crate::village::scenery::{is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use xbemod_vision::template::RegionCache;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const TOWNHALL_TEMPLATES_DIR: &str = "assets/templates/townhall";
pub const LEGACY_TOWNHALL_TEMPLATES_DIR: &str = "assets/templates/smartfarm/townhall";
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

pub type ThMatch = OwnThMatch;

#[derive(Debug, Clone, PartialEq)]
pub struct ThNearMiss {
    pub level: u8,
    pub confidence: f32,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ThProbeOutcome {
    pub best: Option<OwnThMatch>,
    pub near_miss: Option<ThNearMiss>,
    pub template_count: usize,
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

pub fn load_townhall_templates(dir: &Path) -> Vec<(u8, String, Template)> {
    if !xbemod_vision::assets::is_dir(dir) {
        return Vec::new();
    }
    let Ok(mut entries) = xbemod_vision::assets::list_files(dir) else {
        return Vec::new();
    };
    entries.sort();
    let mut out = Vec::new();
    for p in entries {
        if !p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            .unwrap_or(false)
        {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let Some(level) = parse_th_level_from_stem(stem) else {
            continue;
        };
        let file_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(stem)
            .to_string();
        match Template::load(&p) {
            Ok(t) => out.push((level, file_name, t.with_scales(vec![1.0]))),
            Err(e) => tracing::warn!("townhall: gagal load {}: {}", p.display(), e),
        }
    }
    out
}

pub fn load_default_townhall_templates() -> Vec<(u8, String, Template)> {
    let primary = load_townhall_templates(Path::new(TOWNHALL_TEMPLATES_DIR));
    if !primary.is_empty() {
        return primary;
    }
    load_townhall_templates(Path::new(LEGACY_TOWNHALL_TEMPLATES_DIR))
}

fn dir_png_signature(dir: &Path) -> Option<Vec<(String, u64, u128)>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut sig = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")) != Some(true) { continue; }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let meta = entry.metadata().ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
        sig.push((name, len, mtime));
    }
    sig.sort();
    Some(sig)
}

type ThCacheEntry = (Option<Vec<(String, u64, u128)>>, Arc<Vec<(u8, String, Template)>>);

pub fn cached_default_townhall_templates() -> Arc<Vec<(u8, String, Template)>> {
    static CACHE: OnceLock<Mutex<Option<ThCacheEntry>>> = OnceLock::new();
    let sig = dir_png_signature(active_templates_dir());
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some((ref old_sig, ref tmpls)) = *guard {
            if !tmpls.is_empty() && *old_sig == sig { return Arc::clone(tmpls); }
        }
        let loaded = Arc::new(load_default_townhall_templates());
        if !loaded.is_empty() { *guard = Some((sig, Arc::clone(&loaded))); }
        return loaded;
    }
    Arc::new(load_default_townhall_templates())
}

fn active_templates_dir() -> &'static Path {
    let primary = Path::new(TOWNHALL_TEMPLATES_DIR);
    if xbemod_vision::assets::is_dir(primary)
        && !load_townhall_templates(primary).is_empty()
    {
        return primary;
    }
    let legacy = Path::new(LEGACY_TOWNHALL_TEMPLATES_DIR);
    if xbemod_vision::assets::is_dir(legacy) {
        return legacy;
    }
    primary
}

pub fn detect_own_th_from_image(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    save_debug: bool,
) -> Option<OwnThMatch> {
    detect_own_th_in_dir(
        img,
        diamond_hint,
        active_templates_dir(),
        TOWNHALL_MIN_CONFIDENCE,
        save_debug,
    )
}

pub fn detect_own_th_with_probe(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    save_debug: bool,
) -> ThProbeOutcome {
    detect_th_with_probe_in_dir(
        img,
        diamond_hint,
        active_templates_dir(),
        TOWNHALL_MIN_CONFIDENCE,
        save_debug,
        "own_th",
    )
}

pub fn detect_enemy_th_from_image(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    save_debug: bool,
) -> Option<ThMatch> {
    detect_th_with_probe_in_dir(
        img,
        diamond_hint,
        active_templates_dir(),
        TOWNHALL_MIN_CONFIDENCE,
        save_debug,
        "enemy_th",
    )
    .best
}

pub fn detect_best_th_in_cache(
    cache: &RegionCache,
    diamond: (i32, i32, i32, i32),
    scenery: &str,
    templates: &[(u8, String, Template)],
    min_confidence: f32,
) -> Option<ThMatch> {
    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut best: Option<ThMatch> = None;
    for (level, file_name, tmpl) in templates {
        for m in matcher.find_all_region_cached(cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) {
                continue;
            }
            if best.as_ref().map_or(true, |cur| m.confidence > cur.confidence) {
                best = Some(ThMatch {
                    level: *level,
                    confidence: m.confidence,
                    center: (cx, cy),
                    rect: (m.x, m.y, m.w, m.h),
                    template_name: file_name.clone(),
                    scenery: scenery.to_string(),
                    diamond,
                });
            }
        }
    }
    best
}

pub fn detect_enemy_th_in_cache(
    cache: &RegionCache,
    diamond: (i32, i32, i32, i32),
    scenery: &str,
    min_confidence: f32,
) -> Option<ThMatch> {
    let templates = cached_default_townhall_templates();
    if templates.is_empty() {
        return None;
    }
    detect_best_th_in_cache(cache, diamond, scenery, &templates, min_confidence)
}

pub fn detect_own_th_in_dir(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    templates_dir: &Path,
    min_confidence: f32,
    save_debug: bool,
) -> Option<OwnThMatch> {
    detect_th_with_probe_in_dir(
        img,
        diamond_hint,
        templates_dir,
        min_confidence,
        save_debug,
        "own_th",
    )
    .best
}

pub fn detect_th_with_probe_in_dir(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    templates_dir: &Path,
    min_confidence: f32,
    save_debug: bool,
    debug_prefix: &str,
) -> ThProbeOutcome {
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
        return ThProbeOutcome::default();
    }
    let templates = load_townhall_templates(templates_dir);
    if templates.is_empty() {
        tracing::warn!(
            "detect_th: tidak ada template TH_*.png di {}",
            templates_dir.display()
        );
        return ThProbeOutcome::default();
    }
    let Some(cache) = TemplateMatcher::prepare_region_cache(img, region) else {
        return ThProbeOutcome {
            template_count: templates.len(),
            ..Default::default()
        };
    };

    let rw = (region.2 - region.0) as u32;
    let rh = (region.3 - region.1) as u32;

    let best = detect_best_th_in_cache(&cache, diamond, &scenery, &templates, min_confidence);

    let mut near_miss: Option<ThNearMiss> = None;
    if best.is_none() {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![1.0],
            ..Default::default()
        };
        for (level, file_name, tmpl) in &templates {
            let (tw, th) = tmpl.image.dimensions();
            if tw > rw || th > rh {
                continue;
            }
            if let Some(m) = probe.find_best_region_cached(&cache, tmpl) {
                let (cx, cy) = m.center();
                if !is_inside_diamond(cx, cy, diamond) {
                    continue;
                }
                if near_miss
                    .as_ref()
                    .map_or(true, |cur| m.confidence > cur.confidence)
                {
                    near_miss = Some(ThNearMiss {
                        level: *level,
                        confidence: m.confidence,
                        center: (cx, cy),
                        rect: (m.x, m.y, m.w, m.h),
                        template_name: file_name.clone(),
                    });
                }
            }
        }
    }

    if save_debug {
        let dbg_dir = PathBuf::from("Logs").join("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let _ = img.save(dbg_dir.join(format!("{}_raw.png", debug_prefix)));
        let mut ov = img.clone();
        draw_rect(&mut ov, region.0, region.1, rw, rh, (0, 220, 255, 255), 2);
        if let Some(ref hit) = best {
            draw_rect(
                &mut ov,
                hit.rect.0,
                hit.rect.1,
                hit.rect.2,
                hit.rect.3,
                (0, 255, 0, 255),
                3,
            );
        } else if let Some(ref nm) = near_miss {
            draw_rect(
                &mut ov,
                nm.rect.0,
                nm.rect.1,
                nm.rect.2,
                nm.rect.3,
                (255, 70, 70, 255),
                2,
            );
        }
        let _ = ov.save(dbg_dir.join(format!("{}_overlay.png", debug_prefix)));
    }

    ThProbeOutcome {
        best,
        near_miss,
        template_count: templates.len(),
    }
}

fn persist_detected_th(bot: &mut Bot, th: u8) {
    let mut changed = false;
    if !bot.switch_accounts.is_empty() {
        if let Some(slot) = bot.active_account_slot() {
            if bot.config.general.account_th(slot) != Some(th) {
                bot.config.general.set_account_th(slot, th);
                bot.profile.config.general.set_account_th(slot, th);
                changed = true;
            }
        }
    }
    if bot.switch_accounts.len() <= 1 && bot.config.upgrade.town_hall_level != th {
        let max_w = max_wall_for_th(th);
        bot.config.upgrade.town_hall_level = th;
        bot.config.upgrade.walls.max_level = max_w;
        bot.profile.config.upgrade.town_hall_level = th;
        bot.profile.config.upgrade.walls.max_level = max_w;
        changed = true;
    }
    if changed {
        if let Err(e) = bot.profile.save() {
            tracing::warn!("townhall: gagal menyimpan TH{} ke profile: {}", th, e);
        } else {
            tracing::debug!("townhall: TH{} tersimpan ke {}", th, bot.profile.config_path.display());
        }
    }
}

pub async fn detect_own_th_level_with_probe(
    bot: &mut Bot,
    save_debug: bool,
) -> Result<ThProbeOutcome> {
    let mut img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let analyzer = ColorAnalyzer::new();
    let kind = match check_main_screen(&analyzer, &img, &bot.screen_cfg) {
        Some(k) => k,
        None => {
            let k = wait_main_screen_kind(
                &*bot.emulator,
                &mut *bot.capture,
                &bot.screenshot_path,
                &bot.screen_cfg,
                std::time::Duration::from_secs(20),
            )
            .await?;
            img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            k
        }
    };
    if kind != MainKind::Normal {
        tracing::warn!(
            "detect_own_th_level: butuh MainKind::Normal, terbaca {:?}",
            kind
        );
        return Ok(ThProbeOutcome::default());
    }
    let outcome = detect_own_th_with_probe(&img, bot.village_diamond, save_debug);
    if let Some(ref h) = outcome.best {
        if bot.village_diamond.is_none() {
            bot.village_diamond = Some(h.diamond);
        }
        bot.auto_upgrade_config.town_hall_level = h.level;
        bot.auto_upgrade_config.walls.max_level = max_wall_for_th(h.level);
        if let Ok(mut t) = bot.telemetry.lock() {
            t.town_hall_level = Some(h.level);
        }
        persist_detected_th(bot, h.level);
        tracing::info!(
            "Own Town Hall terdeteksi: TH{} (conf={:.2}, tmpl={}, pos=({},{}), max_wall={})",
            h.level,
            h.confidence,
            h.template_name,
            h.center.0,
            h.center.1,
            bot.auto_upgrade_config.walls.max_level
        );
    } else if let Some(ref nm) = outcome.near_miss {
        tracing::info!(
            "Own Town Hall tidak cocok (near-miss: {} conf={:.2}@({},{}); tetap pakai TH={})",
            nm.template_name,
            nm.confidence,
            nm.center.0,
            nm.center.1,
            bot.auto_upgrade_config.town_hall_level
        );
    } else {
        tracing::info!(
            "Own Town Hall tidak cocok dengan {} template (tetap pakai TH={})",
            outcome.template_count,
            bot.auto_upgrade_config.town_hall_level
        );
    }
    Ok(outcome)
}

pub async fn detect_own_th_level(bot: &mut Bot, save_debug: bool) -> Result<Option<OwnThMatch>> {
    Ok(detect_own_th_level_with_probe(bot, save_debug).await?.best)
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
        for th in 2..=8 {
            assert_eq!(max_wall_for_th(th), th);
        }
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
        image::imageops::crop_imm(&img, 500, 350, 40, 40)
            .to_image()
            .save(tmp.join("TH_17.png"))
            .unwrap();
        let mut th15 = ImageBuf::from_pixel(40, 40, Rgba([200, 40, 200, 255]));
        th15.put_pixel(10, 10, Rgba([10, 200, 10, 255]));
        th15.save(tmp.join("TH_15.png")).unwrap();
        let hit = detect_own_th_in_dir(&img, Some((99, 903, 59, 672)), &tmp, 0.85, false)
            .expect("TH_17 should match");
        assert_eq!(hit.level, 17);
        assert_eq!(hit.template_name, "TH_17.png");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reports_near_miss_when_below_threshold() {
        let tmp = std::env::temp_dir().join(format!("xbemod_th_nm_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([20, 30, 20, 255]));
        for y in 350u32..390u32 {
            for x in 500u32..540u32 {
                let r = (((x - 500) * 17 + (y - 350) * 9) % 256) as u8;
                let g = (((x - 500) * 23 + (y - 350) * 15) % 256) as u8;
                let b = (((x - 500) * 13 + (y - 350) * 19) % 256) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
        let mut tmpl = image::imageops::crop_imm(&img, 500, 350, 40, 40).to_image();
        for y in 0..20 {
            for x in 0..40 {
                tmpl.put_pixel(x, y, Rgba([128, 128, 128, 255]));
            }
        }
        tmpl.save(tmp.join("TH_12.png")).unwrap();
        let res = detect_th_with_probe_in_dir(&img, Some((99, 903, 59, 672)), &tmp, 0.99, false, "test");
        assert!(res.best.is_none());
        let nm = res.near_miss.expect("near_miss should be recorded");
        assert_eq!(nm.level, 12);
        assert_eq!(nm.template_name, "TH_12.png");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}