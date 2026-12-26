//! Clan Capital district scenery measurement & camera centering using `pillar_837_516.png`
//! and `stone_649_97.png` (no zoom-out needed; computes live zoom + dynamic diamond).

use crate::bot::Bot;
use crate::control::sleep_control;
use crate::helpers::click::random_center_drag;
use crate::helpers::pixels::{draw_line, draw_rect, grab_screen};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;
use xbemod_vision::{Image, Match, Template, TemplateMatcher};

pub const CAPITAL_PILLAR_TEMPLATE: &str = "assets/templates/capital/pillar_837_516.png";
pub const CAPITAL_PEAK_PILLAR_TEMPLATE: &str = "assets/templates/capital/capitalpeak_pillar_890_532.png";
pub const CAPITAL_PEAK_DEFAULT_PILLAR_REF: (i32, i32) = (890, 532);
/// Reference diamond `(left, right, top, bottom)` when Capital Peak pillar is at `(890, 532)`.
pub const CAPITAL_PEAK_REF_DIAMOND: (i32, i32, i32, i32) = (95, 1006, -11, 674);
pub const CAPITAL_STONE_TEMPLATE: &str = "assets/templates/capital/stone_649_97.png";

pub const CAPITAL_REF_DISTANCE: f32 = 448.17;
/// Reference diamond `(left, right, top, bottom)` when pillar is at `(837, 516)` and stone at `(649, 97)`.
pub const CAPITAL_REF_DIAMOND: (i32, i32, i32, i32) = (30, 985, -49, 663);
pub const CAPITAL_DEFAULT_PILLAR_REF: (i32, i32) = (837, 516);
pub const CAPITAL_DEFAULT_STONE_REF: (i32, i32) = (649, 97);

/// Parse reference coordinates from filenames like `pillar_837_516.png` or `stone_649_97.png`.
pub fn parse_ref_coords_from_filename(path: &str) -> Option<(i32, i32)> {
    let stem = Path::new(path).file_stem()?.to_str()?;
    let parts: Vec<&str> = stem.split('_').collect();
    if parts.len() < 3 {
        return None;
    }
    let x = parts[parts.len() - 2].parse::<i32>().ok()?;
    let y = parts[parts.len() - 1].parse::<i32>().ok()?;
    Some((x, y))
}

#[derive(Debug, Clone)]
pub struct CapitalSceneryResult {
    pub pillar: Option<Match>,
    pub stone: Option<Match>,
    pub pillar_ref: (i32, i32),
    pub stone_ref: (i32, i32),
    pub distance: Option<f32>,
    pub zoom: f32,
    /// Drag delta `(dx, dy)` needed to move `pillar` back to `pillar_ref`.
    pub delta: Option<(i32, i32)>,
    /// Live diamond `(left, right, top, bottom)` adjusted for camera shift & zoom.
    pub diamond: (i32, i32, i32, i32),
    pub measured: bool,
}

fn find_anchor(img: &Image, path_str: &str, region: (i32, i32, i32, i32), min_conf: f32) -> Option<Match> {
    let path = Path::new(path_str);
    if !xbemod_vision::assets::exists(path) {
        return None;
    }
    let tmpl = Template::load(path).ok()?;
    let matcher = TemplateMatcher {
        min_confidence: min_conf,
        scales: vec![0.88, 0.94, 1.0, 1.06, 1.12],
        ..Default::default()
    };
    matcher.find_best_region(img, &tmpl, region)
}

/// Compute dynamic diamond `(left, right, top, bottom)` anchored at live `pillar` `(px, py)` and `zoom`
/// using the supplied `ref_diamond`.
pub fn compute_capital_diamond_with_ref(
    pillar_pos: (i32, i32),
    pillar_ref: (i32, i32),
    ref_diamond: (i32, i32, i32, i32),
    zoom: f32,
) -> (i32, i32, i32, i32) {
    let (px, py) = pillar_pos;
    let (rx, ry) = pillar_ref;
    let (rl, rr, rt, rb) = ref_diamond;
    let left = px + (((rl - rx) as f32) * zoom).round() as i32;
    let right = px + (((rr - rx) as f32) * zoom).round() as i32;
    let top = py + (((rt - ry) as f32) * zoom).round() as i32;
    let bottom = py + (((rb - ry) as f32) * zoom).round() as i32;
    (left, right, top, bottom)
}

