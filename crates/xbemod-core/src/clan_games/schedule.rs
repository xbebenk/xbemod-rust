//! Local PC clock calendar guard for Clan Games (never UTC 0).
//!
//! Schedule in Indonesia (WIB / local PC time):
//! - Starts on day 22 at 15:00 local time.
//! - Runs for 6 days (ends on day 28 at 15:00 local time).
//! - Reward claim window follows for ~7 days (day 28 15:00 through day 5 buffer).

/// Calendar phase derived from the PC's local date and hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgCalendarPhase {
    /// Outside Clan Games (skip checking the caravan).
    Inactive,
    /// Active challenge window (day 22 15:00 ..= day 28 13:59 local time).
    Running,
    /// Reward claim window (day 28 15:00 ..= end of month and days 1..=5 buffer).
    RewardWindow,
}

/// Simple local calendar timestamp (PC timezone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

/// Read the current local date and time from the host OS.
#[cfg(windows)]
pub fn local_now() -> LocalDateTime {
    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }

    let mut st = SystemTimeWin {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    // SAFETY: `st` is a valid, properly aligned writable buffer owned by this stack frame.
    unsafe { GetLocalTime(&mut st) };
    LocalDateTime {
        year: st.w_year,
        month: st.w_month as u8,
        day: st.w_day as u8,
        hour: st.w_hour as u8,
        minute: st.w_minute as u8,
    }
}

#[cfg(not(windows))]
pub fn local_now() -> LocalDateTime {
    LocalDateTime {
        year: 1970,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
    }
}

/// Day of month when Clan Games starts (at [`CG_START_HOUR`]:00 local time).
pub const CG_START_DAY: u8 = 22;
/// Hour of day (local PC time) when Clan Games starts and ends (15:00 WIB).
pub const CG_START_HOUR: u8 = 15;
/// Day of month when Clan Games ends and switches to reward claiming.
pub const CG_END_DAY: u8 = 28;
/// Last day of the following month kept as a reward-claim buffer.
pub const CG_REWARD_BUFFER_LAST_DAY: u8 = 5;

/// Classify a local PC timestamp into [`CgCalendarPhase`].
pub fn classify_cg_phase(dt: LocalDateTime) -> CgCalendarPhase {
    if (dt.day == CG_START_DAY && dt.hour >= CG_START_HOUR)
        || (dt.day > CG_START_DAY && dt.day < CG_END_DAY)
        || (dt.day == CG_END_DAY && dt.hour < CG_START_HOUR)
    {
        CgCalendarPhase::Running
    } else if (dt.day == CG_END_DAY && dt.hour >= CG_START_HOUR)
        || dt.day > CG_END_DAY
        || dt.day <= CG_REWARD_BUFFER_LAST_DAY
    {
        CgCalendarPhase::RewardWindow
    } else {
        CgCalendarPhase::Inactive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(month: u8, day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month,
            day,
            hour,
            minute,
        }
    }

    #[test]
    fn phase_boundaries_follow_local_schedule() {
        assert_eq!(classify_cg_phase(dt(4, 21, 23, 59)), CgCalendarPhase::Inactive);
        assert_eq!(classify_cg_phase(dt(4, 22, 14, 59)), CgCalendarPhase::Inactive);
        assert_eq!(classify_cg_phase(dt(4, 22, 15, 0)), CgCalendarPhase::Running);
        assert_eq!(classify_cg_phase(dt(4, 25, 9, 30)), CgCalendarPhase::Running);
        assert_eq!(classify_cg_phase(dt(4, 28, 14, 59)), CgCalendarPhase::Running);
        assert_eq!(classify_cg_phase(dt(4, 28, 15, 0)), CgCalendarPhase::RewardWindow);
        assert_eq!(classify_cg_phase(dt(4, 30, 23, 59)), CgCalendarPhase::RewardWindow);
        assert_eq!(classify_cg_phase(dt(5, 1, 0, 0)), CgCalendarPhase::RewardWindow);
        assert_eq!(classify_cg_phase(dt(5, 5, 23, 59)), CgCalendarPhase::RewardWindow);
        assert_eq!(classify_cg_phase(dt(5, 6, 0, 0)), CgCalendarPhase::Inactive);
    }
}