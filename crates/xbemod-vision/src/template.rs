//! Template matching: multi-scale, rotation-invariant image search.
//! Replaces ImgLoc SearchTile / SearchMultipleTiles / FindTile.

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use crate::{Image, ImageBuf};
use xbemod_common::Result;

/// Result of a single template match.
#[derive(Debug, Clone)]
pub struct Match {
    /// Top-left corner of the match in the haystack image.
    pub x: i32,
    pub y: i32,
    /// Width/height of the matched region (scaled template size).
    pub w: u32,
    pub h: u32,
    /// Confidence score in [0, 1]. Higher is better.
    pub confidence: f32,
    /// Scale factor applied to the template for this match.
    pub scale: f32,
}

impl Match {
    /// Titik tengah tile (koordinat pakai untuk tap/anchor).
    pub fn center(&self) -> (i32, i32) {
        (self.x + (self.w as i32) / 2, self.y + (self.h as i32) / 2)
    }
}

/// A reusable template image with precomputed pyramid + optional ORB features.
pub struct Template {
    /// Optional human-readable template label (auto-set from path in `Template::load`).
    pub name: Option<String>,
    /// Preprocessed RGBA template (edge-enhanced).
    pub image: ImageBuf,
    /// Optional alpha mask (transparent regions ignored).
    pub mask: Option<ImageBuf>,
    /// Precomputed scale pyramid.
    pub scales: Vec<f32>,
    /// Rotation-invariant features (lazy).
    pub orb_features: Option<Vec<(f32, f32, f32)>>, // (x, y, angle)
}

fn short_template_name(path: &Path) -> String {
    let mut comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    if comps.len() >= 2 {
        let last = comps.pop().unwrap();
        let parent = comps.pop().unwrap();
        format!("{}/{}", parent, last)
    } else {
        comps.pop().unwrap_or_else(|| path.display().to_string())
    }
}

impl Template {
    /// Load a template from a PNG file path (disk override -> embedded fallback).
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let img = crate::assets::load_image(path)?;
        Ok(Self::from_image(img).with_name(short_template_name(path)))
    }

    /// Build a template from an in-memory RGBA buffer.
    pub fn from_image(image: ImageBuf) -> Self {
        let scales = vec![0.8, 0.9, 1.0, 1.1, 1.2];
        Self {
            name: None,
            image,
            mask: None,
            scales,
            orb_features: None,
        }
    }

    /// Set a human-readable template name for `[IMAGE]` debug logs & overlays.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Set an alpha mask (luma image where 255 = keep, 0 = ignore).
    pub fn with_mask(mut self, mask: ImageBuf) -> Self {
        self.mask = Some(mask);
        self
    }

    /// Set custom scales for the pyramid.
    pub fn with_scales(mut self, scales: Vec<f32>) -> Self {
        self.scales = scales;
        self
    }
}

/// Template matching engine.
pub struct TemplateMatcher {
    /// Matching method (only TM_CCOEFF_NORMED supported for now).
    pub method: MatchMethod,
    /// Scales to try in the pyramid.
    pub scales: Vec<f32>,
    /// Whether to enable rotation-invariant ORB fallback.
    pub rotation_invariant: bool,
    /// Non-maximum suppression IoU threshold.
    pub nms_threshold: f32,
    /// Minimum confidence to accept a match.
    pub min_confidence: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMethod {
    TmCcoeffNormed,
}

impl Default for TemplateMatcher {
    fn default() -> Self {
        Self {
            method: MatchMethod::TmCcoeffNormed,
            scales: vec![0.8, 0.9, 1.0, 1.1, 1.2],
            rotation_invariant: false,
            nms_threshold: 0.3,
            min_confidence: 0.85,
        }
    }
}

/// 2D Integral Image (Summed-Area Table) untuk lookup sum & sum-of-squares O(1).
struct IntegralImage {
    stride: usize,
    sum: Vec<f64>,
    sum_sq: Vec<f64>,
}

impl IntegralImage {
    fn new(width: usize, height: usize) -> Self {
        let stride = width + 1;
        let len = stride * (height + 1);
        Self {
            stride,
            sum: vec![0.0; len],
            sum_sq: vec![0.0; len],
        }
    }

    #[inline]
    fn query(&self, x: usize, y: usize, w: usize, h: usize) -> (f64, f64) {
        let x0 = x;
        let y0 = y;
        let x1 = x + w;
        let y1 = y + h;

        let idx00 = y0 * self.stride + x0;
        let idx01 = y0 * self.stride + x1;
        let idx10 = y1 * self.stride + x0;
        let idx11 = y1 * self.stride + x1;

        let s = self.sum[idx11] - self.sum[idx01] - self.sum[idx10] + self.sum[idx00];
        let sq = self.sum_sq[idx11] - self.sum_sq[idx01] - self.sum_sq[idx10] + self.sum_sq[idx00];
        (s, sq)
    }
}

/// Cache haystack RGB (`[R, G, B, 0.0]` f32) + integral image agar tidak dihitung ulang di setiap skala.
struct HaystackCache {
    width: usize,
    height: usize,
    rgb_f32: Vec<f32>,
    sat: IntegralImage,
}

impl HaystackCache {
    fn new(haystack: &Image) -> Self {
        let width = haystack.width() as usize;
        let height = haystack.height() as usize;
        let raw = haystack.as_raw();

        let mut rgb_f32 = Vec::with_capacity(width * height * 4);
        let mut sat = IntegralImage::new(width, height);
        let stride = sat.stride;

        // Konversi RGBA -> [R, G, B, 0.0] f32 + bangun Integral Image RGB dalam 1x pass
        for y in 0..height {
            let row_raw = &raw[y * width * 4..(y + 1) * width * 4];
            let mut row_sum = 0.0f64;
            let mut row_sq = 0.0f64;
            let curr_sat_row = (y + 1) * stride;
            let prev_sat_row = y * stride;

            for (x, px) in row_raw.chunks_exact(4).enumerate() {
                let r = px[0] as f32;
                let g = px[1] as f32;
                let b = px[2] as f32;
                rgb_f32.push(r);
                rgb_f32.push(g);
                rgb_f32.push(b);
                rgb_f32.push(0.0);

                let rf = r as f64;
                let gf = g as f64;
                let bf = b as f64;
                row_sum += rf + gf + bf;
                row_sq += rf * rf + gf * gf + bf * bf;

                sat.sum[curr_sat_row + x + 1] = sat.sum[prev_sat_row + x + 1] + row_sum;
                sat.sum_sq[curr_sat_row + x + 1] = sat.sum_sq[prev_sat_row + x + 1] + row_sq;
            }
        }

        Self {
            width,
            height,
            rgb_f32,
            sat,
        }
    }
}

/// SIMD-friendly dot product menggunakan 8-way accumulator untuk memecah
/// loop-carried dependency float agar LLVM bisa melakukan auto-vectorization.
#[inline]
fn dot_product_f32(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    let mut acc = [0.0f32; 8];
    let chunks_a = a.chunks_exact(8);
    let chunks_b = b.chunks_exact(8);
    let rem_a = chunks_a.remainder();
    let rem_b = chunks_b.remainder();

    for (ca, cb) in chunks_a.zip(chunks_b) {
        acc[0] += ca[0] * cb[0];
        acc[1] += ca[1] * cb[1];
        acc[2] += ca[2] * cb[2];
        acc[3] += ca[3] * cb[3];
        acc[4] += ca[4] * cb[4];
        acc[5] += ca[5] * cb[5];
        acc[6] += ca[6] * cb[6];
        acc[7] += ca[7] * cb[7];
    }

    let mut sum = (acc[0] + acc[1]) + (acc[2] + acc[3]) + (acc[4] + acc[5]) + (acc[6] + acc[7]);
    for (&va, &vb) in rem_a.iter().zip(rem_b.iter()) {
        sum += va * vb;
    }
    sum
}

/// Menyimpan top-K kandidat dari coarse search tanpa alokasi heap tambahan.
#[inline]
fn push_top_k<const K: usize>(top: &mut [(u32, u32, f32); K], len: &mut usize, cand: (u32, u32, f32)) {
    if *len < K {
        top[*len] = cand;
        *len += 1;
        if *len == K {
            top.sort_unstable_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
        }
    } else if cand.2 > top[K - 1].2 {
        top[K - 1] = cand;
        // Insertion step karena sisanya sudah terurut descending
        let mut i = K - 1;
        while i > 0 && top[i].2 > top[i - 1].2 {
            top.swap(i, i - 1);
            i -= 1;
        }
    }
}

/// Precomputed ROI buffer & integral image for matching many templates against the same region.
pub struct RegionCache {
    xs: usize,
    ys: usize,
    roi_w: usize,
    roi_h: usize,
    hay_roi: Vec<f32>,
    sat: IntegralImage,
}

impl TemplateMatcher {
    /// Precompute `RegionCache` once so many templates can be matched against the same ROI quickly.
    pub fn prepare_region_cache(
        haystack: &Image,
        region: (i32, i32, i32, i32),
    ) -> Option<RegionCache> {
        let (x_start, y_start, x_end, y_end) = region;
        let hay_w = haystack.width() as usize;
        let x_start = x_start.max(0) as u32;
        let y_start = y_start.max(0) as u32;
        let x_end = (x_end.max(0) as u32).min(haystack.width());
        let y_end = (y_end.max(0) as u32).min(haystack.height());

        if x_end <= x_start || y_end <= y_start {
            return None;
        }

        let roi_w = (x_end - x_start) as usize;
        let roi_h = (y_end - y_start) as usize;
        let hay_raw = haystack.as_raw();
        let mut hay_roi = Vec::with_capacity(roi_w * roi_h * 4);
        let mut sat = IntegralImage::new(roi_w, roi_h);
        let sat_stride = sat.stride;
        let xs = x_start as usize;
        let ys = y_start as usize;

        for ry in 0..roi_h {
            let row_offset = ((ys + ry) * hay_w + xs) * 4;
            let row_raw = &hay_raw[row_offset..row_offset + roi_w * 4];
            let mut row_sum = 0.0f64;
            let mut row_sq = 0.0f64;
            let curr_sat_row = (ry + 1) * sat_stride;
            let prev_sat_row = ry * sat_stride;

            for (rx, px) in row_raw.chunks_exact(4).enumerate() {
                let r = px[0] as f32;
                let g = px[1] as f32;
                let b = px[2] as f32;
                hay_roi.push(r);
                hay_roi.push(g);
                hay_roi.push(b);
                hay_roi.push(0.0);

                let rf = r as f64;
                let gf = g as f64;
                let bf = b as f64;
                row_sum += rf + gf + bf;
                row_sq += rf * rf + gf * gf + bf * bf;

                sat.sum[curr_sat_row + rx + 1] = sat.sum[prev_sat_row + rx + 1] + row_sum;
                sat.sum_sq[curr_sat_row + rx + 1] = sat.sum_sq[prev_sat_row + rx + 1] + row_sq;
            }
        }

        Some(RegionCache {
            xs,
            ys,
            roi_w,
            roi_h,
            hay_roi,
            sat,
        })
    }

