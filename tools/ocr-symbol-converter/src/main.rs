//! OCR Symbol Converter tool.
//!
//! Converts listSymbols_xxx/ PNG folders into embedded FontSymbols assets.
//!
//! Usage:
//!   ocr-symbol-converter <source_dir> <output_dir>
//!
//! Example:
//!   ocr-symbol-converter "C:\Users\xbe\Desktop\ImglocUtilities\MBR OCR TOOL v4.1\listSymbols_coc-build" assets/ocr_symbols/coc-build

use anyhow::Result;
use std::path::Path;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: ocr-symbol-converter <source_dir> <output_dir>");
        std::process::exit(1);
    }
    let source = Path::new(&args[1]);
    let output = Path::new(&args[2]);

    tracing_subscriber::fmt().init();

    convert_font(source, output)?;

    println!("OCR symbol conversion complete.");
    Ok(())
}

fn convert_font(source: &Path, output: &Path) -> Result<()> {
    if !source.is_dir() {
        anyhow::bail!("source directory not found: {}", source.display());
    }
    std::fs::create_dir_all(output)?;

    let mut symbols_json = serde_json::Map::new();
    let mut widths: Vec<u32> = Vec::new();
    let mut heights: Vec<u32> = Vec::new();

    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let ch = parse_symbol_char(stem);
        let img = image::open(&path)?.to_rgba8();
        let (w, h) = img.dimensions();
        widths.push(w);
        heights.push(h);

        // Copy to output
        let out_name = format!("image_{}.png", ch);
        std::fs::copy(&path, output.join(&out_name))?;

        symbols_json.insert(
            ch.to_string(),
            serde_json::json!({"width": w, "height": h}),
        );
    }

    let meta = serde_json::json!({
        "char_width_range": [widths.iter().min().unwrap_or(&0), widths.iter().max().unwrap_or(&0)],
        "char_height_range": [heights.iter().min().unwrap_or(&0), heights.iter().max().unwrap_or(&0)],
        "symbols": symbols_json,
    });

    let meta_json = serde_json::to_string_pretty(&meta)?;
    std::fs::write(output.join("meta.json"), meta_json)?;

    println!("Converted {} symbols to {}", widths.len(), output.display());
    Ok(())
}

fn parse_symbol_char(stem: &str) -> char {
    // Convention: image_X.png or image_UP_X.png or image_*.png
    let s = stem.strip_prefix("image_").unwrap_or(stem);
    let s = s.strip_prefix("UP_").unwrap_or(s);
    // Take first char of stem after stripping
    s.chars().next().unwrap_or('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_symbol_char_basic() {
        assert_eq!(parse_symbol_char("image_0"), '0');
        assert_eq!(parse_symbol_char("image_UP_A"), 'A');
        assert_eq!(parse_symbol_char("image_a"), 'a');
    }
}
