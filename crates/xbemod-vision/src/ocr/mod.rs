//! Symbol-based OCR engine.
//!
//! Works like ImgLoc DoOCR: capture text region, segment into characters,
//! match each against per-font symbol templates. Falls back to ML (ONNX)
//! when symbol confidence is low.

use crate::{Image, ImageBuf, Rect};
use xbemod_common::{Result, XbeModError};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// OCR result with recognized text and average confidence.
#[derive(Debug, Clone)]
pub struct OcrResult {
    pub text: String,
    pub confidence: f32,
    pub char_results: Vec<CharResult>,
}

/// Result for a single recognized character.
#[derive(Debug, Clone)]
pub struct CharResult {
    pub ch: char,
    pub template_name: String,
    pub confidence: f32,
    pub bbox: Rect,
}

/// Per-font symbol definitions.
pub struct FontSymbols {
    pub symbols: HashMap<char, Vec<Template>>,
    pub char_width_range: (u32, u32),
    pub char_height_range: (u32, u32),
    pub baseline_offset: i32,
}

/// A template for a single character glyph.
#[derive(Debug, Clone)]
pub struct Template {
    pub image: ImageBuf,
    pub scale: f32,
    pub filename: String,
}

/// Segments text regions into character bounding boxes.
pub struct TextSegmenter;

impl TextSegmenter {
    pub fn new() -> Self {
        Self
    }

    pub fn segment_line(&self, image: &Image) -> Vec<(Rect, ImageBuf)> {
        let gray = image::imageops::grayscale(image);
        let (w, h) = gray.dimensions();

        let mut col_dark = vec![0u32; w as usize];
        for y in 0..h {
            for x in 0..w {
                if gray.get_pixel(x, y).0[0] < 128 {
                    col_dark[x as usize] += 1;
                }
            }
        }

        let mut regions: Vec<(Rect, ImageBuf)> = Vec::new();
        let mut in_char = false;
        let mut start = 0;
        for x in 0..w {
            if col_dark[x as usize] > 0 && !in_char {
                in_char = true;
                start = x;
            } else if col_dark[x as usize] == 0 && in_char {
                in_char = false;
                let end = x;
                let region = image::imageops::crop_imm(image, start, 0, end - start, h).to_image();
                regions.push(((start as i32, 0, end - start, h), region));
            }
        }
        if in_char {
            let end = w;
            let region = image::imageops::crop_imm(image, start, 0, end - start, h).to_image();
            regions.push(((start as i32, 0, end - start, h), region));
        }

        regions
    }

    pub fn segment_multi_line(&self, image: &Image) -> Vec<Vec<(Rect, ImageBuf)>> {
        let gray = image::imageops::grayscale(image);
        let (w, h) = gray.dimensions();

        let mut row_dark = vec![0u32; h as usize];
        for y in 0..h {
            for x in 0..w {
                if gray.get_pixel(x, y).0[0] < 128 {
                    row_dark[y as usize] += 1;
                }
            }
        }

        let mut lines: Vec<Vec<(Rect, ImageBuf)>> = Vec::new();
        let mut in_line = false;
        let mut start = 0;
        for y in 0..h {
            if row_dark[y as usize] > 0 && !in_line {
                in_line = true;
                start = y;
            } else if row_dark[y as usize] == 0 && in_line {
                in_line = false;
                let end = y;
                let line_img = image::imageops::crop_imm(image, 0, start, w, end - start).to_image();
                let chars = self.segment_line(&line_img);
                let chars: Vec<(Rect, ImageBuf)> = chars
                    .into_iter()
                    .map(|((x, _, wd, ht), img)| ((x, start as i32, wd, ht), img))
                    .collect();
                lines.push(chars);
            }
        }
        if in_line {
            let end = h;
            let line_img = image::imageops::crop_imm(image, 0, start, w, end - start).to_image();
            let chars = self.segment_line(&line_img);
            let chars: Vec<(Rect, ImageBuf)> = chars
                .into_iter()
                .map(|((x, _, wd, ht), img)| ((x, start as i32, wd, ht), img))
                .collect();
            lines.push(chars);
        }

        lines
    }
}

impl Default for TextSegmenter {
    fn default() -> Self {
        Self::new()
    }
}

/// Symbol-based OCR engine.
pub struct SymbolOcr {
	pub fonts: HashMap<String, FontSymbols>,
	pub segmenter: TextSegmenter,
	pub min_confidence: f32,
	/// Invert template glyphs before matching (for dark-on-light captures).
	pub invert: bool,
}

impl SymbolOcr {
	pub fn new() -> Self {
		Self {
			fonts: HashMap::new(),
			segmenter: TextSegmenter::new(),
			min_confidence: 0.80,
			invert: false,
		}
	}

    /// Load every font subdirectory inside `base_dir` (e.g. `assets/ocr_symbols`).
    pub fn load_fonts_dir(&mut self, base_dir: &std::path::Path) -> Result<usize> {
        if !crate::assets::is_dir(base_dir) {
            return Err(XbeModError::NotFound(format!(
                "ocr_symbols directory not found: {}",
                base_dir.display()
            )));
        }
        let mut count = 0usize;
        for (name, path) in crate::assets::list_subdirs(base_dir)? {
            self.load_font(&name, &path)?;
            count += 1;
        }
        Ok(count)
    }

    pub fn load_font(
        &mut self,
        name: &str,
        dir: &std::path::Path,
    ) -> Result<()> {
        if !crate::assets::is_dir(dir) {
            return Err(XbeModError::NotFound(format!(
                "font directory not found: {}",
                dir.display()
            )));
        }

        let mut symbols: HashMap<char, Vec<Template>> = HashMap::new();
        let mut widths = Vec::new();
        let mut heights = Vec::new();

        let mut files = crate::assets::list_files(dir)?;
        files.sort();
        for path in files {
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let ch = parse_symbol_char(stem);
            let img = crate::assets::load_image(&path)?;
            // Tight-crop to the glyph bounding box (bright pixels on dark bg).
            let img = tight_crop_bright(&img);
            let (w, h) = img.dimensions();
            widths.push(w);
            heights.push(h);
            let tmpl = Template { image: img, scale: 1.0, filename: fname };
            symbols.entry(ch).or_default().push(tmpl);
        }

        let char_width_range = if widths.is_empty() {
            (0, 0)
        } else {
            (widths.iter().min().copied().unwrap_or(0), widths.iter().max().copied().unwrap_or(0))
        };
        let char_height_range = if heights.is_empty() {
            (0, 0)
        } else {
            (heights.iter().min().copied().unwrap_or(0), heights.iter().max().copied().unwrap_or(0))
        };

        if let Some(l_list) = symbols.get(&'l') {
            let _dims: Vec<String> = l_list
                .iter()
                .map(|t| format!("{}x{}", t.image.width(), t.image.height()))
                .collect(); 
        } 

        self.fonts.insert(
            name.to_string(),
            FontSymbols {
                symbols,
                char_width_range,
                char_height_range,
                baseline_offset: 0,
            },
        );

        Ok(())
    }