    /// Match `needle` against a precomputed `RegionCache`.
    pub fn find_best_cached(&self, cache: &RegionCache, needle: &Template) -> Option<Match> {
        let (n_w, n_h) = needle.image.dimensions();
        if n_w == 0 || n_h == 0 {
            return None;
        }
        let nw = n_w as usize;
        let nh = n_h as usize;
        if cache.roi_w < nw || cache.roi_h < nh {
            return None;
        }
        // Small/sharp templates (e.g. 17x7 text) can drop out of TOP_K under 2x2 coarse stride at odd offsets.
        if nw <= 24 || nh <= 24 {
            return self.find_best_region_cached(cache, needle);
        }
        let max_rx = cache.roi_w - nw;
        let max_ry = cache.roi_h - nh;

        let needle_raw = needle.image.as_raw();
        let area_c = (nw * nh * 3) as f64;
        let mut sum_n = 0u64;
        for px in needle_raw.chunks_exact(4) {
            sum_n += px[0] as u64 + px[1] as u64 + px[2] as u64;
        }
        let n_mean = (sum_n as f64 / area_c) as f32;

        let mut needle_rgba = Vec::with_capacity(nw * nh * 4);
        let mut n_norm_sq = 0.0f64;
        for px in needle_raw.chunks_exact(4) {
            let r = px[0] as f32 - n_mean;
            let g = px[1] as f32 - n_mean;
            let b = px[2] as f32 - n_mean;
            needle_rgba.push(r);
            needle_rgba.push(g);
            needle_rgba.push(b);
            needle_rgba.push(0.0);
            n_norm_sq += (r as f64) * (r as f64) + (g as f64) * (g as f64) + (b as f64) * (b as f64);
        }
        let n_norm = n_norm_sq.sqrt();
        if n_norm < 1e-6 {
            return None;
        }

        let row_floats = nw * 4;
        let roi_stride_floats = cache.roi_w * 4;

        let eval_at = |rx: usize, ry: usize| -> f32 {
            let (sum_x, sum_x2) = cache.sat.query(rx, ry, nw, nh);
            let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
            if x_var < 1e-6 {
                return -1.0;
            }

            let mut sum_xy = 0.0f32;
            let mut h_idx = (ry * cache.roi_w + rx) * 4;
            let mut n_idx = 0;

            for _ in 0..nh {
                let h_slice = &cache.hay_roi[h_idx..h_idx + row_floats];
                let n_slice = &needle_rgba[n_idx..n_idx + row_floats];
                sum_xy += dot_product_f32(h_slice, n_slice);
                h_idx += roi_stride_floats;
                n_idx += row_floats;
            }

            let denom = x_var.sqrt() * n_norm;
            ((sum_xy as f64) / denom).clamp(-1.0, 1.0) as f32
        };

        const TOP_K: usize = 8;
        let mut top_candidates = [(0u32, 0u32, f32::NEG_INFINITY); TOP_K];
        let mut top_len = 0usize;

        let mut ry = 0;
        while ry <= max_ry {
            let mut rx = 0;
            while rx <= max_rx {
                let conf = eval_at(rx, ry);
                if conf > -1.0 {
                    push_top_k(&mut top_candidates, &mut top_len, (rx as u32, ry as u32, conf));
                }
                rx += 2;
            }
            ry += 2;
        }

        let mut best: Option<(i32, i32, f32)> = None;
        for &(cx, cy, _) in &top_candidates[..top_len] {
            let fx0 = cx.saturating_sub(1) as usize;
            let fy0 = cy.saturating_sub(1) as usize;
            let fx1 = (cx as usize + 1).min(max_rx);
            let fy1 = (cy as usize + 1).min(max_ry);

            for fy in fy0..=fy1 {
                for fx in fx0..=fx1 {
                    let conf = eval_at(fx, fy);
                    if conf >= self.min_confidence {
                        if best.as_ref().map_or(true, |&(_, _, bc)| conf > bc) {
                            best = Some(((cache.xs + fx) as i32, (cache.ys + fy) as i32, conf));
                        }
                    }
                }
            }
        }

        let out = best.map(|(x, y, conf)| Match {
            x,
            y,
            w: n_w,
            h: n_h,
            confidence: conf,
            scale: 1.0,
        });
        if xbemod_common::log_image_enabled() {
            log_image_cache_result("find_best_cached", cache, needle, self.min_confidence, out.as_slice());
        }
        out
    }

