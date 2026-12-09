//! Game screen detection via pixel checks.
//!
//! Clash of Clans loads in stages (Supercell logo -> loading bar -> main
//! screen). Pixel checks at fixed coordinates let the bot know which stage it
//! is in. All coordinates/colors live in [`CoCScreenConfig`] so they can be
//! tweaked in one place if the game UI changes. A `tolerance` handles minor
//! color differences across emulator/renderer settings.

use std::path::Path;
use std::time::Duration;
use xbemod_common::{Result, XbeModError};
use xbemod_emulator::EmulatorControl;
use xbemod_vision::{ColorAnalyzer, Image, ScreenCapture};
use image::Rgba;

/// A single pixel check: coordinate + expected color.
#[derive(Debug, Clone, Copy)]
pub struct PixelPoint {
    pub x: u32,
    pub y: u32,
    pub color: Rgba<u8>,
}

/// Coordinates and colors for the three loading stages.
///
/// Edit these values here if the game UI changes.
#[derive(Debug, Clone)]
pub struct CoCScreenConfig {
    /// Supercell logo stage: white on logo, black above it.
    pub logo: [PixelPoint; 2],
    /// Loading-bar stage: purple bar start, white "d" glyph.
    pub loading: [PixelPoint; 2],
    /// Main screen: cyan profile button, silver chat tab.
    pub main: [PixelPoint; 2],
    /// "Welcome Back" window: red title bar, white window bar.
    pub welcome: [PixelPoint; 2],
    /// Coordinates of the "Okay" button on the Welcome Back window.
    pub welcome_ok: (u32, u32),
    /// Gold Pass popup: two pixel checks.
    pub goldpass: [PixelPoint; 2],
    /// Coordinates of the button to dismiss the Gold Pass popup.
    pub goldpass_ok: (u32, u32),
    /// Snack Pack popup: two pixel checks.
    pub snackpack: [PixelPoint; 2],
    /// Coordinates of the button to dismiss the Snack Pack popup.
    pub snackpack_ok: (u32, u32),
    /// Snack Pack popup: two pixel checks.
    pub snackpack_collect: [PixelPoint; 2],
    /// Coordinates of the button to dismiss the Snack Pack popup.
    pub snackpack_collect_ok: (u32, u32),
    /// Problem popup (e.g. disconnected): greyed screen at two points.
    pub problem: [PixelPoint; 2],
    /// Coordinates of the "Okay" button on the problem popup.
    pub problem_ok: (u32, u32),
    /// chest page, open chest bonus
    pub chestpage: [PixelPoint; 2],
    /// coord to tap open chest
    pub chestpage_ok: (u32, u32),
    /// chest page, open chest bonus
    pub chestpage_collect: [PixelPoint; 2],
    /// coord to tap open chest
    pub chestpage_collect_ok: (u32, u32),
    /// Main-screen discriminator: normal village color at (1060,60).
    pub main_mode: PixelPoint,
    /// Main-screen discriminator: builder base color at (1060,60).
    pub builder_mode: PixelPoint,
    /// Profile/Settings modal close button (red X at 975,118).
    pub settings_close: PixelPoint,
    /// Per-channel RGB tolerance for every pixel check.
    pub tolerance: u8,
}

