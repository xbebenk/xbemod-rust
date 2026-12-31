use std::path::Path;
use xbemod_core::vision_lab::{list_ocr_fonts, ALL_FONTS_LABEL};
use xbemod_vision::{Image, ImageBuf, SymbolOcr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrPreprocess {
    Raw,
    EnemyLootOutline,
    LootDigits,
    NeutralWhite,
    CapitalWhite,
    TargetColor,
}

impl OcrPreprocess {
    pub const ALL: [Self; 6] = [
        Self::Raw,
        Self::EnemyLootOutline,
        Self::LootDigits,
        Self::NeutralWhite,
        Self::CapitalWhite,
        Self::TargetColor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw (No Filter)",
            Self::EnemyLootOutline => "Enemy Loot (+Outline)",
            Self::LootDigits => "Loot Digits (No Outline)",
            Self::NeutralWhite => "Neutral White (MinRGB/Chroma)",
            Self::CapitalWhite => "Capital White Text",
            Self::TargetColor => "Target Color (RGB +- Tol)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OcrPreset {
    pub name: &'static str,
    pub font: &'static str,
    pub roi: (i32, i32, u32, u32),
    pub preprocess: OcrPreprocess,
    pub target_rgb: [u8; 3],
    pub target_tol: u8,
    pub require_outline: bool,
    pub outline_max_rgb: u8,
    pub min_area: usize,
    pub min_conf: f32,
    pub invert: bool,
    pub bin_threshold: u8,
}

pub const OCR_PRESETS: &[OcrPreset] = &[
    OcrPreset {
        name: "coc-Buildings (#FFFFB7 + Outline)",
        font: "coc-Buildings",
        roi: (300, 531, 480, 27),
        preprocess: OcrPreprocess::TargetColor,
        target_rgb: [0xFF, 0xFF, 0xB7],
        target_tol: 20,
        require_outline: true,
        outline_max_rgb: 120,
        min_area: 6,
        min_conf: 0.80,
        invert: false,
        bin_threshold: 230,
    },
    OcrPreset {
        name: "coc-capitalmenu-name (White #FFFFFF + Outline)",
        font: "coc-capitalmenu-name",
        roi: (366, 265, 162, 16),
        preprocess: OcrPreprocess::TargetColor,
        target_rgb: [0xFF, 0xFF, 0xFF],
        target_tol: 45,
        require_outline: true,
        outline_max_rgb: 120,
        min_area: 2,
        min_conf: 0.80,
        invert: false,
        bin_threshold: 220,
    },
    OcrPreset {
        name: "coc-capitalmenu-name (Ruins #CDF8F8 + Outline)",
        font: "coc-capitalmenu-name",
        roi: (401, 136, 52, 15),
        preprocess: OcrPreprocess::TargetColor,
        target_rgb: [0xCD, 0xF8, 0xF8],
        target_tol: 45,
        require_outline: true,
        outline_max_rgb: 120,
        min_area: 2,
        min_conf: 0.80,
        invert: false,
        bin_threshold: 220,
    },
    OcrPreset {
        name: "coc-capitalmenu-name (Capital White)",
        font: "coc-capitalmenu-name",
        roi: (366, 265, 162, 16),
        preprocess: OcrPreprocess::CapitalWhite,
        target_rgb: [0xFF, 0xFF, 0xFF],
        target_tol: 35,
        require_outline: false,
        outline_max_rgb: 120,
        min_area: 1,
        min_conf: 0.80,
        invert: false,
        bin_threshold: 230,
    },
];

#[derive(Debug, Clone)]
pub struct OcrCharHit {
    pub ch: char,
    pub template_name: String,
    pub confidence: f32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub struct SegmentedGlyph {
    pub label: String,
    pub w: u32,
    pub h: u32,
    pub x: i32,
    pub y: i32,
    pub rgba: ImageBuf,
    pub tex: egui::TextureHandle,
}

pub struct OcrState {
    pub roi: (i32, i32, u32, u32),
    pub selected_preset: Option<usize>,
    pub fonts: Vec<String>,
    pub selected_font: String,
    pub export_font: String,
    pub min_conf: f32,
    pub invert: bool,
    pub bin_threshold: u8,
    pub preprocess: OcrPreprocess,
    pub white_min_chan: u8,
    pub white_max_chroma: u8,
    pub picked_px: Option<(i32, i32)>,
    pub target_rgb: [u8; 3],
    pub target_tol: u8,
    pub target_require_outline: bool,
    pub target_outline_max_rgb: u8,
    pub target_min_area: usize,

    pub raw_tex: Option<egui::TextureHandle>,
    pub bin_tex: Option<egui::TextureHandle>,
    pub bin_stats: String,
    pub preview_dirty: bool,

    pub last_text: String,
    pub last_conf: f32,
    pub char_boxes: Vec<OcrCharHit>,
    pub all_fonts_rows: Vec<(String, String, f32, usize)>,
    pub glyphs: Vec<SegmentedGlyph>,

    engine: SymbolOcr,
}

impl Default for OcrState {
    fn default() -> Self {
        let mut s = Self {
            roi: (100, 260, 120, 30),
            selected_preset: None,
            fonts: Vec::new(),
            selected_font: ALL_FONTS_LABEL.to_string(),
            export_font: String::new(),
            min_conf: 0.80,
            invert: false,
            bin_threshold: 230,
            preprocess: OcrPreprocess::Raw,
            white_min_chan: 215,
            white_max_chroma: 35,
            picked_px: None,
            target_rgb: [255, 255, 255],
            target_tol: 35,
            target_require_outline: true,
            target_outline_max_rgb: 120,
            target_min_area: 6,
            raw_tex: None,
            bin_tex: None,
            bin_stats: String::new(),
            preview_dirty: false,
            last_text: String::new(),
            last_conf: 0.0,
            char_boxes: Vec::new(),
            all_fonts_rows: Vec::new(),
            glyphs: Vec::new(),
            engine: SymbolOcr::new(),
        };
        let _ = s.reload_fonts();
        s
    }
}

impl OcrState {
    pub fn clamp_roi(&mut self, img_w: i32, img_h: i32) {
        self.roi.0 = self.roi.0.clamp(0, (img_w - 1).max(0));
        self.roi.1 = self.roi.1.clamp(0, (img_h - 1).max(0));
        self.roi.2 = self.roi.2.clamp(1, (img_w - self.roi.0).max(1) as u32);
        self.roi.3 = self.roi.3.clamp(1, (img_h - self.roi.1).max(1) as u32);
    }

    pub fn nudge_roi(&mut self, dx: i32, dy: i32, resize: bool, img_w: i32, img_h: i32) {
        if resize {
            self.roi.2 = (self.roi.2 as i32 + dx).max(1) as u32;
            self.roi.3 = (self.roi.3 as i32 + dy).max(1) as u32;
        } else {
            self.roi.0 += dx;
            self.roi.1 += dy;
        }
        self.clamp_roi(img_w, img_h);
        self.preview_dirty = true;
    }

    pub fn apply_preset(&mut self, idx: usize) -> Option<String> {
        let p = OCR_PRESETS.get(idx)?;
        self.selected_preset = Some(idx);
        self.roi = p.roi;
        if self.fonts.iter().any(|f| f == p.font) {
            self.selected_font = p.font.to_string();
        }
        self.export_font = p.font.to_string();
        self.preprocess = p.preprocess;
        self.target_rgb = p.target_rgb;
        self.target_tol = p.target_tol;
        self.target_require_outline = p.require_outline;
        self.target_outline_max_rgb = p.outline_max_rgb;
        self.target_min_area = p.min_area;
        self.min_conf = p.min_conf;
        self.invert = p.invert;
        self.bin_threshold = p.bin_threshold;
        self.picked_px = None;
        self.preview_dirty = true;
        self.clear_results();
        Some(format!(
            "Applied OCR preset '{}': font={} ROI={:?} #{:02X}{:02X}{:02X} tol={} outline={} dark<={} min_px={}",
            p.name,
            p.font,
            p.roi,
            p.target_rgb[0],
            p.target_rgb[1],
            p.target_rgb[2],
            p.target_tol,
            p.require_outline,
            p.outline_max_rgb,
            p.min_area
        ))
    }

    pub fn clear_results(&mut self) {
        self.last_text.clear();
        self.last_conf = 0.0;
        self.char_boxes.clear();
        self.all_fonts_rows.clear();
        self.glyphs.clear();
    }

    pub fn reload_fonts(&mut self) -> Result<usize, String> {
        let mut engine = SymbolOcr::new();
        let base = Path::new("assets/ocr_symbols");
        let count = engine.load_fonts_dir(base).map_err(|e| e.to_string())?;
        self.engine = engine;
        self.fonts = list_ocr_fonts();
        if self.selected_font != ALL_FONTS_LABEL && !self.fonts.iter().any(|f| f == &self.selected_font) {
            self.selected_font = ALL_FONTS_LABEL.to_string();
        }
        if self.export_font.trim().is_empty() {
            if self.selected_font != ALL_FONTS_LABEL {
                self.export_font = self.selected_font.clone();
            } else if let Some(first) = self.fonts.first() {
                self.export_font = first.clone();
            }
        }
        Ok(count)
    }

    fn prepare_filtered_crop(&self, crop: &ImageBuf) -> ImageBuf {
        let base = if self.invert {
            let (w, h) = crop.dimensions();
            let mut inv = ImageBuf::new(w, h);
            for (x, y, p) in crop.enumerate_pixels() {
                inv.put_pixel(x, y, image::Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]));
            }
            inv
        } else {
            crop.clone()
        };
        match self.preprocess {
            OcrPreprocess::Raw => base,
            OcrPreprocess::EnemyLootOutline => xbemod_core::attack::search::isolate_enemy_loot_digits(&base),
            OcrPreprocess::LootDigits => xbemod_core::attack::search::isolate_loot_digits(&base),
            OcrPreprocess::NeutralWhite => {
                xbemod_core::donate::card::isolate_white_text(&base, self.white_min_chan, self.white_max_chroma)
            }
            OcrPreprocess::CapitalWhite => xbemod_core::capital::isolate_capital_white_text(&base),
            OcrPreprocess::TargetColor => isolate_target_color(
                &base,
                self.target_rgb,
                self.target_tol,
                self.target_min_area,
                self.target_require_outline,
                self.target_outline_max_rgb,
            ),
        }
    }

    pub fn refresh_previews(&mut self, ctx: &egui::Context, img: Option<&Image>) {
        if !self.preview_dirty {
            return;
        }
        self.preview_dirty = false;
        let Some(src) = img else {
            self.raw_tex = None;
            self.bin_tex = None;
            self.bin_stats.clear();
            return;
        };
        self.clamp_roi(src.width() as i32, src.height() as i32);
        let (rx, ry, rw, rh) = self.roi;
        let crop = image::imageops::crop_imm(src, rx as u32, ry as u32, rw, rh).to_image();

        let raw_ci = egui::ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], crop.as_raw());
        self.raw_tex = Some(ctx.load_texture("ocr_raw_prev", raw_ci, egui::TextureOptions::NEAREST));

        let filtered = self.prepare_filtered_crop(&crop);
        let mut bin_rgba = image::RgbaImage::from_pixel(rw, rh, image::Rgba([0, 0, 0, 255]));
        let mut active = 0usize;
        let total = (rw as usize) * (rh as usize);
        for (x, y, p) in filtered.enumerate_pixels() {
            let v = p[0].max(p[1]).max(p[2]);
            if v >= self.bin_threshold {
                active += 1;
                bin_rgba.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let pct = if total > 0 {
            (active as f32 / total as f32) * 100.0
        } else {
            0.0
        };
        self.bin_stats = format!("Active px (>={}): {}/{} ({:.1}%)", self.bin_threshold, active, total, pct);
        let bin_ci = egui::ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], bin_rgba.as_raw());
        self.bin_tex = Some(ctx.load_texture("ocr_bin_prev", bin_ci, egui::TextureOptions::NEAREST));
    }

    pub fn run_ocr(&mut self, img: &Image) -> String {
        self.clamp_roi(img.width() as i32, img.height() as i32);
        let (rx, ry, rw, rh) = self.roi;
        let crop = image::imageops::crop_imm(img, rx as u32, ry as u32, rw, rh).to_image();
        let ocr_input = if self.preprocess == OcrPreprocess::Raw {
            self.engine.invert = self.invert;
            crop
        } else {
            self.engine.invert = false;
            self.prepare_filtered_crop(&crop)
        };

        self.engine.min_confidence = self.min_conf;
        self.char_boxes.clear();
        self.all_fonts_rows.clear();

        if self.selected_font == ALL_FONTS_LABEL {
            let mut rows = Vec::new();
            let mut best_chars: Vec<OcrCharHit> = Vec::new();
            let mut best_text = String::new();
            let mut best_conf = 0.0f32;
            let mut best_font = String::new();

            for fname in &self.fonts {
                if let Ok(res) = self.engine.recognize(&ocr_input, fname) {
                    let hits: Vec<OcrCharHit> = res
                        .char_results
                        .iter()
                        .map(|c| OcrCharHit {
                            ch: c.ch,
                            template_name: c.template_name.clone(),
                            confidence: c.confidence,
                            x: rx + c.bbox.0,
                            y: ry + c.bbox.1,
                            w: c.bbox.2,
                            h: c.bbox.3,
                        })
                        .collect();
                    let known = res.char_results.len();
                    if rows.is_empty()
                        || known > best_chars.len()
                        || (known == best_chars.len() && res.confidence > best_conf)
                    {
                        best_chars = hits;
                        best_text = res.text.clone();
                        best_conf = res.confidence;
                        best_font = fname.clone();
                    }
                    rows.push((fname.clone(), res.text, res.confidence, known));
                }
            }
            rows.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| b.2.total_cmp(&a.2)));
            self.char_boxes = best_chars;
            self.last_text = best_text.clone();
            self.last_conf = best_conf;
            self.all_fonts_rows = rows.clone();

            let top_desc: Vec<String> = rows
                .iter()
                .take(8)
                .map(|(f, t, c, n)| format!("{}: {:?} (conf={:.3}, n={})", f, t, c, n))
                .collect();
            format!(
                "OCR ALL FONTS ROI=({},{},{}x{}) best={} -> {:?} ({:.3})\n{}",
                rx,
                ry,
                rw,
                rh,
                best_font,
                best_text,
                best_conf,
                top_desc.join("\n")
            )
        } else {
            match self.engine.recognize(&ocr_input, &self.selected_font) {
                Ok(res) => {
                    self.last_text = res.text.clone();
                    self.last_conf = res.confidence;
                    self.char_boxes = res
                        .char_results
                        .iter()
                        .map(|c| OcrCharHit {
                            ch: c.ch,
                            template_name: c.template_name.clone(),
                            confidence: c.confidence,
                            x: rx + c.bbox.0,
                            y: ry + c.bbox.1,
                            w: c.bbox.2,
                            h: c.bbox.3,
                        })
                        .collect();
                    let detail: Vec<String> = res
                        .char_results
                        .iter()
                        .map(|c| {
                            format!(
                                "'{}'[{}]={:.3}@({},{},{},{})",
                                c.ch, c.template_name, c.confidence, c.bbox.0, c.bbox.1, c.bbox.2, c.bbox.3
                            )
                        })
                        .collect();
                    format!(
                        "OCR font={} ROI=({},{},{}x{}) -> {:?} (conf={:.3})\n{}",
                        self.selected_font,
                        rx,
                        ry,
                        rw,
                        rh,
                        res.text,
                        res.confidence,
                        detail.join(" | ")
                    )
                }
                Err(e) => format!("OCR error: {}", e),
            }
        }
    }

    pub fn segment_glyphs(&mut self, ctx: &egui::Context, img: &Image) -> String {
        self.clamp_roi(img.width() as i32, img.height() as i32);
        let (rx, ry, rw, rh) = self.roi;
        let crop = image::imageops::crop_imm(img, rx as u32, ry as u32, rw, rh).to_image();
        let filtered = self.prepare_filtered_crop(&crop);

        let mut bin = vec![false; (rw as usize) * (rh as usize)];
        for y in 0..rh {
            for x in 0..rw {
                let p = filtered.get_pixel(x, y).0;
                let v = p[0].max(p[1]).max(p[2]);
                if v >= self.bin_threshold {
                    bin[(y * rw + x) as usize] = true;
                }
            }
        }

        let mut col_has = vec![false; rw as usize];
        for x in 0..rw {
            col_has[x as usize] = (0..rh).any(|y| bin[(y * rw + x) as usize]);
        }

        let mut segments: Vec<(u32, u32)> = Vec::new();
        let mut in_seg = false;
        let mut x0 = 0u32;
        for x in 0..=rw {
            let active = x < rw && col_has[x as usize];
            if active && !in_seg {
                in_seg = true;
                x0 = x;
            } else if !active && in_seg {
                in_seg = false;
                if x > x0 {
                    segments.push((x0, x - x0));
                }
            }
        }

        self.glyphs.clear();
        for (idx, (sx, sw)) in segments.into_iter().enumerate() {
            let mut min_y = rh;
            let mut max_y = 0u32;
            let mut found = false;
            for y in 0..rh {
                if (sx..sx + sw).any(|x| bin[(y * rw + x) as usize]) {
                    found = true;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
            if !found {
                continue;
            }
            let gh = max_y - min_y + 1;
            let mut rgba = ImageBuf::from_pixel(sw, gh, image::Rgba([0, 0, 0, 255]));
            for dy in 0..gh {
                for dx in 0..sw {
                    if bin[((min_y + dy) * rw + (sx + dx)) as usize] {
                        rgba.put_pixel(dx, dy, image::Rgba([255, 255, 255, 255]));
                    }
                }
            }
            let abs_x = rx + sx as i32;
            let abs_y = ry + min_y as i32;
            let guessed_label = self
                .char_boxes
                .iter()
                .filter(|c| {
                    let ox0 = abs_x.max(c.x);
                    let ox1 = (abs_x + sw as i32).min(c.x + c.w as i32);
                    ox1 > ox0
                })
                .max_by_key(|c| {
                    let ox0 = abs_x.max(c.x);
                    let ox1 = (abs_x + sw as i32).min(c.x + c.w as i32);
                    ox1 - ox0
                })
                .map(|c| c.ch.to_string())
                .unwrap_or_default();

            let ci = egui::ColorImage::from_rgba_unmultiplied([sw as usize, gh as usize], rgba.as_raw());
            let tex = ctx.load_texture(format!("ocr_seg_{}", idx), ci, egui::TextureOptions::NEAREST);
            self.glyphs.push(SegmentedGlyph {
                label: guessed_label,
                w: sw,
                h: gh,
                x: abs_x,
                y: abs_y,
                rgba,
                tex,
            });
        }

        format!(
            "Segmented {} glyph(s) from ROI=({},{},{}x{}) at thresh={}",
            self.glyphs.len(),
            rx,
            ry,
            rw,
            rh,
            self.bin_threshold
        )
    }

    pub fn save_glyph(&mut self, idx: usize) -> Result<String, String> {
        let g = self
            .glyphs
            .get(idx)
            .ok_or_else(|| "Glyph index out of range.".to_string())?;
        let font_name = self.export_font.trim().to_string();
        if font_name.is_empty() || font_name == ALL_FONTS_LABEL {
            return Err("Specify a valid Target Font folder name.".to_string());
        }
        let mut chars = g.label.trim().chars();
        let Some(ch) = chars.next() else {
            return Err(format!("Glyph #{} label is empty.", idx));
        };
        if chars.next().is_some() {
            return Err(format!("Glyph #{} label must be 1 character.", idx));
        }
        let stem_base = glyph_stem_for_char(ch)?;
        let dir = Path::new("assets/ocr_symbols").join(&font_name);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let mut candidate = dir.join(format!("{}.png", stem_base));
        if candidate.exists() {
            let mut n = 2usize;
            loop {
                let next = dir.join(format!("{}_{}.png", stem_base, n));
                if !next.exists() {
                    candidate = next;
                    break;
                }
                n += 1;
            }
        }

        let (gw, gh) = (g.w, g.h);
        g.rgba.save(&candidate).map_err(|e| e.to_string())?;
        let _ = self.reload_fonts();
        Ok(format!(
            "Saved glyph '{}' ({}x{}) -> {}",
            ch,
            gw,
            gh,
            candidate.display()
        ))
    }

    pub fn save_all_labeled(&mut self) -> Result<String, String> {
        let indices: Vec<usize> = self
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.label.trim().is_empty())
            .map(|(i, _)| i)
            .collect();
        if indices.is_empty() {
            return Err("No labeled glyphs to save.".to_string());
        }
        let mut saved = Vec::new();
        for idx in indices {
            saved.push(self.save_glyph(idx)?);
        }
        Ok(saved.join("\n"))
    }
}