    /// Find all non-overlapping matches of `needle` inside a precomputed `RegionCache`
    /// (supports multiple slots of the same unit/spell on a horizontal bar).
    /// Uses an exact 1x1 scan so small/sharp templates at odd coordinates are never skipped
    /// by a 2x2 coarse stride, followed by 2D IoU NMS.
    pub fn find_all_cached(&self, cache: &RegionCache, needle: &Template) -> Vec<Match> {
        let mut raw_matches = find_all_single_scale_cached(cache, needle, self.min_confidence);
        raw_matches.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        let mut kept: Vec<Match> = Vec::with_capacity(raw_matches.len());
        for m in raw_matches {
            if !kept.iter().any(|k| iou(&m, k) > self.nms_threshold) {
                kept.push(m);
            }
        }
        if xbemod_common::log_image_enabled() {
            log_image_cache_result("find_all_cached", cache, needle, self.min_confidence, &kept);
        }
        kept
    }

    /// Ultra-fast coarse-to-fine RGB template matching.
    pub fn find_best_region(
        &self,
        haystack: &Image,
        needle: &Template,
        region: (i32, i32, i32, i32),
    ) -> Option<Match> {
        let cache = Self::prepare_region_cache(haystack, region)?;
        self.find_best_cached(&cache, needle)
    }

    /// Find the best single match of `needle` in `haystack`.
    pub fn find_best(&self, haystack: &Image, needle: &Template) -> Option<Match> {
        let cache = HaystackCache::new(haystack);
        let mut best: Option<Match> = None;

        for &scale in &self.scales {
            let needle_scaled = scale_template(needle, scale);
            if let Some(m) = match_single_scale_cached(&cache, &needle_scaled, scale, self.min_confidence) {
                if best.as_ref().map_or(true, |b| m.confidence > b.confidence) {
                    best = Some(m);
                }
            }
        }
        if xbemod_common::log_image_enabled() {
            log_image_haystack_result("find_best", haystack, needle, self.min_confidence, best.as_slice());
        }
        best
    }

    /// Find all matches above `min_confidence`, with NMS applied.
    pub fn find_all(&self, haystack: &Image, needle: &Template) -> Vec<Match> {
        let mut all = self.find_at_scales(haystack, needle);

        // Non-maximum suppression
        all.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal));
        let mut kept: Vec<Match> = Vec::with_capacity(all.len());
        for m in all {
            let overlaps = kept.iter().any(|k| iou(&m, k) > self.nms_threshold);
            if !overlaps {
                kept.push(m);
            }
        }

        if xbemod_common::log_image_enabled() {
            log_image_haystack_result("find_all", haystack, needle, self.min_confidence, &kept);
        }
        kept
    }

    /// Find all matches within a region `(x0,y0,x1,y1)` (NMS applied), with
    /// match coordinates returned in the haystack's global coordinate space.
    pub fn find_all_region(
        &self,
        haystack: &Image,
        needle: &Template,
        region: (i32, i32, i32, i32),
    ) -> Vec<Match> {
        let Some(cache) = Self::prepare_region_cache(haystack, region) else {
            return Vec::new();
        };
        self.find_all_region_cached(&cache, needle)
    }

    /// Exact 1x1 scan of `needle` inside a precomputed `RegionCache` (matches `find_all_region` behavior).
    pub fn find_all_region_cached(&self, cache: &RegionCache, needle: &Template) -> Vec<Match> {
        const DUPLICATE_Y_DISTANCE: i32 = 10;

        let mut matches = find_all_single_scale_cached(cache, needle, self.min_confidence);
        remove_duplicates_by_y(&mut matches, DUPLICATE_Y_DISTANCE);
        if xbemod_common::log_image_enabled() {
            log_image_cache_result("find_all_region_cached", cache, needle, self.min_confidence, &matches);
        }
        matches
    }

    /// Exact 1x1 scan of `needle` inside a precomputed `RegionCache` using 2D IoU NMS
    /// (preserves horizontally aligned duplicate objects that `find_all_region_cached` drops via 1D Y-dedup).
    pub fn find_all_region_cached_nms(&self, cache: &RegionCache, needle: &Template) -> Vec<Match> {
        let mut matches = find_all_single_scale_cached(cache, needle, self.min_confidence);
        matches.sort_by(|a, b| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut kept: Vec<Match> = Vec::with_capacity(matches.len());
        for m in matches {
            if !kept.iter().any(|k| iou(&m, k) > self.nms_threshold) {
                kept.push(m);
            }
        }
        if xbemod_common::log_image_enabled() {
            log_image_cache_result("find_all_region_cached_nms", cache, needle, self.min_confidence, &kept);
        }
        kept
    }

    /// Exact 1x1 best match inside a precomputed `RegionCache` (no coarse stride skip).
    pub fn find_best_region_cached(&self, cache: &RegionCache, needle: &Template) -> Option<Match> {
        let out = find_best_single_scale_cached(cache, needle, self.min_confidence);
        if xbemod_common::log_image_enabled() {
            log_image_cache_result("find_best_region_cached", cache, needle, self.min_confidence, out.as_slice());
        }
        out
    }

    /// Match at multiple scales without NMS (returns raw results).
    pub fn find_at_scales(&self, haystack: &Image, needle: &Template) -> Vec<Match> {
        let cache = HaystackCache::new(haystack);
        let mut all = Vec::with_capacity(self.scales.len());

        for &scale in &self.scales {
            let needle_scaled = scale_template(needle, scale);
            if let Some(m) = match_single_scale_cached(&cache, &needle_scaled, scale, self.min_confidence) {
                all.push(m);
            }
        }
        all
    }
}


struct BatchEntry {
    /// Zero-mean, L2-normalized coarse RGB vector (`cw * ch * 3`).
    coarse: Vec<f32>,
    /// Zero-mean, L2-normalized full RGBA vector (`nw * nh * 4`, A=0.0).
    full: Vec<f32>,
    /// False if the coarse block-averaged template is nearly flat.
    coarse_valid: bool,
}

/// Precomputed batch of templates that all share identical `(width, height)` dimensions.
///
/// Uses a shared stride-2 `block x block` box-averaged coarse grid (parallelized over rows)
/// to reject >99% of background positions, followed by exact full-resolution 3x3 refinement
/// and per-template 2D IoU NMS so coordinates and confidence scores match `find_all_cached`.
pub struct SameSizeTemplateBatch {
    nw: usize,
    nh: usize,
    block: usize,
    cw: usize,
    ch: usize,
    entries: Vec<Option<BatchEntry>>,
    coarse_fallback_indices: Vec<usize>,
}

impl SameSizeTemplateBatch {
    /// Build a batch if all templates share the same dimensions divisible by an even `block >= 2`
    /// and each coarse dimension is at least 2. Returns `None` if empty or mismatched sizes.
    pub fn new(templates: &[&Template], block: usize) -> Option<Self> {
        if templates.is_empty() || block < 2 || block % 2 != 0 {
            return None;
        }
        let (nw_u32, nh_u32) = templates[0].image.dimensions();
        let nw = nw_u32 as usize;
        let nh = nh_u32 as usize;
        if nw < block * 2 || nh < block * 2 || nw % block != 0 || nh % block != 0 {
            return None;
        }
        for t in templates.iter().skip(1) {
            let (tw, th) = t.image.dimensions();
            if tw != nw_u32 || th != nh_u32 {
                return None;
            }
        }

        let cw = nw / block;
        let ch = nh / block;
        let block_area = (block * block) as f32;
        let c_len = cw * ch * 3;
        let mut entries = Vec::with_capacity(templates.len());
        let mut coarse_fallback_indices = Vec::new();

        for (idx, t) in templates.iter().enumerate() {
            let Some((_tw, _th, mut full, n_norm)) = prepare_rgb_needle(t) else {
                entries.push(None);
                continue;
            };
            let inv_n_norm = (1.0 / n_norm) as f32;
            for v in &mut full {
                *v *= inv_n_norm;
            }

            let raw = t.image.as_raw();
            let mut coarse = Vec::with_capacity(c_len);
            let mut sum_c = 0.0f64;
            for by in 0..ch {
                for bx in 0..cw {
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    let y0 = by * block;
                    let x0 = bx * block;
                    for dy in 0..block {
                        let row_off = ((y0 + dy) * nw + x0) * 4;
                        for dx in 0..block {
                            let off = row_off + dx * 4;
                            sr += raw[off] as u32;
                            sg += raw[off + 1] as u32;
                            sb += raw[off + 2] as u32;
                        }
                    }
                    let rf = sr as f32 / block_area;
                    let gf = sg as f32 / block_area;
                    let bf = sb as f32 / block_area;
                    coarse.push(rf);
                    coarse.push(gf);
                    coarse.push(bf);
                    sum_c += (rf + gf + bf) as f64;
                }
            }

            let c_mean = (sum_c / c_len as f64) as f32;
            let mut c_norm_sq = 0.0f64;
            for v in &mut coarse {
                *v -= c_mean;
                let vf = *v as f64;
                c_norm_sq += vf * vf;
            }
            let c_norm = c_norm_sq.sqrt();
            let coarse_valid = c_norm >= 1e-6;
            if coarse_valid {
                let inv_c = (1.0 / c_norm) as f32;
                for v in &mut coarse {
                    *v *= inv_c;
                }
            } else {
                coarse_fallback_indices.push(idx);
            }

            entries.push(Some(BatchEntry {
                coarse,
                full,
                coarse_valid,
            }));
        }

        Some(Self {
            nw,
            nh,
            block,
            cw,
            ch,
            entries,
            coarse_fallback_indices,
        })
    }