    /// Recognize text using segmentation + Zero-Normalized Cross-Correlation.
    ///
    /// 1. Binarize the image (text = 1, background = 0).
    /// 2. Vertical projection to find character bounding boxes.
    /// 3. For each segment, match against all templates using ZNCC.
    /// 4. Pick the template with the highest ZNCC score per segment.
pub fn recognize(&self, image: &Image, font_name: &str) -> Result<OcrResult> {
		let font = self
            .fonts
            .get(font_name)
            .ok_or_else(|| XbeModError::NotFound(format!("font '{}' not loaded", font_name)))?;

        // Work in the same polarity as templates: bright text on dark bg.
        let img = if self.invert { invert_image(image) } else { image.clone() };
        let gray = max_channel_gray(&img);
        let (rw, rh) = gray.dimensions();

        // Binarize: bright (>=230) = text (1), dark = background (0).
        let bin = binarize_high(&gray);

        // Vertical projection: count text pixels per column.
        let mut col_sum = vec![0u32; rw as usize];
        for x in 0..rw as usize {
            let mut cnt = 0u32;
            for y in 0..rh as usize {
                if bin.get_pixel(x as u32, y as u32).0[0] >= 128 {
                    cnt += 1;
                }
            }
            col_sum[x] = cnt;
        }

        // Segment: find [x_start, x_end] ranges where col_sum > 0.
        let mut segments: Vec<(i32, u32)> = Vec::new(); // (x_start, width)
        let mut in_char = false;
        let mut start = 0usize;
        for x in 0..=rw as usize {
            let has_text = x < rw as usize && col_sum[x] > 0;
            if has_text && !in_char {
                in_char = true;
                start = x;
            } else if !has_text && in_char {
                in_char = false;
                let end = x;
                if end > start {
                    segments.push((start as i32, (end - start) as u32));
                }
            }
        }

        // Precompute binarized templates in deterministic char + filename order.
        let mut sym_entries: Vec<(char, &Vec<Template>)> =
            font.symbols.iter().map(|(&ch, list)| (ch, list)).collect();
        sym_entries.sort_by_key(|(ch, _)| *ch);
        let mut tmpls: Vec<(char, image::GrayImage, String)> = Vec::new();
        for (ch, list) in sym_entries {
            for t in list {
                let tg = binarize_high(&max_channel_gray(&t.image));
                tmpls.push((ch, tg, t.filename.clone()));
            }
        }

        let ocr_dbg = xbemod_common::debug_flags().is_ocr();
        let mut text = String::new();
        let mut char_results = Vec::new();
        let mut debug_segs: Vec<OcrDebugSeg> = Vec::new();
        let mut total_conf = 0.0f32;

        for (sx, sw) in &segments {
            let (sx, sw) = (*sx, *sw);
            if sw == 0 || sw > rw {
                continue;
            }
            // Extract segment as binary and measure active vertical bounds + fg pixel count.
            let seg = image::imageops::crop_imm(&bin, sx as u32, 0, sw, rh).to_image();
            let mut seg_min_y = rh;
            let mut seg_max_y = 0u32;
            let mut seg_fg = 0u32;
            for yy in 0..rh {
                for xx in 0..sw {
                    if seg.get_pixel(xx, yy).0[0] >= 128 {
                        seg_fg += 1;
                        seg_min_y = seg_min_y.min(yy);
                        seg_max_y = seg_max_y.max(yy);
                    }
                }
            }
            let seg_active_h = if seg_fg > 0 { seg_max_y - seg_min_y + 1 } else { rh };

            let mut candidates: Vec<(char, u32, u32, f32, f32, String)> = Vec::new(); // (ch, tw, th, zncc, iou, fname)
            for (ch, tg, tfile) in &tmpls {
                let (tw, th) = tg.dimensions();
                if tw == 0 || th == 0 || tw > sw + 2 || sw > tw + 2 || th > rh + 2 {
                    continue;
                }
                let mut tg_fg = 0u32;
                for yy in 0..th {
                    for xx in 0..tw {
                        if tg.get_pixel(xx, yy).0[0] >= 128 {
                            tg_fg += 1;
                        }
                    }
                }
                let is_solid_tmpl = tg_fg == tw * th;
                let max_x_shift = if tw > sw { tw - sw } else { sw - tw };
                let mut best_zncc = f32::MIN;
                let mut best_iou = 0.0f32;
                for x_shift in 0..=max_x_shift {
                    let padded;
                    let (seg_use, ox): (&image::GrayImage, u32) = if tw > sw || th > rh {
                        let pad_x = if tw > sw { x_shift } else { 0 };
                        let ox_in_padded = if tw > sw { 0 } else { x_shift };
                        padded = pad_to_black_at(&seg, sw.max(tw), rh.max(th), pad_x, 0);
                        (&padded, ox_in_padded)
                    } else {
                        (&seg, x_shift)
                    };
                    let seg_h = seg_use.height();
                    for y in 0..=(seg_h - th) {
                        let mut inter = 0u32;
                        for ty in 0..th {
                            for tx in 0..tw {
                                if seg_use.get_pixel(ox + tx, y as u32 + ty).0[0] >= 128
                                    && tg.get_pixel(tx, ty).0[0] >= 128
                                {
                                    inter += 1;
                                }
                            }
                        }
                        let union = seg_fg + tg_fg - inter;
                        let iou = if union > 0 { inter as f32 / union as f32 } else { 0.0 };
                        let score = if is_solid_tmpl {
                            // Template solid penuh (mis. 'l', 'I', '-') punya var_b == 0 di ZNCC;
                            // gunakan IoU agar tidak selalu mengembalikan 0.0.
                            iou
                        } else {
                            zncc(seg_use, tg, ox, y as u32)
                        };
                        if score > best_zncc || ((score - best_zncc).abs() <= 1e-4 && iou > best_iou) {
                            best_zncc = score;
                            best_iou = iou;
                        }
                    }
                }
                candidates.push((*ch, tw, th, best_zncc, best_iou, tfile.clone()));
            }

            candidates.sort_by_key(|c| {
                let z = if c.3.is_finite() { c.3.clamp(-1.0, 1.0) } else { -1.0 };
                let z_bucket = (z * 100.0).round() as i32;
                let h_diff = (c.2 as i32 - seg_active_h as i32).abs();
                let iou_pts = (c.4.clamp(0.0, 1.0) * 1000.0).round() as i32 - h_diff * 50;
                let z_exact = (z * 10000.0).round() as i32;
                std::cmp::Reverse((z_bucket, iou_pts, z_exact))
            });

            let matched_direct = candidates
                .first()
                .filter(|c| c.3.clamp(0.0, 1.0) >= self.min_confidence)
                .map(|c| (c.0, c.3.clamp(0.0, 1.0), c.5.clone()));

            if let Some((ch, conf, fname)) = matched_direct {
                if ocr_dbg {
                    let top_score = candidates[0].3;
                    let ties: Vec<String> = candidates
                        .iter()
                        .skip(1)
                        .filter(|c| c.0 != ch && (top_score - c.3) <= 0.005)
                        .map(|c| format!("'{}'[{}]={:.3}(iou={:.2})", c.0, c.5, c.3, c.4))
                        .collect();
                    if !ties.is_empty() {
                        tracing::info!(
                            "[OCR-TIE] font={} winner='{}'[{}]={:.3}(iou={:.2}) at x={} tied=[{}]",
                            font_name, ch, fname, top_score, candidates[0].4, sx, ties.join(", ")
                        );
                    }
                }
                let bbox = (sx, 0, sw, rh);
                text.push(ch);
                char_results.push(CharResult {
                    ch,
                    template_name: fname,
                    confidence: conf,
                    bbox,
                });
                if ocr_dbg {
                    debug_segs.push(OcrDebugSeg::Match { bbox, ch, conf });
                }
                total_conf += conf;
            } else if let Some(split_hits) =
                match_connected_components(&seg, sx, &tmpls, self.min_confidence)
            {
                for cr in split_hits {
                    text.push(cr.ch);
                    total_conf += cr.confidence;
                    if ocr_dbg {
                        debug_segs.push(OcrDebugSeg::Split {
                            bbox: cr.bbox,
                            ch: cr.ch,
                            conf: cr.confidence,
                        });
                    }
                    char_results.push(cr);
                }
            } else {
                text.push('?');
                if ocr_dbg {
                    debug_segs.push(OcrDebugSeg::Miss {
                        bbox: (sx, 0, sw, rh),
                    });
                }
            }
        }

        let confidence = if !char_results.is_empty() {
            total_conf / char_results.len() as f32
        } else {
            0.0
        };

        if ocr_dbg {
            let min_char_conf = char_results
                .iter()
                .map(|c| c.confidence)
                .fold(f32::INFINITY, f32::min);
            let min_char_conf = if min_char_conf.is_finite() {
                min_char_conf
            } else {
                0.0
            };
            let detail: Vec<String> = char_results
                .iter()
                .map(|c| format!("'{}'[{}]@({},{},{},{})={:.2}", c.ch, c.template_name, c.bbox.0, c.bbox.1, c.bbox.2, c.bbox.3, c.confidence))
                .collect();
            let saved = save_ocr_debug_bundle(
                image,
                &bin,
                font_name,
                self.invert,
                self.min_confidence,
                &text,
                &char_results,
                &debug_segs,
            );
            let dir_note = match &saved {
                Some((seq, status, dir, cached)) => {
                    let suffix = if *cached { " (cached)" } else { "" };
                    format!(" #{:04} [{}] dir={}{}", seq, status, dir.display(), suffix)
                }
                None => String::new(),
            };
            tracing::info!(
                "[OCR]{} font={} {}x{} segs={} text={:?} conf={:.3}(min={:.2}) min_conf={:.2} chars=[{}]",
                dir_note,
                font_name,
                rw,
                rh,
                segments.len(),
                text,
                confidence,
                min_char_conf,
                self.min_confidence,
                detail.join(", ")
            );
        }

        Ok(OcrResult {
            text,
            confidence,
            char_results,
        })
    }


}