impl Default for CoCScreenConfig {
    fn default() -> Self {
        Self {
            logo: [
                PixelPoint { x: 520, y: 360, color: Rgba([0xFF, 0xFF, 0xFF, 255]) }, // check putih di logo supercell
                PixelPoint { x: 520, y: 130, color: Rgba([0x00, 0x00, 0x00, 255]) }, // check hitam di background
            ],
            loading: [
                PixelPoint { x: 404, y: 680, color: Rgba([0xAD, 0x2D, 0xBD, 255]) }, // check ungu di awal progressbar
                PixelPoint { x: 561, y: 661, color: Rgba([0xFF, 0xFF, 0xFF, 255]) }, // check putih huruf d (loading)
            ],
            main: [
                PixelPoint { x: 31, y: 20, color: Rgba([0x1F, 0xDC, 0xFE, 255]) }, // check cyan di profile button
                PixelPoint { x: 60, y: 340, color: Rgba([0xF7, 0xEF, 0xD0, 255]) }, // check silver di chat tab
            ],
            welcome: [
                PixelPoint { x: 812, y: 162, color: Rgba([0xC3, 0x37, 0x26, 255]) }, // check red window title
                PixelPoint { x: 812, y: 600, color: Rgba([0xE7, 0xE8, 0xE1, 255]) }, // check white window bar
            ],
            welcome_ok: (550, 600), // Okay button on Welcome Back Window
            goldpass: [
                PixelPoint { x: 935, y: 155, color: Rgba([0xF4, 0x15, 0x1D, 255]) }, // check red button
                PixelPoint { x: 952, y: 136, color: Rgba([0x5D, 0x55, 0x52, 255]) }, // check grey border
            ],
            goldpass_ok: (920, 150), // GoldPass dismiss-button coordinate.
            snackpack: [
                PixelPoint { x: 865, y: 415, color: Rgba([0xFC, 0xFB, 0xFC, 255]) }, // knife
                PixelPoint { x: 528, y: 248, color: Rgba([0x9F, 0x86, 0x63, 255]) }, // snackpack handle
            ],
            snackpack_ok: (355, 430), // Snack Pack dismiss-button coordinate.
            snackpack_collect: [
                PixelPoint { x: 600, y: 266, color: Rgba([0x78, 0xB9, 0xD9, 255]) }, // info icon on center of page
                PixelPoint { x: 520, y: 610, color: Rgba([0x88, 0xD4, 0x3B, 255]) }, // 8BD43B
            ],
            snackpack_collect_ok: (520, 600), // Snack Pack dismiss-button coordinate.
            problem: [
                PixelPoint { x: 335, y: 305, color: Rgba([0x1C, 0x1B, 0x1B, 255]) }, // check gray
                PixelPoint { x: 750, y: 305, color: Rgba([0x1C, 0x1B, 0x1B, 255]) }, // check gray
            ],
            problem_ok: (355, 430), // problemaffect
            chestpage: [
                PixelPoint { x: 165, y: 155, color: Rgba([0x79, 0x51, 0x2C, 255]) }, // check pilar kiri, warna krem
                PixelPoint { x: 822, y: 152, color: Rgba([0x99, 0x66, 0x31, 255]) }, // check pilar kanan, warna krem
            ],
            chestpage_ok: (355, 430), // open chest
            chestpage_collect: [
                PixelPoint { x: 550, y: 650, color: Rgba([0xDE, 0xA5, 0x79, 255]) }, // check lantai krem, dibawah button collect
                PixelPoint { x: 550, y: 622, color: Rgba([0x88, 0xD4, 0x3B, 255]) }, // check warna hijau di button collect
            ],
            chestpage_collect_ok: (550, 610), // click collect
            main_mode: PixelPoint { x: 1060, y: 60, color: Rgba([0xB8, 0x30, 0xD1, 255]) }, // check purple main (normal village)
            builder_mode: PixelPoint { x: 1060, y: 60, color: Rgba([0xA7, 0x44, 0xF5, 255]) }, // check purple builder base (night)
            settings_close: PixelPoint { x: 975, y: 118, color: Rgba([0xDE, 0x21, 0x25, 255]) }, // red X button on Settings modal
            tolerance: 20,
        }
    }
}

/// High-level loading stage detected from the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenStep {
    /// Supercell logo.
    Logo,
    /// Loading bar.
    Loading,
    /// "Welcome Back" popup over the main screen.
    Welcome,
    /// Gold Pass popup.
    GoldPass,
    /// Snack Pack popup.
    SnackPack,
    /// Snack Pack collect screen.
    SnackPackCollect,
    /// Problem popup (disconnected / another login / etc.).
    Problem,
    /// Chest page (tap to open chest).
    ChestPage,
    /// Chest page collect button.
    ChestPageCollect,
    /// Main screen (ready).
    MainScreen,
    /// Profile/Settings modal left open (can be dismissed via close X).
    SettingsModal,
    /// No known stage matched.
    Unknown,
}

/// Which main screen is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainKind {
    /// Normal (home) village.
    Normal,
    /// Builder base (night).
    Builder,
    /// Could not be determined.
    Unknown,
}

