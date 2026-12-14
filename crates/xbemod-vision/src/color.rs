//! Color analysis: dominant color extraction, masking, histograms.
//! Replaces PixelSearch / ColorCheck functionality.

use crate::{Image, Rect};
use image::{
    ImageBuffer, Luma, Pixel, Rgba,
};

/// Analyzes colors within image regions.
pub struct ColorAnalyzer;

impl ColorAnalyzer {
    pub fn new() -> Self {
        Self
    }

    /// Read the RGBA color of a single pixel at (x, y).
    ///
    /// Returns `None` if the coordinate is outside the image bounds.
    pub fn pixel_color(&self, image: &Image, x: u32, y: u32) -> Option<Rgba<u8>> {
        if x >= image.width() || y >= image.height() {
            return None;
        }
        Some(image.get_pixel(x, y).to_rgba())
    }

    /// Check whether the pixel at (x, y) matches `target` within `tolerance`
    /// (Euclidean RGB distance). Returns `false` if out of bounds.
    ///
    /// Mirrors AutoIt `ColorCheck` at a single coordinate.
    pub fn color_at(&self, image: &Image, x: u32, y: u32, target: Rgba<u8>, tolerance: u8) -> bool {
        let Some(px) = self.pixel_color(image, x, y) else {
            if xbemod_common::debug_flags().is_pixel() {
                tracing::info!(
                    "[PIXEL] ({},{}) OUT_OF_BOUNDS ({}x{}) exp=#{:02X}{:02X}{:02X}",
                    x, y, image.width(), image.height(), target[0], target[1], target[2]
                );
            }
            return false;
        };
        let dr = px[0] as i32 - target[0] as i32;
        let dg = px[1] as i32 - target[1] as i32;
        let db = px[2] as i32 - target[2] as i32;
        let matched = (dr * dr + dg * dg + db * db) as f32 <= (tolerance as f32).powi(2);
        if xbemod_common::debug_flags().is_pixel() {
            tracing::info!(
                "[PIXEL] ({:>4},{:>4}) exp=#{:02X}{:02X}{:02X} act=#{:02X}{:02X}{:02X} tol={} -> {}",
                x, y, target[0], target[1], target[2], px[0], px[1], px[2], tolerance, matched
            );
        }
        matched
    }

    /// Extract the dominant color from a region using k-means clustering (k=1).
    pub fn dominant_color(&self, image: &Image, region: Option<Rect>) -> Rgba<u8> {
        let sub = match region {
            Some((x, y, w, h)) => {
                image::imageops::crop_imm(image, x as u32, y as u32, w as u32, h as u32).to_image()
            }
            None => image.clone(),
        };

        let mut total_r: u64 = 0;
        let mut total_g: u64 = 0;
        let mut total_b: u64 = 0;
        let mut count: u64 = 0;

        for pixel in sub.pixels() {
            let rgba = pixel.to_rgba();
            total_r += rgba[0] as u64;
            total_g += rgba[1] as u64;
            total_b += rgba[2] as u64;
            count += 1;
        }

        if count == 0 {
            return Rgba([0, 0, 0, 255]);
        }

        Rgba([
            (total_r / count) as u8,
            (total_g / count) as u8,
            (total_b / count) as u8,
            255,
        ])
    }

    /// Create a binary mask where pixels match `target` within `tolerance`.
    pub fn color_mask(
        &self,
        image: &Image,
        target: Rgba<u8>,
        tolerance: u8,
    ) -> ImageBuffer<Luma<u8>, Vec<u8>> {
        let (w, h) = image.dimensions();
        let mut mask = ImageBuffer::new(w, h);
        for (x, y, pixel) in image.enumerate_pixels() {
            let rgba = pixel.to_rgba();
            let dr = rgba[0] as i32 - target[0] as i32;
            let dg = rgba[1] as i32 - target[1] as i32;
            let db = rgba[2] as i32 - target[2] as i32;
            let dist = (dr * dr + dg * dg + db * db) as f32;
            let val = if dist <= (tolerance as f32).powi(2) {
                255u8
            } else {
                0u8
            };
            mask.put_pixel(x, y, Luma([val]));
        }
        mask
    }

    /// Build a grayscale histogram of a region.
    pub fn histogram(&self, image: &Image, region: Option<Rect>) -> [u64; 256] {
        let sub = match region {
            Some((x, y, w, h)) => {
                image::imageops::crop_imm(image, x as u32, y as u32, w as u32, h as u32).to_image()
            }
            None => image.clone(),
        };
        let mut hist = [0u64; 256];
        for pixel in sub.pixels() {
            let rgba = pixel.to_rgba();
            let gray = ((rgba[0] as u32 * 299 + rgba[1] as u32 * 587 + rgba[2] as u32 * 114) / 1000) as u8;
            hist[gray as usize] += 1;
        }
        hist
    }

    /// Check whether a target color is present above a threshold fraction.
    pub fn is_color_present(&self, image: &Image, target: Rgba<u8>, threshold: f32) -> bool {
        let total = (image.width() * image.height()) as f32;
        if total == 0.0 {
            return false;
        }
        let mut hits = 0u32;
        for pixel in image.pixels() {
            let rgba = pixel.to_rgba();
            let dr = rgba[0] as i32 - target[0] as i32;
            let dg = rgba[1] as i32 - target[1] as i32;
            let db = rgba[2] as i32 - target[2] as i32;
            if dr * dr + dg * dg + db * db <= 400 {
                hits += 1;
            }
        }
        (hits as f32 / total) >= threshold
    }
}

impl Default for ColorAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dominant_color_solid() {
        let img = ImageBuffer::from_pixel(4, 4, Rgba([10, 20, 30, 255]));
        let analyzer = ColorAnalyzer::new();
        let c = analyzer.dominant_color(&img, None);
        assert_eq!(c, Rgba([10, 20, 30, 255]));
    }

    #[test]
    fn color_mask_works() {
        let img = ImageBuffer::from_pixel(2, 2, Rgba([100, 100, 100, 255]));
        let analyzer = ColorAnalyzer::new();
        let mask = analyzer.color_mask(&img, Rgba([100, 100, 100, 255]), 10);
        assert_eq!(mask.get_pixel(0, 0).0[0], 255);
        let mask2 = analyzer.color_mask(&img, Rgba([0, 0, 0, 255]), 10);
        assert_eq!(mask2.get_pixel(0, 0).0[0], 0);
    }

    #[test]
    fn pixel_color_and_color_at() {
        let img = ImageBuffer::from_pixel(2, 2, Rgba([200, 100, 50, 255]));
        let analyzer = ColorAnalyzer::new();
        assert_eq!(analyzer.pixel_color(&img, 1, 1), Some(Rgba([200, 100, 50, 255])));
        assert_eq!(analyzer.pixel_color(&img, 5, 5), None);
        assert!(analyzer.color_at(&img, 0, 0, Rgba([200, 100, 50, 255]), 10));
        assert!(!analyzer.color_at(&img, 0, 0, Rgba([0, 0, 0, 255]), 10));
        assert!(!analyzer.color_at(&img, 9, 9, Rgba([200, 100, 50, 255]), 10));
    }
}
