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

/// Show or hide the emulator window via `MuMuManager control -v <index> show_window|hide_window`.
pub async fn set_window_visible(paths: &MuMuPaths, index: u32, visible: bool) -> Result<()> {
    let action = if visible { "show_window" } else { "hide_window" };
    let mut cmd = Command::new(&paths.mumu_manager);
    cmd.arg("control")
        .arg("-v")
        .arg(index.to_string())
        .arg(action);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager {}: {}", action, e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("MuMuManager {} failed: {}", action, stderr.trim()));
    }
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&output.stdout) {
        if let Some(code) = v.get("errcode").and_then(|c| c.as_i64()) {
            if code != 0 {
                let msg = v.get("errmsg").and_then(|m| m.as_str()).unwrap_or("");
                return Err(anyhow!("MuMuManager {} errcode {}: {}", action, code, msg));
            }
        }
    }
    Ok(())
}

/// Hide the emulator window for an instance.
pub async fn hide_window(paths: &MuMuPaths, index: u32) -> Result<()> {
    set_window_visible(paths, index, false).await
}

fn parse_hwnd_value(v: &serde_json::Value) -> Option<usize> {
    match v {
        serde_json::Value::String(s) => {
            let trimmed = s.trim().trim_start_matches("0x").trim_start_matches("0X");
            if trimmed.is_empty() {
                None
            } else {
                usize::from_str_radix(trimmed, 16).ok()
            }
        }
        serde_json::Value::Number(n) => n.as_u64().map(|x| x as usize).filter(|&x| x != 0),
        _ => None,
    }
}

pub(crate) fn extract_main_wnd(value: &serde_json::Value, index: u32) -> Option<usize> {
    let key = index.to_string();
    let item = if value.get("main_wnd").is_some() || value.get("is_process_started").is_some() {
        value
    } else if let Some(sub) = value.get(&key) {
        sub
    } else {
        value
    };
    if item.get("is_process_started").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    item.get("main_wnd").and_then(parse_hwnd_value)
}

#[cfg(windows)]
fn hwnd_is_visible(hwnd: usize) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsWindowVisible(h_wnd: *mut std::ffi::c_void) -> i32;
    }
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as *mut std::ffi::c_void) != 0 }
}

#[cfg(not(windows))]
fn hwnd_is_visible(_hwnd: usize) -> bool {
    false
}

/// Check whether an instance's main emulator window is currently visible (`Some(true)`),
/// hidden (`Some(false)`), or not running / unavailable (`None`).
pub async fn is_window_visible(paths: &MuMuPaths, index: u32) -> Result<Option<bool>> {
    let mut cmd = Command::new(&paths.mumu_manager);
    cmd.arg("info").arg("-v").arg(index.to_string());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| anyhow!("failed to run MuMuManager info: {}", e))?;
    if !output.status.success() {
        return Ok(None);
    }
    let value: serde_json::Value = match serde_json::from_slice(&output.stdout) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let Some(hwnd) = extract_main_wnd(&value, index) else {
        return Ok(None);
    };
    if cfg!(windows) {
        Ok(Some(hwnd_is_visible(hwnd)))
    } else {
        Ok(None)
    }
}

/// Show the emulator window for an instance.
pub async fn show_window(paths: &MuMuPaths, index: u32) -> Result<()> {
    set_window_visible(paths, index, true).await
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

    #[test]
    fn extract_main_wnd_handles_direct_and_keyed_json() {
        let direct: serde_json::Value = serde_json::from_str(
            r#"{"index":"3","is_process_started":true,"main_wnd":"000300C4"}"#,
        )
        .unwrap();
        assert_eq!(extract_main_wnd(&direct, 3), Some(0x0003_00C4));

        let keyed: serde_json::Value = serde_json::from_str(
            r#"{"3":{"index":"3","is_process_started":true,"main_wnd":"000300C4"}}"#,
        )
        .unwrap();
        assert_eq!(extract_main_wnd(&keyed, 3), Some(0x0003_00C4));

        let stopped: serde_json::Value = serde_json::from_str(
            r#"{"index":"3","is_process_started":false,"main_wnd":"000300C4"}"#,
        )
        .unwrap();
        assert_eq!(extract_main_wnd(&stopped, 3), None);
    }
}