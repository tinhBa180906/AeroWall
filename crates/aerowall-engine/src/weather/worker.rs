//! Condvar-driven background weather sync worker with SQLite 6-hour offline cache
//! fallback and exponential backoff (`60s -> 300s -> 900s`, `UC-01 E1/E2`).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use aerowall_core::db::Storage;
use aerowall_core::models::LocationCache;
use aerowall_core::weather::{WEATHER_CACHE_MAX_AGE_HOURS, backoff_delay_for_failure};
use chrono::Utc;
use tracing::{info, warn};

use crate::state::EngineState;
use crate::weather::client::OpenMeteoClient;

/// Thread-safe handle for waking or shutting down the background weather sync worker.
#[derive(Debug, Clone)]
pub struct WeatherWakeHandle {
    shutdown: Arc<AtomicBool>,
    wake_signal: Arc<(Mutex<u64>, Condvar)>,
    consecutive_failures: Arc<AtomicU32>,
}

impl WeatherWakeHandle {
    /// Wakes the worker immediately (e.g. after `ReloadConfig` or `SetActivePreset` IPC).
    pub fn wake(&self) {
        let (lock, cvar) = &*self.wake_signal;
        if let Ok(mut seq) = lock.lock() {
            *seq = seq.wrapping_add(1);
            cvar.notify_all();
        }
    }

    /// Signals the worker to exit cleanly and wakes it immediately.
    pub fn signal_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.wake();
    }

    /// Returns the current consecutive sync failure count (for observability/tests).
    #[must_use]
    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures.load(Ordering::Acquire)
    }
}

/// Owns the dedicated background weather sync thread and joins cleanly on `Drop`.
#[derive(Debug)]
pub struct WeatherSyncWorker {
    wake_handle: WeatherWakeHandle,
    worker: Option<JoinHandle<()>>,
}

impl WeatherSyncWorker {
    /// Spawns the background weather synchronization thread.
    ///
    /// `on_weather_updated` is invoked whenever live or cached weather is applied to
    /// `EngineState` (e.g., to wake the `winit` event loop).
    ///
    /// # Errors
    /// Returns an error if the OS thread cannot be spawned.
    pub fn start<F>(
        client: OpenMeteoClient,
        state: Arc<Mutex<EngineState>>,
        on_weather_updated: F,
    ) -> anyhow::Result<Self>
    where
        F: Fn() + Send + 'static,
    {
        let wake_handle = WeatherWakeHandle {
            shutdown: Arc::new(AtomicBool::new(false)),
            wake_signal: Arc::new((Mutex::new(0_u64), Condvar::new())),
            consecutive_failures: Arc::new(AtomicU32::new(0)),
        };

        let bg_handle = wake_handle.clone();
        let worker = thread::Builder::new()
            .name("aerowall-weather-sync".to_owned())
            .spawn(move || {
                worker_loop(&client, &state, &bg_handle, &on_weather_updated);
            })?;

        Ok(Self {
            wake_handle,
            worker: Some(worker),
        })
    }

    /// Returns a cloneable wake/shutdown handle for `ipc_bridge` and `app`.
    #[must_use]
    pub fn wake_handle(&self) -> WeatherWakeHandle {
        self.wake_handle.clone()
    }