impl Default for SymbolOcr {
    fn default() -> Self {
        Self::new()
    }
}

/// Match 2D 8-connected foreground components inside a merged segment (e.g. X-overlapping "74"
/// or a digit + stray dot). Returns Some only when all >=6px components match above min_conf.
fn match_connected_components(
    seg: &image::GrayImage,
    seg_x: i32,
    tmpls: &[(char, image::GrayImage, String)],
    min_conf: f32,
) -> Option<Vec<CharResult>> {
    let (sw, sh) = seg.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let mut visited = vec![false; (sw * sh) as usize];
    let mut stack = Vec::new();
    let mut comps: Vec<(u32, u32, u32, u32, Vec<(u32, u32)>)> = Vec::new();

    for sy in 0..sh {
        for sx in 0..sw {
            let sidx = (sy * sw + sx) as usize;
            if seg.get_pixel(sx, sy).0[0] < 128 || visited[sidx] {
                continue;
            }
            visited[sidx] = true;
            stack.clear();
            stack.push((sx, sy));
            let mut pixels = Vec::new();
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (sx, sx, sy, sy);
            while let Some((cx, cy)) = stack.pop() {
                pixels.push((cx, cy));
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(sw - 1);
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(sh - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = (ny * sw + nx) as usize;
                        if seg.get_pixel(nx, ny).0[0] >= 128 && !visited[nidx] {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            if pixels.len() >= 6 {
                comps.push((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1, pixels));
            }
        }
    }

    if comps.is_empty() {
        return None;
    }
    comps.sort_by_key(|c| c.0);

    let mut out = Vec::with_capacity(comps.len());
    for (min_x, min_y, cw, ch, pixels) in comps {
        let comp_fg = pixels.len() as u32;
        let mut sub = image::GrayImage::from_pixel(cw, ch, image::Luma([0u8]));
        for (px, py) in pixels {
            sub.put_pixel(px - min_x, py - min_y, image::Luma([255u8]));
        }

        let mut best: Option<(char, f32, &str)> = None;
        for (tch, tg, tfile) in tmpls {
            let (tw, th) = tg.dimensions();
            if tw == 0 || th == 0 || tw > cw + 2 || th > ch + 2 {
                continue;
            }
            let mut tg_fg = 0u32;
            for yy in 0..th {
                for xx in 0..tw {
                    if tg.get_pixel(xx, yy).0[0] >= 128 {
                        tg_fg += 1;
                    }
                }
            }
            let is_solid_tmpl = tg_fg == tw * th;
            let padded;
            let sub_use: &image::GrayImage = if tw > cw || th > ch {
                padded = pad_to_black(&sub, cw.max(tw), ch.max(th));
                &padded
            } else {
                &sub
            };
            let max_oy = sub_use.height().saturating_sub(th);
            let max_ox = sub_use.width().saturating_sub(tw);
            for oy in 0..=max_oy {
                for ox in 0..=max_ox {
                    let score = if is_solid_tmpl {
                        let mut inter = 0u32;
                        for ty in 0..th {
                            for tx in 0..tw {
                                if sub_use.get_pixel(ox + tx, oy + ty).0[0] >= 128
                                    && tg.get_pixel(tx, ty).0[0] >= 128
                                {
                                    inter += 1;
                                }
                            }
                        }
                        let union = comp_fg + tg_fg - inter;
                        if union > 0 { inter as f32 / union as f32 } else { 0.0 }
                    } else {
                        zncc(sub_use, tg, ox, oy)
                    };
                    if best.map_or(true, |(_, bs, _)| score > bs) {
                        best = Some((*tch, score, tfile.as_str()));
                    }
                }
            }
        }

        let (bch, bscore, bfile) = best?;
        let conf = bscore.clamp(0.0, 1.0);
        if conf < min_conf {
            return None;
        }
        out.push(CharResult {
            ch: bch,
            template_name: bfile.to_string(),
            confidence: conf,
            bbox: (seg_x + min_x as i32, min_y as i32, cw, ch),
        });
    }
    Some(out)
}

/// Zero-Normalized Cross-Correlation between a segment and a template.
///
/// Both images are binary (0 or 255). The template is placed at (ox, oy) within
/// the segment. Returns a score in [-1, 1] where 1 = perfect match.
fn zncc(seg: &image::GrayImage, tmpl: &image::GrayImage, ox: u32, oy: u32) -> f32 {
    let (tw, th) = tmpl.dimensions();
    let (sw, sh) = seg.dimensions();
    if tw == 0 || th == 0 || ox + tw > sw || oy + th > sh {
        return f32::MIN;
    }
    let n = (tw * th) as f32;
    let mut sum_a = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut sum_aa = 0.0f32;
    let mut sum_bb = 0.0f32;
    let mut sum_ab = 0.0f32;
    for ty in 0..th {
        for tx in 0..tw {
            let va = seg.get_pixel(ox + tx, oy + ty).0[0] as f32;
            let vb = tmpl.get_pixel(tx, ty).0[0] as f32;
            sum_a += va;
            sum_b += vb;
            sum_aa += va * va;
            sum_bb += vb * vb;
            sum_ab += va * vb;
        }
    }
    let mean_a = sum_a / n;
    let mean_b = sum_b / n;
    let cov = sum_ab - n * mean_a * mean_b;
    let var_a = sum_aa - n * mean_a * mean_a;
    let var_b = sum_bb - n * mean_b * mean_b;
    let denom = (var_a * var_b).max(0.0).sqrt();
    if denom < 1e-6 {
        return 0.0;
    }
    (cov / denom).clamp(-1.0, 1.0)
}

/// Invert an RGBA image (255 - channel).
fn invert_image(img: &Image) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::new(w, h);
    for (x, y, p) in img.enumerate_pixels() {
        out.put_pixel(x, y, image::Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]));
    }
    out
}

