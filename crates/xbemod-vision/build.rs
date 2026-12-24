//! Build script: embed `<workspace>/assets` into the binary when `embed-assets` feature is enabled.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_files(root: &Path, cur: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(cur) else {
        return;
    };
    let mut items: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    items.sort();
    for path in items {
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            collect_files(root, &path, out);
        } else if path.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(rel) = path.strip_prefix(root) {
                let key = rel.to_string_lossy().replace('\\', "/");
                out.push((key, path));
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_EMBED_ASSETS");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("embedded_assets.rs");

    if env::var_os("CARGO_FEATURE_EMBED_ASSETS").is_none() {
        fs::write(
            dest,
            "pub static EMBEDDED_ASSETS: &[(&str, &[u8])] = &[];\n",
        )
        .expect("write empty embedded_assets.rs");
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let assets_dir = manifest_dir.join("..").join("..").join("assets");
    println!("cargo:rerun-if-changed={}", assets_dir.display());

    let mut files = Vec::new();
    if assets_dir.is_dir() {
        collect_files(&assets_dir, &assets_dir, &mut files);
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut src = String::from("pub static EMBEDDED_ASSETS: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in &files {
        let abs_str = abs.canonicalize().unwrap_or_else(|_| abs.clone());
        let abs_norm = abs_str.to_string_lossy().replace('\\', "/");
        src.push_str(&format!(
            "    ({:?}, include_bytes!({:?})),\n",
            rel, abs_norm
        ));
    }
    src.push_str("];\n");

    fs::write(dest, src).expect("write embedded_assets.rs");
}