    #[inline]
    fn exact_conf(&self, cache: &RegionCache, fx: usize, fy: usize, full_unit: &[f32]) -> f32 {
        let area_c = (self.nw * self.nh * 3) as f64;
        let (sum_x, sum_x2) = cache.sat.query(fx, fy, self.nw, self.nh);
        let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
        if x_var < 1e-6 {
            return -1.0;
        }
        let row_floats = self.nw * 4;
        let roi_stride_floats = cache.roi_w * 4;
        let mut sum_xy = 0.0f32;
        let mut h_idx = (fy * cache.roi_w + fx) * 4;
        let mut n_idx = 0usize;
        for _ in 0..self.nh {
            let h_slice = &cache.hay_roi[h_idx..h_idx + row_floats];
            let n_slice = &full_unit[n_idx..n_idx + row_floats];
            sum_xy += dot_product_f32(h_slice, n_slice);
            h_idx += roi_stride_floats;
            n_idx += row_floats;
        }
        ((sum_xy as f64) / x_var.sqrt()).clamp(-1.0, 1.0) as f32
    }

    /// Match all templates in the batch against `cache`, returning `(template_index, Match)`.
    pub fn find_all_cached(
        &self,
        cache: &RegionCache,
        min_confidence: f32,
        nms_threshold: f32,
    ) -> Vec<(usize, Match)> {
        if cache.roi_w < self.nw || cache.roi_h < self.nh {
            return Vec::new();
        }
        let max_rx = cache.roi_w - self.nw;
        let max_ry = cache.roi_h - self.nh;
        let block = self.block;
        let block_area = (block * block) as f32;
        let step_cells = block / 2;
        let c_len = self.cw * self.ch * 3;
        let n_c = c_len as f64;
        let coarse_thresh = (min_confidence - 0.35).clamp(0.35, 0.65);

        // Precompute stride-2 `block x block` RGB mean grid across the ROI once.
        let gw = (cache.roi_w - block) / 2 + 1;
        let gh = (cache.roi_h - block) / 2 + 1;
        let mut grid = vec![0.0f32; gw * gh * 3];
        let roi_w = cache.roi_w;
        for gy in 0..gh {
            let y0 = gy * 2;
            let row_out = gy * gw * 3;
            for gx in 0..gw {
                let x0 = gx * 2;
                let mut sr = 0.0f32;
                let mut sg = 0.0f32;
                let mut sb = 0.0f32;
                for dy in 0..block {
                    let base = ((y0 + dy) * roi_w + x0) * 4;
                    for dx in 0..block {
                        let off = base + dx * 4;
                        sr += cache.hay_roi[off];
                        sg += cache.hay_roi[off + 1];
                        sb += cache.hay_roi[off + 2];
                    }
                }
                let out_off = row_out + gx * 3;
                grid[out_off] = sr / block_area;
                grid[out_off + 1] = sg / block_area;
                grid[out_off + 2] = sb / block_area;
            }
        }

        let max_sx = max_rx / 2;
        let max_sy = max_ry / 2;
        let total_sy = max_sy + 1;
        let valid_entries: Vec<(usize, &[f32])> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, opt)| {
                let e = opt.as_ref()?;
                if e.coarse_valid {
                    Some((i, e.coarse.as_slice()))
                } else {
                    None
                }
            })
            .collect();

        let num_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 16)
            .min(total_sy.max(1));

        let grid_ref = &grid;
        let valid_ref = &valid_entries;

        let scan_sy_range = |sy_start: usize, sy_end: usize| -> Vec<(usize, usize, usize)> {
            let mut local_cands = Vec::new();
            let mut patch = vec![0.0f32; c_len];
            for sy in sy_start..sy_end {
                let ry = sy * 2;
                for sx in 0..=max_sx {
                    let mut p_idx = 0usize;
                    let mut p_sum = 0.0f64;
                    let mut p_sum_sq = 0.0f64;
                    for by in 0..self.ch {
                        let gy = sy + by * step_cells;
                        let row_off = gy * gw;
                        for bx in 0..self.cw {
                            let gx = sx + bx * step_cells;
                            let off = (row_off + gx) * 3;
                            let r = grid_ref[off];
                            let g = grid_ref[off + 1];
                            let b = grid_ref[off + 2];
                            patch[p_idx] = r;
                            patch[p_idx + 1] = g;
                            patch[p_idx + 2] = b;
                            p_idx += 3;
                            let rf = r as f64;
                            let gf = g as f64;
                            let bf = b as f64;
                            p_sum += rf + gf + bf;
                            p_sum_sq += rf * rf + gf * gf + bf * bf;
                        }
                    }
                    let p_var = (p_sum_sq - (p_sum * p_sum) / n_c).max(0.0);
                    if p_var < 1e-6 {
                        continue;
                    }
                    let inv_p_norm = (1.0 / p_var.sqrt()) as f32;
                    let rx = sx * 2;
                    for &(t_idx, coarse) in valid_ref {
                        let score = dot_product_f32(&patch, coarse) * inv_p_norm;
                        if score >= coarse_thresh {
                            local_cands.push((t_idx, rx, ry));
                        }
                    }
                }
            }
            local_cands
        };

        let coarse_candidates: Vec<(usize, usize, usize)> = if num_threads <= 1 || total_sy <= 4 {
            scan_sy_range(0, total_sy)
        } else {
            let chunk = (total_sy + num_threads - 1) / num_threads;
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(num_threads);
                let mut sy0 = 0usize;
                while sy0 < total_sy {
                    let sy1 = (sy0 + chunk).min(total_sy);
                    handles.push(s.spawn(move || scan_sy_range(sy0, sy1)));
                    sy0 = sy1;
                }
                let mut all = Vec::new();
                for h in handles {
                    if let Ok(batch) = h.join() {
                        all.extend(batch);
                    }
                }
                all
            })
        };

        // Stage 2: exact 3x3 full-resolution refinement on coarse hits.
        let mut refined: HashSet<(usize, usize, usize)> = HashSet::with_capacity(coarse_candidates.len() * 4);
        let mut raw_matches: Vec<(usize, Match)> = Vec::new();
        for (t_idx, rx, ry) in coarse_candidates {
            let Some(Some(entry)) = self.entries.get(t_idx) else { continue };
            let fx0 = rx.saturating_sub(1);
            let fy0 = ry.saturating_sub(1);
            let fx1 = (rx + 1).min(max_rx);
            let fy1 = (ry + 1).min(max_ry);
            for fy in fy0..=fy1 {
                for fx in fx0..=fx1 {
                    if !refined.insert((t_idx, fx, fy)) {
                        continue;
                    }
                    let conf = self.exact_conf(cache, fx, fy, &entry.full);
                    if conf >= min_confidence {
                        raw_matches.push((
                            t_idx,
                            Match {
                                x: (cache.xs + fx) as i32,
                                y: (cache.ys + fy) as i32,
                                w: self.nw as u32,
                                h: self.nh as u32,
                                confidence: conf,
                                scale: 1.0,
                            },
                        ));
                    }
                }
            }
        }

        // Exact fallback for any template whose coarse block average was flat.
        for &t_idx in &self.coarse_fallback_indices {
            let Some(Some(entry)) = self.entries.get(t_idx) else { continue };
            for fy in 0..=max_ry {
                for fx in 0..=max_rx {
                    let conf = self.exact_conf(cache, fx, fy, &entry.full);
                    if conf >= min_confidence {
                        raw_matches.push((
                            t_idx,
                            Match {
                                x: (cache.xs + fx) as i32,
                                y: (cache.ys + fy) as i32,
                                w: self.nw as u32,
                                h: self.nh as u32,
                                confidence: conf,
                                scale: 1.0,
                            },
                        ));
                    }
                }
            }
        }

        // Deterministic sort + per-template 2D IoU NMS (matches TemplateMatcher::find_all_cached).
        raw_matches.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.confidence.total_cmp(&a.1.confidence))
                .then_with(|| a.1.y.cmp(&b.1.y))
                .then_with(|| a.1.x.cmp(&b.1.x))
        });

        let mut kept: Vec<(usize, Match)> = Vec::with_capacity(raw_matches.len());
        let mut per_tmpl_start = 0usize;
        let mut cur_tmpl: Option<usize> = None;
        for (t_idx, m) in raw_matches {
            if cur_tmpl != Some(t_idx) {
                cur_tmpl = Some(t_idx);
                per_tmpl_start = kept.len();
            }
            if !kept[per_tmpl_start..].iter().any(|(_, k)| iou(&m, k) > nms_threshold) {
                kept.push((t_idx, m));
            }
        }
        kept
    }
}