/// Pad a grayscale image with black (0) to at least `w` x `h`, placing `img` at `(ox, oy)`.
fn pad_to_black_at(
    img: &image::GrayImage,
    w: u32,
    h: u32,
    ox: u32,
    oy: u32,
) -> image::GrayImage {
    let (iw, ih) = img.dimensions();
    let (nw, nh) = (iw.max(w), ih.max(h));
    let mut out = image::GrayImage::from_pixel(nw, nh, image::Luma([0u8]));
    image::imageops::replace(&mut out, img, ox as i64, oy as i64);
    out
}

/// Pad a grayscale image with black (0) to at least `w` x `h`.
fn pad_to_black(img: &image::GrayImage, w: u32, h: u32) -> image::GrayImage {
    pad_to_black_at(img, w, h, 0, 0)
}

/// Grayscale via max(R,G,B) — reads both white and bright-green text.
fn max_channel_gray(img: &Image) -> image::GrayImage {
    let (w, h) = img.dimensions();
    let mut out = image::GrayImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels() {
        let v = p[0].max(p[1]).max(p[2]);
        out.put_pixel(x, y, image::Luma([v]));
    }
    out
}

/// Binarize a grayscale image (gray >= 230 -> 255, else 0).
fn binarize_high(img: &image::GrayImage) -> image::GrayImage {
    let (w, h) = img.dimensions();
    let mut out = image::GrayImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let v = if img.get_pixel(x, y).0[0] >= 230 { 255u8 } else { 0u8 };
            out.put_pixel(x, y, image::Luma([v]));
        }
    }
    out
}

