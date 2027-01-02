//! Clan Games automation (`board.rs`, `purge.rs`, calendar guard, telemetry).
//!
//! TODOs to discuss before finalizing:
//! - Active slot 1 / failed red X detection (#7).
//! - MV/BB border disambiguation for twin icons (#13).
//! - Reward claiming (`rewards.rs`) once day-28 screenshot is captured.

pub mod board;
pub mod purge;
pub mod roi;
pub mod schedule;
pub mod templates;

use std::time::Instant;

use anyhow::Result;

use crate::bot::Bot;
use crate::helpers::pixels::grab_screen;

pub use roi::ClanGamesRoiConfig;
pub use schedule::{classify_cg_phase, local_now, CgCalendarPhase, LocalDateTime};
pub use templates::{
    challenge_id_from_template_stem, parse_cg_remaining_minutes, parse_cg_score_pair,
    sort_candidates_by_score_desc, CgTileCandidate,
};

/// Per-account Clan Games summary cached for the GUI Accounts Status table.
#[derive(Debug, Clone, Default)]
pub struct ClanGamesAccountReport {
    pub last_score: Option<u32>,
    pub score_limit: Option<u32>,
    pub last_status: Option<String>,
    pub reward_claimed: bool,
    pub last_updated_epoch_secs: Option<u64>,
}

/// Decision returned before departing for a Builder Base attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgBbCheckOutcome {
    /// Clan Games disabled, TH <= 5, or outside the Running calendar window (BB runs normally).
    NotActive,
    /// A BB challenge is active/ready; BB attack should bypass `only_if_star_bonus`.
    ProceedWithBbChallenge,
    /// No matching BB challenge, purge cooldown, or running a Main Village challenge -> skip BB attack.
    SkipNoBbChallenge,
}

/// Village scope used when selecting Clan Games challenges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgRunScope {
    /// Before Main Village attack: prefer MV; if only BB exists, start BB and skip MV attack.
    MainOnly,
    /// Before Builder Base: only select BB challenges.
    BbOnly,
}

/// Outcome returned by [`run_clan_games_routine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgRoutineOutcome {
    /// Proceed with the current loop phase normally.
    Proceed,
    /// During `MainOnly`: no MV challenge found, but a BB challenge was started ->
    /// skip MV attack and go straight to Builder Base.
    SkipMvGoToBb,
    /// During `MainOnly`: no matching challenge (or cooldown) while score is below limit ->
    /// skip MV attack and run normal village routines.
    SkipMvNoChallenge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PurgeTier {
    /// Custom template missing from the built-in challenge ID catalog (highest priority in all modes).
    Unknown,
    /// Disabled tile matching the account's `challenge_mode`.
    ModeDisabled,
    /// First visible tile purge (intended rule, ONLY enabled in `CgChallengeMode::All`).
    FirstVisibleAllMode,
}

impl PurgeTier {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown_priority",
            Self::ModeDisabled => "mode_disabled",
            Self::FirstVisibleAllMode => "first_visible_all_mode",
        }
    }
}

#[derive(Debug, Clone)]
struct PurgeTarget {
    x: i32,
    y: i32,
    need_scroll_top: bool,
    id: String,
    tier: PurgeTier,
}

fn is_preferred_purge_hit(
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    h: &board::BoardHit,
) -> bool {
    match cfg.challenge_mode {
        xbemod_common::clan_games::CgChallengeMode::BbOnly => {
            !h.is_unknown && !h.is_shared && h.is_bb && !h.could_be_enabled_bb(cfg)
        }
        xbemod_common::clan_games::CgChallengeMode::MvOnly => {
            !h.is_unknown && !h.is_shared && !h.is_bb && !h.could_be_enabled_mv(cfg)
        }
        xbemod_common::clan_games::CgChallengeMode::All => {
            !h.is_unknown && !h.could_be_enabled_mv(cfg) && !h.could_be_enabled_bb(cfg)
        }
    }
}

/// Pick the best purge target within a single scanned page (Tier 1: unknown -> Tier 2: mode disabled).
fn pick_purge_from_slice(
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    hits: &[board::BoardHit],
    need_scroll_top: bool,
) -> Option<PurgeTarget> {
    if let Some(h) = hits.iter().find(|h| h.is_unknown) {
        let (x, y) = h.m.center();
        return Some(PurgeTarget {
            x,
            y,
            need_scroll_top,
            id: h.id.clone(),
            tier: PurgeTier::Unknown,
        });
    }
    if let Some(h) = hits.iter().find(|h| is_preferred_purge_hit(cfg, h)) {
        let (x, y) = h.m.center();
        return Some(PurgeTarget {
            x,
            y,
            need_scroll_top,
            id: h.id.clone(),
            tier: PurgeTier::ModeDisabled,
        });
    }
    None
}