    /// Signals shutdown and joins the background worker thread cleanly (`< 500 ms`).
    pub fn stop_and_join(&mut self) {
        self.wake_handle.signal_shutdown();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WeatherSyncWorker {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn worker_loop<F>(
    client: &OpenMeteoClient,
    state_lock: &Arc<Mutex<EngineState>>,
    handle: &WeatherWakeHandle,
    on_weather_updated: &F,
) where
    F: Fn(),
{
    let mut cached_loaded_for_location: Option<i64> = None;

    while !handle.shutdown.load(Ordering::Acquire) {
        let (db_path, sync_interval_min, active_location_id) = match state_lock.lock() {
            Ok(guard) => (
                guard.db_path.clone(),
                guard.settings.weather_sync_interval_min,
                guard.settings.active_location_id,
            ),
            Err(_) => break,
        };

        let Some(loc_id) = active_location_id else {
            // No location configured yet: sleep cleanly until woken by ReloadConfig or Shutdown.
            wait_interruptible(handle, None);
            continue;
        };

        let Ok(storage) = Storage::open(&db_path) else {
            warn!("weather worker could not open SQLite storage; retrying with backoff");
            let failures = handle.consecutive_failures.fetch_add(1, Ordering::AcqRel) + 1;
            wait_interruptible(handle, Some(backoff_delay_for_failure(failures)));
            continue;
        };

        let Ok(location) = storage.get_location(loc_id) else {
            warn!(
                location_id = loc_id,
                "active_location_id not found in location_cache"
            );
            wait_interruptible(handle, None);
            continue;
        };

        // Cold-start / offline cache hydration (UC-01 E1): apply fresh <= 6h cache immediately.
        if cached_loaded_for_location != Some(loc_id) {
            cached_loaded_for_location = Some(loc_id);
            if location.is_fresh(Utc::now(), WEATHER_CACHE_MAX_AGE_HOURS) {
                if let Ok(mut guard) = state_lock.lock() {
                    guard.apply_cached_location(location.clone());
                }
                on_weather_updated();
            }
        }

        match client.fetch_current_weather(location.latitude, location.longitude) {
            Ok(reading) => {
                handle.consecutive_failures.store(0, Ordering::Release);

                let updated_cache = LocationCache {
                    location_id: location.location_id,
                    city_name: location.city_name.clone(),
                    latitude: location.latitude,
                    longitude: location.longitude,
                    wmo_code: reading.wmo_code,
                    temp_c: reading.temp_c,
                    wind_kph: reading.wind_kph,
                    sunrise: if reading.sunrise.is_empty() {
                        location.sunrise.clone()
                    } else {
                        reading.sunrise.clone()
                    },
                    sunset: if reading.sunset.is_empty() {
                        location.sunset.clone()
                    } else {
                        reading.sunset.clone()
                    },
                    fetched_at: reading.fetched_at.clone(),
                };

                if let Err(err) = storage.upsert_location_cache(&updated_cache) {
                    warn!("failed persisting updated location_cache row: {err}");
                }

                if let Ok(mut guard) = state_lock.lock() {
                    guard.apply_live_weather_reading(reading, Some(updated_cache));
                }
                on_weather_updated();

                info!(
                    city = %location.city_name,
                    sync_interval_min,
                    "weather sync succeeded"
                );
                let sleep_dur = Duration::from_secs(u64::from(sync_interval_min.clamp(5, 60)) * 60);
                wait_interruptible(handle, Some(sleep_dur));
            }
            Err(err) => {
                let failures = handle.consecutive_failures.fetch_add(1, Ordering::AcqRel) + 1;
                let backoff = backoff_delay_for_failure(failures);
                warn!(
                    city = %location.city_name,
                    consecutive_failures = failures,
                    backoff_secs = backoff.as_secs(),
                    "weather sync failed ({err}); retaining fresh offline cache if available"
                );

                // Ensure fresh offline cache remains applied if live reading was never fetched.
                if location.is_fresh(Utc::now(), WEATHER_CACHE_MAX_AGE_HOURS)
                    && let Ok(mut guard) = state_lock.lock()
                    && guard.live_weather_reading.is_none()
                {
                    guard.apply_cached_location(location);
                    on_weather_updated();
                }

                wait_interruptible(handle, Some(backoff));
            }
        }
    }
}

fn wait_interruptible(handle: &WeatherWakeHandle, timeout: Option<Duration>) {
    let (lock, cvar) = &*handle.wake_signal;
    let Ok(guard) = lock.lock() else {
        return;
    };
    if handle.shutdown.load(Ordering::Acquire) {
        return;
    }
    let start_seq = *guard;
    match timeout {
        Some(dur) => {
            let _ = cvar.wait_timeout_while(guard, dur, |seq| {
                !handle.shutdown.load(Ordering::Acquire) && *seq == start_seq
            });
        }
        None => {
            drop(cvar.wait_while(guard, |seq| {
                !handle.shutdown.load(Ordering::Acquire) && *seq == start_seq
            }));
        }
    }
}