/// Compute dynamic diamond `(left, right, top, bottom)` anchored at live `pillar` `(px, py)` and `zoom`.
pub fn compute_capital_diamond(
    pillar_pos: (i32, i32),
    pillar_ref: (i32, i32),
    zoom: f32,
) -> (i32, i32, i32, i32) {
    compute_capital_diamond_with_ref(pillar_pos, pillar_ref, CAPITAL_REF_DIAMOND, zoom)
}

/// Measure Clan Capital district scenery using `pillar_837_516.png` and `stone_649_97.png`.
pub fn measure_capital_scenery(img: &Image) -> CapitalSceneryResult {
    let (iw, ih) = (img.width() as i32, img.height() as i32);

    // Try Capital Peak pillar first (single-anchor; Capital Peak top-right stone varies by level)
    let cp_ref = parse_ref_coords_from_filename(CAPITAL_PEAK_PILLAR_TEMPLATE)
        .unwrap_or(CAPITAL_PEAK_DEFAULT_PILLAR_REF);
    let cp_roi = (450.min(iw), 240.min(ih), iw, ih);
    if let Some(cp_match) = find_anchor(img, CAPITAL_PEAK_PILLAR_TEMPLATE, cp_roi, 0.76) {
        let (px, py) = cp_match.center();
        let diamond = compute_capital_diamond_with_ref((px, py), cp_ref, CAPITAL_PEAK_REF_DIAMOND, 1.0);
        return CapitalSceneryResult {
            pillar: Some(cp_match),
            stone: None,
            pillar_ref: cp_ref,
            stone_ref: (0, 0),
            distance: None,
            zoom: 1.0,
            delta: Some((cp_ref.0 - px, cp_ref.1 - py)),
            diamond,
            measured: true,
        };
    }

    let pillar_ref = parse_ref_coords_from_filename(CAPITAL_PILLAR_TEMPLATE)
        .unwrap_or(CAPITAL_DEFAULT_PILLAR_REF);
    let stone_ref = parse_ref_coords_from_filename(CAPITAL_STONE_TEMPLATE)
        .unwrap_or(CAPITAL_DEFAULT_STONE_REF);

    let pillar_roi = (300.min(iw), 200.min(ih), iw, ih);
    let stone_roi = (300.min(iw), 0, iw, (ih * 2 / 3).min(ih));

    let pillar = find_anchor(img, CAPITAL_PILLAR_TEMPLATE, pillar_roi, 0.76);
    let stone = find_anchor(img, CAPITAL_STONE_TEMPLATE, stone_roi, 0.76);

    match (&pillar, &stone) {
        (Some(p), Some(s)) => {
            let (px, py) = p.center();
            let (sx, sy) = s.center();
            let dx_ps = (px - sx) as f32;
            let dy_ps = (py - sy) as f32;
            let dist = (dx_ps * dx_ps + dy_ps * dy_ps).sqrt();
            let zoom = (dist / CAPITAL_REF_DISTANCE).clamp(0.6, 1.8);
            let diamond = compute_capital_diamond((px, py), pillar_ref, zoom);
            CapitalSceneryResult {
                pillar,
                stone,
                pillar_ref,
                stone_ref,
                distance: Some(dist),
                zoom,
                delta: Some((pillar_ref.0 - px, pillar_ref.1 - py)),
                diamond,
                measured: true,
            }
        }
        (Some(p), None) => {
            let (px, py) = p.center();
            let diamond = compute_capital_diamond((px, py), pillar_ref, 1.0);
            CapitalSceneryResult {
                pillar,
                stone,
                pillar_ref,
                stone_ref,
                distance: None,
                zoom: 1.0,
                delta: Some((pillar_ref.0 - px, pillar_ref.1 - py)),
                diamond,
                measured: true,
            }
        }
        _ => CapitalSceneryResult {
            pillar,
            stone,
            pillar_ref,
            stone_ref,
            distance: None,
            zoom: 1.0,
            delta: None,
            diamond: CAPITAL_REF_DIAMOND,
            measured: false,
        },
    }
}

