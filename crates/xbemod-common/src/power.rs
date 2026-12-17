//! Host OS sleep inhibitor (prevents Windows system sleep while still allowing display off).

#[cfg(windows)]
mod imp {
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread::JoinHandle;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }

    pub struct SleepInhibitorGuard {
        signal: Arc<(Mutex<bool>, Condvar)>,
        handle: Option<JoinHandle<()>>,
    }

    impl SleepInhibitorGuard {
        pub fn new() -> Self {
            let signal = Arc::new((Mutex::new(false), Condvar::new()));
            let thread_sig = Arc::clone(&signal);
            let handle = std::thread::Builder::new()
                .name("xbemod-sleep-guard".to_string())
                .spawn(move || {
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
                    }
                    let (lock, cvar) = &*thread_sig;
                    let mut stop = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while !*stop {
                        stop = cvar.wait(stop).unwrap_or_else(|e| e.into_inner());
                    }
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS);
                    }
                })
                .ok();
            Self { signal, handle }
        }
    }

    impl Drop for SleepInhibitorGuard {
        fn drop(&mut self) {
            let (lock, cvar) = &*self.signal;
            if let Ok(mut stop) = lock.lock() {
                *stop = true;
                cvar.notify_all();
            }
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct SleepInhibitorGuard;

    impl SleepInhibitorGuard {
        pub fn new() -> Self {
            Self
        }
    }
}

pub use imp::SleepInhibitorGuard;

impl Default for SleepInhibitorGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_inhibitor_guard_creates_and_drops_cleanly() {
        let guard = SleepInhibitorGuard::new();
        drop(guard);
    }
}