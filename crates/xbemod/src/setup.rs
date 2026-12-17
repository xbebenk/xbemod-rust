//! Shared setup utilities for CLI commands.

use anyhow::Result;
use std::path::{Path, PathBuf};
use xbemod_common::Profile;
use xbemod_core::auto_upgrade::assets::AutoUpgradeAssets;
use xbemod_core::{Bot, CoCScreenConfig};
use xbemod_emulator::{
    connect_mumu_session, detect_mumu_paths, EmulatorSessionConfig, MuMuPaths,
};
use xbemod_vision::{Image, SymbolOcr};

/// OCR font paths.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct OcrFonts {
    pub coc_ms: PathBuf,
    pub coc_builders: PathBuf,
    pub coc_upgrademenu_name: PathBuf,
    pub coc_upgrademenu_cost: PathBuf,
}

#[allow(dead_code)]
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

/// Load all OCR fonts under `assets/ocr_symbols` into an existing [`SymbolOcr`] instance.
pub fn load_ocr_fonts_into(ocr: &mut SymbolOcr) -> Result<()> {
    let base = PathBuf::from("assets").join("ocr_symbols");
    let loaded = ocr.load_fonts_dir(&base)?;
    tracing::debug!("Loaded {} OCR font folder(s) from {}", loaded, base.display());
    ocr.min_confidence = 0.60;
    Ok(())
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

/// Setup a Bot (launch/foreground app, shared folder, capture) for one-shot commands.
/// Also loads auto-upgrade assets and OCR fonts.
pub async fn setup_bot(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Bot> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let mut sess_cfg = EmulatorSessionConfig::from(&profile.config.general);
    sess_cfg.headless = profile.config.advanced.headless;
    if let Some(ov) = instance_override {
        sess_cfg.instance = ov;
    }
    let session = connect_mumu_session(&sess_cfg).await?;

    let mut bot = Bot::new(profile, session.emulator, session.capture);
    bot.package = session.package;
    bot.screenshot_path = session.screenshot_path;
    bot.screen_cfg = CoCScreenConfig::default();

    bot.auto_upgrade_assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));
    bot.attack_assets = xbemod_core::attack::AttackBarAssets::load(Path::new("assets/templates/attack_bar"));
    {
        let mut ocr = bot.auto_upgrade_ocr.borrow_mut();
        load_ocr_fonts_into(&mut ocr)?;
    }

    Ok(bot)
}

/// Launch/foreground the configured instance and capture one fresh screenshot.
pub async fn capture_fresh_screen(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Image> {
    let profile = Profile::load(profiles_dir.join(&profile_name))?;
    let mut sess_cfg = EmulatorSessionConfig::from(&profile.config.general);
    sess_cfg.headless = profile.config.advanced.headless;
    if let Some(ov) = instance_override {
        sess_cfg.instance = ov;
    }
    let mut session = connect_mumu_session(&sess_cfg).await?;
    session.emulator.take_screenshot(&session.screenshot_path).await?;
    Ok(session.capture.capture(None).await?)
}