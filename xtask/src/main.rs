//! Build automation: asset embedding, code generation.
//!
//! Run with: cargo run -p xtask

fn main() {
    println!("xbeMod xtask - build automation");
    println!("Available tasks:");
    println!("  embed-assets   Embed template/OCR assets into source");
    println!("  gen-code       Generate boilerplate code");
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}
