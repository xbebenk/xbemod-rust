//! Main Village Clan Castle auto-locate and (next stage) Treasury collection.

use crate::bot::Bot;
use crate::helpers::pixels::draw_rect;
use crate::screen::{capture_screen, check_main_screen, wait_main_screen_kind, MainKind};
use crate::village::scenery::{is_inside_diamond, ScanScope};
use crate::village::size::get_village_size_with_scope;
use anyhow::Result;
use std::path::Path;
use xbemod_vision::{ColorAnalyzer, Image, Template, TemplateMatcher};

pub const TREASURY_TEMPLATES_DIR: &str = "assets/templates/collect/treasury";
pub const CLAN_CASTLE_TEMPLATES_DIR: &str = "assets/templates/collect/treasury/clan_castle";
pub const CLAN_CASTLE_MIN_CONFIDENCE: f32 = 0.78;

#[derive(Debug, Clone, PartialEq)]
pub struct ClanCastleMatch {
    pub confidence: f32,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
    pub scenery: String,
    pub diamond: (i32, i32, i32, i32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanCastleNearMiss {
    pub confidence: f32,
    pub center: (i32, i32),
    pub rect: (i32, i32, u32, u32),
    pub template_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ClanCastleProbeOutcome {
    pub best: Option<ClanCastleMatch>,
    pub near_miss: Option<ClanCastleNearMiss>,
    pub template_count: usize,
}

pub fn load_clan_castle_templates(dir: &Path) -> Vec<(String, Template)> {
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
        let file_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.png")
            .to_string();
        match Template::load(&p) {
            Ok(t) => out.push((file_name, t.with_scales(vec![1.0]))),
            Err(e) => tracing::warn!("treasury: failed to load {}: {}", p.display(), e),
        }
    }
    out
}

pub fn detect_clan_castle_with_probe_in_dir(
    img: &Image,
    diamond_hint: Option<(i32, i32, i32, i32)>,
    templates_dir: &Path,
    min_confidence: f32,
    save_debug: bool,
    debug_prefix: &str,
) -> ClanCastleProbeOutcome {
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
        return ClanCastleProbeOutcome::default();
    }
    let rw = (region.2 - region.0) as u32;
    let rh = (region.3 - region.1) as u32;

    if save_debug {
        let dbg_dir = xbemod_common::logs_path("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
        let _ = img.save(dbg_dir.join(format!("{}_raw.png", debug_prefix)));
    }

    let templates = load_clan_castle_templates(templates_dir);
    if templates.is_empty() {
        tracing::warn!(
            "treasury: no *.png templates found in {}",
            templates_dir.display()
        );
        if save_debug {
            let dbg_dir = xbemod_common::logs_path("village_crops");
            let mut ov = img.clone();
            draw_rect(&mut ov, region.0, region.1, rw, rh, (0, 220, 255, 255), 2);
            let _ = ov.save(dbg_dir.join(format!("{}_overlay.png", debug_prefix)));
        }
        return ClanCastleProbeOutcome::default();
    }

    let Some(cache) = TemplateMatcher::prepare_region_cache(img, region) else {
        return ClanCastleProbeOutcome {
            template_count: templates.len(),
            ..Default::default()
        };
    };

    let matcher = TemplateMatcher {
        min_confidence,
        scales: vec![1.0],
        ..Default::default()
    };
    let mut best: Option<ClanCastleMatch> = None;
    for (file_name, tmpl) in &templates {
        for m in matcher.find_all_region_cached(&cache, tmpl) {
            let (cx, cy) = m.center();
            if !is_inside_diamond(cx, cy, diamond) {
                continue;
            }
            if best.as_ref().map_or(true, |cur| m.confidence > cur.confidence) {
                best = Some(ClanCastleMatch {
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

    let mut near_miss: Option<ClanCastleNearMiss> = None;
    if best.is_none() {
        let probe = TemplateMatcher {
            min_confidence: 0.0,
            scales: vec![1.0],
            ..Default::default()
        };
        for (file_name, tmpl) in &templates {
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
                    near_miss = Some(ClanCastleNearMiss {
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
        let dbg_dir = xbemod_common::logs_path("village_crops");
        let _ = std::fs::create_dir_all(&dbg_dir);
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

    ClanCastleProbeOutcome {
        best,
        near_miss,
        template_count: templates.len(),
    }
}

pub async fn locate_clan_castle_with_probe(
    bot: &mut Bot,
    save_debug: bool,
) -> Result<ClanCastleProbeOutcome> {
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
            "locate_cc: requires MainKind::Normal, got {:?}",
            kind
        );
        return Ok(ClanCastleProbeOutcome::default());
    }
    let outcome = detect_clan_castle_with_probe_in_dir(
        &img,
        bot.village_diamond,
        Path::new(CLAN_CASTLE_TEMPLATES_DIR),
        CLAN_CASTLE_MIN_CONFIDENCE,
        save_debug,
        "locate_cc",
    );
    if let Some(ref h) = outcome.best {
        if bot.village_diamond.is_none() {
            bot.village_diamond = Some(h.diamond);
        }
        tracing::info!(
            "locate_cc: FOUND tmpl={} conf={:.2} pos=({},{})",
            h.template_name,
            h.confidence,
            h.center.0,
            h.center.1
        );
    } else if let Some(ref nm) = outcome.near_miss {
        tracing::info!(
            "locate_cc: NOT FOUND (near-miss: {} conf={:.2}@({},{}), {} tmpl)",
            nm.template_name,
            nm.confidence,
            nm.center.0,
            nm.center.1,
            outcome.template_count
        );
    } else {
        tracing::info!(
            "locate_cc: NOT FOUND ({} tmpl in {})",
            outcome.template_count,
            CLAN_CASTLE_TEMPLATES_DIR
        );
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use xbemod_vision::ImageBuf;

    fn write_textured_patch(img: &mut ImageBuf, x0: u32, y0: u32) {
        for y in y0..(y0 + 40) {
            for x in x0..(x0 + 40) {
                let r = (((x - x0) * 19 + (y - y0) * 7) % 256) as u8;
                let g = (((x - x0) * 31 + (y - y0) * 13) % 256) as u8;
                let b = (((x - x0) * 11 + (y - y0) * 23) % 256) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
    }

    #[test]
    fn detects_highest_confidence_cc_inside_diamond() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_hit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([15, 25, 15, 255]));
        write_textured_patch(&mut img, 500, 350);
        image::imageops::crop_imm(&img, 500, 350, 40, 40)
            .to_image()
            .save(tmp.join("castle_match.png"))
            .unwrap();
        let mut decoy = ImageBuf::from_pixel(40, 40, Rgba([200, 40, 200, 255]));
        decoy.put_pixel(10, 10, Rgba([10, 200, 10, 255]));
        decoy.save(tmp.join("castle_decoy.png")).unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.85,
            false,
            "test",
        );
        let hit = res.best.expect("castle_match.png should match");
        assert_eq!(hit.template_name, "castle_match.png");
        assert_eq!(res.template_count, 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skips_match_outside_diamond() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_out_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([15, 25, 15, 255]));
        // Inside bounding box (99..903, 59..672) but outside diamond polygon.
        write_textured_patch(&mut img, 100, 60);
        image::imageops::crop_imm(&img, 100, 60, 40, 40)
            .to_image()
            .save(tmp.join("castle_corner.png"))
            .unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.80,
            false,
            "test",
        );
        assert!(res.best.is_none());
        assert!(res.near_miss.is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reports_near_miss_when_below_threshold() {
        let tmp = std::env::temp_dir().join(format!("xbemod_cc_nm_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([20, 30, 20, 255]));
        write_textured_patch(&mut img, 500, 350);
        let mut tmpl = image::imageops::crop_imm(&img, 500, 350, 40, 40).to_image();
        for y in 0..20 {
            for x in 0..40 {
                tmpl.put_pixel(x, y, Rgba([128, 128, 128, 255]));
            }
        }
        tmpl.save(tmp.join("castle_partial.png")).unwrap();

        let res = detect_clan_castle_with_probe_in_dir(
            &img,
            Some((99, 903, 59, 672)),
            &tmp,
            0.99,
            false,
            "test",
        );
        assert!(res.best.is_none());
        let nm = res.near_miss.expect("near_miss should be recorded");
        assert_eq!(nm.template_name, "castle_partial.png");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}