/// Choose a purge target across Rows 1-2 and Row 3.
/// - Tier 1: `is_unknown` custom priority template (all modes).
/// - Tier 2: disabled tile matching `cfg.challenge_mode` (non-shared for MvOnly/BbOnly).
/// - Tier 3: first visible tile purge ONLY in `CgChallengeMode::All`; `MvOnly`/`BbOnly` skip purge.
fn pick_purge_target(
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    hits_r12: &[board::BoardHit],
    hits_r3: &[board::BoardHit],
    currently_on_row3: bool,
) -> Option<PurgeTarget> {
    if currently_on_row3 {
        if let Some(t) = pick_purge_from_slice(cfg, hits_r3, false) {
            return Some(t);
        }
        if let Some(t) = pick_purge_from_slice(cfg, hits_r12, true) {
            return Some(t);
        }
    } else {
        if let Some(t) = pick_purge_from_slice(cfg, hits_r12, false) {
            return Some(t);
        }
        if let Some(t) = pick_purge_from_slice(cfg, hits_r3, false) {
            return Some(t);
        }
    }

    if cfg.challenge_mode == xbemod_common::clan_games::CgChallengeMode::All {
        if let Some(h) = hits_r12.first() {
            let (x, y) = h.m.center();
            return Some(PurgeTarget {
                x,
                y,
                need_scroll_top: currently_on_row3,
                id: h.id.clone(),
                tier: PurgeTier::FirstVisibleAllMode,
            });
        }
        if let Some(h) = hits_r3.first() {
            let (x, y) = h.m.center();
            return Some(PurgeTarget {
                x,
                y,
                need_scroll_top: false,
                id: h.id.clone(),
                tier: PurgeTier::FirstVisibleAllMode,
            });
        }
    }
    None
}

async fn execute_purge_target(
    bot: &mut Bot,
    roi: &ClanGamesRoiConfig,
    cfg: &xbemod_common::clan_games::ClanGamesConfig,
    reason: &str,
    target: &PurgeTarget,
) -> Result<(String, purge::PurgeOutcome)> {
    if target.need_scroll_top {
        tracing::info!(
            "Clan Games [{}]: scrolling back to top to purge {} [tier={}]",
            reason,
            target.id,
            target.tier.as_str()
        );
        let _ = board::scroll_back_to_top(bot, roi).await?;
    }
    tracing::info!(
        "Clan Games [{}]: purging {} [tier={}] @ ({},{}) (mode={:?}, scroll_top={})",
        reason,
        target.id,
        target.tier.as_str(),
        target.x,
        target.y,
        cfg.challenge_mode,
        target.need_scroll_top
    );
    let res = purge::purge_tile(bot, target.x, target.y, roi).await?;
    let status = match res {
        purge::PurgeOutcome::Cooldown => {
            bot.cg_purged_this_visit = true;
            tracing::info!("Clan Games [{}]: purge triggered cooldown popup", reason);
            "Cooldown".to_string()
        }
        purge::PurgeOutcome::Purged => {
            bot.cg_purged_this_visit = true;
            tracing::info!(
                "Clan Games [{}]: purged {} [tier={}] successfully",
                reason,
                target.id,
                target.tier.as_str()
            );
            if reason == "PreSwitchPurge" {
                "Purged (pre-switch)".to_string()
            } else {
                "Purged".to_string()
            }
        }
        purge::PurgeOutcome::Failed => {
            tracing::warn!(
                "Clan Games [{}]: failed purging {} [tier={}] @ ({},{})",
                reason,
                target.id,
                target.tier.as_str(),
                target.x,
                target.y
            );
            "Purge failed".to_string()
        }
    };
    Ok((status, res))
}
async fn close_with_warn(bot: &mut Bot, roi: &ClanGamesRoiConfig) {
    if let Err(e) = board::close_clan_games_window(bot, roi).await {
        tracing::warn!("Clan Games: failed closing window: {}", e);
    }
}

/// Main Village / Builder Base Clan Games routine entry point.
/// True when Clan Games is enabled, TH > 5 (or unknown), inside Running phase, and calibrated.
pub fn is_cg_runtime_active(bot: &Bot) -> bool {
    if !bot.config.village.clan_games {
        return false;
    }
    let th = bot.auto_upgrade_config.town_hall_level;
    if th > 0 && th <= 5 {
        return false;
    }
    if classify_cg_phase(local_now()) != CgCalendarPhase::Running {
        return false;
    }
    ClanGamesRoiConfig::default().calibrated
}

fn cg_account_label(bot: &Bot) -> String {
    if let Some(&slot) = bot.switch_accounts.get(bot.account_cursor) {
        bot.config.general.account_label(slot)
    } else {
        bot.profile.name.clone()
    }
}

fn cg_challenge_display(id: &str) -> String {
    match xbemod_common::clan_games::find_cg_challenge(id) {
        Some(def) => format!("{} ({})", def.name, id),
        None => id.to_string(),
    }
}

pub async fn run_clan_games_routine(bot: &mut Bot, scope: CgRunScope) -> Result<CgRoutineOutcome> {
    run_clan_games_routine_inner(bot, scope, false, None).await
}

