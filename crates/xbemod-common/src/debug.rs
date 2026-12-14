//! Granular runtime debug flags controlled from Vision Tester.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Atomic debug toggles for specific subsystems (`Image`, `Pixel`, `OCR`, `Click`).
pub struct DebugFlags {
    pub image: AtomicBool,
    pub pixel: AtomicBool,
    pub ocr: AtomicBool,
    pub click: AtomicBool,
}

impl DebugFlags {
    pub const fn new() -> Self {
        Self {
            image: AtomicBool::new(false),
            pixel: AtomicBool::new(false),
            ocr: AtomicBool::new(false),
            click: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn is_image(&self) -> bool {
        self.image.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn is_pixel(&self) -> bool {
        self.pixel.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn is_ocr(&self) -> bool {
        self.ocr.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn is_click(&self) -> bool {
        self.click.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn set_image(&self, on: bool) {
        self.image.store(on, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_pixel(&self, on: bool) {
        self.pixel.store(on, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_ocr(&self, on: bool) {
        self.ocr.store(on, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_click(&self, on: bool) {
        self.click.store(on, Ordering::Relaxed);
    }

    #[inline]
    pub fn any(&self) -> bool {
        self.is_image() || self.is_pixel() || self.is_ocr() || self.is_click()
    }

    #[inline]
    pub fn set_all(&self, on: bool) {
        self.set_image(on);
        self.set_pixel(on);
        self.set_ocr(on);
        self.set_click(on);
    }
}

impl Default for DebugFlags {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_DEBUG_FLAGS: OnceLock<DebugFlags> = OnceLock::new();

/// Global singleton debug flags shared across crates.
#[inline]
pub fn debug_flags() -> &'static DebugFlags {
    GLOBAL_DEBUG_FLAGS.get_or_init(DebugFlags::new)
}

/// Returns true if either profile `debug_images` or Vision Test `Image` debug toggle is enabled.
#[inline]
pub fn save_debug_images(cfg_enabled: bool) -> bool {
    cfg_enabled || debug_flags().is_image()
}