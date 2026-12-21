//! Non-blocking, coalescing Windows Named Pipe IPC client worker for `aerowall-studio`.
//!
//! Ensures dragging weather/widget sliders updates `aerowall-engine` in `< 50 ms`
//! without ever blocking the `egui` UI thread or queuing stale intermediate slider values.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use aerowall_core::ipc::{EngineStatusSnapshot, IpcRequest, IpcResponse};
use aerowall_core::models::{WeatherOverride, WidgetLayout};
use aerowall_win32::ipc::NamedPipeClient;
use tracing::debug;

/// Bounded per-request Named Pipe timeout so an offline engine never stalls the worker.
pub const IPC_REQUEST_TIMEOUT: Duration = Duration::from_millis(500);

/// Periodic background engine status poll interval (`2 s`).
pub const STATUS_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Observable connection state between `aerowall-studio` and `aerowall-engine`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineConnectionStatus {
    /// `true` if the most recent Named Pipe call succeeded.
    pub connected: bool,
    /// Latest engine runtime status snapshot received from `GetEngineStatus`.
    pub snapshot: Option<EngineStatusSnapshot>,
    /// Most recent transport/protocol error message when disconnected.
    pub last_error: Option<String>,
    /// Last measured round-trip IPC latency in microseconds.
    pub last_rtt_us: Option<u64>,
}

#[derive(Debug, Default)]
struct IpcOutbox {
    commands: VecDeque<IpcRequest>,
    latest_weather: Option<WeatherOverride>,
    latest_widgets: BTreeMap<String, WidgetLayout>,
    poll_status_now: bool,
    shutdown: bool,
}

impl IpcOutbox {
    fn has_pending_work(&self) -> bool {
        self.shutdown
            || !self.commands.is_empty()
            || self.latest_weather.is_some()
            || !self.latest_widgets.is_empty()
            || self.poll_status_now
    }
}

/// Non-blocking Named Pipe IPC bridge owned by `aerowall-studio`.
#[derive(Debug)]
pub struct StudioIpcClient {
    outbox: Arc<(Mutex<IpcOutbox>, Condvar)>,
    status: Arc<Mutex<EngineConnectionStatus>>,
    worker: Option<JoinHandle<()>>,
}

impl StudioIpcClient {
    /// Spawns the background IPC worker targeting `pipe_name` and triggers an immediate
    /// initial `GetEngineStatus` poll.
    ///
    /// # Errors
    /// Returns an error if the OS thread cannot be spawned.
    pub fn start(pipe_name: impl Into<String>) -> anyhow::Result<Self> {
        let pipe_name = pipe_name.into();
        let outbox = Arc::new((
            Mutex::new(IpcOutbox {
                poll_status_now: true,
                ..IpcOutbox::default()
            }),
            Condvar::new(),
        ));
        let status = Arc::new(Mutex::new(EngineConnectionStatus::default()));

        let bg_outbox = Arc::clone(&outbox);
        let bg_status = Arc::clone(&status);

        let worker = thread::Builder::new()
            .name("aerowall-studio-ipc".to_owned())
            .spawn(move || {
                ipc_worker_loop(&pipe_name, &bg_outbox, &bg_status);
            })?;

        Ok(Self {
            outbox,
            status,
            worker: Some(worker),
        })
    }

    /// Queues a coalesced live weather override update (overwrites any unsent older slider drag).
    pub fn send_live_weather(&self, override_cfg: WeatherOverride) {
        let (lock, cvar) = &*self.outbox;
        if let Ok(mut box_guard) = lock.lock() {
            box_guard.latest_weather = Some(override_cfg);
            cvar.notify_one();
        }
    }

    /// Queues a coalesced live widget layout update (keyed by `widget_id`).
    pub fn send_live_widget(&self, widget: WidgetLayout) {
        let (lock, cvar) = &*self.outbox;
        if let Ok(mut box_guard) = lock.lock() {
            box_guard
                .latest_widgets
                .insert(widget.widget_id.clone(), widget);
            cvar.notify_one();
        }
    }

