//! Condvar-driven background Auto-Pause & Battery Eco Mode watchdog worker (`UC-05`, `FR-SYS-03`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use aerowall_win32::display::MonitorInfo;
use aerowall_win32::watchdog::{query_foreground_window, query_power_status, should_autopause};
use tracing::{info, warn};

use crate::state::EngineState;

/// Polling cadence for foreground window and AC/battery status checks (`500 ms`).
pub const WATCHDOG_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Thread-safe handle for waking or stopping the background watchdog worker.
#[derive(Debug, Clone)]
pub struct WatchdogWakeHandle {
    shutdown: Arc<AtomicBool>,
    wake_signal: Arc<(Mutex<u64>, Condvar)>,
}

impl WatchdogWakeHandle {
    /// Wakes the watchdog immediately (e.g., after `ReloadConfig` updates whitelist or settings).
    pub fn wake(&self) {
        let (lock, cvar) = &*self.wake_signal;
        if let Ok(mut seq) = lock.lock() {
            *seq = seq.wrapping_add(1);
            cvar.notify_all();
        }
    }

    /// Signals the worker to exit cleanly and wakes it immediately (`< 200 ms` join).
    pub fn signal_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.wake();
    }
}

/// Owns the dedicated background Auto-Pause & battery watchdog thread.
#[derive(Debug)]
pub struct WatchdogWorker {
    wake_handle: WatchdogWakeHandle,
    worker: Option<JoinHandle<()>>,
}

impl WatchdogWorker {
    /// Spawns the background watchdog thread.
    ///
    /// `on_state_changed` is invoked ONLY when `(paused_by_fullscreen, on_battery, runtime_state)`
    /// actually changes, keeping `winit`'s `ControlFlow::Wait` completely idle when paused.
    ///
    /// # Errors
    /// Returns an error if the OS thread cannot be spawned.
    pub fn start<F>(
        state: Arc<Mutex<EngineState>>,
        primary_monitor: MonitorInfo,
        on_state_changed: F,
    ) -> anyhow::Result<Self>
    where
        F: Fn() + Send + 'static,
    {
        let wake_handle = WatchdogWakeHandle {
            shutdown: Arc::new(AtomicBool::new(false)),
            wake_signal: Arc::new((Mutex::new(0_u64), Condvar::new())),
        };

        let bg_handle = wake_handle.clone();
        let worker = thread::Builder::new()
            .name("aerowall-watchdog".to_owned())
            .spawn(move || {
                watchdog_loop(&state, &primary_monitor, &bg_handle, &on_state_changed);
            })?;

        Ok(Self {
            wake_handle,
            worker: Some(worker),
        })
    }

    /// Returns a cloneable wake handle for `ipc_bridge`.
    #[must_use]
    pub fn wake_handle(&self) -> WatchdogWakeHandle {
        self.wake_handle.clone()
    }

    /// Signals shutdown and joins the watchdog thread cleanly (`< 200 ms`).
    pub fn stop_and_join(&mut self) {
        self.wake_handle.signal_shutdown();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WatchdogWorker {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn watchdog_loop<F>(
    state_lock: &Arc<Mutex<EngineState>>,
    primary_monitor: &MonitorInfo,
    handle: &WatchdogWakeHandle,
    on_state_changed: &F,
) where
    F: Fn(),
{
    let own_pid = std::process::id();
    let mut last_on_battery = false;
    let mut logged_initial_power = false;

    while !handle.shutdown.load(Ordering::Acquire) {
        let (auto_pause_enabled, autopause_mode, whitelist) = match state_lock.lock() {
            Ok(guard) => (
                guard.settings.auto_pause_fullscreen,
                guard.settings.autopause_mode,
                guard.whitelist.clone(),
            ),
            Err(_) => break,
        };

        let on_battery = match query_power_status() {
            Ok(power) => {
                if !logged_initial_power {
                    logged_initial_power = true;
                    info!(
                        on_battery = power.on_battery,
                        battery_percent = ?power.battery_percent,
                        "watchdog probed initial system power status"
                    );
                }
                last_on_battery = power.on_battery;
                power.on_battery
            }
            Err(err) => {
                warn!("watchdog power status query failed: {err}");
                last_on_battery
            }
        };

        let paused_by_fullscreen = if auto_pause_enabled {
            match query_foreground_window() {
                Ok(Some(sample)) => should_autopause(
                    &sample,
                    primary_monitor,
                    autopause_mode,
                    &whitelist,
                    own_pid,
                ),
                Ok(None) => false,
                Err(err) => {
                    warn!("watchdog foreground window probe failed: {err}");
                    false
                }
            }
        } else {
            false
        };

        let transition = match state_lock.lock() {
            Ok(mut guard) => {
                if guard.apply_watchdog_status(paused_by_fullscreen, on_battery) {
                    Some((guard.runtime_state, guard.effective_target_fps()))
                } else {
                    None
                }
            }
            Err(_) => break,
        };

        if let Some((runtime_state, target_fps)) = transition {
            info!(
                ?runtime_state,
                paused_by_fullscreen,
                on_battery,
                target_fps,
                "watchdog transitioned engine runtime state"
            );
            on_state_changed();
        }

        wait_poll_interval(handle, WATCHDOG_POLL_INTERVAL);
    }
}

fn wait_poll_interval(handle: &WatchdogWakeHandle, interval: Duration) {
    let (lock, cvar) = &*handle.wake_signal;
    let Ok(guard) = lock.lock() else {
        return;
    };
    if handle.shutdown.load(Ordering::Acquire) {
        return;
    }
    let start_seq = *guard;
    let _ = cvar.wait_timeout_while(guard, interval, |seq| {
        !handle.shutdown.load(Ordering::Acquire) && *seq == start_seq
    });
}
