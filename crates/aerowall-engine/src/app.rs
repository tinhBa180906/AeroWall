//! `winit` desktop wallpaper event loop, shell attachment lifecycle, and frame pacing.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aerowall_core::ipc::EngineRuntimeState;
use aerowall_core::layout::MonitorRect;
use aerowall_win32::display::MonitorInfo;
use aerowall_win32::memory::query_current_process_memory;
use aerowall_win32::os_version::WindowsVersion;
use aerowall_win32::shell::{
    AttachedWallpaperState, WallpaperAttachStrategy, inspect_desktop_hierarchy, is_window_valid,
    register_taskbar_created_message, select_strategy,
};
use aerowall_win32::startup::{is_startup_enabled, set_startup_enabled};
use anyhow::Context;
use chrono::Local;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing::{error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::config::EngineConfig;
use crate::ipc_bridge::{EngineUserEvent, IpcBridgeHandle};
use crate::renderer::{
    PARTICLE_COUNT, SLIDER_TRANSITION_DURATION_SECS, SkyRenderer, WEATHER_TRANSITION_DURATION_SECS,
    WeatherTransition, WeatherUniforms, WidgetDataContext, compute_day_progress,
};
use crate::state::EngineState;
use crate::tray::{TrayAction, TrayController, spawn_studio_app};
use crate::watchdog_worker::WatchdogWorker;
use crate::weather::{OpenMeteoClient, WeatherSyncWorker};

const SHELL_HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(2);

struct ActiveDesktopSession {
    window: Arc<Window>,
    renderer: SkyRenderer,
    monitor_rect: MonitorRect,
    transition: WeatherTransition,
    strategy: Box<dyn WallpaperAttachStrategy>,
    attached: AttachedWallpaperState,
    ipc_bridge: IpcBridgeHandle,
    weather_worker: Option<WeatherSyncWorker>,
    watchdog_worker: Option<WatchdogWorker>,
    tray: Option<TrayController>,
    last_shell_check: Instant,
    last_frame_at: Instant,
    next_frame_at: Instant,
}

struct EngineApp {
    config: EngineConfig,
    os_version: WindowsVersion,
    primary_monitor: MonitorInfo,
    state: Arc<Mutex<EngineState>>,
    proxy: EventLoopProxy<EngineUserEvent>,
    start_time: Instant,
    session: Option<ActiveDesktopSession>,
    startup_error: Option<anyhow::Error>,
    shutting_down: bool,
}

impl EngineApp {
    #[allow(clippy::too_many_lines)]
    fn initialize_session(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let mon = &self.primary_monitor;
        let width = u32::try_from(mon.bounds.width().max(1)).unwrap_or(1);
        let height = u32::try_from(mon.bounds.height().max(1)).unwrap_or(1);

        // Create hidden borderless window first so there is zero white-window flash before attach.
        let attrs = WindowAttributes::default()
            .with_title("AeroWall Wallpaper Surface")
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(width, height))
            .with_position(PhysicalPosition::new(mon.bounds.left, mon.bounds.top));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .context("winit failed to create wallpaper window")?,
        );

        let raw_hwnd = extract_win32_hwnd(&window)?;
        let hierarchy = inspect_desktop_hierarchy()
            .context("failed to inspect Windows desktop shell hierarchy")?;
        let strategy = select_strategy(&self.os_version, &hierarchy);
        let attached = strategy
            .attach(raw_hwnd, mon.bounds, &hierarchy)
            .context("failed to attach wallpaper window to desktop shell")?;

        window.set_visible(true);

        let mut renderer =
            SkyRenderer::new(&window).context("failed to initialize wgpu SkyRenderer")?;

        let initial_weather = match self.state.lock() {
            Ok(guard) => {
                renderer.sync_custom_background(
                    guard.active_bundle.preset.art_style,
                    guard.active_bundle.preset.bg_image_path.as_deref(),
                );
                guard.effective_weather_params()
            }
            Err(_) => aerowall_core::weather::ResolvedWeatherParams::default(),
        };
        let transition = WeatherTransition::new(&initial_weather);

        let adapter = renderer.adapter_info();
        let format = renderer.surface_format();
        let (ws_mb, priv_mb) = current_memory_mb();

        info!(
            os_build = self.os_version.build,
            backend = ?attached.backend,
            monitor_id = %mon.monitor_id,
            resolution = format_args!("{}x{}", mon.bounds.width(), mon.bounds.height()),
            dpi_scale = mon.dpi_scale,
            adapter_name = %adapter.name,
            gpu_backend = ?adapter.backend,
            surface_format = ?format,
            particle_capacity = PARTICLE_COUNT,
            working_set_mb = format_args!("{ws_mb:.2}"),
            private_usage_mb = format_args!("{priv_mb:.2}"),
            "aerowall-engine attached and renderer initialized"
        );

        if let Ok(mut guard) = self.state.lock() {
            guard.recompute_runtime_state();
        }

        let weather_worker = match OpenMeteoClient::new() {
            Ok(client) => {
                let wake_proxy = self.proxy.clone();
                match WeatherSyncWorker::start(client, Arc::clone(&self.state), move || {
                    let _ = wake_proxy.send_event(EngineUserEvent::WakeRender);
                }) {
                    Ok(worker) => Some(worker),
                    Err(err) => {
                        warn!("failed to start background weather sync worker: {err}");
                        None
                    }
                }
            }
            Err(err) => {
                warn!("failed to initialize Open-Meteo HTTPS client: {err}");
                None
            }
        };

        let weather_wake = weather_worker.as_ref().map(WeatherSyncWorker::wake_handle);

        let watchdog_worker = {
            let wake_proxy = self.proxy.clone();
            match WatchdogWorker::start(
                Arc::clone(&self.state),
                self.primary_monitor.clone(),
                move || {
                    let _ = wake_proxy.send_event(EngineUserEvent::WakeRender);
                },
            ) {
                Ok(worker) => Some(worker),
                Err(err) => {
                    warn!("failed to start Auto-Pause watchdog worker: {err}");
                    None
                }
            }
        };
        let watchdog_wake = watchdog_worker.as_ref().map(WatchdogWorker::wake_handle);

        let tray = if self.config.no_tray {
            info!("Process 1 System Tray disabled via --no-tray");
            None
        } else {
            let (paused, presets, active_preset_id, db_auto_start) = match self.state.lock() {
                Ok(guard) => (
                    guard.paused_by_user,
                    guard.list_preset_summaries(),
                    guard.active_bundle.preset.preset_id.clone(),
                    guard.settings.auto_start,
                ),
                Err(_) => (false, Vec::new(), String::new(), false),
            };
            let startup_checked = is_startup_enabled().unwrap_or(db_auto_start);
            match TrayController::new(
                self.proxy.clone(),
                paused,
                startup_checked,
                &presets,
                &active_preset_id,
            ) {
                Ok(controller) => Some(controller),
                Err(err) => {
                    warn!("failed initializing Process 1 System Tray controller: {err}");
                    None
                }
            }
        };

        let ipc_bridge = IpcBridgeHandle::start(
            &self.config.pipe_name,
            Arc::clone(&self.state),
            self.proxy.clone(),
            weather_wake,
            watchdog_wake,
        )
        .context("failed to start Named Pipe IPC server")?;

        if let Some(exit_ms) = self.config.smoke_exit_after_ms {
            let timer_proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(exit_ms));
                let _ = timer_proxy.send_event(EngineUserEvent::Shutdown);
            });
        }

        let now = Instant::now();
        let monitor_rect = mon.to_monitor_rect();
        self.session = Some(ActiveDesktopSession {
            window,
            renderer,
            monitor_rect,
            transition,
            strategy,
            attached,
            ipc_bridge,
            weather_worker,
            watchdog_worker,
            tray,
            last_shell_check: now,
            last_frame_at: now,
            next_frame_at: now,
        });

        Ok(())
    }

    fn initiate_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;

        let (ws_mb, priv_mb) = current_memory_mb();
        info!(
            working_set_mb = format_args!("{ws_mb:.2}"),
            private_usage_mb = format_args!("{priv_mb:.2}"),
            "shutting down aerowall-engine cleanly"
        );

        self.cleanup_session();
        event_loop.exit();
    }

    fn cleanup_session(&mut self) {
        if let Some(mut session) = self.session.take() {
            session.ipc_bridge.stop_and_join();
            if let Some(mut worker) = session.watchdog_worker.take() {
                worker.stop_and_join();
            }
            if let Some(mut worker) = session.weather_worker.take() {
                worker.stop_and_join();
            }
            if let Some(mut tray) = session.tray.take() {
                tray.shutdown();
            }
            if let Err(err) = session.strategy.detach(&session.attached) {
                warn!("desktop detach reported warning: {err}");
            }
        }
    }

    fn handle_tray_action(&mut self, event_loop: &ActiveEventLoop, action: TrayAction) {
        match action {
            TrayAction::OpenStudio => spawn_studio_app(false),
            TrayAction::EditLayout => spawn_studio_app(true),
            TrayAction::TogglePause => {
                let new_paused = match self.state.lock() {
                    Ok(mut guard) => {
                        let next = !guard.paused_by_user;
                        guard.set_user_paused(next);
                        next
                    }
                    Err(_) => return,
                };
                if let Some(session) = self.session.as_mut() {
                    if let Some(ref tray) = session.tray {
                        tray.sync_pause_label(new_paused);
                    }
                    session.next_frame_at = Instant::now();
                    session.window.request_redraw();
                }
                info!(paused = new_paused, "toggled wallpaper pause via tray");
            }
            TrayAction::SwitchPreset(preset_id) => {
                let updated = match self.state.lock() {
                    Ok(mut guard) => match guard.switch_preset(&preset_id) {
                        Ok(()) => Some((
                            guard.list_preset_summaries(),
                            guard.active_bundle.preset.preset_id.clone(),
                        )),
                        Err(err) => {
                            warn!(%preset_id, "tray preset switch failed: {err}");
                            None
                        }
                    },
                    Err(_) => None,
                };
                if let Some((presets, active_id)) = updated
                    && let Some(session) = self.session.as_mut()
                {
                    if let Some(ref mut tray) = session.tray {
                        tray.sync_presets(&presets, &active_id);
                    }
                    if let Some(ref worker) = session.weather_worker {
                        worker.wake_handle().wake();
                    }
                    session.next_frame_at = Instant::now();
                    session.window.request_redraw();
                }
            }
            TrayAction::ToggleStartup => {
                let current_enabled = is_startup_enabled().unwrap_or_else(|_| {
                    self.state
                        .lock()
                        .is_ok_and(|guard| guard.settings.auto_start)
                });
                let desired = !current_enabled;
                match std::env::current_exe() {
                    Ok(exe_path) => match set_startup_enabled(desired, &exe_path) {
                        Ok(()) => {
                            if let Ok(mut guard) = self.state.lock()
                                && let Err(err) = guard.set_auto_start_persisted(desired)
                            {
                                warn!("failed persisting auto_start to SQLite: {err}");
                            }
                            if let Some(session) = self.session.as_ref()
                                && let Some(ref tray) = session.tray
                            {
                                tray.sync_startup_checked(desired);
                            }
                            info!(
                                enabled = desired,
                                "updated HKCU Launch at Windows Startup via tray"
                            );
                        }
                        Err(err) => {
                            warn!("failed updating HKCU Launch at Startup registry key: {err}");
                            if let Some(session) = self.session.as_ref()
                                && let Some(ref tray) = session.tray
                            {
                                tray.sync_startup_checked(current_enabled);
                            }
                        }
                    },
                    Err(err) => {
                        warn!("failed resolving current_exe for startup toggle: {err}");
                    }
                }
            }
            TrayAction::Quit => {
                self.initiate_shutdown(event_loop);
            }
        }
    }

    fn maybe_recover_shell(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.last_shell_check.elapsed() < SHELL_HEALTH_CHECK_INTERVAL {
            return;
        }
        session.last_shell_check = Instant::now();

        if is_window_valid(session.attached.host_parent_hwnd) {
            return;
        }

        warn!("desktop shell host parent became invalid (explorer.exe restart); reattaching");
        if let Ok(mut guard) = self.state.lock() {
            guard.runtime_state = EngineRuntimeState::Recovery;
        }

        match inspect_desktop_hierarchy() {
            Ok(hierarchy) => {
                let strategy = select_strategy(&self.os_version, &hierarchy);
                match strategy.attach(
                    session.attached.wallpaper_hwnd,
                    self.primary_monitor.bounds,
                    &hierarchy,
                ) {
                    Ok(new_attached) => {
                        session.strategy = strategy;
                        session.attached = new_attached;
                        session.renderer.reconfigure();
                        if let Ok(mut guard) = self.state.lock() {
                            guard.recompute_runtime_state();
                        }
                        info!(backend = ?new_attached.backend, "reattached to Windows desktop shell");
                    }
                    Err(err) => {
                        error!("failed to reattach wallpaper after shell restart: {err}");
                    }
                }
            }
            Err(err) => {
                error!("failed inspecting desktop hierarchy during recovery: {err}");
            }
        }
    }
}

