//! Top-level attack cycle orchestrator (SmartFarm & CSV).

use crate::attack::anger_roots::run_anger_roots;
use crate::attack::bar::scan_attack_bar;
use crate::attack::csv::run_csv_attack;
use crate::attack::models::{AttackSummary, SearchOutcome};
use crate::attack::search::{end_battle_and_return_home, run_village_search, wait_until_boost_buttons_gone};
use crate::attack::smart_farm::run_smart_farm;
use crate::attack_csv::parse_attack_csv;
use crate::bot::Bot;
use crate::screen::capture_screen;
use anyhow::Result;
use std::path::Path;

/// Execute a full search + attack cycle (SmartFarm or CSV) when `search.enabled` is true.
pub async fn run_attack_cycle(bot: &mut Bot) -> Result<Option<AttackSummary>> {
    if !bot.config.search.enabled {
        tracing::info!("Attack cycle dilewati: search.enabled = false");
        return Ok(None);
    }

    match run_village_search(bot).await? {
        SearchOutcome::AbortedDisabled => Ok(None),
        SearchOutcome::AbortedMaxSearches { searches, last_loot } => {
            tracing::info!(
                "Attack cycle selesai tanpa serangan (searches={}, last_loot={}/{}/{})",
                searches,
                last_loot.gold,
                last_loot.elixir,
                last_loot.dark
            );
            Ok(None)
        }
        SearchOutcome::Found { searches, loot } => {
            crate::control::check_control().await?;
            let img = capture_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
            crate::control::check_control().await?;
            let save_debug = xbemod_common::save_debug_images(bot.config.advanced.debug_images);
            let mut bar = {
                let ocr = bot.auto_upgrade_ocr.borrow();
                scan_attack_bar(
                    &img,
                    &ocr,
                    &bot.attack_roi,
                    &bot.attack_assets,
                    save_debug,
                )
            };

            if !bar.has_any_unit() {
                tracing::warn!(
                    "AttackBar kosong / belum ada template unit di {:?}; akhiri battle & kembali ke desa",
                    bot.attack_roi.attack_bar_templates_dir
                );
                end_battle_and_return_home(bot).await?;
                return Ok(None);
            }

            wait_until_boost_buttons_gone(bot, Some(&img)).await?;
            crate::control::check_control().await?;
            let strategy = bot.config.attack.strategy.clone();
            tracing::warn!(
                "Initiating {} attack ([G]:{} [E]:{} [D]:{})",
                strategy,
                loot.gold,
                loot.elixir,
                loot.dark
            );
            let mut summary = if strategy.eq_ignore_ascii_case("CSV") {
                if let Some(csv_path_str) = bot
                    .config
                    .attack
                    .csv_file
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let csv_path = Path::new(csv_path_str);
                    match parse_attack_csv(csv_path) {
                        Ok(csv) => run_csv_attack(bot, &csv, &mut bar, &loot).await?,
                        Err(e) => {
                            tracing::warn!(
                                "Gagal muat CSV '{}' ({}); fallback ke SmartFarm",
                                csv_path.display(),
                                e
                            );
                            run_smart_farm(bot, &mut bar, &loot).await?
                        }
                    }
                } else {
                    tracing::warn!("Strategy=CSV tetapi csv_file kosong; fallback ke SmartFarm");
                    run_smart_farm(bot, &mut bar, &loot).await?
                }
            } else if strategy.eq_ignore_ascii_case("AngryRoots") {
                run_anger_roots(bot, &mut bar, &loot).await?
            } else {
                if !strategy.eq_ignore_ascii_case("SmartFarm") {
                    tracing::info!(
                        "Mode '{}' diarahkan ke SmartFarm (hanya SmartFarm, AngryRoots & CSV yang aktif)",
                        strategy
                    );
                }
                run_smart_farm(bot, &mut bar, &loot).await?
            };

            summary.searches = searches;
            tracing::info!(
                "Attack selesai dalam {}s (searches={}, deployed={}, sisa loot={}/{}/{})",
                summary.duration_secs,
                summary.searches,
                summary.units_deployed,
                summary.remaining_loot.gold,
                summary.remaining_loot.elixir,
                summary.remaining_loot.dark
            );
            Ok(Some(summary))
        }
    }
}