/// Prepare zero-mean RGB needle buffer & L2 norm for `RegionCache` matching.
fn prepare_rgb_needle(needle: &Template) -> Option<(u32, u32, Vec<f32>, f64)> {
    let (n_w, n_h) = needle.image.dimensions();
    if n_w == 0 || n_h == 0 {
        return None;
    }
    let nw = n_w as usize;
    let nh = n_h as usize;
    let needle_raw = needle.image.as_raw();
    let area_c = (nw * nh * 3) as f64;
    let mut sum_n = 0u64;
    for px in needle_raw.chunks_exact(4) {
        sum_n += px[0] as u64 + px[1] as u64 + px[2] as u64;
    }
    let n_mean = (sum_n as f64 / area_c) as f32;

    let mut needle_rgba = Vec::with_capacity(nw * nh * 4);
    let mut n_norm_sq = 0.0f64;
    for px in needle_raw.chunks_exact(4) {
        let r = px[0] as f32 - n_mean;
        let g = px[1] as f32 - n_mean;
        let b = px[2] as f32 - n_mean;
        needle_rgba.push(r);
        needle_rgba.push(g);
        needle_rgba.push(b);
        needle_rgba.push(0.0);
        n_norm_sq += (r as f64) * (r as f64) + (g as f64) * (g as f64) + (b as f64) * (b as f64);
    }
    let n_norm = n_norm_sq.sqrt();
    if n_norm < 1e-6 {
        return None;
    }
    Some((n_w, n_h, needle_rgba, n_norm))
}

/// Find all template matches inside a precomputed RGB `RegionCache` (scale 1.0 only, exact 1x1 scan).
fn find_all_single_scale_cached(
    cache: &RegionCache,
    needle: &Template,
    min_confidence: f32,
) -> Vec<Match> {
    let Some((n_w, n_h, needle_rgba, n_norm)) = prepare_rgb_needle(needle) else {
        return Vec::new();
    };
    let nw = n_w as usize;
    let nh = n_h as usize;
    if cache.roi_w < nw || cache.roi_h < nh {
        return Vec::new();
    }
    let max_rx = cache.roi_w - nw;
    let max_ry = cache.roi_h - nh;
    let area_c = (nw * nh * 3) as f64;
    let row_floats = nw * 4;
    let roi_stride_floats = cache.roi_w * 4;
    let mut matches = Vec::new();

    for ry in 0..=max_ry {
        for rx in 0..=max_rx {
            let (sum_x, sum_x2) = cache.sat.query(rx, ry, nw, nh);
            let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
            if x_var < 1e-6 {
                continue;
            }

            let mut sum_xy = 0.0f32;
            let mut h_idx = (ry * cache.roi_w + rx) * 4;
            let mut n_idx = 0;

            for _ in 0..nh {
                let h_slice = &cache.hay_roi[h_idx..h_idx + row_floats];
                let n_slice = &needle_rgba[n_idx..n_idx + row_floats];
                sum_xy += dot_product_f32(h_slice, n_slice);
                h_idx += roi_stride_floats;
                n_idx += row_floats;
            }

            let denom = x_var.sqrt() * n_norm;
            let confidence = ((sum_xy as f64) / denom).clamp(-1.0, 1.0) as f32;

            if confidence >= min_confidence {
                matches.push(Match {
                    x: (cache.xs + rx) as i32,
                    y: (cache.ys + ry) as i32,
                    w: n_w,
                    h: n_h,
                    confidence,
                    scale: 1.0,
                });
            }
        }
    }

    matches
}

/// Find the single best template match inside a precomputed RGB `RegionCache` (exact 1x1 scan).
fn find_best_single_scale_cached(
    cache: &RegionCache,
    needle: &Template,
    min_confidence: f32,
) -> Option<Match> {
    let (n_w, n_h, needle_rgba, n_norm) = prepare_rgb_needle(needle)?;
    let nw = n_w as usize;
    let nh = n_h as usize;
    if cache.roi_w < nw || cache.roi_h < nh {
        return None;
    }
    let max_rx = cache.roi_w - nw;
    let max_ry = cache.roi_h - nh;
    let area_c = (nw * nh * 3) as f64;
    let row_floats = nw * 4;
    let roi_stride_floats = cache.roi_w * 4;
    let mut best: Option<Match> = None;

    for ry in 0..=max_ry {
        for rx in 0..=max_rx {
            let (sum_x, sum_x2) = cache.sat.query(rx, ry, nw, nh);
            let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
            if x_var < 1e-6 {
                continue;
            }

            let mut sum_xy = 0.0f32;
            let mut h_idx = (ry * cache.roi_w + rx) * 4;
            let mut n_idx = 0;

            for _ in 0..nh {
                let h_slice = &cache.hay_roi[h_idx..h_idx + row_floats];
                let n_slice = &needle_rgba[n_idx..n_idx + row_floats];
                sum_xy += dot_product_f32(h_slice, n_slice);
                h_idx += roi_stride_floats;
                n_idx += row_floats;
            }

            let denom = x_var.sqrt() * n_norm;
            let confidence = ((sum_xy as f64) / denom).clamp(-1.0, 1.0) as f32;

            if confidence >= min_confidence && best.as_ref().map_or(true, |b| confidence > b.confidence) {
                best = Some(Match {
                    x: (cache.xs + rx) as i32,
                    y: (cache.ys + ry) as i32,
                    w: n_w,
                    h: n_h,
                    confidence,
                    scale: 1.0,
                });
            }
        }
    }

    best
}

