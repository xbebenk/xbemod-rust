//! Vision stack: screen capture, template matching, color analysis, symbol OCR.
//!
//! Clean-room implementation that replaces MyBot.run.dll / ImgLoc functionality
//! without depending on any external compiled DLL.

//#![warn(missing_docs)]

pub mod assets;
pub mod capture;
pub mod color;
pub mod ocr;
pub mod template;

pub use capture::{ScreenCapture, SharedFolderCapture};
pub use color::ColorAnalyzer;
pub use ocr::{SymbolOcr, FontSymbols, OcrResult};
pub use template::{TemplateMatcher, Template, Match, SameSizeTemplateBatch};

pub type Image = image::RgbaImage;
pub type ImageBuf = image::ImageBuffer<image::Rgba<u8>, Vec<u8>>;
pub type Rect = (i32, i32, u32, u32); // (x, y, width, height)

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_contains() {
        let r: Rect = (10, 20, 100, 200);
        let (x, y, w, h) = r;
        assert_eq!(x, 10);
        assert_eq!(y, 20);
        assert_eq!(w, 100);
        assert_eq!(h, 200);
    }
}