/// Crop an image to the bounding box of bright pixels (max channel >= 230).
fn tight_crop_bright(img: &Image) -> ImageBuf {
    let (w, h) = img.dimensions();
    let gray = max_channel_gray(img);
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if gray.get_pixel(x, y).0[0] >= 230 {
                found = true;
                if x < min_x { min_x = x; }
                if y < min_y { min_y = y; }
                if x > max_x { max_x = x; }
                if y > max_y { max_y = y; }
            }
        }
    }
    if !found {
        return img.clone();
    }
    image::imageops::crop_imm(img, min_x, min_y, max_x - min_x + 1, max_y - min_y + 1).to_image()
}

/// Parse symbol char from filename stem.
/// Supports: `image_X` / `image_UP_X` (legacy), and `a` / `a+` / `a+_2` (new; `+` = uppercase).
fn parse_symbol_char(stem: &str) -> char {
    if let Some(s) = stem.strip_prefix("image_") {
        let s = s.strip_prefix("UP_").unwrap_or(s);
        return s.chars().next().unwrap_or('_');
    }
    let s = stem;
    let first = s.chars().next().unwrap_or('_');
    if s.chars().nth(1) == Some('+') {
        first.to_ascii_uppercase()
    } else {
        first
    }
}

/// Segment bright text (`max(R, G, B) >= threshold`, e.g. `230`) into tight-cropped
/// white-on-black RGBA character PNGs for building `assets/ocr_symbols/<font>` templates.
pub fn extract_glyph_crops(
    image: &Image,
    out_dir: &std::path::Path,
    prefix: &str,
    threshold: u8,
) -> Result<usize> {
    let gray = max_channel_gray(image);
    let (w, h) = gray.dimensions();
    if w == 0 || h == 0 {
        return Ok(0);
    }

    // 1. Detect horizontal text lines (height >= 6)
    let mut rows: Vec<(u32, u32)> = Vec::new();
    let mut in_row = false;
    let mut y_start = 0u32;
    for y in 0..=h {
        let active = y < h && (0..w).any(|x| gray.get_pixel(x, y).0[0] >= threshold);
        if active && !in_row {
            in_row = true;
            y_start = y;
        } else if !active && in_row {
            in_row = false;
            if y - y_start >= 6 {
                rows.push((y_start, y));
            }
        }
    }
    if rows.is_empty() {
        return Ok(0);
    }

    std::fs::create_dir_all(out_dir).map_err(XbeModError::Io)?;
    let mut idx = 0usize;

    // 2. Segment characters left -> right inside each row (width >= 2)
    for (r_idx, (ry1, ry2)) in rows.into_iter().enumerate() {
        let rh = ry2 - ry1;
        let mut in_char = false;
        let mut x_start = 0u32;
        for x in 0..=w {
            let active = x < w && (0..rh).any(|dy| gray.get_pixel(x, ry1 + dy).0[0] >= threshold);
            if active && !in_char {
                in_char = true;
                x_start = x;
            } else if !active && in_char {
                in_char = false;
                let cw = x - x_start;
                if cw >= 2 {
                    let mut min_dy = rh;
                    let mut max_dy = 0u32;
                    let mut found = false;
                    for dy in 0..rh {
                        if (0..cw).any(|dx| gray.get_pixel(x_start + dx, ry1 + dy).0[0] >= threshold)
                        {
                            found = true;
                            min_dy = min_dy.min(dy);
                            max_dy = max_dy.max(dy);
                        }
                    }
                    if found {
                        let ch_h = max_dy - min_dy + 1;
                        let mut out =
                            ImageBuf::from_pixel(cw, ch_h, image::Rgba([0, 0, 0, 255]));
                        for dy in 0..ch_h {
                            for dx in 0..cw {
                                if gray.get_pixel(x_start + dx, ry1 + min_dy + dy).0[0]
                                    >= threshold
                                {
                                    out.put_pixel(dx, dy, image::Rgba([255, 255, 255, 255]));
                                }
                            }
                        }
                        let fname = format!("{}_r{:02}_c{:03}.png", prefix, r_idx, idx);
                        out.save(out_dir.join(fname))
                            .map_err(|e| XbeModError::Image(e.to_string()))?;
                        idx += 1;
                    }
                }
            }
        }
    }

    Ok(idx)
}

#[derive(Debug, Clone, Copy)]
enum OcrDebugSeg {
    Match { bbox: Rect, ch: char, conf: f32 },
    Split { bbox: Rect, ch: char, conf: f32 },
    Miss { bbox: Rect },
}

static OCR_DEBUG_SEQ: AtomicU64 = AtomicU64::new(1);
static OCR_DEBUG_RECENT: OnceLock<Mutex<VecDeque<(u64, String, u64, &'static str, PathBuf)>>> =
    OnceLock::new();

fn hash_ocr_input(
    image: &Image,
    font_name: &str,
    invert: bool,
    min_conf: f32,
    status: &str,
    text: &str,
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, font_name.as_bytes());
    mix(&mut h, status.as_bytes());
    mix(&mut h, text.as_bytes());
    mix(&mut h, &[invert as u8]);
    mix(&mut h, &min_conf.to_bits().to_le_bytes());
    mix(&mut h, &image.width().to_le_bytes());
    mix(&mut h, &image.height().to_le_bytes());
    mix(&mut h, image.as_raw());
    h
}

fn sanitize_fs_name(s: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_len));
    for ch in s.chars() {
        if out.chars().count() >= max_len {
            break;
        }
        let mapped = match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => ch,
            _ => '_',
        };
        out.push(mapped);
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "empty".to_string()
    } else {
        trimmed.to_string()
    }
}

fn char_file_tag(ch: char) -> String {
    match ch {
        'a'..='z' | '0'..='9' => ch.to_string(),
        'A'..='Z' => format!("{}+", ch.to_ascii_lowercase()),
        '/' => "slash".to_string(),
        '\\' => "bslash".to_string(),
        ':' => "colon".to_string(),
        '?' => "qmark".to_string(),
        '*' => "star".to_string(),
        '"' => "quote".to_string(),
        '<' => "lt".to_string(),
        '>' => "gt".to_string(),
        '|' => "pipe".to_string(),
        '%' => "pct".to_string(),
        '.' => "dot".to_string(),
        ',' => "comma".to_string(),
        '-' => "dash".to_string(),
        '+' => "plus".to_string(),
        ' ' => "space".to_string(),
        _ => format!("u{:04X}", ch as u32),
    }
}

