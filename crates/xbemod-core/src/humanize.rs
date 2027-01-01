//! Human-like behavior & randomization helpers:
//! - Timing & interval jitter (`cycle_interval`, account switch delay, pre-Next, pre-deploy)
//! - Safe Fisher-Yates shuffle for independent non-critical housekeeping tasks
//! - Occasional short idle pauses (3-8s) between routines or post-attack

use crate::helpers::click::{next_random_u64, rand_range};
use std::time::Duration;
use xbemod_common::HumanizeConfig;

/// Independent non-critical housekeeping tasks that can be safely shuffled
/// without disturbing the core sequential pipeline (`FirstCheck -> Attack -> Collect -> Upgrade/Wall`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HousekeepingTask {
    Achievements,
    DailyBonus,
    ClearObstacles,
    ClearTombstones,
    CollectLootCart,
    Gembox,
    ClanCapitalGold,
}

pub const DEFAULT_HOUSEKEEPING_ORDER: [HousekeepingTask; 7] = [
    HousekeepingTask::Gembox,
    HousekeepingTask::ClearTombstones,
    HousekeepingTask::CollectLootCart,
    HousekeepingTask::DailyBonus,
    HousekeepingTask::Achievements,
    HousekeepingTask::ClanCapitalGold,
    HousekeepingTask::ClearObstacles,
];

/// Sample a unit float in `[0.0, 1.0)`.
#[inline]
fn random_unit_f64() -> f64 {
    ((next_random_u64() >> 11) as f64) / ((1u64 << 53) as f64)
}

/// Apply symmetric percentage jitter `[-pct, +pct]` deterministically from `roll_unit` in `[0.0, 1.0)`.
pub fn jitter_duration_with_roll(base: Duration, jitter_pct: u8, roll_unit: f64) -> Duration {
    let pct = jitter_pct.min(40);
    if pct == 0 || base.is_zero() {
        return base;
    }
    let clamped = roll_unit.clamp(0.0, 0.999_999_999_999);
    let factor = 1.0 + (clamped * 2.0 - 1.0) * (pct as f64 / 100.0);
    let scaled_ms = ((base.as_millis() as f64) * factor).round() as u64;
    let min_ms = if base >= Duration::from_secs(1) { 1000 } else { 1 };
    Duration::from_millis(scaled_ms.max(min_ms))
}

/// Apply configured jitter to a base interval (`cycle_interval`, etc.).
pub fn jitter_duration(base: Duration, cfg: &HumanizeConfig) -> Duration {
    if !cfg.enabled || cfg.timing_jitter_pct == 0 || base.is_zero() {
        return base;
    }
    jitter_duration_with_roll(base, cfg.timing_jitter_pct, random_unit_f64())
}

/// Delay between finishing one account and starting the next in multi-account rotation.
pub fn account_switch_delay(cfg: &HumanizeConfig) -> Duration {
    if !cfg.enabled {
        return Duration::from_secs(2);
    }
    let base = Duration::from_millis(rand_range(2200, 4800).max(2000) as u64);
    jitter_duration(base, cfg).max(Duration::from_secs(2))
}

/// Human-like scouting/observation delay before dropping the first unit on a matched target base.
pub fn pre_deploy_scout_delay(cfg: &HumanizeConfig) -> Duration {
    if !cfg.enabled {
        return Duration::ZERO;
    }
    let ms = rand_range(900, 2400).max(0) as u64;
    Duration::from_millis(ms)
}

/// Small randomized pause before tapping `Next` during village scouting.
pub fn pre_next_search_delay(cfg: &HumanizeConfig) -> Duration {
    if !cfg.enabled {
        return Duration::ZERO;
    }
    let ms = rand_range(350, 1100).max(0) as u64;
    Duration::from_millis(ms)
}

/// Occasionally return a short human-like idle pause (`3000..=8000` ms) with ~25% probability.
pub fn occasional_idle_pause_ms(cfg: &HumanizeConfig) -> Option<u64> {
    if !cfg.enabled || !cfg.occasional_idle_pause {
        return None;
    }
    if rand_range(0, 3) == 0 {
        Some(rand_range(3000, 8000).clamp(3000, 8000) as u64)
    } else {
        None
    }
}

/// Deterministically shuffle housekeeping tasks with a provided index picker `pick(upper_inclusive)`.
pub fn shuffle_housekeeping_with<F>(mut pick: F) -> [HousekeepingTask; 7]
where
    F: FnMut(usize) -> usize,
{
    let mut order = DEFAULT_HOUSEKEEPING_ORDER;
    for i in (1..order.len()).rev() {
        let j = pick(i).min(i);
        order.swap(i, j);
    }
    order
}

/// Return housekeeping tasks in shuffled order when enabled, or default order otherwise.
pub fn housekeeping_task_order(cfg: &HumanizeConfig) -> [HousekeepingTask; 7] {
    if !cfg.enabled || !cfg.shuffle_housekeeping {
        return DEFAULT_HOUSEKEEPING_ORDER;
    }
    shuffle_housekeeping_with(|max_idx| rand_range(0, max_idx as i32).clamp(0, max_idx as i32) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn jitter_duration_stays_within_expected_bounds() {
        let base = Duration::from_secs(30);
        let lo = jitter_duration_with_roll(base, 20, 0.0);
        let mid = jitter_duration_with_roll(base, 20, 0.5);
        let hi = jitter_duration_with_roll(base, 20, 0.999_999);
        assert_eq!(lo, Duration::from_secs(24));
        assert_eq!(mid, Duration::from_secs(30));
        assert!(hi <= Duration::from_secs(36) && hi >= Duration::from_millis(35_999));

        // Disabled passthrough
        let off = HumanizeConfig {
            enabled: false,
            timing_jitter_pct: 20,
            shuffle_housekeeping: true,
            occasional_idle_pause: true,
        };
        assert_eq!(jitter_duration(base, &off), base);
        assert_eq!(pre_deploy_scout_delay(&off), Duration::ZERO);
        assert_eq!(pre_next_search_delay(&off), Duration::ZERO);
        assert_eq!(occasional_idle_pause_ms(&off), None);
    }

    #[test]
    fn shuffle_housekeeping_preserves_all_seven_tasks_without_duplicates() {
        let order = shuffle_housekeeping_with(|i| (i * 3 + 1) % (i + 1));
        let unique: HashSet<HousekeepingTask> = order.iter().copied().collect();
        assert_eq!(unique.len(), 7);
        for task in DEFAULT_HOUSEKEEPING_ORDER {
            assert!(unique.contains(&task));
        }

        let off = HumanizeConfig {
            enabled: true,
            timing_jitter_pct: 20,
            shuffle_housekeeping: false,
            occasional_idle_pause: true,
        };
        assert_eq!(housekeeping_task_order(&off), DEFAULT_HOUSEKEEPING_ORDER);
    }

    #[test]
    fn enabled_delays_respect_human_ranges() {
        let cfg = HumanizeConfig::default();
        for _ in 0..20 {
            let scout = pre_deploy_scout_delay(&cfg);
            assert!(scout >= Duration::from_millis(900) && scout <= Duration::from_millis(2400));
            let nxt = pre_next_search_delay(&cfg);
            assert!(nxt >= Duration::from_millis(350) && nxt <= Duration::from_millis(1100));
            let sw = account_switch_delay(&cfg);
            assert!(sw >= Duration::from_secs(2) && sw <= Duration::from_millis(6000));
            if let Some(idle) = occasional_idle_pause_ms(&cfg) {
                assert!((3000..=8000).contains(&idle));
            }
        }
    }
}