fn glyph_stem_for_char(ch: char) -> Result<String, String> {
    if ch.is_whitespace() || ch.is_control() {
        return Err("Whitespace/control characters cannot be exported as glyph files.".to_string());
    }
    if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
        return Err(format!(
            "Character '{}' is not allowed in Windows filenames.",
            ch
        ));
    }
    if ch.is_ascii_uppercase() {
        Ok(format!("{}+", ch.to_ascii_lowercase()))
    } else {
        Ok(ch.to_string())
    }
}

pub use xbemod_vision::ocr::isolate_target_color;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolate_target_color_keeps_outlined_glyph_and_rejects_flat_bg() {
        let mut img = ImageBuf::from_pixel(24, 14, image::Rgba([100, 180, 90, 255]));
        // Outlined red glyph (left)
        for y in 2..11 {
            for x in 2..9 {
                img.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
            }
        }
        for y in 4..9 {
            for x in 4..7 {
                img.put_pixel(x, y, image::Rgba([255, 110, 105, 255]));
            }
        }
        // Unoutlined red noise (right)
        for y in 4..9 {
            for x in 15..18 {
                img.put_pixel(x, y, image::Rgba([250, 112, 108, 255]));
            }
        }

        let res = isolate_target_color(&img, [255, 110, 105], 20, 6, true, 120);
        assert_eq!(res.get_pixel(5, 6).0[0], 255);
        assert_eq!(res.get_pixel(16, 6).0[0], 0);
    }
}