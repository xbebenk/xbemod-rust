//! Cooperative Pause/Stop control across async bot routines.
//!
//! Uses `tokio::task_local!` scoped around `Bot::run()` iterations so any
//! nested helper (`wait_main_screen`, `tap`, `wait_for_pixel`, `switch_account`,
//! `converge_view`, `run_auto_upgrade`, etc.) responds to Pause/Stop within
//! ~100ms without changing existing function signatures.

use crate::bot::RunState;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xbemod_common::{Result, XbeModError};

const POLL_SLICE: Duration = Duration::from_millis(100);

tokio::task_local! {
    static ACTIVE_CONTROL: Arc<Mutex<RunState>>;
}

/// Run `fut` with `control` bound as the active task-local [`RunState`].
pub async fn scope_control<F>(control: Arc<Mutex<RunState>>, fut: F) -> F::Output
where
    F: Future,
{
    ACTIVE_CONTROL.scope(control, fut).await
}

fn read_state(ctrl: &Arc<Mutex<RunState>>) -> RunState {
    ctrl.lock().map(|g| *g).unwrap_or(RunState::Stopped)
}

async fn check_ctrl_arc(ctrl: &Arc<Mutex<RunState>>) -> Result<Duration> {
    let mut pause_started: Option<Instant> = None;
    loop {
        match read_state(ctrl) {
            RunState::Running => {
                return Ok(pause_started.map(|t| t.elapsed()).unwrap_or(Duration::ZERO));
            }
            RunState::Stopped => return Err(XbeModError::Stopped),
            RunState::Paused => {
                if pause_started.is_none() {
                    pause_started = Some(Instant::now());
                }
                tokio::time::sleep(POLL_SLICE).await;
            }
        }
    }
}

/// Check the active task-local [`RunState`]:
/// - `Running` -> returns `Ok(paused_duration)` immediately.
/// - `Paused`  -> waits in 100ms ticks until resumed or stopped.
/// - `Stopped` -> returns `Err(XbeModError::Stopped)` immediately.
///
/// Outside `scope_control` (CLI one-shots, unit tests, Vision Tester),
/// returns `Ok(Duration::ZERO)`.
pub async fn check_control() -> Result<Duration> {
    let ctrl = ACTIVE_CONTROL.try_with(|c| c.clone()).ok();
    match ctrl {
        Some(ref c) => check_ctrl_arc(c).await,
        None => Ok(Duration::ZERO),
    }
}

/// Like [`check_control`], falling back to `fallback` when outside `scope_control`.
pub async fn check_control_or(fallback: &Arc<Mutex<RunState>>) -> Result<Duration> {
    let ctrl = ACTIVE_CONTROL
        .try_with(|c| c.clone())
        .unwrap_or_else(|_| fallback.clone());
    check_ctrl_arc(&ctrl).await
}

/// Cooperative sleep (Rust equivalent of AutoIt `_Sleep`):
/// sleeps `total` in 100ms slices, pausing in-place if `Paused` and aborting
/// within <=100ms with `Err(XbeModError::Stopped)` if `Stopped`.
///
/// Returns total duration spent paused while waiting.
pub async fn sleep_control(total: Duration) -> Result<Duration> {
    let mut paused = check_control().await?;
    let mut remaining = total;
    while !remaining.is_zero() {
        let slice = remaining.min(POLL_SLICE);
        tokio::time::sleep(slice).await;
        remaining = remaining.saturating_sub(slice);
        paused += check_control().await?;
    }
    Ok(paused)
}

/// Returns `true` if an `XbeModError` is `XbeModError::Stopped`.
pub fn is_stopped_xbemod_error(err: &XbeModError) -> bool {
    matches!(err, XbeModError::Stopped)
}

/// Returns `true` if `err` (or any source in its chain) is `XbeModError::Stopped`.
pub fn is_stopped_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<XbeModError>(),
            Some(XbeModError::Stopped)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unscoped_check_and_sleep_succeed() {
        let paused = check_control().await.unwrap();
        assert_eq!(paused, Duration::ZERO);
        let p2 = sleep_control(Duration::from_millis(10)).await.unwrap();
        assert_eq!(p2, Duration::ZERO);
    }

    #[tokio::test]
    async fn stop_aborts_long_sleep_fast() {
        let ctrl = Arc::new(Mutex::new(RunState::Running));
        let ctrl2 = ctrl.clone();

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            *ctrl2.lock().unwrap() = RunState::Stopped;
        });

        let start = Instant::now();
        let res = scope_control(ctrl, sleep_control(Duration::from_secs(10))).await;
        assert!(matches!(res, Err(XbeModError::Stopped)));
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[tokio::test]
    async fn pause_waits_and_resumes_with_measured_duration() {
        let ctrl = Arc::new(Mutex::new(RunState::Paused));
        let ctrl2 = ctrl.clone();

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            *ctrl2.lock().unwrap() = RunState::Running;
        });

        let paused = scope_control(ctrl, check_control()).await.unwrap();
        assert!(paused >= Duration::from_millis(100));
    }
}