fn extract_tight_binary_glyph(bin: &image::GrayImage, bbox: Rect) -> Option<ImageBuf> {
    let (bw, bh) = bin.dimensions();
    if bw == 0 || bh == 0 || bbox.2 == 0 || bbox.3 == 0 {
        return None;
    }
    let x0 = bbox.0.clamp(0, bw as i32) as u32;
    let y0 = bbox.1.clamp(0, bh as i32) as u32;
    let x1 = (bbox.0 + bbox.2 as i32).clamp(0, bw as i32) as u32;
    let y1 = (bbox.1 + bbox.3 as i32).clamp(0, bh as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let mut min_x = x1;
    let mut min_y = y1;
    let mut max_x = x0;
    let mut max_y = y0;
    let mut found = false;

    for y in y0..y1 {
        for x in x0..x1 {
            if bin.get_pixel(x, y).0[0] >= 128 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return None;
    }

    let tw = max_x - min_x + 1;
    let th = max_y - min_y + 1;
    let mut out = ImageBuf::from_pixel(tw, th, image::Rgba([0, 0, 0, 255]));
    for dy in 0..th {
        for dx in 0..tw {
            if bin.get_pixel(min_x + dx, min_y + dy).0[0] >= 128 {
                out.put_pixel(dx, dy, image::Rgba([255, 255, 255, 255]));
            }
        }
    }
    Some(out)
}

fn draw_ocr_debug_overlay(raw: &Image, segs: &[OcrDebugSeg]) -> ImageBuf {
    let (rw, rh) = raw.dimensions();
    let pad = 2i32;
    let cw = rw + (pad as u32) * 2;
    let ch = rh + (pad as u32) * 2;
    let mut canvas = ImageBuf::from_pixel(cw, ch, image::Rgba([18, 20, 28, 255]));
    image::imageops::replace(&mut canvas, raw, pad as i64, pad as i64);

    let set_px = |img: &mut ImageBuf, x: i32, y: i32, col: image::Rgba<u8>| {
        if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
            img.put_pixel(x as u32, y as u32, col);
        }
    };

    for seg in segs {
        let (bbox, col) = match *seg {
            OcrDebugSeg::Match { bbox, .. } => (bbox, image::Rgba([0, 230, 118, 255])),
            OcrDebugSeg::Split { bbox, .. } => (bbox, image::Rgba([255, 210, 0, 255])),
            OcrDebugSeg::Miss { bbox } => (bbox, image::Rgba([255, 65, 65, 255])),
        };
        let x0 = pad + bbox.0 - 1;
        let y0 = pad + bbox.1 - 1;
        let x1 = pad + bbox.0 + bbox.2 as i32;
        let y1 = pad + bbox.1 + bbox.3 as i32;
        for x in x0..=x1 {
            set_px(&mut canvas, x, y0, col);
            set_px(&mut canvas, x, y1, col);
        }
        for y in y0..=y1 {
            set_px(&mut canvas, x0, y, col);
            set_px(&mut canvas, x1, y, col);
        }
    }

    canvas
}

fn save_ocr_debug_bundle(
    raw: &Image,
    bin: &image::GrayImage,
    font_name: &str,
    invert: bool,
    min_conf: f32,
    text: &str,
    char_results: &[CharResult],
    segs: &[OcrDebugSeg],
) -> Option<(u64, &'static str, PathBuf, bool)> {
    save_ocr_debug_bundle_in(
        xbemod_common::logs_path("ocr_debug").as_path(),
        raw,
        bin,
        font_name,
        invert,
        min_conf,
        text,
        char_results,
        segs,
    )
}

fn save_ocr_debug_bundle_in(
    base_dir: &Path,
    raw: &Image,
    bin: &image::GrayImage,
    font_name: &str,
    invert: bool,
    min_conf: f32,
    text: &str,
    char_results: &[CharResult],
    segs: &[OcrDebugSeg],
) -> Option<(u64, &'static str, PathBuf, bool)> {
    let status = if segs.is_empty()
        || text.contains('?')
        || char_results.is_empty()
        || segs.iter().any(|s| matches!(s, OcrDebugSeg::Miss { .. }))
    {
        "MISS"
    } else if char_results.iter().any(|c| c.confidence < 0.90) {
        "LOW"
    } else {
        "OK"
    };

    let hash = hash_ocr_input(raw, font_name, invert, min_conf, status, text);
    let cache = OCR_DEBUG_RECENT.get_or_init(|| Mutex::new(VecDeque::with_capacity(32)));
    if let Ok(guard) = cache.lock() {
        if let Some((_, _, seq, prev_status, prev_dir)) = guard
            .iter()
            .rev()
            .find(|(h, f, _, _, d)| *h == hash && f == font_name && d.is_dir())
        {
            return Some((*seq, *prev_status, prev_dir.clone(), true));
        }
    }

    let seq = OCR_DEBUG_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_font = sanitize_fs_name(font_name, 48);
    let safe_text = sanitize_fs_name(text, 24);
    let dir = base_dir
        .join(safe_font)
        .join(format!("{:04}_{}_{}", seq, status, safe_text));

    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }

    let _ = raw.save(dir.join("raw.png"));
    let _ = bin.save(dir.join("bin.png"));
    let overlay = draw_ocr_debug_overlay(raw, segs);
    let _ = overlay.save(dir.join("overlay.png"));

    for (idx, seg) in segs.iter().enumerate() {
        let (bbox, fname) = match *seg {
            OcrDebugSeg::Match { bbox, ch, conf } => (
                bbox,
                format!("g{:02}_{}_{:.2}.png", idx, char_file_tag(ch), conf),
            ),
            OcrDebugSeg::Split { bbox, ch, conf } => (
                bbox,
                format!("g{:02}_split_{}_{:.2}.png", idx, char_file_tag(ch), conf),
            ),
            OcrDebugSeg::Miss { bbox } => (bbox, format!("g{:02}_MISS.png", idx)),
        };
        if let Some(glyph) = extract_tight_binary_glyph(bin, bbox) {
            let _ = glyph.save(dir.join(fname));
        }
    }

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 32 {
            guard.pop_front();
        }
        guard.push_back((hash, font_name.to_string(), seq, status, dir.clone()));
    }

    Some((seq, status, dir, false))
}

