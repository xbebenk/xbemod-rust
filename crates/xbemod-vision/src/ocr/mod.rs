//! Symbol-based OCR engine.
//!
//! Works like ImgLoc DoOCR: capture text region, segment into characters,
//! match each against per-font symbol templates. Falls back to ML (ONNX)
//! when symbol confidence is low.

use crate::{Image, ImageBuf, Rect};
use xbemod_common::{Result, XbeModError};
use image::GenericImageView;
use std::collections::HashMap;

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
    /// Use greedy left-to-right matching instead of global+overlap.
    pub greedy: bool,
    /// Max score for a greedy match to be accepted.
    pub greedy_threshold: f32,
}

impl SymbolOcr {
    pub fn new() -> Self {
        Self {
            fonts: HashMap::new(),
            segmenter: TextSegmenter::new(),
            min_confidence: 0.80,
            invert: false,
            greedy: false,
            greedy_threshold: 0.05,
        }
    }

    pub fn load_font(
        &mut self,
        name: &str,
        dir: &std::path::Path,
    ) -> Result<()> {
        if !dir.is_dir() {
            return Err(XbeModError::NotFound(format!(
                "font directory not found: {}",
                dir.display()
            )));
        }

        let mut symbols: HashMap<char, Vec<Template>> = HashMap::new();
        let mut widths = Vec::new();
        let mut heights = Vec::new();

        for entry in std::fs::read_dir(dir)
            .map_err(|e| XbeModError::Io(e))?
        {
            let entry = entry.map_err(|e| XbeModError::Io(e))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let ch = parse_symbol_char(stem);
            let img = image::open(&path)
                .map_err(|e| XbeModError::Image(format!("failed to load {}: {}", path.display(), e)))?
                .to_rgba8();
            // Tight-crop to the glyph bounding box (bright pixels on dark bg).
            let img = tight_crop_bright(&img);
            let (w, h) = img.dimensions();
            widths.push(w);
            heights.push(h);
            let tmpl = Template { image: img, scale: 1.0 };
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
        if self.greedy {
            return self.recognize_greedy(image, font_name);
        }
        let font = self
            .fonts
            .get(font_name)
            .ok_or_else(|| XbeModError::NotFound(format!("font '{}' not loaded", font_name)))?;

        // Work in the same polarity as templates: bright text on dark bg.
        let img = if self.invert { invert_image(image) } else { image.clone() };
        let gray = image::imageops::grayscale(&img);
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

        // Precompute binarized templates (do NOT invert — match image polarity).
        let mut tmpls: Vec<(char, image::GrayImage)> = Vec::new();
        for (ch, list) in &font.symbols {
            for t in list {
                let tg = binarize_high(&image::imageops::grayscale(&t.image));
                tmpls.push((*ch, tg));
            }
        }

        let mut text = String::new();
        let mut char_results = Vec::new();
        let mut total_conf = 0.0f32;

        for (sx, sw) in &segments {
            let (sx, sw) = (*sx, *sw);
            if sw == 0 || sw > rw {
                continue;
            }
            // Extract segment as binary.
            let seg = image::imageops::crop_imm(&bin, sx as u32, 0, sw, rh).to_image();

            let mut best: Option<(char, f32)> = None; // (ch, zncc)
            for (ch, tg) in &tmpls {
                let (tw, th) = tg.dimensions();
                if tw == 0 || th == 0 || tw > sw || th > rh {
                    continue;
                }
                // Slide template vertically within segment, compute ZNCC.
                let mut best_zncc = f32::MIN;
                for y in 0..=(rh - th) {
                    let score = zncc(&seg, tg, 0, y as u32);
                    if score > best_zncc {
                        best_zncc = score;
                    }
                }
                let better = match &best {
                    None => true,
                    Some((_, bs)) => best_zncc > *bs,
                };
                if better {
                    best = Some((*ch, best_zncc));
                }
            }

            if let Some((ch, score)) = best {
                let conf = score.clamp(0.0, 1.0);
                tracing::info!(
                    "segment x={} w={} -> '{}' zncc={:.3}",
                    sx, sw, ch, score
                );
                if conf >= self.min_confidence {
                    text.push(ch);
                    char_results.push(CharResult {
                        ch,
                        confidence: conf,
                        bbox: (sx, 0, sw, rh),
                    });
                    total_conf += conf;
                } else {
                    text.push('?');
                }
            } else {
                text.push('?');
            }
        }

        let confidence = if !char_results.is_empty() {
            total_conf / char_results.len() as f32
        } else {
            0.0
        };

        Ok(OcrResult {
            text,
            confidence,
            char_results,
        })
    }

    /// Greedy left-to-right matcher: at each x, pick the best template; if its
    /// score is within `greedy_threshold`, accept it and jump by its width,
    /// else advance 1px.
    pub fn recognize_greedy(&self, image: &Image, font_name: &str) -> Result<OcrResult> {
        let font = self
            .fonts
            .get(font_name)
            .ok_or_else(|| XbeModError::NotFound(format!("font '{}' not loaded", font_name)))?;

        let img = if self.invert { invert_image(image) } else { image.clone() };
        let gray = binarize(&image::imageops::grayscale(&img));
        let (rw, rh) = gray.dimensions();

        // Precompute grayscale templates.
        let mut tmpls: Vec<(char, image::GrayImage)> = Vec::new();
        for (ch, list) in &font.symbols {
            for t in list {
                let timg = if self.invert { invert_image(&t.image) } else { t.image.clone() };
                tmpls.push((*ch, image::imageops::grayscale(&timg)));
            }
        }

        let mut text = String::new();
        let mut char_results = Vec::new();
        let mut total_conf = 0.0f32;
        let mut x = 0i32;
        while x < rw as i32 {
            let mut best: Option<(char, i32, u32, f32)> = None; // ch, x, w, score
            for (ch, tg) in &tmpls {
                let (tw, th) = tg.dimensions();
                if tw == 0 || th == 0 || (x as u32) + tw > rw || th > rh {
                    continue;
                }
                for y in 0..=(rh - th) {
                    let mut s = 0.0f32;
                    for ty in 0..th {
                        for tx in 0..tw {
                            let a = gray.get_pixel(x as u32 + tx, y + ty).0[0] as f32;
                            let b = tg.get_pixel(tx, ty).0[0] as f32;
                            let d = a - b;
                            s += d * d;
                        }
                    }
                    s /= (tw * th) as f32;
                    s /= 255.0 * 255.0;
                    let better = match &best {
                        None => true,
                        Some((_, _, _, bs)) => s < *bs,
                    };
                    if better {
                        best = Some((*ch, x, tw, s));
                    }
                }
            }

            match best {
                Some((ch, bx, w, score)) if score <= self.greedy_threshold => {
                    let conf = (1.0 - score).clamp(0.0, 1.0);
                    tracing::info!(
                        "greedy accept '{}' at x={} w={} score={:.3}",
                        ch,
                        bx,
                        w,
                        score
                    );
                    text.push(ch);
                    char_results.push(CharResult { ch, confidence: conf, bbox: (bx, 0, w, rh) });
                    total_conf += conf;
                    x = bx + w as i32;
                }
                Some((_, _, _, score)) => {
                    tracing::debug!("greedy skip x={} best_score={:.3}", x, score);
                    x += 1;
                }
                None => {
                    x += 1;
                }
            }
        }

        let confidence = if !char_results.is_empty() {
            total_conf / char_results.len() as f32
        } else {
            0.0
        };

        Ok(OcrResult { text, confidence, char_results })
    }
}

impl Default for SymbolOcr {
    fn default() -> Self {
        Self::new()
    }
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

/// Binarize a grayscale image (gray >= 128 -> 255, else 0).
fn binarize(img: &image::GrayImage) -> image::GrayImage {
    let (w, h) = img.dimensions();
    let mut out = image::GrayImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let v = if img.get_pixel(x, y).0[0] >= 128 { 255u8 } else { 0u8 };
            out.put_pixel(x, y, image::Luma([v]));
        }
    }
    out
}