fn all_match(analyzer: &ColorAnalyzer, img: &Image, points: &[PixelPoint], tolerance: u8) -> bool {
    points
        .iter()
        .all(|p| analyzer.color_at(img, p.x, p.y, p.color, tolerance))
}

fn hex(c: Rgba<u8>) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Log every pixel check for a stage: coordinate, expected vs actual, match.
fn log_stage(analyzer: &ColorAnalyzer, img: &Image, name: &str, points: &[PixelPoint], tol: u8) {
    for p in points {
        match analyzer.pixel_color(img, p.x, p.y) {
            Some(actual) => {
                let m = analyzer.color_at(img, p.x, p.y, p.color, tol);
                tracing::debug!(
                    "pixel[{:<8}] ({:>4},{:>4}) expected {} actual {} match={}",
                    name,
                    p.x,
                    p.y,
                    hex(p.color),
                    hex(actual),
                    m
                );
            }
            None => {
                tracing::warn!(
                    "pixel[{:<8}] ({:>4},{:>4}) out of bounds (expected {})",
                    name,
                    p.x,
                    p.y,
                    hex(p.color)
                );
            }
        }
    }
}

/// Log all stage pixel checks for one captured frame.
pub fn log_all_pixels(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) {
    log_stage(analyzer, img, "logo", &cfg.logo, cfg.tolerance);
    log_stage(analyzer, img, "loading", &cfg.loading, cfg.tolerance);
    log_stage(analyzer, img, "welcome", &cfg.welcome, cfg.tolerance);
    log_stage(analyzer, img, "goldpass", &cfg.goldpass, cfg.tolerance);
    log_stage(analyzer, img, "snackpack", &cfg.snackpack, cfg.tolerance);
    log_stage(analyzer, img,"snackpack_collect",&cfg.snackpack_collect,cfg.tolerance);
    log_stage(analyzer, img, "problem", &cfg.problem, cfg.tolerance);
    log_stage(analyzer, img, "chestpage", &cfg.chestpage, cfg.tolerance);
    log_stage(analyzer, img, "chestpage_collect", &cfg.chestpage_collect, cfg.tolerance);
    log_stage(analyzer, img, "main", &cfg.main, cfg.tolerance);
    log_stage(analyzer, img, "mode", &[cfg.main_mode, cfg.builder_mode], cfg.tolerance);
    log_stage(analyzer, img, "settings", &[cfg.settings_close], cfg.tolerance);
}

/// Determine which main screen is showing (normal village vs builder base).
pub fn detect_main_kind(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> MainKind {
    if analyzer.color_at(img, cfg.main_mode.x, cfg.main_mode.y, cfg.main_mode.color, cfg.tolerance) {
        MainKind::Normal
    } else if analyzer.color_at(img, cfg.builder_mode.x, cfg.builder_mode.y, cfg.builder_mode.color, cfg.tolerance) {
        MainKind::Builder
    } else {
        MainKind::Unknown
    }
}

/// Classify the current screen into a loading stage.
pub fn detect_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> ScreenStep {
    if is_problem_affect(analyzer, img, cfg) {
        ScreenStep::Problem
    } else if is_welcome_page(analyzer, img, cfg) {
        ScreenStep::Welcome
     } else if is_goldpass_page(analyzer, img, cfg) {
        ScreenStep::GoldPass
    } else if is_snackpack_collect_page(analyzer, img, cfg) {
        ScreenStep::SnackPackCollect
    } else if is_snackpack_page(analyzer, img, cfg) {
        ScreenStep::SnackPack
    } else if is_chest_page_collect(analyzer, img, cfg) {
        ScreenStep::ChestPageCollect
    } else if is_chest_page(analyzer, img, cfg) {
        ScreenStep::ChestPage
    } else if is_main_screen(analyzer, img, cfg) {
        ScreenStep::MainScreen
    } else if is_loading(analyzer, img, cfg) {
        ScreenStep::Loading
    } else if is_logo(analyzer, img, cfg) {
        ScreenStep::Logo
    } else if is_settings_modal(analyzer, img, cfg) {
        ScreenStep::SettingsModal
    } else {
        ScreenStep::Unknown
    }
}

/// Supercell logo stage.
pub fn is_logo(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.logo, cfg.tolerance)
}

