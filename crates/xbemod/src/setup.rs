//! Shared setup utilities for CLI commands.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;
use xbemod_common::Profile;
use xbemod_core::auto_upgrade::assets::AutoUpgradeAssets;
use xbemod_core::{Bot, CoCScreenConfig};
use xbemod_emulator::{
    build_control, check_shared_folder, detect_mumu_paths, ensure_app_foreground, launch_mumu,
    resolve_shared_folder, EmulatorControl, MuMuPaths,
};
use xbemod_emulator::AdbMemoryCapture;
use xbemod_vision::{Image, ScreenCapture, SymbolOcr};

/// Map profile `InputMode` to emulator `TouchBackend`.
pub fn to_touch_backend(mode: xbemod_common::InputMode) -> xbemod_emulator::TouchBackend {
    match mode {
        xbemod_common::InputMode::Minitouch => xbemod_emulator::TouchBackend::Minitouch,
        xbemod_common::InputMode::LegacyAdb => xbemod_emulator::TouchBackend::LegacyAdb,
    }
}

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

/// Load all OCR fonts into an existing [`SymbolOcr`] instance.
pub fn load_ocr_fonts_into(ocr: &mut SymbolOcr) -> Result<()> {
    let fonts = OcrFonts::default();
    ocr.load_font("coc-ms", &fonts.coc_ms)?;
    ocr.load_font("coc-Builders", &fonts.coc_builders)?;
    ocr.load_font("coc-upgrademenu-name", &fonts.coc_upgrademenu_name)?;
    ocr.load_font("coc-upgrademenu-cost", &fonts.coc_upgrademenu_cost)?;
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

struct ConnectedInstance {
    profile: Profile,
    paths: MuMuPaths,
    index: u32,
    serial: String,
    package: String,
    screenshot_path: PathBuf,
    emulator: Box<dyn EmulatorControl>,
    capture: Box<dyn ScreenCapture>,
}

async fn connect_instance(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<ConnectedInstance> {
    let (profile, paths, index, instance_str) =
        resolve_target(profile_name, profiles_dir, instance_override).await?;
    let info = launch_mumu(&paths, index, profile.config.general.auto_launch).await?;
    let (package, _shared, screenshot_path) =
        prepare_app_and_shared(&profile, &paths, &info.serial, &instance_str).await?;

    let emulator = build_control(&paths, &info)
        .with_touch_backend(
            to_touch_backend(profile.config.general.input_mode),
            "tools/minitouch/minitouch",
        )
        .with_skip_disk_screenshot(true);
    let capture = Box::new(AdbMemoryCapture::new(&paths.adb, &info.serial));

    Ok(ConnectedInstance {
        profile,
        paths,
        index,
        serial: info.serial,
        package,
        screenshot_path,
        emulator: Box::new(emulator),
        capture,
    })
}

/// Setup a Bot (launch/foreground app, shared folder, capture) for one-shot commands.
/// Also loads auto-upgrade assets and OCR fonts.
pub async fn setup_bot(
    profile_name: String,
    profiles_dir: PathBuf,
    instance_override: Option<String>,
) -> Result<Bot> {
    let conn = connect_instance(profile_name, profiles_dir, instance_override).await?;

    let mut bot = Bot::new(conn.profile, conn.emulator, conn.capture);
    bot.adb_path = conn.paths.adb.clone();
    bot.mumu_paths = Some(conn.paths);
    bot.instance_index = Some(conn.index);
    bot.serial = conn.serial;
    bot.package = conn.package;
    bot.screenshot_path = conn.screenshot_path;
    bot.screen_cfg = CoCScreenConfig::default();
    bot.minitouch_path = PathBuf::from("tools").join("minitouch").join("minitouch");

    bot.auto_upgrade_assets = AutoUpgradeAssets::load(Path::new("assets/templates/auto_upgrade"));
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
    let mut conn = connect_instance(profile_name, profiles_dir, instance_override).await?;
    conn.emulator.take_screenshot(&conn.screenshot_path).await?;
    Ok(conn.capture.capture(None).await?)
}
