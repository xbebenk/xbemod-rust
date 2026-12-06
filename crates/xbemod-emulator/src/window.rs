//! Emulator window geometry via MuMuManager.
//!
//! `MuMuManager control -v <index> layout_window` with no arguments returns the
//! current window rectangle as JSON: `{ "x": .., "y": .., "width": .., "height": .. }`.

use crate::MuMuPaths;
use anyhow::{anyhow, Result};
use tokio::process::Command;

/// Window rectangle in screen coordinates: (left, top, width, height).
pub type WindowRect = (i32, i32, u32, u32);

/// Query the emulator window rectangle for an instance.
///
/// Returns `None` if the instance is not running or the rectangle cannot be
/// read.
pub async fn get_window_rect(paths: &MuMuPaths, index: u32) -> Result<Option<WindowRect>> {
    let output = Command::new(&paths.mumu_manager)
        .arg("control")
        .arg("-v")
        .arg(index.to_string())
        .arg("layout_window")
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager layout_window: {}", e))?;
    if !output.status.success() {
        return Ok(None);
    }
    let value: serde_json::Value = match serde_json::from_slice(&output.stdout) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let get = |k: &str| value.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    let x = get("x") as i32;
    let y = get("y") as i32;
    let w = get("width").max(0) as u32;
    let h = get("height").max(0) as u32;
    if w == 0 || h == 0 {
        return Ok(None);
    }
    Ok(Some((x, y, w, h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rect_json() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"height":720,"width":1080,"x":0,"y":0}"#).unwrap();
        let get = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
        assert_eq!((get("x") as i32, get("y") as i32, get("width") as u32, get("height") as u32), (0, 0, 1080, 720));
    }
}