/// Remove duplicate matches based on their Y coordinates.
/// Behavior follows AutoIt's RemoveDupCNX().
fn remove_duplicates_by_y(
    matches: &mut Vec<Match>,
    distance: i32,
) {
    // Pilih match dengan confidence tertinggi dulu agar piksel pinggiran (y-1)
    // tidak menelan puncak aslinya (y, conf tinggi).
    matches.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));

    let mut filtered = Vec::with_capacity(matches.len());
    for candidate in matches.drain(..) {
        if filtered
            .iter()
            .all(|k: &Match| (k.y - candidate.y).abs() >= distance)
        {
            filtered.push(candidate);
        }
    }

    // Pertahankan kontrak output terurut berdasarkan y ascending.
    filtered.sort_by_key(|m| m.y);
    *matches = filtered;
}

/// Scale a template by a factor (zero-copy saat scale == 1.0).
fn scale_template<'a>(needle: &'a Template, scale: f32) -> Cow<'a, ImageBuf> {
    let (w, h) = needle.image.dimensions();
    if w == 0 || h == 0 || (scale - 1.0).abs() < 1e-4 {
        return Cow::Borrowed(&needle.image);
    }
    let new_w = ((w as f32 * scale).round() as u32).max(1);
    let new_h = ((h as f32 * scale).round() as u32).max(1);
    Cow::Owned(image::imageops::resize(
        &needle.image,
        new_w,
        new_h,
        image::imageops::FilterType::Triangle,
    ))
}

/// Single-scale normalized cross-correlation menggunakan precomputed HaystackCache.
fn match_single_scale_cached(
    cache: &HaystackCache,
    needle: &ImageBuf,
    scale: f32,
    min_confidence: f32,
) -> Option<Match> {
    let (n_w, n_h) = needle.dimensions();
    let nw = n_w as usize;
    let nh = n_h as usize;

    if nw == 0 || nh == 0 || nw > cache.width || nh > cache.height {
        return None;
    }

    // Konversi needle ke zero-mean RGB f32 ([R, G, B, 0.0]) dalam 1x pass
    let needle_raw = needle.as_raw();
    let area_c = (nw * nh * 3) as f64;
    let mut needle_rgb = Vec::with_capacity(nw * nh * 4);
    let mut n_sum = 0.0f64;

    for px in needle_raw.chunks_exact(4) {
        let r = px[0] as f32;
        let g = px[1] as f32;
        let b = px[2] as f32;
        needle_rgb.push(r);
        needle_rgb.push(g);
        needle_rgb.push(b);
        needle_rgb.push(0.0);
        n_sum += (r as f64) + (g as f64) + (b as f64);
    }

    let n_mean = (n_sum / area_c) as f32;
    let mut n_norm_sq = 0.0f64;
    for px in needle_rgb.chunks_exact_mut(4) {
        for c in 0..3 {
            px[c] -= n_mean;
            let vf = px[c] as f64;
            n_norm_sq += vf * vf;
        }
    }

    let n_norm = n_norm_sq.sqrt();
    if n_norm < 1e-6 {
        return None;
    }

    let max_x = cache.width - nw;
    let max_y = cache.height - nh;
    let row_floats = nw * 4;
    let hay_stride_floats = cache.width * 4;

    let eval_at = |x: usize, y: usize| -> f32 {
        let (sum_x, sum_x2) = cache.sat.query(x, y, nw, nh);
        let x_var = (sum_x2 - (sum_x * sum_x) / area_c).max(0.0);
        if x_var < 1e-6 {
            return -1.0;
        }

        let mut sum_xy = 0.0f32;
        let mut h_idx = (y * cache.width + x) * 4;
        let mut n_idx = 0;

        for _ in 0..nh {
            let h_slice = &cache.rgb_f32[h_idx..h_idx + row_floats];
            let n_slice = &needle_rgb[n_idx..n_idx + row_floats];
            sum_xy += dot_product_f32(h_slice, n_slice);
            h_idx += hay_stride_floats;
            n_idx += row_floats;
        }

        let denom = x_var.sqrt() * n_norm;
        ((sum_xy as f64) / denom).clamp(-1.0, 1.0) as f32
    };

    let mut best: Option<(i32, i32, f32)> = None;
    let search_count = (max_x + 1) * (max_y + 1);

    // Gunakan coarse-to-fine jika area pencarian besar dan template cukup besar
    if nw >= 12 && nh >= 12 && search_count > 256 {
        const TOP_K: usize = 16;
        let mut top_candidates = [(0u32, 0u32, f32::NEG_INFINITY); TOP_K];
        let mut top_len = 0usize;

        let mut y = 0;
        while y <= max_y {
            let mut x = 0;
            while x <= max_x {
                let conf = eval_at(x, y);
                if conf > -1.0 {
                    push_top_k(&mut top_candidates, &mut top_len, (x as u32, y as u32, conf));
                }
                x += 2;
            }
            y += 2;
        }

        for &(cx, cy, _) in &top_candidates[..top_len] {
            let fx0 = cx.saturating_sub(1) as usize;
            let fy0 = cy.saturating_sub(1) as usize;
            let fx1 = (cx as usize + 1).min(max_x);
            let fy1 = (cy as usize + 1).min(max_y);

            for fy in fy0..=fy1 {
                for fx in fx0..=fx1 {
                    let conf = eval_at(fx, fy);
                    if conf >= min_confidence {
                        if best.as_ref().map_or(true, |&(_, _, bc)| conf > bc) {
                            best = Some((fx as i32, fy as i32, conf));
                        }
                    }
                }
            }
        }
    } else {
        // Exhaustive scan untuk template kecil / ROI sempit
        for y in 0..=max_y {
            for x in 0..=max_x {
                let conf = eval_at(x, y);
                if conf >= min_confidence {
                    if best.as_ref().map_or(true, |&(_, _, bc)| conf > bc) {
                        best = Some((x as i32, y as i32, conf));
                    }
                }
            }
        }
    }

    best.map(|(x, y, conf)| Match {
        x,
        y,
        w: n_w,
        h: n_h,
        confidence: conf,
        scale,
    })
}

/// Intersection-over-union between two matches (using bounding boxes).
fn iou(a: &Match, b: &Match) -> f32 {
    let ax1 = a.x as f32;
    let ay1 = a.y as f32;
    let ax2 = ax1 + a.w as f32;
    let ay2 = ay1 + a.h as f32;
    let bx1 = b.x as f32;
    let by1 = b.y as f32;
    let bx2 = bx1 + b.w as f32;
    let by2 = by1 + b.h as f32;

    let inter_x = ax2.min(bx2) - ax1.max(bx1);
    let inter_y = ay2.min(by2) - ay1.max(by1);
    if inter_x <= 0.0 || inter_y <= 0.0 {
        return 0.0;
    }
    let inter = inter_x * inter_y;
    let area_a = (ax2 - ax1) * (ay2 - ay1);
    let area_b = (bx2 - bx1) * (by2 - by1);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        return 0.0;
    }
    inter / union
}

static IMAGE_DEBUG_SEQ: AtomicU64 = AtomicU64::new(1);
static IMAGE_DEBUG_RECENT: OnceLock<Mutex<VecDeque<(u64, String, u64, PathBuf)>>> = OnceLock::new();

fn sanitize_tmpl_dir_name(name: &str) -> String {
    let trimmed = name.strip_suffix(".png").unwrap_or(name);
    let mut out = String::with_capacity(trimmed.len().min(64));
    for ch in trimmed.chars() {
        if out.chars().count() >= 64 {
            break;
        }
        let mapped = match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => ch,
            _ => '_',
        };
        out.push(mapped);
    }
    let clean = out.trim_matches('_');
    if clean.is_empty() {
        "mem".to_string()
    } else {
        clean.to_string()
    }
}

fn hash_image_hit(tmpl_label: &str, crop: &ImageBuf, matches: &[Match]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, tmpl_label.as_bytes());
    mix(&mut h, &crop.width().to_le_bytes());
    mix(&mut h, &crop.height().to_le_bytes());
    for m in matches {
        mix(&mut h, &m.x.to_le_bytes());
        mix(&mut h, &m.y.to_le_bytes());
        mix(&mut h, &m.w.to_le_bytes());
        mix(&mut h, &m.h.to_le_bytes());
    }
    mix(&mut h, crop.as_raw());
    h
}