/// Crop an image to the bounding box of bright pixels (gray > 128).
fn tight_crop_bright(img: &Image) -> ImageBuf {
    let (w, h) = img.dimensions();
    let gray = image::imageops::grayscale(img);
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if gray.get_pixel(x, y).0[0] > 128 {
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

/// Compare two images using normalized cross-correlation on grayscale.
fn compare_template(a: &Image, b: &Image) -> f32 {
    let (aw, ah) = a.dimensions();
    let (bw, bh) = b.dimensions();
    if aw == 0 || ah == 0 || bw == 0 || bh == 0 {
        return 0.0;
    }
    let b_resized = image::imageops::resize(b, aw, ah, image::imageops::FilterType::Triangle);
    let ga = image::imageops::grayscale(a);
    let gb = image::imageops::grayscale(&b_resized);

    let mut sum_a = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut sum_aa = 0.0f32;
    let mut sum_bb = 0.0f32;
    let mut sum_ab = 0.0f32;
    let n = (aw * ah) as f32;

    for y in 0..ah {
        for x in 0..aw {
            let va = ga.get_pixel(x, y).0[0] as f32;
            let vb = gb.get_pixel(x, y).0[0] as f32;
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
    (cov / denom).clamp(0.0, 1.0)
}

/// Parse symbol char from filename stem: image_X.png or image_UP_X.png
fn parse_symbol_char(stem: &str) -> char {
    let s = stem.strip_prefix("image_").unwrap_or(stem);
    let s = s.strip_prefix("UP_").unwrap_or(s);
    s.chars().next().unwrap_or('_')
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
        let b = a.clone();
        let conf = compare_template(&a, &b);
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
}
