use std::collections::BTreeSet;
use std::path::Path;
use xbemod_core::vision_lab::{filter_templates_by_alias, list_template_pngs};
use xbemod_vision::{Image, Match, Template, TemplateMatcher};

const HIT_PALETTE: &[[u8; 3]] = &[
    [80, 255, 120],
    [255, 220, 60],
    [255, 140, 60],
    [255, 90, 220],
    [120, 220, 255],
    [180, 255, 90],
];
const NEAR_MISS_COLOR: [u8; 3] = [255, 165, 50];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskMode {
    Off,
    RgbTol,
    WhiteDigits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TmplSearchMode {
    /// Return only the best match per template (1 template -> 1 coord, or N -> N best).
    BestPerTemplate,
    /// Return all non-overlapping matches (NMS) per template (1 or many -> many coords).
    AllNms,
}

#[derive(Debug, Clone)]
pub struct TmplHit {
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub confidence: f32,
    pub scale: f32,
    pub color: [u8; 3],
    pub is_near_miss: bool,
}

pub struct RoiState {
    pub roi: (i32, i32, u32, u32),
    pub fixed_crop_enabled: bool,
    pub fixed_crop_w: u32,
    pub fixed_crop_h: u32,
    pub picked_px: Option<(i32, i32)>,
    pub picked_rgb: [u8; 3],
    pub ncc_min_conf: f32,
    pub ncc_matches: Vec<Match>,
    pub save_name: String,

    // External Template Search (in ROI)
    pub tmpl_full_screen: bool,
    pub tmpl_mode: TmplSearchMode,
    pub tmpl_scales_text: String,
    pub tmpl_min_conf: f32,
    pub tmpl_nms_iou: f32,
    pub tmpl_group: String,
    pub tmpl_filter: String,
    pub tmpl_selected: BTreeSet<String>,
    pub cached_templates: Option<Vec<String>>,
    pub tmpl_hits: Vec<TmplHit>,
    pub tmpl_search_rect: Option<(i32, i32, u32, u32)>,

    pub mask_mode: MaskMode,
    pub mask_tol: u8,
    pub white_min_rgb: u8,
    pub white_max_sat: u8,
    pub mask_tex: Option<egui::TextureHandle>,
    pub mask_stats: String,
    pub preview_dirty: bool,
}

impl Default for RoiState {
    fn default() -> Self {
        Self {
            roi: (100, 260, 120, 60),
            fixed_crop_enabled: false,
            fixed_crop_w: 30,
            fixed_crop_h: 30,
            picked_px: None,
            picked_rgb: [255, 255, 255],
            ncc_min_conf: 0.80,
            ncc_matches: Vec::new(),
            save_name: "crop_sample".to_string(),
            tmpl_full_screen: false,
            tmpl_mode: TmplSearchMode::BestPerTemplate,
            tmpl_scales_text: "1.0".to_string(),
            tmpl_min_conf: 0.70,
            tmpl_nms_iou: 0.30,
            tmpl_group: "donate_troops".to_string(),
            tmpl_filter: String::new(),
            tmpl_selected: BTreeSet::new(),
            cached_templates: None,
            tmpl_hits: Vec::new(),
            tmpl_search_rect: None,
            mask_mode: MaskMode::Off,
            mask_tol: 25,
            white_min_rgb: 220,
            white_max_sat: 35,
            mask_tex: None,
            mask_stats: String::new(),
            preview_dirty: false,
        }
    }
}

impl RoiState {
    pub fn clamp_roi(&mut self, img_w: i32, img_h: i32) {
        self.roi.0 = self.roi.0.clamp(0, (img_w - 1).max(0));
        self.roi.1 = self.roi.1.clamp(0, (img_h - 1).max(0));
        self.roi.2 = self.roi.2.clamp(1, (img_w - self.roi.0).max(1) as u32);
        self.roi.3 = self.roi.3.clamp(1, (img_h - self.roi.1).max(1) as u32);
    }

    pub fn apply_fixed_crop_at(&mut self, cx: i32, cy: i32, img_w: i32, img_h: i32) {
        let w = self.fixed_crop_w.max(1);
        let h = self.fixed_crop_h.max(1);
        let x0 = cx - (w as i32) / 2;
        let y0 = cy - (h as i32) / 2;
        self.roi = (x0, y0, w, h);
        self.clamp_roi(img_w, img_h);
        self.preview_dirty = true;
    }

    pub fn nudge_roi(&mut self, dx: i32, dy: i32, resize: bool, img_w: i32, img_h: i32) {
        if resize {
            let nw = (self.roi.2 as i32 + dx).max(1) as u32;
            let nh = (self.roi.3 as i32 + dy).max(1) as u32;
            self.roi.2 = nw;
            self.roi.3 = nh;
        } else {
            self.roi.0 += dx;
            self.roi.1 += dy;
        }
        self.clamp_roi(img_w, img_h);
        self.preview_dirty = true;
    }

    pub fn clear_all_hits(&mut self) {
        self.ncc_matches.clear();
        self.tmpl_hits.clear();
        self.tmpl_search_rect = None;
    }

    pub fn ensure_templates(&mut self) -> &[String] {
        if self.cached_templates.is_none() {
            self.cached_templates = Some(list_template_pngs());
        }
        self.cached_templates.as_deref().unwrap_or(&[])
    }

    pub fn refresh_templates(&mut self) {
        self.cached_templates = Some(list_template_pngs());
    }

    pub fn filtered_templates(&mut self) -> Vec<String> {
        let all = self.ensure_templates().to_vec();
        filter_templates_by_alias(&all, &self.tmpl_group, &self.tmpl_filter)
    }

    pub fn parse_scales(&self) -> Result<Vec<f32>, String> {
        let mut out = Vec::new();
        for tok in self.tmpl_scales_text.split([',', ';', ' ', '\t']) {
            let s = tok.trim();
            if s.is_empty() {
                continue;
            }
            let val = s
                .parse::<f32>()
                .map_err(|_| format!("Invalid scale value '{}' (use e.g. 1.0 or 0.8, 0.9, 1.0)", s))?;
            if !(0.20..=3.00).contains(&val) {
                return Err(format!("Scale {} out of range (0.20..=3.00)", val));
            }
            if !out.iter().any(|existing: &f32| (*existing - val).abs() < 1e-4) {
                out.push(val);
            }
        }
        if out.is_empty() {
            return Err("Scales list is empty (use e.g. 1.0 or 0.8, 0.9, 1.0, 1.1, 1.2)".to_string());
        }
        Ok(out)
    }

    pub fn run_self_ncc(&mut self, img: &Image) -> String {
        self.clamp_roi(img.width() as i32, img.height() as i32);
        let (x, y, w, h) = self.roi;
        let crop = image::imageops::crop_imm(img, x as u32, y as u32, w, h).to_image();
        let tmpl = Template::from_image(crop);
        let matcher = TemplateMatcher {
            min_confidence: self.ncc_min_conf,
            scales: vec![1.0],
            ..Default::default()
        };
        let bounds = (0, 0, img.width() as i32, img.height() as i32);
        let Some(cache) = TemplateMatcher::prepare_region_cache(img, bounds) else {
            self.ncc_matches.clear();
            return "Failed to prepare region cache.".to_string();
        };
        let mut hits = matcher.find_all_region_cached_nms(&cache, &tmpl);
        hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        let summary: Vec<String> = hits
            .iter()
            .take(10)
            .map(|m| {
                let c = m.center();
                format!("{:.3}@({},{}) [box {},{} {}x{}]", m.confidence, c.0, c.1, m.x, m.y, m.w, m.h)
            })
            .collect();
        let count = hits.len();
        self.ncc_matches = hits;
        format!("NCC hits (>= {:.2}): {} -> {:?}", self.ncc_min_conf, count, summary)
    }

    pub fn run_template_search(&mut self, img: &Image) -> String {
        if self.tmpl_selected.is_empty() {
            return "No template checked. Tick at least 1 template first.".to_string();
        }
        let scales = match self.parse_scales() {
            Ok(s) => s,
            Err(e) => return e,
        };

        let (rx, ry, rw, rh) = if self.tmpl_full_screen {
            (0i32, 0i32, img.width(), img.height())
        } else {
            self.clamp_roi(img.width() as i32, img.height() as i32);
            self.roi
        };
        self.tmpl_search_rect = Some((rx, ry, rw, rh));
        self.tmpl_hits.clear();

        let min_conf = self.tmpl_min_conf.clamp(0.0, 1.0);
        let nms_iou = self.tmpl_nms_iou.clamp(0.01, 0.99);
        let use_cache = scales.len() == 1 && (scales[0] - 1.0).abs() < 1e-4;

        let matcher = TemplateMatcher {
            min_confidence: min_conf,
            nms_threshold: nms_iou,
            scales: scales.clone(),
            ..Default::default()
        };
        let probe_matcher = TemplateMatcher {
            min_confidence: 0.0,
            nms_threshold: nms_iou,
            scales: scales.clone(),
            ..Default::default()
        };

        let sub_img = if use_cache {
            None
        } else {
            Some(image::imageops::crop_imm(img, rx as u32, ry as u32, rw, rh).to_image())
        };
        let region_cache = if use_cache {
            let bounds = (rx, ry, rx + rw as i32, ry + rh as i32);
            TemplateMatcher::prepare_region_cache(img, bounds)
        } else {
            None
        };

        let selected: Vec<String> = self.tmpl_selected.iter().cloned().collect();
        let mut hits: Vec<TmplHit> = Vec::new();
        let mut near_misses: Vec<TmplHit> = Vec::new();
        let mut errors: Vec<String> = Vec::new();

        for (idx, rel) in selected.iter().enumerate() {
            let clean_rel = rel.trim().replace('\\', "/");
            if clean_rel.contains("..") {
                errors.push(format!("{}: invalid path", clean_rel));
                continue;
            }
            let full_path = Path::new("assets").join("templates").join(&clean_rel);
            let tmpl = match Template::load(&full_path) {
                Ok(t) => t.with_name(clean_rel.clone()).with_scales(scales.clone()),
                Err(e) => {
                    errors.push(format!("{}: {}", clean_rel, e));
                    continue;
                }
            };
            let label = short_template_label(&clean_rel);
            let color = HIT_PALETTE[idx % HIT_PALETTE.len()];

            let found: Vec<Match> = if let Some(ref cache) = region_cache {
                match self.tmpl_mode {
                    TmplSearchMode::BestPerTemplate => {
                        matcher.find_best_region_cached(cache, &tmpl).into_iter().collect()
                    }
                    TmplSearchMode::AllNms => matcher.find_all_region_cached_nms(cache, &tmpl),
                }
            } else if let Some(ref sub) = sub_img {
                let mut raw = match self.tmpl_mode {
                    TmplSearchMode::BestPerTemplate => {
                        matcher.find_best(sub, &tmpl).into_iter().collect()
                    }
                    TmplSearchMode::AllNms => matcher.find_all(sub, &tmpl),
                };
                for m in &mut raw {
                    m.x += rx;
                    m.y += ry;
                }
                raw
            } else {
                Vec::new()
            };

            if found.is_empty() {
                let near = if let Some(ref cache) = region_cache {
                    probe_matcher.find_best_region_cached(cache, &tmpl)
                } else if let Some(ref sub) = sub_img {
                    probe_matcher.find_best(sub, &tmpl).map(|mut m| {
                        m.x += rx;
                        m.y += ry;
                        m
                    })
                } else {
                    None
                };
                if let Some(nm) = near {
                    near_misses.push(TmplHit {
                        label,
                        x: nm.x,
                        y: nm.y,
                        w: nm.w,
                        h: nm.h,
                        confidence: nm.confidence,
                        scale: nm.scale,
                        color: NEAR_MISS_COLOR,
                        is_near_miss: true,
                    });
                }
            } else {
                for m in found {
                    hits.push(TmplHit {
                        label: label.clone(),
                        x: m.x,
                        y: m.y,
                        w: m.w,
                        h: m.h,
                        confidence: m.confidence,
                        scale: m.scale,
                        color,
                        is_near_miss: false,
                    });
                }
            }
        }

        hits.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        near_misses.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));

        let mode_str = match self.tmpl_mode {
            TmplSearchMode::BestPerTemplate => "Best",
            TmplSearchMode::AllNms => "All(NMS)",
        };
        let scales_str = scales
            .iter()
            .map(|s| format!("{:.2}", s))
            .collect::<Vec<_>>()
            .join(",");

        let mut lines = Vec::new();
        lines.push(format!(
            "Mode={} | ROI=({},{},{}x{}) | Scales=[{}] | MinConf={:.2} | NMS={:.2} | Tmpl={} | Hits={}",
            mode_str, rx, ry, rw, rh, scales_str, min_conf, nms_iou, selected.len(), hits.len()
        ));

        for h in hits.iter().take(40) {
            let cx = h.x + (h.w as i32) / 2;
            let cy = h.y + (h.h as i32) / 2;
            lines.push(format!(
                "+ {} conf={:.3} scale={:.2} center=({},{}) box=({},{},{}x{})",
                h.label, h.confidence, h.scale, cx, cy, h.x, h.y, h.w, h.h
            ));
        }
        if hits.len() > 40 {
            lines.push(format!("... (+{} more hits)", hits.len() - 40));
        }

        if hits.is_empty() && !near_misses.is_empty() {
            lines.push("Best near-misses (below Min Conf):".to_string());
            for nm in near_misses.iter().take(5) {
                let cx = nm.x + (nm.w as i32) / 2;
                let cy = nm.y + (nm.h as i32) / 2;
                lines.push(format!(
                    "~ {} conf={:.3} scale={:.2} center=({},{}) box=({},{},{}x{})",
                    nm.label, nm.confidence, nm.scale, cx, cy, nm.x, nm.y, nm.w, nm.h
                ));
            }
            self.tmpl_hits = near_misses.into_iter().take(3).collect();
        } else {
            self.tmpl_hits = hits;
        }

        for err in errors {
            lines.push(format!("! {}", err));
        }
        lines.join("\n")
    }

    pub fn refresh_mask_preview(&mut self, ctx: &egui::Context, img: Option<&Image>) {
        if !self.preview_dirty {
            return;
        }
        self.preview_dirty = false;
        let Some(src) = img else {
            self.mask_tex = None;
            self.mask_stats.clear();
            return;
        };
        if self.mask_mode == MaskMode::Off {
            self.mask_tex = None;
            self.mask_stats.clear();
            return;
        }
        self.clamp_roi(src.width() as i32, src.height() as i32);
        let (rx, ry, rw, rh) = self.roi;
        let crop = image::imageops::crop_imm(src, rx as u32, ry as u32, rw, rh).to_image();
        let mut masked = image::RgbaImage::from_pixel(rw, rh, image::Rgba([0, 0, 0, 255]));
        let mut hits = 0usize;
        let total = (rw as usize) * (rh as usize);

        for (x, y, p) in crop.enumerate_pixels() {
            let pass = match self.mask_mode {
                MaskMode::Off => false,
                MaskMode::RgbTol => {
                    p[0].abs_diff(self.picked_rgb[0]) <= self.mask_tol
                        && p[1].abs_diff(self.picked_rgb[1]) <= self.mask_tol
                        && p[2].abs_diff(self.picked_rgb[2]) <= self.mask_tol
                }
                MaskMode::WhiteDigits => {
                    let min_c = p[0].min(p[1]).min(p[2]);
                    let max_c = p[0].max(p[1]).max(p[2]);
                    min_c >= self.white_min_rgb && max_c.saturating_sub(min_c) <= self.white_max_sat
                }
            };
            if pass {
                hits += 1;
                masked.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let pct = if total > 0 {
            (hits as f32 / total as f32) * 100.0
        } else {
            0.0
        };
        self.mask_stats = format!("Mask hits: {}/{} ({:.1}%)", hits, total, pct);
        let ci = egui::ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], masked.as_raw());
        self.mask_tex = Some(ctx.load_texture("roi_mask_prev", ci, egui::TextureOptions::NEAREST));
    }

    pub fn save_roi_crop(&mut self, img: &Image, custom_path: Option<&std::path::Path>) -> Result<String, String> {
        self.clamp_roi(img.width() as i32, img.height() as i32);
        let (x, y, w, h) = self.roi;
        let crop = image::imageops::crop_imm(img, x as u32, y as u32, w, h).to_image();
        let out_path = if let Some(p) = custom_path {
            p.to_path_buf()
        } else {
            let dir = std::path::PathBuf::from("Logs/dev_crops");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let clean = self.save_name.trim();
            let stem = if clean.is_empty() { "crop_sample" } else { clean };
            let fname = if stem.ends_with(".png") {
                stem.to_string()
            } else {
                format!("{}.png", stem)
            };
            dir.join(fname)
        };
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        crop.save(&out_path).map_err(|e| e.to_string())?;
        Ok(format!("Saved crop {}x{} -> {}", w, h, out_path.display()))
    }
}

fn short_template_label(rel_path: &str) -> String {
    Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel_path)
        .to_string()
}