/// Center Clan Capital district camera using `pillar_837_516.png` (without zoom-out).
pub async fn center_capital_camera(
    bot: &mut Bot,
    tol: i32,
    max_iters: usize,
) -> Result<(Image, CapitalSceneryResult)> {
    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    let mut res = measure_capital_scenery(&screen);

    for iter in 1..=max_iters {
        let Some((dx, dy)) = res.delta else {
            tracing::warn!("Capital Scenery: pillar belum ketemu (iter {}/{}), pakai diamond default", iter, max_iters);
            break;
        };
        let (pinfo, pconf) = res
            .pillar
            .as_ref()
            .map(|m| (m.center(), m.confidence))
            .unwrap_or(((0, 0), 0.0));
        if dx.abs() <= tol && dy.abs() <= tol {
            tracing::info!(
                "Capital Scenery: CENTER OK (iter {}/{}) ref={:?} pillar={:?} conf={:.3} stone={} zoom={:.3} delta=({},{}) diamond={:?}",
                iter,
                max_iters,
                res.pillar_ref,
                pinfo,
                pconf,
                res.stone.is_some(),
                res.zoom,
                dx,
                dy,
                res.diamond
            );
            break;
        }
        let cdx = dx.clamp(-240, 240);
        let cdy = dy.clamp(-220, 220);
        tracing::info!(
            "Capital Scenery: pan kamera (iter {}/{}) ref={:?} pillar={:?} conf={:.3} stone={} delta=({},{}) -> drag ({},{}) zoom={:.3}",
            iter,
            max_iters,
            res.pillar_ref,
            pinfo,
            pconf,
            res.stone.is_some(),
            dx,
            dy,
            cdx,
            cdy,
            res.zoom
        );
        random_center_drag(&*bot.emulator, cdx, cdy, screen.width(), screen.height()).await;
        sleep_control(Duration::from_millis(500)).await?;
        screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
        res = measure_capital_scenery(&screen);
    }

    Ok((screen, res))
}

/// Draw the live Capital diamond (`left, top, right, bottom`) and anchor matches onto `overlay`.
pub fn draw_capital_scenery_overlay(overlay: &mut Image, res: &CapitalSceneryResult) {
    let (l, r, t, b) = res.diamond;
    let cx = (l + r) / 2;
    let cy = (t + b) / 2;
    let dcol = (255, 0, 255, 255);
    draw_line(overlay, (l, cy), (cx, t), dcol, 2);
    draw_line(overlay, (cx, t), (r, cy), dcol, 2);
    draw_line(overlay, (r, cy), (cx, b), dcol, 2);
    draw_line(overlay, (cx, b), (l, cy), dcol, 2);

    if let Some(p) = &res.pillar {
        draw_rect(overlay, p.x, p.y, p.w, p.h, (0, 255, 0, 255), 2);
    }
    if let Some(s) = &res.stone {
        draw_rect(overlay, s.x, s.y, s.w, s.h, (0, 220, 255, 255), 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_capital_anchor_coords_and_computes_ref_diamond() {
        assert_eq!(parse_ref_coords_from_filename(CAPITAL_PILLAR_TEMPLATE), Some((837, 516)));
        assert_eq!(parse_ref_coords_from_filename(CAPITAL_STONE_TEMPLATE), Some((649, 97)));
        let d_ref = compute_capital_diamond((837, 516), (837, 516), 1.0);
        assert_eq!(d_ref, CAPITAL_REF_DIAMOND);
        let d_shift = compute_capital_diamond((787, 506), (837, 516), 1.0);
        assert_eq!(d_shift, (-20, 935, -59, 653));
        let dist = (((693 - 649) as f32).powi(2) + ((543 - 97) as f32).powi(2)).sqrt();
        assert!((dist - CAPITAL_REF_DISTANCE).abs() < 0.05);

        assert_eq!(parse_ref_coords_from_filename(CAPITAL_PEAK_PILLAR_TEMPLATE), Some((890, 532)));
        let cp_ref = compute_capital_diamond_with_ref((890, 532), (890, 532), CAPITAL_PEAK_REF_DIAMOND, 1.0);
        assert_eq!(cp_ref, CAPITAL_PEAK_REF_DIAMOND);
        let cp_shift = compute_capital_diamond_with_ref((840, 522), (890, 532), CAPITAL_PEAK_REF_DIAMOND, 1.0);
        assert_eq!(cp_shift, (45, 956, -21, 664));
    }
}