fn draw_box_outline(img: &mut ImageBuf, x: i32, y: i32, w: u32, h: u32, col: image::Rgba<u8>) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    if iw == 0 || ih == 0 || w == 0 || h == 0 {
        return;
    }
    let x0 = x;
    let y0 = y;
    let x1 = x + w as i32 - 1;
    let y1 = y + h as i32 - 1;
    for px in x0..=x1 {
        for off in 0..2 {
            if px >= 0 && px < iw {
                if y0 + off >= 0 && y0 + off < ih {
                    img.put_pixel(px as u32, (y0 + off) as u32, col);
                }
                if y1 - off >= 0 && y1 - off < ih {
                    img.put_pixel(px as u32, (y1 - off) as u32, col);
                }
            }
        }
    }
    for py in y0..=y1 {
        for off in 0..2 {
            if py >= 0 && py < ih {
                if x0 + off >= 0 && x0 + off < iw {
                    img.put_pixel((x0 + off) as u32, py as u32, col);
                }
                if x1 - off >= 0 && x1 - off < iw {
                    img.put_pixel((x1 - off) as u32, py as u32, col);
                }
            }
        }
    }
}

fn region_cache_to_image(cache: &RegionCache) -> ImageBuf {
    let mut buf = ImageBuf::from_pixel(
        cache.roi_w as u32,
        cache.roi_h as u32,
        image::Rgba([0, 0, 0, 255]),
    );
    for (dst, src) in buf.as_mut().chunks_exact_mut(4).zip(cache.hay_roi.chunks_exact(4)) {
        dst[0] = src[0].round().clamp(0.0, 255.0) as u8;
        dst[1] = src[1].round().clamp(0.0, 255.0) as u8;
        dst[2] = src[2].round().clamp(0.0, 255.0) as u8;
        dst[3] = 255;
    }
    buf
}

fn save_image_debug_hit_in(
    base_dir: &Path,
    tmpl_label: &str,
    mut overlay_crop: ImageBuf,
    local_matches: &[Match],
) -> Option<(u64, PathBuf, bool)> {
    let top_conf = local_matches
        .iter()
        .map(|m| m.confidence)
        .fold(0.0f32, f32::max);
    let hash = hash_image_hit(tmpl_label, &overlay_crop, local_matches);
    let cache = IMAGE_DEBUG_RECENT.get_or_init(|| Mutex::new(VecDeque::with_capacity(32)));
    if let Ok(guard) = cache.lock() {
        if let Some((_, _, seq, prev_path)) = guard
            .iter()
            .rev()
            .find(|(h, lbl, _, p)| *h == hash && lbl == tmpl_label && p.is_file())
        {
            return Some((*seq, prev_path.clone(), true));
        }
    }

    for m in local_matches {
        draw_box_outline(
            &mut overlay_crop,
            m.x,
            m.y,
            m.w,
            m.h,
            image::Rgba([0, 230, 118, 255]),
        );
    }

    let seq = IMAGE_DEBUG_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base_dir.join(sanitize_tmpl_dir_name(tmpl_label));
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let file = dir.join(format!("{:04}_HIT_{:.2}.png", seq, top_conf));
    if overlay_crop.save(&file).is_err() {
        return None;
    }

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 32 {
            guard.pop_front();
        }
        guard.push_back((hash, tmpl_label.to_string(), seq, file.clone()));
    }
    Some((seq, file, false))
}

fn log_image_cache_result(
    op: &str,
    cache: &RegionCache,
    needle: &Template,
    min_conf: f32,
    matches: &[Match],
) {
    let tmpl_label = needle.name.as_deref().unwrap_or("<mem>");
    let (tw, th) = needle.image.dimensions();
    if matches.is_empty() {
        tracing::info!(
            "[IMAGE] [MISS] {} tmpl={:?} roi=({},{} {}x{}) tmpl_sz={}x{} min={:.2}",
            op, tmpl_label, cache.xs, cache.ys, cache.roi_w, cache.roi_h, tw, th, min_conf
        );
        return;
    }
    if min_conf < 0.30 && matches[0].confidence < 0.50 {
        let top = &matches[0];
        tracing::info!(
            "[IMAGE] [PROBE] {} tmpl={:?} roi=({},{} {}x{}) tmpl_sz={}x{} min={:.2} top=({},{}) conf={:.3}",
            op, tmpl_label, cache.xs, cache.ys, cache.roi_w, cache.roi_h, tw, th, min_conf,
            top.x, top.y, top.confidence
        );
        return;
    }
    let crop = region_cache_to_image(cache);
    let local_matches: Vec<Match> = matches
        .iter()
        .map(|m| Match {
            x: m.x - cache.xs as i32,
            y: m.y - cache.ys as i32,
            w: m.w,
            h: m.h,
            confidence: m.confidence,
            scale: m.scale,
        })
        .collect();
    let saved = save_image_debug_hit_in(
        xbemod_common::logs_path("image_debug").as_path(),
        tmpl_label,
        crop,
        &local_matches,
    );
    let file_note = match &saved {
        Some((seq, path, cached)) => {
            let suffix = if *cached { " (cached)" } else { "" };
            format!(" #{:04} file={}{}", seq, path.display(), suffix)
        }
        None => String::new(),
    };
    let top = &matches[0];
    tracing::info!(
        "[IMAGE] [HIT]{} {} tmpl={:?} roi=({},{} {}x{}) tmpl_sz={}x{} min={:.2} hits={} top=({},{}) conf={:.3}",
        file_note, op, tmpl_label, cache.xs, cache.ys, cache.roi_w, cache.roi_h, tw, th, min_conf,
        matches.len(), top.x, top.y, top.confidence
    );
}