/// Isolate pixels matching `target_rgb` (`abs_diff <= tol` per channel) onto pure black.
/// Optionally filters out tiny components (`< min_area`) and components lacking CoC's dark outline
/// (`>= 35%` of 2px surrounding ring having `max(R,G,B) <= outline_max_rgb`).
pub fn isolate_target_color(
    img: &ImageBuf,
    target_rgb: [u8; 3],
    tol: u8,
    min_area: usize,
    require_outline: bool,
    outline_max_rgb: u8,
) -> ImageBuf {
    let (w, h) = img.dimensions();
    let mut out = ImageBuf::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    if w == 0 || h == 0 {
        return out;
    }
    let mut mask = vec![false; (w * h) as usize];
    for (x, y, p) in img.enumerate_pixels() {
        if p[0].abs_diff(target_rgb[0]) <= tol
            && p[1].abs_diff(target_rgb[1]) <= tol
            && p[2].abs_diff(target_rgb[2]) <= tol
        {
            mask[(y * w + x) as usize] = true;
        }
    }
    let min_area = min_area.max(1);
    let mut visited = vec![false; mask.len()];
    let mut border_stamp = vec![0u32; mask.len()];
    let mut comp_id = 0u32;
    let mut stack = Vec::new();
    let mut comp = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            let sidx = (sy * w + sx) as usize;
            if !mask[sidx] || visited[sidx] { continue; }
            visited[sidx] = true;
            stack.clear();
            comp.clear();
            stack.push((sx, sy));
            while let Some((cx, cy)) = stack.pop() {
                comp.push((cx, cy));
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(w - 1);
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(h - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = (ny * w + nx) as usize;
                        if mask[nidx] && !visited[nidx] {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            if comp.len() < min_area { continue; }
            if require_outline {
                comp_id += 1;
                let mut border_total = 0usize;
                let mut dark_border = 0usize;
                for &(px, py) in &comp {
                    let x0 = px.saturating_sub(2);
                    let x1 = (px + 2).min(w - 1);
                    let y0 = py.saturating_sub(2);
                    let y1 = (py + 2).min(h - 1);
                    for ny in y0..=y1 {
                        for nx in x0..=x1 {
                            let nidx = (ny * w + nx) as usize;
                            if !mask[nidx] && border_stamp[nidx] != comp_id {
                                border_stamp[nidx] = comp_id;
                                border_total += 1;
                                let p = img.get_pixel(nx, ny);
                                if p[0].max(p[1]).max(p[2]) <= outline_max_rgb {
                                    dark_border += 1;
                                }
                            }
                        }
                    }
                }
                if border_total == 0 || dark_border * 100 < border_total * 35 { continue; }
            }
            for &(px, py) in &comp {
                out.put_pixel(px, py, image::Rgba([255, 255, 255, 255]));
            }
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_template_identical() {
        let mut a = image::ImageBuffer::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]));
        for y in 0..4 {
            for x in 0..4 {
                let v = ((x * 11 + y * 17) % 256) as u8;
                a.put_pixel(x, y, image::Rgba([v, v, v, 255]));
            }
        }
        let ga = max_channel_gray(&a);
        let gb = ga.clone();
        let conf = zncc(&ga, &gb, 0, 0);
        assert!((conf - 1.0).abs() < 1e-4);
    }

    #[test]
    fn segment_line() {
        let mut img = image::ImageBuffer::from_pixel(20, 10, image::Rgba([255, 255, 255, 255]));
        for y in 0..10 {
            for x in 2..5 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let seg = TextSegmenter::new();
        let regions = seg.segment_line(&img);
        assert_eq!(regions.len(), 1);
    }

    #[test]
    fn parse_symbol_char_basic() {
        assert_eq!(parse_symbol_char("image_0"), '0');
        assert_eq!(parse_symbol_char("image_UP_A"), 'A');
        assert_eq!(parse_symbol_char("image_a"), 'a');
    }

    #[test]
    fn parse_symbol_char_new_convention() {
        assert_eq!(parse_symbol_char("a"), 'a');
        assert_eq!(parse_symbol_char("a+"), 'A');
        assert_eq!(parse_symbol_char("a+_2"), 'A');
        assert_eq!(parse_symbol_char("0"), '0');
    }

    #[test]
    fn extract_glyph_crops_splits_two_chars() {
        let mut img = image::ImageBuffer::from_pixel(20, 12, image::Rgba([0, 0, 0, 255]));
        for y in 2..10 {
            for x in 2..5 {
                img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
            for x in 8..11 {
                img.put_pixel(x, y, image::Rgba([250, 250, 250, 255]));
            }
        }
        let dir = std::env::temp_dir().join(format!("xbemod_glyph_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let n = extract_glyph_crops(&img, &dir, "test", 230).unwrap();
        assert_eq!(n, 2);
        assert!(dir.join("test_r00_c000.png").exists());
        assert!(dir.join("test_r00_c001.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ocr_debug_bundle_saves_raw_bin_overlay_and_glyphs() {
        let mut raw = ImageBuf::from_pixel(20, 12, image::Rgba([0, 0, 0, 255]));
        for y in 2..10 {
            for x in 2..5 {
                raw.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
            for x in 8..11 {
                raw.put_pixel(x, y, image::Rgba([245, 245, 245, 255]));
            }
        }
        let bin = binarize_high(&max_channel_gray(&raw));
        let chars = vec![CharResult {
            ch: 'A',
            template_name: "A.png".to_string(),
            confidence: 0.97,
            bbox: (2, 0, 3, 12),
        }];
        let segs = vec![
            OcrDebugSeg::Match {
                bbox: (2, 0, 3, 12),
                ch: 'A',
                conf: 0.97,
            },
            OcrDebugSeg::Miss {
                bbox: (8, 0, 3, 12),
            },
        ];

        let root = std::env::temp_dir().join(format!("xbemod_ocr_dbg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (_, status, out_dir, cached) = save_ocr_debug_bundle_in(
            &root,
            &raw,
            &bin,
            "coc-test-font",
            false,
            0.80,
            "A?",
            &chars,
            &segs,
        )
        .expect("should save bundle");

        assert_eq!(status, "MISS");
        assert!(!cached);
        assert!(out_dir.join("raw.png").exists());
        assert!(out_dir.join("bin.png").exists());
        assert!(out_dir.join("overlay.png").exists());
        assert!(out_dir.join("g00_a+_0.97.png").exists());
        assert!(out_dir.join("g01_MISS.png").exists());

        let (_, _, _, cached2) = save_ocr_debug_bundle_in(
            &root,
            &raw,
            &bin,
            "coc-test-font",
            false,
            0.80,
            "A?",
            &chars,
            &segs,
        )
        .expect("should deduplicate");
        assert!(cached2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recognize_solid_vertical_bar_matches_without_zncc_zero() {
        let mut symbols = HashMap::new();
        let l_img = ImageBuf::from_pixel(2, 10, image::Rgba([255, 255, 255, 255]));
        symbols.insert(
            'l',
            vec![Template {
                image: l_img,
                scale: 1.0,
                filename: "l.png".to_string(),
            }],
        );
        let mut ocr = SymbolOcr::new();
        ocr.fonts.insert(
            "test-solid".to_string(),
            FontSymbols {
                symbols,
                char_width_range: (2, 2),
                char_height_range: (10, 10),
                baseline_offset: 0,
            },
        );

        let mut line = ImageBuf::from_pixel(12, 16, image::Rgba([0, 0, 0, 255]));
        for y in 3..13 {
            for x in 4..6 {
                line.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let res = ocr.recognize(&line, "test-solid").unwrap();
        assert_eq!(res.text, "l");
        assert!((res.confidence - 1.0).abs() < 1e-4);
    }

    #[test]
    fn recognize_horizontal_shift_matches_narrower_segment() {
        // Template 7x7 berbentuk 'u' dengan margin kosong di kiri 1px
        let mut tmpl_img = ImageBuf::from_pixel(7, 7, image::Rgba([0, 0, 0, 255]));
        for y in 0..6 {
            tmpl_img.put_pixel(1, y, image::Rgba([255, 255, 255, 255]));
            tmpl_img.put_pixel(6, y, image::Rgba([255, 255, 255, 255]));
        }
        for x in 2..6 {
            tmpl_img.put_pixel(x, 6, image::Rgba([255, 255, 255, 255]));
        }
        let mut symbols = HashMap::new();
        symbols.insert(
            'u',
            vec![Template {
                image: tmpl_img,
                scale: 1.0,
                filename: "u.png".to_string(),
            }],
        );
        let mut ocr = SymbolOcr::new();
        ocr.fonts.insert(
            "test-shift".to_string(),
            FontSymbols {
                symbols,
                char_width_range: (7, 7),
                char_height_range: (7, 7),
                baseline_offset: 0,
            },
        );

        // Input di layar hanya lebar 6px (kolom kiri template tidak ada)
        let mut line = ImageBuf::from_pixel(12, 11, image::Rgba([0, 0, 0, 255]));
        for y in 2..8 {
            line.put_pixel(3, y, image::Rgba([255, 255, 255, 255]));
            line.put_pixel(8, y, image::Rgba([255, 255, 255, 255]));
        }
        for x in 4..8 {
            line.put_pixel(x, 8, image::Rgba([255, 255, 255, 255]));
        }
        let res = ocr.recognize(&line, "test-shift").unwrap();
        assert_eq!(res.text, "u");
        assert!((res.confidence - 1.0).abs() < 1e-4);
    }

    #[test]
    fn recognize_does_not_match_narrow_n_on_wide_m_segment() {
        // Template 'n' (7x7): persis separuh kiri huruf 'm' (12x7)
        let mut n_img = ImageBuf::from_pixel(7, 7, image::Rgba([0, 0, 0, 255]));
        for x in 0..7 {
            n_img.put_pixel(x, 0, image::Rgba([255, 255, 255, 255]));
        }
        for y in 1..7 {
            n_img.put_pixel(0, y, image::Rgba([255, 255, 255, 255]));
            n_img.put_pixel(5, y, image::Rgba([255, 255, 255, 255]));
            n_img.put_pixel(6, y, image::Rgba([255, 255, 255, 255]));
        }

        // Template 'm' (12x7): beda 1px di ujung kanan dibanding input
        let mut m_img = ImageBuf::from_pixel(12, 7, image::Rgba([0, 0, 0, 255]));
        for x in 0..12 {
            m_img.put_pixel(x, 0, image::Rgba([255, 255, 255, 255]));
        }
        for y in 1..7 {
            m_img.put_pixel(0, y, image::Rgba([255, 255, 255, 255]));
            m_img.put_pixel(5, y, image::Rgba([255, 255, 255, 255]));
            m_img.put_pixel(6, y, image::Rgba([255, 255, 255, 255]));
            m_img.put_pixel(11, y, image::Rgba([255, 255, 255, 255]));
        }

        let mut symbols = HashMap::new();
        symbols.insert('n', vec![Template { image: n_img, scale: 1.0, filename: "n.png".to_string() }]);
        symbols.insert('m', vec![Template { image: m_img, scale: 1.0, filename: "m.png".to_string() }]);

        let mut ocr = SymbolOcr::new();
        ocr.fonts.insert(
            "test-mn".to_string(),
            FontSymbols {
                symbols,
                char_width_range: (7, 12),
                char_height_range: (7, 7),
                baseline_offset: 0,
            },
        );

        let mut line = ImageBuf::from_pixel(16, 10, image::Rgba([0, 0, 0, 255]));
        for x in 2..14 {
            line.put_pixel(x, 1, image::Rgba([255, 255, 255, 255]));
        }
        for y in 2..8 {
            line.put_pixel(2, y, image::Rgba([255, 255, 255, 255]));
            line.put_pixel(7, y, image::Rgba([255, 255, 255, 255]));
            line.put_pixel(8, y, image::Rgba([255, 255, 255, 255]));
            line.put_pixel(13, y, image::Rgba([255, 255, 255, 255]));
        }
        // 1px variasi di kanan bawah m
        line.put_pixel(12, 7, image::Rgba([255, 255, 255, 255]));

        let res = ocr.recognize(&line, "test-mn").unwrap();
        assert_eq!(res.text, "m");
    }
}
