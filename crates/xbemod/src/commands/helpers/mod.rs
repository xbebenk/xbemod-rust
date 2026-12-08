//! Shared types and setup for test subcommands.

use crate::setup::{setup_bot, AutoUpgradeAssets, AutoUpgradeConfig, AutoUpgradeRoiConfig, OcrFonts, load_ocr_fonts};
use anyhow::Result;
use std::path::Path;
use xbemod_core::auto_upgrade::models::UpgradeSession;
use xbemod_core::auto_upgrade::vision::find_upgrade_rows;

/// Re-export commonly used types
pub use xbemod_core::auto_upgrade::models::{AutoUpgradeAssets, AutoUpgradeConfig, AutoUpgradeRoiConfig, UpgradeSession};
pub use xbemod_core::auto_upgrade::vision::find_upgrade_rows;