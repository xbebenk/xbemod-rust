//! Granular runtime debug flags controlled from Vision Tester.

use std::cell::Cell;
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

thread_local! {
    static SUPPRESS_PIXEL_LOG: Cell<u32> = const { Cell::new(0) };
    static SUPPRESS_IMAGE_LOG: Cell<u32> = const { Cell::new(0) };
}

/// Returns true if raw per-pixel `[PIXEL]` logging should be emitted on the current thread.
#[inline]
pub fn log_pixel_enabled() -> bool {
    debug_flags().is_pixel() && SUPPRESS_PIXEL_LOG.with(|c| c.get() == 0)
}

/// Returns true if `[IMAGE]` / `[SCREEN-TMPL]` logging should be emitted on the current thread.
#[inline]
pub fn log_image_enabled() -> bool {
    debug_flags().is_image() && SUPPRESS_IMAGE_LOG.with(|c| c.get() == 0)
}

/// Run `f` on the current thread with raw `[PIXEL]` logs suppressed (image/overlay saves unaffected).
pub fn with_pixel_log_suppressed<R>(f: impl FnOnce() -> R) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            SUPPRESS_PIXEL_LOG.with(|c| c.set(c.get().saturating_sub(1)));
        }
    }
    SUPPRESS_PIXEL_LOG.with(|c| c.set(c.get().saturating_add(1)));
    let _g = Guard;
    f()
}

/// Run `f` on the current thread with `[IMAGE]` / `[SCREEN-TMPL]` logs suppressed.
pub fn with_image_log_suppressed<R>(f: impl FnOnce() -> R) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            SUPPRESS_IMAGE_LOG.with(|c| c.set(c.get().saturating_sub(1)));
        }
    }
    SUPPRESS_IMAGE_LOG.with(|c| c.set(c.get().saturating_add(1)));
    let _g = Guard;
    f()
}