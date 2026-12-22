//! Condvar-driven background Auto-Pause, Battery Eco Mode, Display Hot-Plug Topology,
//! and System Clock/Timezone Shift (`EC-04`) watchdog worker (`UC-05`, `FR-SYS-03`, `FR-SHELL-03`).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use aerowall_core::models::AutoPauseMode;
use aerowall_core::multimonitor::{MonitorDescriptor, topology_fingerprint};
use aerowall_win32::display::{MonitorInfo, enumerate_monitors};
use aerowall_win32::watchdog::{query_foreground_window, query_power_status, should_autopause};
use tracing::{info, warn};

use crate::state::EngineState;
use crate::time_guard::ClockShiftDetector;
use crate::weather::WeatherWakeHandle;

/// Polling cadence for foreground window, AC/battery, and clock-shift checks (`500 ms`).
pub const WATCHDOG_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Display topology hot-plug / DPI fingerprint check interval (`2 s`).
pub const TOPOLOGY_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Converts a Win32 [`MonitorInfo`] slice into OS-agnostic [`MonitorDescriptor`]s.
#[must_use]
pub fn monitors_to_descriptors(monitors: &[MonitorInfo]) -> Vec<MonitorDescriptor> {
    monitors
        .iter()
        .map(|m| {
            let rect = m.to_monitor_rect();
            MonitorDescriptor {
                monitor_id: m.monitor_id.clone(),
                device_name: m.device_name.clone(),
                left: m.bounds.left,
                top: m.bounds.top,
                width: u32::try_from(m.bounds.width().max(1)).unwrap_or(1),
                height: u32::try_from(m.bounds.height().max(1)).unwrap_or(1),
                dpi_scale: m.dpi_scale,
                is_primary: m.is_primary,
                work_area_insets: rect.safe_insets,
            }
        })
        .collect()
}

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

/// Owns the dedicated background Auto-Pause, topology, and clock-shift watchdog thread.
#[derive(Debug)]
pub struct WatchdogWorker {
    wake_handle: WatchdogWakeHandle,
    worker: Option<JoinHandle<()>>,
}

impl WatchdogWorker {
    /// Spawns the background watchdog thread.
    ///
    /// `on_state_changed` is invoked ONLY when pause/battery/topology/clock-shift state
    /// actually changes, keeping `winit`'s `ControlFlow::Wait` completely idle when paused.
    ///
    /// # Errors
    /// Returns an error if the OS thread cannot be spawned.
    pub fn start<F>(
        state: Arc<Mutex<EngineState>>,
        initial_monitors: Vec<MonitorInfo>,
        weather_wake: Option<WeatherWakeHandle>,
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
                watchdog_loop(
                    &state,
                    initial_monitors,
                    weather_wake.as_ref(),
                    &bg_handle,
                    &on_state_changed,
                );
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

#[allow(clippy::too_many_lines)]
fn watchdog_loop<F>(
    state_lock: &Arc<Mutex<EngineState>>,
    mut monitors: Vec<MonitorInfo>,
    weather_wake: Option<&WeatherWakeHandle>,
    handle: &WatchdogWakeHandle,
    on_state_changed: &F,
) where
    F: Fn(),
{
    let own_pid = std::process::id();
    let mut last_on_battery = false;
    let mut logged_initial_power = false;
    let mut last_topology_fp = topology_fingerprint(&monitors_to_descriptors(&monitors));
    let mut last_topology_check = Instant::now();
    let mut clock_detector = ClockShiftDetector::now();

    while !handle.shutdown.load(Ordering::Acquire) {
        // 1. Detect system timezone / wall-clock jumps (EC-04).
        if let Some(shift) = clock_detector.check_now() {
            info!(
                ?shift,
                "EC-04 detected system time or timezone change; refreshing widgets and solar cycle"
            );
            if let Some(wake) = weather_wake {
                wake.wake();
            }
            on_state_changed();
        }

        // 2. Detect display hot-plug, disconnect, resolution, or DPI changes every 2s (FR-SHELL-03).
        if last_topology_check.elapsed() >= TOPOLOGY_CHECK_INTERVAL {
            last_topology_check = Instant::now();
            if let Ok(latest) = enumerate_monitors()
                && !latest.is_empty()
            {
                let latest_fp = topology_fingerprint(&monitors_to_descriptors(&latest));
                if latest_fp != last_topology_fp {
                    info!(
                        old_fingerprint = %last_topology_fp,
                        new_fingerprint = %latest_fp,
                        monitor_count = latest.len(),
                        "display topology changed; scheduling multi-surface rebuild"
                    );
                    last_topology_fp = latest_fp;
                    monitors = latest;
                    if let Ok(mut guard) = state_lock.lock() {
                        guard.sync_monitors_to_db(&monitors);
                        guard.topology_rebuild_requested = true;
                    }
                    on_state_changed();
                }
            }
        }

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

        let mut paused_monitors = HashSet::new();
        let paused_by_fullscreen = if auto_pause_enabled {
            match query_foreground_window() {
                Ok(Some(sample)) => {
                    if autopause_mode == AutoPauseMode::PerMonitor {
                        for mon in &monitors {
                            if should_autopause(
                                &sample,
                                mon,
                                AutoPauseMode::PerMonitor,
                                &whitelist,
                                own_pid,
                            ) {
                                paused_monitors.insert(mon.monitor_id.clone());
                            }
                        }
                        !monitors.is_empty() && paused_monitors.len() == monitors.len()
                    } else {
                        monitors.iter().any(|mon| {
                            should_autopause(&sample, mon, autopause_mode, &whitelist, own_pid)
                        })
                    }
                }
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
                if guard.apply_watchdog_status_multi(
                    paused_by_fullscreen,
                    paused_monitors,
                    on_battery,
                ) {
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