/// Loading-bar stage.
pub fn is_loading(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.loading, cfg.tolerance)
}

/// Main screen (either normal village or builder base).
pub fn is_main_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.main, cfg.tolerance)
}

/// "Welcome Back" popup.
pub fn is_welcome_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.welcome, cfg.tolerance)
}

/// Gold Pass popup.
pub fn is_goldpass_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.goldpass, cfg.tolerance)
}

/// Snack Pack popup.
pub fn is_snackpack_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.snackpack, cfg.tolerance)
}

/// Snack Pack collect screen.
pub fn is_snackpack_collect_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.snackpack_collect, cfg.tolerance)
}

/// Problem popup (disconnected / another login / etc.).
pub fn is_problem_affect(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.problem, cfg.tolerance)
}

/// Chest page (open chest bonus).
pub fn is_chest_page(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.chestpage, cfg.tolerance)
}

/// Chest page collect button.
pub fn is_chest_page_collect(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    all_match(analyzer, img, &cfg.chestpage_collect, cfg.tolerance)
}

/// Builder base (night) main screen.
pub fn is_builder_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    is_main_screen(analyzer, img, cfg) && detect_main_kind(analyzer, img, cfg) == MainKind::Builder
}

/// Normal (home) village main screen.
pub fn is_normal_screen(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    is_main_screen(analyzer, img, cfg) && detect_main_kind(analyzer, img, cfg) == MainKind::Normal
}

/// Profile/Settings modal (red close X button).
pub fn is_settings_modal(analyzer: &ColorAnalyzer, img: &Image, cfg: &CoCScreenConfig) -> bool {
    analyzer.color_at(
        img,
        cfg.settings_close.x,
        cfg.settings_close.y,
        cfg.settings_close.color,
        cfg.tolerance,
    )
}