    /// Queues an ordered control command (`ReloadConfig`, `SetActivePreset`, `SetPaused`, etc.).
    pub fn send_command(&self, request: IpcRequest) {
        let (lock, cvar) = &*self.outbox;
        if let Ok(mut box_guard) = lock.lock() {
            box_guard.commands.push_back(request);
            cvar.notify_one();
        }
    }

    /// Requests an immediate `GetEngineStatus` refresh on the background thread.
    pub fn request_status_refresh(&self) {
        let (lock, cvar) = &*self.outbox;
        if let Ok(mut box_guard) = lock.lock() {
            box_guard.poll_status_now = true;
            cvar.notify_one();
        }
    }

    /// Returns a cloned snapshot of the latest [`EngineConnectionStatus`].
    #[must_use]
    pub fn status(&self) -> EngineConnectionStatus {
        self.status
            .lock()
            .map_or_else(|_| EngineConnectionStatus::default(), |g| g.clone())
    }

    /// Signals the background IPC worker to exit and joins it cleanly (`< 300 ms`).
    pub fn stop_and_join(&mut self) {
        let (lock, cvar) = &*self.outbox;
        if let Ok(mut box_guard) = lock.lock() {
            box_guard.shutdown = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for StudioIpcClient {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn ipc_worker_loop(
    pipe_name: &str,
    outbox: &Arc<(Mutex<IpcOutbox>, Condvar)>,
    status_lock: &Arc<Mutex<EngineConnectionStatus>>,
) {
    let mut last_poll = Instant::now()
        .checked_sub(STATUS_POLL_INTERVAL)
        .unwrap_or_else(Instant::now);

    loop {
        let next_request: Option<IpcRequest> = {
            let (lock, cvar) = &**outbox;
            let Ok(mut guard) = lock.lock() else {
                break;
            };

            if !guard.has_pending_work() {
                let remaining = STATUS_POLL_INTERVAL.saturating_sub(last_poll.elapsed());
                if !remaining.is_zero() {
                    let wait_res =
                        cvar.wait_timeout_while(guard, remaining, |g| !g.has_pending_work());
                    guard = match wait_res {
                        Ok((g, _)) => g,
                        Err(_) => break,
                    };
                }
            }

            if guard.shutdown {
                break;
            }

            if let Some(cmd) = guard.commands.pop_front() {
                Some(cmd)
            } else if let Some(ov) = guard.latest_weather.take() {
                Some(IpcRequest::ApplyLiveWeatherOverride(ov))
            } else if let Some((_, widget)) = guard.latest_widgets.pop_first() {
                Some(IpcRequest::ApplyLiveWidgetLayout(widget))
            } else if guard.poll_status_now || last_poll.elapsed() >= STATUS_POLL_INTERVAL {
                guard.poll_status_now = false;
                last_poll = Instant::now();
                Some(IpcRequest::GetEngineStatus)
            } else {
                None
            }
        };

        let Some(req) = next_request else {
            continue;
        };

        let is_status_req = matches!(req, IpcRequest::GetEngineStatus);
        let started = Instant::now();
        match NamedPipeClient::send(pipe_name, req, IPC_REQUEST_TIMEOUT) {
            Ok(resp) => {
                #[allow(clippy::cast_possible_truncation)]
                let rtt_us = started.elapsed().as_micros() as u64;
                if let Ok(mut st) = status_lock.lock() {
                    st.connected = true;
                    st.last_error = None;
                    st.last_rtt_us = Some(rtt_us);
                    if let IpcResponse::Status(snap) = resp {
                        st.snapshot = Some(snap);
                    }
                }
                if !is_status_req {
                    // Refresh status right after state-changing commands (e.g. SetPaused, SetActivePreset).
                    let (lock, _) = &**outbox;
                    if let Ok(mut guard) = lock.lock() {
                        guard.poll_status_now = true;
                    }
                }
            }
            Err(err) => {
                debug!(%pipe_name, "Studio IPC call did not reach engine: {err}");
                if let Ok(mut st) = status_lock.lock() {
                    st.connected = false;
                    st.snapshot = None;
                    st.last_error = Some(err.to_string());
                }
            }
        }
    }
}
