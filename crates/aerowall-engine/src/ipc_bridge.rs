//! Background Windows Named Pipe IPC bridge for `aerowall-engine`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use aerowall_core::ipc::{IPC_PROTOCOL_VERSION, IpcErrorCode, IpcRequest, IpcResponse};
use aerowall_win32::ipc::{NamedPipeServer, request_shutdown};
use tracing::{info, warn};
use winit::event_loop::EventLoopProxy;

use crate::state::EngineState;
use crate::tray::{TrayAction, spawn_studio_app};
use crate::watchdog_worker::WatchdogWakeHandle;
use crate::weather::WeatherWakeHandle;

/// Custom events sent from background IPC / Tray / Watchdog / Ctrl+C threads to `winit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineUserEvent {
    /// Wake the event loop to apply updated state or render immediately.
    WakeRender,
    /// User invoked an action from the Process 1 Windows System Tray menu.
    TrayAction(TrayAction),
    /// Initiate clean detach, IPC shutdown, and process exit.
    Shutdown,
}

/// Owns the running Named Pipe server thread and provides deterministic shutdown.
#[derive(Debug)]
pub struct IpcBridgeHandle {
    shutdown_flag: Arc<AtomicBool>,
    server: Arc<NamedPipeServer>,
    worker: Option<JoinHandle<()>>,
}

impl IpcBridgeHandle {
    /// Binds the Windows Named Pipe synchronously (guaranteeing immediate readiness)
    /// and spawns the background request-dispatch loop.
    ///
    /// # Errors
    /// Returns an error if `NamedPipeServer::bind` fails.
    pub fn start(
        pipe_name: &str,
        state: Arc<Mutex<EngineState>>,
        proxy: EventLoopProxy<EngineUserEvent>,
        weather_wake: Option<WeatherWakeHandle>,
        watchdog_wake: Option<WatchdogWakeHandle>,
        allow_studio_spawn: bool,
    ) -> anyhow::Result<Self> {
        let server = Arc::new(NamedPipeServer::bind(pipe_name)?);
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let server_bg = Arc::clone(&server);
        let flag_bg = Arc::clone(&shutdown_flag);

        let worker = thread::Builder::new()
            .name("aerowall-ipc-server".to_owned())
            .spawn(move || {
                if let Err(err) = server_bg.serve_until_stopped(&flag_bg, |req| {
                    handle_ipc_request(
                        &state,
                        &proxy,
                        weather_wake.as_ref(),
                        watchdog_wake.as_ref(),
                        allow_studio_spawn,
                        req,
                    )
                }) {
                    warn!("IPC server loop exited with error: {err}");
                }
            })?;

        Ok(Self {
            shutdown_flag,
            server,
            worker: Some(worker),
        })
    }

    /// Signals the IPC server to stop and joins its background thread cleanly.
    pub fn stop_and_join(&mut self) {
        request_shutdown(&self.shutdown_flag);
        self.server.signal_stop();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for IpcBridgeHandle {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

#[allow(clippy::too_many_lines)]
fn handle_ipc_request(
    state_lock: &Arc<Mutex<EngineState>>,
    proxy: &EventLoopProxy<EngineUserEvent>,
    weather_wake: Option<&WeatherWakeHandle>,
    watchdog_wake: Option<&WatchdogWakeHandle>,
    allow_studio_spawn: bool,
    request: IpcRequest,
) -> IpcResponse {
    match request {
        IpcRequest::Ping => IpcResponse::Pong {
            protocol_version: IPC_PROTOCOL_VERSION,
            engine_version: aerowall_core::version().to_owned(),
        },
        IpcRequest::GetEngineStatus => {
            let Ok(guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            IpcResponse::Status(guard.to_status_snapshot())
        }
        IpcRequest::ReloadConfig => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            if let Err(err) = guard.reload_from_db() {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: format!("failed reloading config: {err}"),
                };
            }
            if let Some(wake) = weather_wake {
                wake.wake();
            }
            if let Some(wake) = watchdog_wake {
                wake.wake();
            }
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::ApplyLiveWeatherOverride(override_cfg) => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            guard.apply_live_weather(override_cfg);
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::ApplyLiveWidgetLayout(widget) => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            guard.apply_live_widget(widget);
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::SetActivePreset {
            preset_id,
            monitor_id,
        } => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            match guard.switch_preset_for_target(&preset_id, monitor_id.as_deref()) {
                Ok(()) => {
                    if let Some(wake) = weather_wake {
                        wake.wake();
                    }
                    let _ = proxy.send_event(EngineUserEvent::WakeRender);
                    IpcResponse::Ack
                }
                Err(err) => IpcResponse::Error {
                    code: IpcErrorCode::NotFound,
                    message: err.to_string(),
                },
            }
        }
        IpcRequest::EnterEditMode { monitor_id } => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            guard.enter_edit_mode_for_monitor(monitor_id);
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::ExitEditMode { commit_reload } => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            if let Err(err) = guard.exit_edit_mode(commit_reload) {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: format!("failed exiting edit mode: {err}"),
                };
            }
            if let Some(wake) = watchdog_wake {
                wake.wake();
            }
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::SetPaused(paused) => {
            let Ok(mut guard) = state_lock.lock() else {
                return IpcResponse::Error {
                    code: IpcErrorCode::Internal,
                    message: "engine state lock poisoned".to_owned(),
                };
            };
            guard.set_user_paused(paused);
            info!(paused, "updated engine user pause state");
            let _ = proxy.send_event(EngineUserEvent::WakeRender);
            IpcResponse::Ack
        }
        IpcRequest::OpenStudio => {
            if allow_studio_spawn {
                info!("received OpenStudio IPC request; spawning aerowall-studio.exe");
                spawn_studio_app(false);
            } else {
                info!(
                    "received OpenStudio IPC request (--no-tray headless mode; skipping GUI spawn)"
                );
            }
            IpcResponse::Ack
        }
        IpcRequest::Shutdown => {
            info!("received Shutdown IPC request");
            let _ = proxy.send_event(EngineUserEvent::Shutdown);
            IpcResponse::Ack
        }
    }
}
