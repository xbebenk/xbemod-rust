//! Shared setup utilities for CLI commands.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;
use xbemod_common::{Profile, Result as CommonResult};
use xbemod_emulator::{
    build_control, check_shared_folder, detect_mumu_paths, ensure_app_foreground, launch_mumu,
    resolve_shared_folder, MuMuPaths, EmulatorControl,
};
use xbemod_vision::{Image, ScreenCapture, SharedFolderCapture, SymbolOcr};
use xbemod_core::{Bot, CoCScreenConfig, RunState, wait_main_screen};

/// Re-export commonly used auto-upgrade types
pub use xbemod_core::auto_upgrade::assets::AutoUpgradeAssets;
pub use xbemod_core::auto_upgrade::models::{AutoUpgradeConfig, UpgradeSession};
pub use xbemod_core::auto_upgrade::roi::AutoUpgradeRoiConfig;
pub use xbemod_core::auto_upgrade::vision::find_upgrade_rows;

/// OCR font paths.
#[derive(Clone, Debug)]
pub struct OcrFonts {
    pub coc_ms: PathBuf,
    pub coc_builders: PathBuf,
    pub coc_upgrademenu_name: PathBuf,
    pub coc_upgrademenu_cost: PathBuf,
}

impl OcrFonts {
    pub fn default() -> Self {
        let base = PathBuf::from("assets").join("ocr_symbols");
        Self {
            coc_ms: base.join("coc-ms"),
            coc_builders: base.join("coc-Builders"),
            coc_upgrademenu_name: base.join("coc-upgrademenu-name"),
            coc_upgrademenu_cost: base.join("coc-upgrademenu-cost"),
        }
    }
}

/// Load all OCR fonts into a SymbolOcr instance.
pub fn load_ocr_fonts() -> Result<SymbolOcr> {
    let mut ocr = SymbolOcr::new();
    let fonts = OcrFonts::default();
    ocr.load_font("coc-ms", &fonts.coc_ms)?;
    ocr.load_font("coc-Builders", &fonts.coc_builders)?;
    ocr.load_font("coc-upgrademenu-name", &fonts.coc_upgrademenu_name)?;
    ocr.load_font("coc-upgrademenu-cost", &fonts.coc_upgrademenu_cost)?;
    Ok(ocr)
}

/// Helper terpusat untuk load profile, deteksi path MuMu, dan parse instance index.
pub async fn resolve_target(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<(Profile, MuMuPaths, u32, String)> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let cfg = &profile.config.general;
    let paths = detect_mumu_paths(&cfg.install_dir, &cfg.adb_path)?;
    let instance_str = instance_override.unwrap_or_else(|| cfg.instance.clone());
    let index: u32 = instance_str
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid instance index '{}' (expected a number)", instance_str))?;
    Ok((profile, paths, index, instance_str))
}

/// Helper terpusat untuk memastikan game foreground + memvalidasi shared folder.
pub async fn prepare_app_and_shared(
    profile: &Profile,
    paths: &MuMuPaths,
    serial: &str,
    instance_str: &str,
) -> Result<(String, PathBuf, PathBuf)> {
    let cfg = &profile.config.general;
    let package = if cfg.package_name.is_empty() {
        xbemod_emulator::DEFAULT_PACKAGE.to_string()
    } else {
        cfg.package_name.clone()
    };
    ensure_app_foreground(&paths.adb, serial, &package, Duration::from_secs(120)).await?;

    let shared = resolve_shared_folder(paths, &cfg.shared_folder_path, instance_str);
    check_shared_folder(&shared)?;
    let screenshot_path = shared.join("screenshot.png");
    Ok((package, shared, screenshot_path))
}

/// Setup a Bot (launch/foreground app, shared folder, capture) for one-shot commands.
/// Also loads auto-upgrade assets and OCR fonts.
pub async fn setup_bot(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Bot> {
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info);
    let capture = SharedFolderCapture::new(shared);

    let mut bot = Bot::new(profile, Box::new(emulator), Box::new(capture));
    bot.adb_path = paths.adb;
    bot.serial = info.serial;
    bot.package = package;
    bot.screenshot_path = screenshot_path;
    bot.screen_cfg = xbemod_core::CoCScreenConfig::default();
    bot.minitouch_path = PathBuf::from("tools").join("minitouch").join("minitouch");

    // Load auto-upgrade assets
    bot.auto_upgrade_assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));

    // Load OCR fonts for auto-upgrade
    {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        let fonts = OcrFonts::default();
        ocr.load_font("coc-ms", &fonts.coc_ms)?;
        ocr.load_font("coc-Builders", &fonts.coc_builders)?;
        ocr.load_font("coc-upgrademenu-name", &fonts.coc_upgrademenu_name)?;
        ocr.load_font("coc-upgrademenu-cost", &fonts.coc_upgrademenu_cost)?;
    }

    Ok(bot)
}

/// Launch/foreground the configured instance and capture one fresh screenshot.
pub async fn capture_fresh_screen(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Image> {
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (_package, shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info);
    emulator.take_screenshot(&screenshot_path).await?;
    let mut capture = SharedFolderCapture::new(shared);
    Ok(capture.capture(None).await?)
}