fn log_image_haystack_result(
    op: &str,
    haystack: &Image,
    needle: &Template,
    min_conf: f32,
    matches: &[Match],
) {
    let tmpl_label = needle.name.as_deref().unwrap_or("<mem>");
    let (tw, th) = needle.image.dimensions();
    if matches.is_empty() {
        tracing::info!(
            "[IMAGE] [MISS] {} tmpl={:?} hay={}x{} tmpl_sz={}x{} min={:.2}",
            op, tmpl_label, haystack.width(), haystack.height(), tw, th, min_conf
        );
        return;
    }
    if min_conf < 0.30 && matches[0].confidence < 0.50 {
        let top = &matches[0];
        tracing::info!(
            "[IMAGE] [PROBE] {} tmpl={:?} hay={}x{} tmpl_sz={}x{} min={:.2} top=({},{}) s={:.2} conf={:.3}",
            op, tmpl_label, haystack.width(), haystack.height(), tw, th, min_conf,
            top.x, top.y, top.scale, top.confidence
        );
        return;
    }
    let (hw, hh) = (haystack.width() as i32, haystack.height() as i32);
    let mut x0 = hw;
    let mut y0 = hh;
    let mut x1 = 0i32;
    let mut y1 = 0i32;
    for m in matches {
        x0 = x0.min(m.x);
        y0 = y0.min(m.y);
        x1 = x1.max(m.x + m.w as i32);
        y1 = y1.max(m.y + m.h as i32);
    }
    let margin = 40i32;
    let cx0 = (x0 - margin).clamp(0, (hw - 1).max(0)) as u32;
    let cy0 = (y0 - margin).clamp(0, (hh - 1).max(0)) as u32;
    let cx1 = (x1 + margin).clamp(0, hw) as u32;
    let cy1 = (y1 + margin).clamp(0, hh) as u32;
    let cw = cx1.saturating_sub(cx0).max(1);
    let ch = cy1.saturating_sub(cy0).max(1);
    let crop = image::imageops::crop_imm(haystack, cx0, cy0, cw, ch).to_image();
    let local_matches: Vec<Match> = matches
        .iter()
        .map(|m| Match {
            x: m.x - cx0 as i32,
            y: m.y - cy0 as i32,
            w: m.w,
            h: m.h,
            confidence: m.confidence,
            scale: m.scale,
        })
        .collect();
    let saved = save_image_debug_hit_in(
        xbemod_common::logs_path("image_debug").as_path(),
        tmpl_label,
        crop,
        &local_matches,
    );
    let file_note = match &saved {
        Some((seq, path, cached)) => {
            let suffix = if *cached { " (cached)" } else { "" };
            format!(" #{:04} file={}{}", seq, path.display(), suffix)
        }
        None => String::new(),
    };
    let top = &matches[0];
    tracing::info!(
        "[IMAGE] [HIT]{} {} tmpl={:?} hay={}x{} tmpl_sz={}x{} min={:.2} hits={} top=({},{}) s={:.2} conf={:.3}",
        file_note, op, tmpl_label, haystack.width(), haystack.height(), tw, th, min_conf,
        matches.len(), top.x, top.y, top.scale, top.confidence
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_of_match() {
        let m = Match { x: 10, y: 20, w: 8, h: 6, confidence: 1.0, scale: 1.0 };
        assert_eq!(m.center(), (14, 23));
    }

    #[test]
    fn find_best_identical_image() {
        let mut haystack = ImageBuf::from_pixel(10, 10, image::Rgba([0, 0, 0, 255]));
        for y in 0..10 {
            for x in 0..10 {
                let v = ((x * 7 + y * 13) % 256) as u8;
                haystack.put_pixel(x, y, image::Rgba([v, v, v, 255]));
            }
        }
        let needle = Template::from_image(haystack.clone());
        let matcher = TemplateMatcher {
            min_confidence: 0.5,
            ..Default::default()
        };
        let m = matcher.find_best(&haystack, &needle);
        assert!(m.is_some());
        let m = m.unwrap();
        assert!(m.confidence > 0.9);
    }

    #[test]
    fn find_all_cached_detects_sharp_peak_at_odd_coords() {
        let mut hay = ImageBuf::from_pixel(64, 64, image::Rgba([20, 40, 60, 255]));
        let mut tmpl_img = ImageBuf::from_pixel(16, 16, image::Rgba([0, 0, 0, 255]));
        for y in 0..16u32 {
            for x in 0..16u32 {
                let v = if (x + y) % 2 == 0 { 240 } else { 15 };
                let r = if x % 2 == 0 { v } else { 255 - v };
                let px = image::Rgba([r, v, ((x * 37 + y * 53) % 256) as u8, 255]);
                tmpl_img.put_pixel(x, y, px);
                hay.put_pixel(23 + x, 21 + y, px);
            }
        }
        let cache = TemplateMatcher::prepare_region_cache(&hay, (0, 0, 64, 64)).unwrap();
        let tmpl = Template::from_image(tmpl_img).with_scales(vec![1.0]);
        let matcher = TemplateMatcher {
            min_confidence: 0.85,
            scales: vec![1.0],
            ..Default::default()
        };
        let hits = matcher.find_all_cached(&cache, &tmpl);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].x, hits[0].y), (23, 21));
        assert!(hits[0].confidence > 0.99);
    }

    #[test]
    fn image_debug_hit_saves_overlay_and_deduplicates() {
        let crop = ImageBuf::from_pixel(40, 40, image::Rgba([30, 50, 70, 255]));
        let matches = vec![Match {
            x: 10,
            y: 12,
            w: 16,
            h: 16,
            confidence: 0.94,
            scale: 1.0,
        }];
        let root = std::env::temp_dir().join(format!("xbemod_img_dbg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let (_, file1, cached1) =
            save_image_debug_hit_in(&root, "builderbase/boat_to_builder.png", crop.clone(), &matches)
                .expect("should save image hit");
        assert!(!cached1);
        assert!(file1.exists());

        let (_, file2, cached2) =
            save_image_debug_hit_in(&root, "builderbase/boat_to_builder.png", crop, &matches)
                .expect("should deduplicate");
        assert!(cached2);
        assert_eq!(file1, file2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_all_region_cached_nms_keeps_horizontal_duplicates() {
        let mut haystack = ImageBuf::from_pixel(120, 40, image::Rgba([20, 30, 40, 255]));
        let mut tmpl_img = ImageBuf::new(16, 16);
        for y in 0..16u32 {
            for x in 0..16u32 {
                let r = ((x * 13 + y * 5) % 256) as u8;
                let g = ((y * 17 + x * 3) % 256) as u8;
                let b = (((x + y) * 11) % 256) as u8;
                let px = image::Rgba([r, g, b, 255]);
                tmpl_img.put_pixel(x, y, px);
                haystack.put_pixel(12 + x, 12 + y, px);
                haystack.put_pixel(72 + x, 12 + y, px);
            }
        }
        let tmpl = Template {
            name: Some("dup_test".to_string()),
            image: tmpl_img,
            mask: None,
            scales: vec![1.0],
            orb_features: None,
        };
        let cache = TemplateMatcher::prepare_region_cache(&haystack, (0, 0, 120, 40)).unwrap();
        let matcher = TemplateMatcher {
            min_confidence: 0.9,
            scales: vec![1.0],
            ..Default::default()
        };

        // 1D Y-dedup drops the second horizontally aligned object.
        let y_dedup = matcher.find_all_region_cached(&cache, &tmpl);
        assert_eq!(y_dedup.len(), 1);

        // 2D IoU NMS keeps both objects.
        let mut nms_hits = matcher.find_all_region_cached_nms(&cache, &tmpl);
        assert_eq!(nms_hits.len(), 2);
        nms_hits.sort_by_key(|m| m.x);
        assert_eq!((nms_hits[0].x, nms_hits[0].y), (12, 12));
        assert_eq!((nms_hits[1].x, nms_hits[1].y), (72, 12));
    }

    #[test]
    fn same_size_batch_matches_exact_find_all_cached() {
        let mut hay = ImageBuf::from_pixel(160, 100, image::Rgba([25, 35, 45, 255]));
        let make_icon = |seed: u8| {
            let mut img = ImageBuf::from_pixel(40, 40, image::Rgba([0, 0, 0, 255]));
            for y in 0..40u32 {
                for x in 0..40u32 {
                    let r = ((x * 5 + seed as u32 * 13) % 256) as u8;
                    let g = ((y * 6 + seed as u32 * 29) % 256) as u8;
                    let b = (((x + y) * 3 + seed as u32 * 7) % 256) as u8;
                    img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
                }
            }
            img
        };
        let icon0 = make_icon(1);
        let icon1 = make_icon(9);
        // Place at odd coordinates, including duplicates of icon0
        image::imageops::overlay(&mut hay, &icon0, 13, 17);
        image::imageops::overlay(&mut hay, &icon0, 109, 19);
        image::imageops::overlay(&mut hay, &icon1, 57, 45);

        let t0 = Template::from_image(icon0).with_scales(vec![1.0]);
        let t1 = Template::from_image(icon1).with_scales(vec![1.0]);
        let batch = SameSizeTemplateBatch::new(&[&t0, &t1], 4).expect("batch should build");
        let cache = TemplateMatcher::prepare_region_cache(&hay, (0, 0, 160, 100)).unwrap();

        let mut hits = batch.find_all_cached(&cache, 0.80, 0.30);
        hits.sort_by_key(|(idx, m)| (*idx, m.x, m.y));
        assert_eq!(hits.len(), 3);
        assert_eq!((hits[0].0, hits[0].1.x, hits[0].1.y), (0, 13, 17));
        assert_eq!((hits[1].0, hits[1].1.x, hits[1].1.y), (0, 109, 19));
        assert_eq!((hits[2].0, hits[2].1.x, hits[2].1.y), (1, 57, 45));
        for &(_, ref m) in &hits {
            assert!(m.confidence > 0.999, "expected exact match, got {}", m.confidence);
        }
    }
}