async fn run_clan_games_routine_inner(
    bot: &mut Bot,
    scope: CgRunScope,
    already_open: bool,
    completed_notify: Option<(String, &'static str)>,
) -> Result<CgRoutineOutcome> {
    if !bot.config.village.clan_games {
        return Ok(CgRoutineOutcome::Proceed);
    }
    let th = bot.auto_upgrade_config.town_hall_level;
    if th > 0 && th <= 5 {
        tracing::info!("Clan Games: TH{} <= 5, skipping", th);
        return Ok(CgRoutineOutcome::Proceed);
    }

    let phase = classify_cg_phase(local_now());
    if phase != CgCalendarPhase::Running {
        return Ok(CgRoutineOutcome::Proceed);
    }

    let roi = ClanGamesRoiConfig::default();
    if !roi.calibrated {
        return Ok(CgRoutineOutcome::Proceed);
    }

    bot.last_clan_games_check = Some(Instant::now());

    let cfg = bot.config.village.clan_games_config.clone();
    if scope == CgRunScope::BbOnly && !cfg.allows_bb() {
        tracing::info!("Clan Games: challenge_mode == MvOnly -> skipping BbOnly CG check");
        return Ok(CgRoutineOutcome::Proceed);
    }
    if cfg.enabled_challenges.is_empty() {
        tracing::warn!("Clan Games: enabled_challenges is empty, skipping start/purge");
        bot.cg_active_bb_challenge = false;
        bot.cg_active_mv_challenge = false;
        bot.record_clan_games_status(None, None, Some("No events enabled".to_string()), None);
        return Ok(CgRoutineOutcome::Proceed);
    }

    if !already_open && !board::open_clan_games_window(bot, &roi).await? {
        return Ok(CgRoutineOutcome::Proceed);
    }

    let mut screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if board::is_cooldown_popup_open(&screen, &roi) {
        tracing::info!("Clan Games: cooldown popup active, closing window");
        bot.cg_purged_this_visit = true;
        bot.cg_active_bb_challenge = false;
        bot.cg_active_mv_challenge = false;
        if cfg.force_switch_if_no_event {
            bot.cg_force_switch_requested = true;
        }
        if let Some((done_id, done_side)) = completed_notify {
            let acc = cg_account_label(bot);
            let disp = cg_challenge_display(&done_id);
            bot.notifier.notify_cg_completed(&acc, &disp, done_side, None, None);
        }
        bot.record_clan_games_status(None, None, Some("Cooldown".to_string()), None);
        close_with_warn(bot, &roi).await;
        if scope == CgRunScope::MainOnly && !bot.cg_score_halted {
            return Ok(CgRoutineOutcome::SkipMvNoChallenge);
        }
        return Ok(CgRoutineOutcome::Proceed);
    }

    let score_pair = board::read_personal_score(bot, &screen, &roi);
    let rem_mins = board::read_event_remaining_minutes(bot, &screen, &roi);
    let (score_opt, limit_opt) = match score_pair {
        Some((s, l)) => (Some(s), Some(l)),
        None => (None, None),
    };
    if let (Some(s), Some(l)) = (score_opt, limit_opt) {
        tracing::info!("Clan Games: score={}/{} rem_mins={:?}", s, l, rem_mins);
    }
    if let Some((done_id, done_side)) = completed_notify {
        let acc = cg_account_label(bot);
        let disp = cg_challenge_display(&done_id);
        bot.notifier.notify_cg_completed(&acc, &disp, done_side, score_opt, limit_opt);
    }

    if board::is_slot1_failed(&screen, &roi) {
        tracing::info!("Clan Games: failed challenge on slot 1 (#EB2B26) -> clearing");
        bot.cg_active_bb_challenge = false;
        bot.cg_active_mv_challenge = false;
        bot.cg_current_event = None;
        if let Some(refreshed) = board::clear_failed_slot1(bot, &roi).await? {
            screen = refreshed;
            bot.record_clan_games_status(score_opt, limit_opt, Some("Cleared failed".to_string()), None);
        } else {
            bot.record_clan_games_status(score_opt, limit_opt, Some("Failed clear err".to_string()), None);
            close_with_warn(bot, &roi).await;
            return Ok(CgRoutineOutcome::Proceed);
        }
    }

    let png_paths = board::list_challenge_template_paths();

    if board::is_slot1_active(&screen, &roi) {
        match board::handle_active_slot1(bot, &screen, &roi, &cfg, &png_paths).await? {
            board::ActiveSlotOutcome::Enabled { id, is_bb } => {
                tracing::info!("Clan Games: active slot 1 = {} (is_bb={}, enabled)", id, is_bb);
                bot.cg_active_bb_challenge = is_bb;
                bot.cg_active_mv_challenge = !is_bb;
                bot.cg_current_event = Some(id.clone());
                bot.cg_force_switch_requested = false;
                if is_bb { bot.cg_bb_missed_progress_count = 0; } else { bot.cg_mv_missed_progress_count = 0; }
                bot.record_clan_games_status(
                    score_opt,
                    limit_opt,
                    Some(format!("Active: {}", id)),
                    None,
                );
                close_with_warn(bot, &roi).await;
                if scope == CgRunScope::MainOnly && is_bb {
                    return Ok(CgRoutineOutcome::SkipMvGoToBb);
                }
                return Ok(CgRoutineOutcome::Proceed);
            }
            board::ActiveSlotOutcome::DisabledKept { id, is_bb } => {
                tracing::info!("Clan Games: active slot 1 = {} (disabled, kept)", id);
                bot.cg_active_bb_challenge = is_bb;
                bot.cg_active_mv_challenge = !is_bb;
                bot.cg_current_event = Some(id.clone());
                bot.record_clan_games_status(
                    score_opt,
                    limit_opt,
                    Some(format!("Active: {}", id)),
                    None,
                );
                close_with_warn(bot, &roi).await;
                return Ok(CgRoutineOutcome::Proceed);
            }
            board::ActiveSlotOutcome::Trashed { id, cooldown: _ } => {
                bot.cg_active_bb_challenge = false;
                bot.cg_active_mv_challenge = false;
                bot.cg_current_event = None;
                bot.cg_purged_this_visit = true;
                if cfg.force_switch_if_no_event {
                    bot.cg_force_switch_requested = true;
                }
                tracing::info!("Clan Games: trashed active challenge {} -> forcing cooldown=true", id);
                let st = "Cooldown".to_string();
                bot.record_clan_games_status(score_opt, limit_opt, Some(st), None);
                close_with_warn(bot, &roi).await;
                if scope == CgRunScope::MainOnly && !bot.cg_score_halted {
                    return Ok(CgRoutineOutcome::SkipMvNoChallenge);
                }
                return Ok(CgRoutineOutcome::Proceed);
            }
            board::ActiveSlotOutcome::Unknown => {
                bot.cg_active_mv_challenge = false;
                tracing::info!("Clan Games: active challenge already running on slot 1");
                bot.record_clan_games_status(score_opt, limit_opt, Some("Active".to_string()), None);
                close_with_warn(bot, &roi).await;
                if scope == CgRunScope::MainOnly && !bot.cg_score_halted {
                    return Ok(CgRoutineOutcome::SkipMvNoChallenge);
                }
                return Ok(CgRoutineOutcome::Proceed);
            }
        }
    }
    // Failed slot 1 (#EB2B26) handled above before active check.
    if png_paths.is_empty() {
        tracing::warn!("Clan Games: no challenge PNG templates found");
        bot.cg_active_bb_challenge = false;
        bot.cg_active_mv_challenge = false;
        bot.record_clan_games_status(score_opt, limit_opt, Some("No templates".to_string()), None);
        close_with_warn(bot, &roi).await;
        return Ok(CgRoutineOutcome::Proceed);
    }

    // Score limit reached (score >= limit) -> stop taking challenges & release halt bypass.
    if let Some((sc, lim)) = score_pair {
        if lim > 0 && sc >= lim {
            tracing::info!("Clan Games: score {}/{} reached limit -> skipping challenges", sc, lim);
            bot.cg_score_halted = true;
            bot.cg_active_bb_challenge = false;
            bot.cg_active_mv_challenge = false;
            if cfg.force_switch_if_no_event {
                bot.cg_force_switch_requested = true;
            }
            bot.record_clan_games_status(score_opt, limit_opt, Some("Maxed".to_string()), None);
            close_with_warn(bot, &roi).await;
            return Ok(CgRoutineOutcome::Proceed);
        }
    }

    // Purge-only window (reached stop score with more than purge_until_days left).
    if let (Some((sc, lim)), Some(rem)) = (score_pair, rem_mins) {
        if cfg.should_purge_only(sc, lim, rem) {
            let cutoff_mins = (cfg.purge_until_days as u32).saturating_mul(1440);
            tracing::info!(
                "Clan Games [PurgeOnly]: entered purge-only mode (score={}/{} >= stop_score={}, rem_mins={} > cutoff={} [{}d], mode={:?}, auto_purge={})",
                sc,
                lim,
                cfg.effective_stop_score(),
                rem,
                cutoff_mins,
                cfg.purge_until_days,
                cfg.challenge_mode,
                cfg.auto_purge
            );
            bot.cg_score_halted = true;
            let mut status = "Purge only".to_string();
            if cfg.auto_purge {
                let hits_r12 = board::scan_region_hits(&screen, roi.board_rect, &png_paths);
                if let Some(target) = pick_purge_from_slice(&cfg, &hits_r12, false) {
                    tracing::info!(
                        "Clan Games [PurgeOnly]: found {} [tier={}] on rows 1-2 -> purging directly without scrolling",
                        target.id,
                        target.tier.as_str()
                    );
                    if let Ok((st, _)) = execute_purge_target(bot, &roi, &cfg, "PurgeOnly", &target).await {
                        status = format!("Purge only ({})", st);
                    }
                } else {
                    tracing::info!(
                        "Clan Games [PurgeOnly]: no unknown/mode-disabled tile on rows 1-2 (matched={}, mode={:?}) -> scrolling to row 3",
                        hits_r12.len(),
                        cfg.challenge_mode
                    );
                    let screen3 = board::scroll_to_row3(bot, &roi).await?;
                    let hits_r3 = board::scan_region_hits(&screen3, roi.row3_rect, &png_paths);
                    if let Some(target) = pick_purge_target(&cfg, &hits_r12, &hits_r3, true) {
                        if let Ok((st, _)) = execute_purge_target(bot, &roi, &cfg, "PurgeOnly", &target).await {
                            status = format!("Purge only ({})", st);
                        }
                    } else {
                        tracing::info!(
                            "Clan Games [PurgeOnly]: skipped purge (no unknown/mode-disabled tile on rows 1-3 for mode={:?}; leaving board untouched for other accounts)",
                            cfg.challenge_mode
                        );
                        status = "Purge only (skipped)".to_string();
                    }
                }
            } else {
                tracing::info!("Clan Games [PurgeOnly]: auto_purge is disabled -> skipping purge");
            }
            bot.cg_active_bb_challenge = false;
            bot.cg_active_mv_challenge = false;
            if cfg.force_switch_if_no_event {
                bot.cg_force_switch_requested = true;
            }
            bot.record_clan_games_status(score_opt, limit_opt, Some(status), None);
            close_with_warn(bot, &roi).await;
            return Ok(CgRoutineOutcome::Proceed);
        }
    }

    // Step 1: Scan Rows 1-2 first.
    let hits_r12 = board::scan_region_hits(&screen, roi.board_rect, &png_paths);

    let mut outcome = CgRoutineOutcome::Proceed;
    let mut started_opt = None;
    let mut purge_target: Option<PurgeTarget> = None;

    let effective_bb_only = scope == CgRunScope::BbOnly
        || cfg.challenge_mode == xbemod_common::clan_games::CgChallengeMode::BbOnly;

    if effective_bb_only {
        let bb_hits_r12: Vec<board::BoardHit> = hits_r12
            .iter()
            .filter(|h| h.could_be_enabled_bb(&cfg))
            .cloned()
            .collect();
        let (cands_r12, fast_r12) =
            board::probe_candidates(bot, &bb_hits_r12, &roi, &cfg, Some(true)).await?;
        if fast_r12.is_some() {
            started_opt = fast_r12;
        } else {
            let mut bb_r12: Vec<CgTileCandidate> =
                cands_r12.into_iter().filter(|c| c.is_bb).collect();
            if !bb_r12.is_empty() {
                started_opt = board::start_best_candidate(bot, &mut bb_r12, &roi).await?;
            } else {
                tracing::info!("Clan Games: no BB event on rows 1-2, scrolling to row 3");
                let screen3 = board::scroll_to_row3(bot, &roi).await?;
                let hits_r3 = board::scan_region_hits(&screen3, roi.row3_rect, &png_paths);
                let bb_hits_r3: Vec<board::BoardHit> = hits_r3
                    .iter()
                    .filter(|h| h.could_be_enabled_bb(&cfg))
                    .cloned()
                    .collect();
                let (cands_r3, fast_r3) =
                    board::probe_candidates(bot, &bb_hits_r3, &roi, &cfg, Some(true)).await?;
                if fast_r3.is_some() {
                    started_opt = fast_r3;
                } else {
                    let mut bb_r3: Vec<CgTileCandidate> =
                        cands_r3.into_iter().filter(|c| c.is_bb).collect();
                    if !bb_r3.is_empty() {
                        started_opt =
                            board::start_best_candidate(bot, &mut bb_r3, &roi).await?;
                    } else {
                        purge_target = pick_purge_target(&cfg, &hits_r12, &hits_r3, true);
                    }
                }
            }
        }
        if scope == CgRunScope::MainOnly && started_opt.is_some() {
            outcome = CgRoutineOutcome::SkipMvGoToBb;
        }
    } else {
        let allow_bb_fallback = cfg.allows_bb();
        let mv_cand_hits_r12: Vec<board::BoardHit> = hits_r12
            .iter()
            .filter(|h| h.could_be_enabled_mv(&cfg))
            .cloned()
            .collect();
        let (cands_r12, fast_started) =
            board::probe_candidates(bot, &mv_cand_hits_r12, &roi, &cfg, Some(false)).await?;
        if fast_started.is_some() {
            started_opt = fast_started;
        } else {
            let mut mv_r12: Vec<CgTileCandidate> =
                cands_r12.iter().filter(|c| !c.is_bb).cloned().collect();
            if !mv_r12.is_empty() {
                started_opt = board::start_best_candidate(bot, &mut mv_r12, &roi).await?;
            } else {
                let mut bb_from_shared_r12: Vec<CgTileCandidate> =
                    cands_r12.into_iter().filter(|c| c.is_bb).collect();

                tracing::info!("Clan Games: no MV event on rows 1-2, scrolling to row 3");
                let screen3 = board::scroll_to_row3(bot, &roi).await?;
                let hits_r3 = board::scan_region_hits(&screen3, roi.row3_rect, &png_paths);

                let mv_cand_hits_r3: Vec<board::BoardHit> = hits_r3
                    .iter()
                    .filter(|h| h.could_be_enabled_mv(&cfg))
                    .cloned()
                    .collect();
                let (cands_r3, fast_mv_r3) =
                    board::probe_candidates(bot, &mv_cand_hits_r3, &roi, &cfg, Some(false))
                        .await?;
                if fast_mv_r3.is_some() {
                    started_opt = fast_mv_r3;
                } else {
                    let mut mv_r3: Vec<CgTileCandidate> =
                        cands_r3.iter().filter(|c| !c.is_bb).cloned().collect();
                    if !mv_r3.is_empty() {
                        started_opt =
                            board::start_best_candidate(bot, &mut mv_r3, &roi).await?;
                    } else if !allow_bb_fallback {
                        purge_target = pick_purge_target(&cfg, &hits_r12, &hits_r3, true);
                    } else {
                        // No MV on rows 1-3 -> try BB on row 3 first, then rows 1-2.
                        let mut bb_r3_cands: Vec<CgTileCandidate> =
                            cands_r3.into_iter().filter(|c| c.is_bb).collect();
                        let bb_extra_r3: Vec<board::BoardHit> = hits_r3
                            .iter()
                            .filter(|h| {
                                h.could_be_enabled_bb(&cfg) && !h.could_be_enabled_mv(&cfg)
                            })
                            .cloned()
                            .collect();
                        let (extra_cands_r3, fast_bb_r3) = board::probe_candidates(
                            bot,
                            &bb_extra_r3,
                            &roi,
                            &cfg,
                            if bb_r3_cands.is_empty() { Some(true) } else { None },
                        )
                        .await?;
                        if fast_bb_r3.is_some() {
                            started_opt = fast_bb_r3;
                            outcome = CgRoutineOutcome::SkipMvGoToBb;
                        } else {
                            bb_r3_cands.extend(extra_cands_r3.into_iter().filter(|c| c.is_bb));
                            if !bb_r3_cands.is_empty() {
                                started_opt =
                                    board::start_best_candidate(bot, &mut bb_r3_cands, &roi)
                                        .await?;
                                if started_opt.is_some() {
                                    outcome = CgRoutineOutcome::SkipMvGoToBb;
                                }
                            } else {
                                let has_bb_r12 = !bb_from_shared_r12.is_empty()
                                    || hits_r12.iter().any(|h| {
                                        h.could_be_enabled_bb(&cfg)
                                            && !h.could_be_enabled_mv(&cfg)
                                    });
                                if has_bb_r12 {
                                    tracing::info!(
                                        "Clan Games: no MV event, checking BB on rows 1-2 -> scrolling back up"
                                    );
                                    let screen_top = board::scroll_back_to_top(bot, &roi).await?;
                                    let top_hits = board::scan_region_hits(
                                        &screen_top,
                                        roi.board_rect,
                                        &png_paths,
                                    );
                                    let bb_top_hits: Vec<board::BoardHit> = top_hits
                                        .iter()
                                        .filter(|h| h.could_be_enabled_bb(&cfg))
                                        .cloned()
                                        .collect();
                                    let (top_cands, fast_top) = board::probe_candidates(
                                        bot,
                                        &bb_top_hits,
                                        &roi,
                                        &cfg,
                                        Some(true),
                                    )
                                    .await?;
                                    if fast_top.is_some() {
                                        started_opt = fast_top;
                                        outcome = CgRoutineOutcome::SkipMvGoToBb;
                                    } else {
                                        let mut bb_top: Vec<CgTileCandidate> = top_cands
                                            .into_iter()
                                            .filter(|c| c.is_bb)
                                            .collect();
                                        if bb_top.is_empty() && !bb_from_shared_r12.is_empty() {
                                            bb_top = std::mem::take(&mut bb_from_shared_r12);
                                        }
                                        started_opt = board::start_best_candidate(
                                            bot,
                                            &mut bb_top,
                                            &roi,
                                        )
                                        .await?;
                                        if started_opt.is_some() {
                                            outcome = CgRoutineOutcome::SkipMvGoToBb;
                                        } else {
                                            purge_target = pick_purge_target(&cfg, &top_hits, &[], false);
                                        }
                                    }
                                } else {
                                    purge_target = pick_purge_target(&cfg, &hits_r12, &hits_r3, true);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(started) = started_opt {
        bot.cg_active_bb_challenge = started.is_bb;
        bot.cg_active_mv_challenge = !started.is_bb;
        if started.is_bb { bot.cg_bb_missed_progress_count = 0; } else { bot.cg_mv_missed_progress_count = 0; }
        bot.cg_current_event = Some(started.id.clone());
        bot.cg_force_switch_requested = false;
        let status = format!("{} ({})", started.id, started.score);
        bot.record_clan_games_status(score_opt, limit_opt, Some(status), None);
        let acc = cg_account_label(bot);
        let disp = cg_challenge_display(&started.id);
        let side = if started.is_bb { "BB" } else { "MV" };
        bot.notifier.notify_cg_started(&acc, &disp, side, started.score, score_opt, limit_opt);
    } else {
        bot.cg_active_bb_challenge = false;
        bot.cg_active_mv_challenge = false;
        if scope == CgRunScope::MainOnly && !bot.cg_score_halted {
            outcome = CgRoutineOutcome::SkipMvNoChallenge;
        }
        let mut status = "No matching event".to_string();
        if cfg.auto_purge {
            if let Some(target) = purge_target {
                let (st, _) = execute_purge_target(bot, &roi, &cfg, "NoMatch", &target).await?;
                status = st;
            } else {
                tracing::info!(
                    "Clan Games [NoMatch]: skipped purge (no unknown/mode-disabled tile on rows 1-3 for mode={:?}; leaving board untouched for other accounts)",
                    cfg.challenge_mode
                );
            }
        }
        if cfg.force_switch_if_no_event {
            bot.cg_force_switch_requested = true;
        }
        bot.record_clan_games_status(score_opt, limit_opt, Some(status), None);
    }

    close_with_warn(bot, &roi).await;
    Ok(outcome)
}

/// Pre-flight check executed before Builder Base attack when Clan Games is enabled.
pub async fn check_clan_games_for_bb(bot: &mut Bot) -> Result<CgBbCheckOutcome> {
    if !bot.config.village.clan_games {
        return Ok(CgBbCheckOutcome::NotActive);
    }
    let th = bot.auto_upgrade_config.town_hall_level;
    if th > 0 && th <= 5 {
        return Ok(CgBbCheckOutcome::NotActive);
    }
    if classify_cg_phase(local_now()) != CgCalendarPhase::Running {
        return Ok(CgBbCheckOutcome::NotActive);
    }
    let roi = ClanGamesRoiConfig::default();
    if !roi.calibrated {
        return Ok(CgBbCheckOutcome::NotActive);
    }
    if bot.cg_active_bb_challenge {
        Ok(CgBbCheckOutcome::ProceedWithBbChallenge)
    } else {
        Ok(CgBbCheckOutcome::SkipNoBbChallenge)
    }
}

/// Check bottom-right `Challenge Progress` popup after returning to Home/BB from an attack.
/// - `InProgress`: resets miss counter, keeps active flag (skip reopening CG window next attack).
/// - `NotVisible`: increments miss counter; clears active flag after 2 consecutive misses.
/// - `Completed`: resets miss counter, taps `New Challenge`, and runs CG routine directly (`already_open`).
pub async fn check_post_attack_progress(
    bot: &mut Bot,
    scope: CgRunScope,
) -> Result<CgRoutineOutcome> {
    if !is_cg_runtime_active(bot) {
        return Ok(CgRoutineOutcome::Proceed);
    }
    match scope {
        CgRunScope::MainOnly if !bot.cg_active_mv_challenge => {
            return Ok(CgRoutineOutcome::Proceed);
        }
        CgRunScope::BbOnly if !bot.cg_active_bb_challenge => {
            return Ok(CgRoutineOutcome::Proceed);
        }
        _ => {}
    }

    // Give the post-attack popup a brief settle before polling so progress/complete don't swap mid-frame.
    crate::helpers::click::wait_ms(1000).await;
    if bot.check_abort().is_some() {
        return Ok(CgRoutineOutcome::Proceed);
    }

    let roi = ClanGamesRoiConfig::default();
    let state = board::poll_challenge_progress(bot, &roi, 0.75, 5500, 3000).await?;
    if bot.check_abort().is_some() {
        return Ok(CgRoutineOutcome::Proceed);
    }

    match state {
        board::ChallengeProgressState::InProgress {
            title_conf,
            title_center,
            end_conf,
            end_center,
        } => {
            match scope {
                CgRunScope::MainOnly => {
                    bot.cg_mv_missed_progress_count = 0;
                    bot.cg_active_mv_challenge = true;
                }
                CgRunScope::BbOnly => {
                    bot.cg_bb_missed_progress_count = 0;
                }
            }
            tracing::info!(
                "Clan Games [{:?}]: Challenge Progress visible (InProgress title={:.3} @ {:?}, end={:.3} @ {:?}) -> skip reopening CG window next attack",
                scope,
                title_conf,
                title_center,
                end_conf,
                end_center
            );
            Ok(CgRoutineOutcome::Proceed)
        }
        board::ChallengeProgressState::Completed {
            new_btn_conf,
            new_btn_center,
            ..
        } => {
            let done_id = bot.cg_current_event.take().unwrap_or_else(|| "Unknown".to_string());
            let done_side = match scope {
                CgRunScope::MainOnly => "MV",
                CgRunScope::BbOnly => "BB",
            };
            match scope {
                CgRunScope::MainOnly => {
                    bot.cg_mv_missed_progress_count = 0;
                    bot.cg_active_mv_challenge = false;
                }
                CgRunScope::BbOnly => {
                    bot.cg_bb_missed_progress_count = 0;
                    bot.cg_active_bb_challenge = false;
                }
            }
            tracing::info!(
                "Clan Games [{:?}]: Challenge Completed! (conf={:.3}) -> tapping New Challenge @ {:?}",
                scope,
                new_btn_conf,
                new_btn_center
            );
            if board::open_clan_games_via_new_challenge(bot, new_btn_center, &roi).await? {
                run_clan_games_routine_inner(bot, scope, true, Some((done_id, done_side))).await
            } else {
                let acc = cg_account_label(bot);
                let disp = cg_challenge_display(&done_id);
                bot.notifier.notify_cg_completed(&acc, &disp, done_side, None, None);
                tracing::warn!(
                    "Clan Games [{:?}]: failed to open window via New Challenge; will verify CG window next time",
                    scope
                );
                Ok(CgRoutineOutcome::Proceed)
            }
        }
        board::ChallengeProgressState::NotVisible => {
            match scope {
                CgRunScope::MainOnly => {
                    bot.cg_mv_missed_progress_count =
                        bot.cg_mv_missed_progress_count.saturating_add(1);
                    if bot.cg_mv_missed_progress_count >= 2 {
                        bot.cg_active_mv_challenge = false;
                        bot.cg_mv_missed_progress_count = 0;
                        tracing::info!(
                            "Clan Games [MainOnly]: Challenge Progress not visible 2x in a row -> will re-verify CG window before next attack"
                        );
                    } else {
                        tracing::info!(
                            "Clan Games [MainOnly]: Challenge Progress not visible ({}/2) -> skipping CG re-check for now",
                            bot.cg_mv_missed_progress_count
                        );
                    }
                }
                CgRunScope::BbOnly => {
                    bot.cg_bb_missed_progress_count =
                        bot.cg_bb_missed_progress_count.saturating_add(1);
                    tracing::info!(
                        "Clan Games [BbOnly]: Challenge Progress not visible ({}/2)",
                        bot.cg_bb_missed_progress_count
                    );
                }
            }
            Ok(CgRoutineOutcome::Proceed)
        }
    }
}

/// Best-effort single purge of an unused/disabled challenge right before switching
/// to another account, when no challenge is active and we haven't purged/hit cooldown this visit.
pub async fn try_purge_before_switch(bot: &mut Bot) -> Result<()> {
    if bot.switch_accounts.len() <= 1 || !is_cg_runtime_active(bot) {
        return Ok(());
    }
    if bot.cg_active_mv_challenge || bot.cg_active_bb_challenge || bot.cg_purged_this_visit {
        return Ok(());
    }
    let cfg = bot.config.village.clan_games_config.clone();
    if !cfg.auto_purge {
        return Ok(());
    }
    let roi = ClanGamesRoiConfig::default();
    if !board::open_clan_games_window(bot, &roi).await? {
        return Ok(());
    }

    let screen = grab_screen(&*bot.emulator, &mut *bot.capture, &bot.screenshot_path).await?;
    if board::is_cooldown_popup_open(&screen, &roi) {
        tracing::info!("Clan Games [PreSwitchPurge]: cooldown popup active, skipping");
        bot.cg_purged_this_visit = true;
        close_with_warn(bot, &roi).await;
        return Ok(());
    }
    if board::is_slot1_active(&screen, &roi) || board::is_slot1_failed(&screen, &roi) {
        tracing::info!("Clan Games [PreSwitchPurge]: slot 1 active/failed, leaving untouched");
        close_with_warn(bot, &roi).await;
        return Ok(());
    }

    let png_paths = board::list_challenge_template_paths();
    if png_paths.is_empty() {
        close_with_warn(bot, &roi).await;
        return Ok(());
    }

    let hits_r12 = board::scan_region_hits(&screen, roi.board_rect, &png_paths);
    let mut target = pick_purge_from_slice(&cfg, &hits_r12, false);

    if target.is_some() {
        if let Some(ref t) = target {
            tracing::info!(
                "Clan Games [PreSwitchPurge]: found {} [tier={}] on rows 1-2 -> purging without scrolling",
                t.id,
                t.tier.as_str()
            );
        }
    } else {
        tracing::info!(
            "Clan Games [PreSwitchPurge]: no unknown/mode-disabled tile on rows 1-2 (matched={}, mode={:?}) -> scrolling to row 3",
            hits_r12.len(),
            cfg.challenge_mode
        );
        let screen3 = board::scroll_to_row3(bot, &roi).await?;
        let hits_r3 = board::scan_region_hits(&screen3, roi.row3_rect, &png_paths);
        target = pick_purge_from_slice(&cfg, &hits_r3, false);
    }

    if let Some(target) = target {
        let (st, _) = execute_purge_target(bot, &roi, &cfg, "PreSwitchPurge", &target).await?;
        bot.record_clan_games_status(None, None, Some(st), None);
    } else {
        tracing::info!(
            "Clan Games [PreSwitchPurge]: skipped purge (no unknown/mode-disabled tile on rows 1-3 for mode={:?}; leaving board untouched for other accounts)",
            cfg.challenge_mode
        );
    }

    close_with_warn(bot, &roi).await;
    Ok(())
}

#[cfg(test)]
mod mode_purge_tests {
    use super::*;
    use xbemod_common::clan_games::{CgChallengeMode, ClanGamesConfig};

    fn mk_hit(id: &str, x: i32, y: i32, is_bb: bool, is_shared: bool, is_unknown: bool) -> board::BoardHit {
        board::BoardHit {
            id: id.to_string(),
            stem: id.to_string(),
            m: xbemod_vision::Match { x, y, w: 40, h: 40, confidence: 0.99, scale: 1.0 },
            is_bb,
            is_shared,
            is_unknown,
        }
    }

    #[test]
    fn pick_purge_target_respects_mode_unknown_priority_and_first_visible_only_in_all() {
        let mv_dis = mk_hit("D-GoldGrab", 100, 100, false, false, false);
        let bb_dis = mk_hit("B-StarC", 200, 100, true, false, false);
        let unk = mk_hit("Custom-Trash", 300, 100, false, false, true);
        let r12 = vec![mv_dis.clone(), bb_dis.clone()];

        let mut cfg = ClanGamesConfig::default();
        cfg.challenge_mode = CgChallengeMode::BbOnly;
        let pick_bb = pick_purge_target(&cfg, &r12, &[], false).unwrap();
        assert_eq!(pick_bb.id, "B-StarC");
        assert_eq!(pick_bb.tier, PurgeTier::ModeDisabled);
        assert!(!pick_bb.need_scroll_top);

        cfg.challenge_mode = CgChallengeMode::MvOnly;
        let pick_mv = pick_purge_target(&cfg, &r12, &[], false).unwrap();
        assert_eq!(pick_mv.id, "D-GoldGrab");
        assert_eq!(pick_mv.tier, PurgeTier::ModeDisabled);

        // Unknown custom template beats normal disabled tiles in ALL modes (including BbOnly).
        let with_unk = vec![mv_dis.clone(), bb_dis, unk];
        for mode in [CgChallengeMode::All, CgChallengeMode::MvOnly, CgChallengeMode::BbOnly] {
            cfg.challenge_mode = mode;
            let pick_unk = pick_purge_target(&cfg, &with_unk, &[], false).unwrap();
            assert_eq!(pick_unk.id, "Custom-Trash");
            assert_eq!(pick_unk.tier, PurgeTier::Unknown);
        }

        // No disabled BB/unknown tile -> BbOnly & MvOnly skip purge (None) instead of blind fallback.
        let only_mv = vec![mv_dis];
        cfg.challenge_mode = CgChallengeMode::BbOnly;
        assert!(pick_purge_target(&cfg, &only_mv, &[], true).is_none());

        // In All mode, a disabled MV tile is picked as ModeDisabled.
        cfg.challenge_mode = CgChallengeMode::All;
        let dis_all = pick_purge_target(&cfg, &only_mv, &[], true).unwrap();
        assert_eq!(dis_all.id, "D-GoldGrab");
        assert_eq!(dis_all.tier, PurgeTier::ModeDisabled);
        assert!(dis_all.need_scroll_top);

        // When ALL tiles are enabled (no unknown, no disabled):
        // - MvOnly skips purge (None).
        // - Only All mode allows blind tile-1 fallback (scrolling up if currently on row 3).
        cfg.enabled_challenges = vec!["D-GoldGrab".to_string()];
        cfg.challenge_mode = CgChallengeMode::MvOnly;
        assert!(pick_purge_target(&cfg, &only_mv, &[], true).is_none());

        cfg.challenge_mode = CgChallengeMode::All;
        let fb = pick_purge_target(&cfg, &only_mv, &[], true).unwrap();
        assert_eq!(fb.id, "D-GoldGrab");
        assert_eq!(fb.tier, PurgeTier::FirstVisibleAllMode);
        assert!(fb.need_scroll_top);
    }
}
