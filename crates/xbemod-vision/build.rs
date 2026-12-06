//! Build automation: asset embedding (stub).
//!
//! Asset embedding (templates + OCR symbols) will be implemented once the
//! `assets/` tree is populated. For now this is a no-op so the crate builds.

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:warning=xbemod-vision asset embedding is a stub (no assets embedded yet)");
}