/// Wait until the main screen is reached, capturing periodically.
///
/// A fresh screenshot is written via `emulator` before each read so stale
/// files are never classified. Returns an error if `timeout` elapses first.
pub async fn wait_main_screen(
    emulator: &dyn EmulatorControl,
    capture: &mut dyn ScreenCapture,
    screenshot_path: &Path,
    cfg: &CoCScreenConfig,
    timeout: Duration,
) -> Result<()> {
    let analyzer = ColorAnalyzer::new();
    let start = tokio::time::Instant::now();
    let interval = Duration::from_millis(1000);

    loop {
        emulator.take_screenshot(screenshot_path).await?;
        let img = capture.capture(None).await?;
        log_all_pixels(&analyzer, &img, cfg);
        match detect_screen(&analyzer, &img, cfg) {
            ScreenStep::MainScreen => {
                match detect_main_kind(&analyzer, &img, cfg) {
                    MainKind::Normal => tracing::info!("Main screen detected (normal village); ready."),
                    MainKind::Builder => tracing::info!("Main screen detected (builder base); ready."),
                    MainKind::Unknown => tracing::info!("Main screen detected (kind unknown); ready."),
                }
                return Ok(());
            }
            ScreenStep::Welcome => {
                let (x, y) = cfg.welcome_ok;
                tracing::info!("Welcome Back window detected; clicking Okay at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::GoldPass => {
                let (x, y) = cfg.goldpass_ok;
                tracing::info!("Gold Pass popup detected; clicking at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::SnackPack => {
                let (x, y) = cfg.snackpack_ok;
                tracing::info!("Snack Pack popup detected; clicking at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::SnackPackCollect => {
                let (x, y) = cfg.snackpack_collect_ok;
                tracing::info!(
                    "Snack Pack collect screen detected; tapping collect at ({},{}).",
                    x,
                    y
                );
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::Problem => {
                let (x, y) = cfg.problem_ok;
                tracing::warn!("Problem popup detected (disconnected?); dismissing at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::ChestPage => {
                let (x, y) = cfg.chestpage_ok;
                tracing::info!("Chest page detected; tapping open chest at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::ChestPageCollect => {
                let (x, y) = cfg.chestpage_collect_ok;
                tracing::info!("Chest collect button detected; tapping collect at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::SettingsModal => {
                let (x, y) = (cfg.settings_close.x, cfg.settings_close.y);
                tracing::info!("Settings modal detected; closing at ({},{}).", x, y);
                emulator.tap(x as i32, y as i32).await?;
            }
            ScreenStep::Logo => tracing::info!("Loading: Supercell logo..."),
            ScreenStep::Loading => tracing::info!("Loading: progress bar..."),
            ScreenStep::Unknown => tracing::warn!("Loading: unknown screen, waiting..."),
        }

        if start.elapsed() >= timeout {
            return Err(XbeModError::Capture(format!(
                "timed out waiting for main screen ({}s)",
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xbemod_vision::ImageBuf;

    fn img_with(points: &[PixelPoint]) -> Image {
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        for p in points {
            img.put_pixel(p.x, p.y, p.color);
        }
        img
    }

    #[test]
    fn detect_each_stage() {
        let cfg = CoCScreenConfig::default();
        let analyzer = ColorAnalyzer::new();

        let logo = img_with(&cfg.logo);
        assert_eq!(detect_screen(&analyzer, &logo, &cfg), ScreenStep::Logo);

        let loading = img_with(&cfg.loading);
        assert_eq!(detect_screen(&analyzer, &loading, &cfg), ScreenStep::Loading);

        let main = img_with(&cfg.main);
        assert_eq!(detect_screen(&analyzer, &main, &cfg), ScreenStep::MainScreen);

        let welcome = img_with(&cfg.welcome);
        assert_eq!(detect_screen(&analyzer, &welcome, &cfg), ScreenStep::Welcome);

        let goldpass = img_with(&cfg.goldpass);
        assert_eq!(detect_screen(&analyzer, &goldpass, &cfg), ScreenStep::GoldPass);

        let snackpack = img_with(&cfg.snackpack);
        assert_eq!(detect_screen(&analyzer, &snackpack, &cfg), ScreenStep::SnackPack);

        let snackpack_collect = img_with(&cfg.snackpack_collect);
        assert_eq!(detect_screen(&analyzer, &snackpack_collect, &cfg),ScreenStep::SnackPackCollect);

        let problem = img_with(&cfg.problem);
        assert_eq!(detect_screen(&analyzer, &problem, &cfg), ScreenStep::Problem);

        let chest = img_with(&cfg.chestpage);
        assert_eq!(detect_screen(&analyzer, &chest, &cfg), ScreenStep::ChestPage);

        let chest_collect = img_with(&cfg.chestpage_collect);
        assert_eq!(detect_screen(&analyzer, &chest_collect, &cfg), ScreenStep::ChestPageCollect);

        let mut chest_both = img_with(&cfg.chestpage);
        for p in &cfg.chestpage_collect {
            chest_both.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_screen(&analyzer, &chest_both, &cfg), ScreenStep::ChestPageCollect);

        let mut main_img = img_with(&cfg.main);
        for p in [cfg.main_mode].iter() {
            main_img.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_main_kind(&analyzer, &main_img, &cfg), MainKind::Normal);

        let mut builder_img = img_with(&cfg.main);
        for p in [cfg.builder_mode].iter() {
            builder_img.put_pixel(p.x, p.y, p.color);
        }
        assert_eq!(detect_main_kind(&analyzer, &builder_img, &cfg), MainKind::Builder);

        let settings = img_with(&[cfg.settings_close]);
        assert_eq!(detect_screen(&analyzer, &settings, &cfg), ScreenStep::SettingsModal);

        let unknown = ImageBuf::from_pixel(1080, 760, Rgba([1, 2, 3, 255]));
        assert_eq!(detect_screen(&analyzer, &unknown, &cfg), ScreenStep::Unknown);
    }

    #[test]
    fn tolerance_allows_drift() {
        let cfg = CoCScreenConfig::default();
        let analyzer = ColorAnalyzer::new();
        let mut img = ImageBuf::from_pixel(1080, 760, Rgba([0, 0, 0, 255]));
        // Slightly off expected colors, within tolerance.
        for p in &cfg.main {
            let c = p.color;
            img.put_pixel(p.x, p.y, Rgba([c[0].saturating_add(5), c[1], c[2], 255]));
        }
        assert_eq!(detect_screen(&analyzer, &img, &cfg), ScreenStep::MainScreen);
    }
}