impl Drop for EngineApp {
    fn drop(&mut self) {
        self.cleanup_session();
    }
}

impl ApplicationHandler<EngineUserEvent> for EngineApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.session.is_some() || self.shutting_down {
            return;
        }
        if let Err(err) = self.initialize_session(event_loop) {
            error!("aerowall-engine startup failed: {err:#}");
            self.startup_error = Some(err);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: EngineUserEvent) {
        match event {
            EngineUserEvent::WakeRender => {
                if let Some(session) = self.session.as_mut() {
                    if let Ok(guard) = self.state.lock()
                        && let Some(ref tray) = session.tray
                    {
                        tray.sync_pause_label(guard.paused_by_user);
                    }
                    session.next_frame_at = Instant::now();
                    session.window.request_redraw();
                }
            }
            EngineUserEvent::TrayAction(action) => {
                self.handle_tray_action(event_loop, action);
            }
            EngineUserEvent::Shutdown => {
                self.initiate_shutdown(event_loop);
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.initiate_shutdown(event_loop);
            }
            WindowEvent::Resized(new_size) => {
                if let Some(session) = self.session.as_mut() {
                    session.renderer.resize(new_size.width, new_size.height);
                    #[allow(clippy::cast_precision_loss)]
                    if new_size.width > 0 && new_size.height > 0 {
                        session.monitor_rect.width_px = new_size.width as f32;
                        session.monitor_rect.height_px = new_size.height as f32;
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(session) = self.session.as_mut() {
                    #[allow(clippy::cast_possible_truncation)]
                    let scale = scale_factor as f32;
                    if scale.is_finite() && scale > 0.0 {
                        session.monitor_rect.dpi_scale = scale;
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let (
                    paused,
                    particle_density_scale,
                    weather,
                    is_slider,
                    override_hours,
                    sunrise_min,
                    sunset_min,
                    art_style,
                    bg_fit_mode,
                    bg_image_path,
                    widgets,
                    temp_c,
                    city_name,
                ) = match self.state.lock() {
                    Ok(guard) => {
                        let (sr, ss) = guard.active_sunrise_sunset_minutes();
                        let (temp, city) = guard.active_temperature_and_city();
                        (
                            guard.is_paused(),
                            guard.particle_density_scale(),
                            guard.effective_weather_params(),
                            guard.last_update_was_slider,
                            guard.time_override_hours,
                            sr,
                            ss,
                            guard.active_bundle.preset.art_style,
                            guard.active_bundle.preset.bg_fit_mode,
                            guard.active_bundle.preset.bg_image_path.clone(),
                            guard.active_widgets(),
                            temp,
                            city,
                        )
                    }
                    Err(_) => return,
                };

                if paused {
                    return;
                }

                let Some(session) = self.session.as_mut() else {
                    return;
                };

                session
                    .renderer
                    .sync_custom_background(art_style, bg_image_path.as_deref());

                let now = Instant::now();
                let dt_secs = now
                    .saturating_duration_since(session.last_frame_at)
                    .as_secs_f32();
                session.last_frame_at = now;

                let duration = if is_slider {
                    SLIDER_TRANSITION_DURATION_SECS
                } else {
                    WEATHER_TRANSITION_DURATION_SECS
                };
                session.transition.set_target(&weather, duration);
                let _ = session.transition.advance(dt_secs);

                let (w, h) = session.renderer.size();
                let (bg_size, has_custom_bg) = session.renderer.background_state();
                let uniforms = WeatherUniforms::build(
                    self.start_time.elapsed().as_secs_f32(),
                    compute_day_progress(override_hours, sunrise_min, sunset_min),
                    session.transition.current(),
                    w,
                    h,
                    bg_size,
                    art_style,
                    bg_fit_mode,
                    has_custom_bg,
                );

                let widget_ctx = WidgetDataContext {
                    now_local: Local::now(),
                    temp_c,
                    condition_label: weather.condition_label.clone(),
                    city_name,
                };

                match session.renderer.render(
                    &uniforms,
                    particle_density_scale,
                    &widgets,
                    &widget_ctx,
                    &session.monitor_rect,
                ) {
                    Ok(()) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        session.renderer.reconfigure();
                    }
                    Err(wgpu::SurfaceError::Timeout) => {
                        warn!("wgpu surface acquire timed out; skipping frame");
                    }
                    Err(wgpu::SurfaceError::OutOfMemory) => {
                        error!("wgpu reported OutOfMemory; shutting down cleanly");
                        self.initiate_shutdown(event_loop);
                    }
                    Err(wgpu::SurfaceError::Other) => {
                        warn!("wgpu reported transient SurfaceError::Other; reconfiguring");
                        session.renderer.reconfigure();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutting_down {
            return;
        }

        self.maybe_recover_shell();

        let (paused, target_fps) = match self.state.lock() {
            Ok(guard) => (guard.is_paused(), guard.effective_target_fps()),
            Err(_) => (true, 0),
        };

        if paused || target_fps == 0 {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }

        let Some(session) = self.session.as_mut() else {
            return;
        };

        let now = Instant::now();
        if now >= session.next_frame_at {
            session.window.request_redraw();
            let frame_interval = Duration::from_micros(1_000_000 / u64::from(target_fps.max(1)));
            session.next_frame_at = now + frame_interval;
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(session.next_frame_at));
    }
}

/// Runs the `aerowall-engine` desktop wallpaper event loop until cleanly shut down.
///
/// # Errors
/// Returns an error if event loop creation, window/shell attachment, or GPU initialization fails.
pub fn run_engine(
    config: EngineConfig,
    os_version: WindowsVersion,
    primary_monitor: MonitorInfo,
    state: Arc<Mutex<EngineState>>,
) -> anyhow::Result<()> {
    // Register TaskbarCreated message ID upfront for FR-SHELL-02 observability.
    if let Ok(msg_id) = register_taskbar_created_message() {
        info!(
            taskbar_created_msg_id = format_args!("0x{msg_id:X}"),
            "registered TaskbarCreated"
        );
    }

    let event_loop = EventLoop::<EngineUserEvent>::with_user_event()
        .build()
        .context("failed to build winit EventLoop")?;
    let proxy = event_loop.create_proxy();

    // Register Ctrl+C handler for clean console termination.
    let ctrlc_proxy = proxy.clone();
    let _ = ctrlc::set_handler(move || {
        let _ = ctrlc_proxy.send_event(EngineUserEvent::Shutdown);
    });

    let mut app = EngineApp {
        config,
        os_version,
        primary_monitor,
        state,
        proxy,
        start_time: Instant::now(),
        session: None,
        startup_error: None,
        shutting_down: false,
    };

    event_loop
        .run_app(&mut app)
        .context("winit EventLoop::run_app exited with error")?;

    if let Some(err) = app.startup_error.take() {
        return Err(err);
    }

    Ok(())
}

fn extract_win32_hwnd(window: &Window) -> anyhow::Result<isize> {
    let handle = window
        .window_handle()
        .map_err(|e| anyhow::anyhow!("failed to retrieve raw window handle: {e}"))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get()),
        other => anyhow::bail!("expected Win32 RawWindowHandle, got {other:?}"),
    }
}

fn current_memory_mb() -> (f64, f64) {
    query_current_process_memory()
        .map_or((0.0, 0.0), |m| (m.working_set_mb(), m.private_usage_mb()))
}
