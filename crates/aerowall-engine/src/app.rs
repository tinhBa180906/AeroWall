//! Multi-monitor `winit` desktop wallpaper event loop, shared GPU context, shell attachment
//! lifecycle, hot-plug rebuild, and frame pacing (`FR-SHELL-01..04`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aerowall_core::ipc::EngineRuntimeState;
use aerowall_core::layout::MonitorRect;
use aerowall_core::multimonitor::{SurfacePlanEntry, plan_surfaces};
use aerowall_win32::display::{MonitorInfo, PixelRect, enumerate_monitors};
use aerowall_win32::memory::{
    query_current_process_handle_count, query_current_process_memory,
    trim_current_process_working_set,
};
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
    FrameTimeTracker, PARTICLE_COUNT, SLIDER_TRANSITION_DURATION_SECS, SharedGpuContext,
    WEATHER_TRANSITION_DURATION_SECS, WallpaperSurfaceRenderer, WeatherTransition, WeatherUniforms,
    WidgetDataContext, compute_day_progress,
};
use crate::state::EngineState;
use crate::tray::{TrayAction, TrayController, spawn_studio_app};
use crate::watchdog_worker::{WatchdogWorker, monitors_to_descriptors};
use crate::weather::{OpenMeteoClient, WeatherSyncWorker};

const SHELL_HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Owns a single attached wallpaper window and its `wgpu::Surface` renderer.
///
/// Field order is strictly significant: `renderer` (`wgpu::Surface`) MUST be declared
/// before `window` (`Arc<Window>`) so Rust drops the GPU surface before destroying the HWND.
struct MonitorSurface {
    surface_key: String,
    monitor_ids: Vec<String>,
    target_bounds: PixelRect,
    monitor_rect: MonitorRect,
    preset_id: String,
    transition: WeatherTransition,
    last_frame_at: Instant,
    frame_tracker: FrameTimeTracker,
    // CRITICAL DROP ORDER: `renderer` before `window`!
    renderer: WallpaperSurfaceRenderer,
    strategy: Box<dyn WallpaperAttachStrategy>,
    attached: AttachedWallpaperState,
    window: Arc<Window>,
}

impl MonitorSurface {
    fn detach_cleanly(&self) {
        if let Err(err) = self.strategy.detach(&self.attached) {
            warn!(
                surface_key = %self.surface_key,
                "desktop detach reported warning: {err}"
            );
        }
    }
}

struct ActiveDesktopSession {
    // CRITICAL DROP ORDER: `surfaces` dropped before `gpu` device!
    surfaces: Vec<MonitorSurface>,
    gpu: SharedGpuContext,
    ipc_bridge: IpcBridgeHandle,
    weather_worker: Option<WeatherSyncWorker>,
    watchdog_worker: Option<WatchdogWorker>,
    tray: Option<TrayController>,
    last_shell_check: Instant,
    next_frame_at: Instant,
}

struct EngineApp {
    config: EngineConfig,
    os_version: WindowsVersion,
    initial_monitors: Vec<MonitorInfo>,
    state: Arc<Mutex<EngineState>>,
    proxy: EventLoopProxy<EngineUserEvent>,
    start_time: Instant,
    session: Option<ActiveDesktopSession>,
    startup_error: Option<anyhow::Error>,
    shutting_down: bool,
    trimmed_while_paused: bool,
}

impl EngineApp {
    #[allow(clippy::too_many_lines)]
    fn initialize_session(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        if let Ok(mut guard) = self.state.lock() {
            guard.sync_monitors_to_db(&self.initial_monitors);
        }

        let plan = self.build_surface_plan(&self.initial_monitors)?;
        let hierarchy = inspect_desktop_hierarchy()
            .context("failed to inspect Windows desktop shell hierarchy")?;

        let mut gpu_opt: Option<SharedGpuContext> = None;
        let mut surfaces = Vec::with_capacity(plan.len());

        for entry in plan {
            let (maybe_gpu, surface) =
                self.create_monitor_surface(event_loop, &entry, &hierarchy, gpu_opt.as_ref())?;
            if let Some(created_gpu) = maybe_gpu {
                gpu_opt = Some(created_gpu);
            }
            surfaces.push(surface);
        }

        let gpu = gpu_opt.context("failed creating SharedGpuContext for initial monitors")?;

        let adapter = gpu.adapter_info();
        let format = gpu.surface_format();
        let (ws_mb, priv_mb) = current_memory_mb();
        let _ = trim_current_process_working_set();
        let (post_trim_ws_mb, post_trim_priv_mb) = current_memory_mb();
        let handles = query_current_process_handle_count().unwrap_or(0);

        info!(
            os_build = self.os_version.build,
            surface_count = surfaces.len(),
            monitor_count = self.initial_monitors.len(),
            adapter_name = %adapter.name,
            gpu_backend = ?adapter.backend,
            surface_format = ?format,
            particle_capacity = PARTICLE_COUNT,
            handle_count = handles,
            working_set_mb = format_args!("{ws_mb:.2}"),
            private_usage_mb = format_args!("{priv_mb:.2}"),
            post_trim_working_set_mb = format_args!("{post_trim_ws_mb:.2}"),
            post_trim_private_usage_mb = format_args!("{post_trim_priv_mb:.2}"),
            "aerowall-engine attached and shared GPU renderer initialized"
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
                self.initial_monitors.clone(),
                weather_wake.clone(),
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
            let (paused, widgets_visible, presets, active_preset_id, db_auto_start) =
                match self.state.lock() {
                    Ok(guard) => (
                        guard.paused_by_user,
                        guard.any_widget_enabled(),
                        guard.list_preset_summaries(),
                        guard.active_bundle.preset.preset_id.clone(),
                        guard.settings.auto_start,
                    ),
                    Err(_) => (false, true, Vec::new(), String::new(), false),
                };
            let startup_checked = is_startup_enabled().unwrap_or(db_auto_start);
            match TrayController::new(
                self.proxy.clone(),
                paused,
                widgets_visible,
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
            !self.config.no_tray,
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
        self.session = Some(ActiveDesktopSession {
            surfaces,
            gpu,
            ipc_bridge,
            weather_worker,
            watchdog_worker,
            tray,
            last_shell_check: now,
            next_frame_at: now,
        });

        Ok(())
    }

    fn build_surface_plan(
        &self,
        monitors: &[MonitorInfo],
    ) -> anyhow::Result<Vec<SurfacePlanEntry>> {
        let descriptors = monitors_to_descriptors(monitors);
        let (mode, profiles, global_preset_id) = match self.state.lock() {
            Ok(guard) => (
                guard.settings.multi_monitor_mode,
                guard.monitor_profiles.clone(),
                guard.active_bundle.preset.preset_id.clone(),
            ),
            Err(_) => anyhow::bail!("engine state lock poisoned"),
        };
        let plan = plan_surfaces(mode, &descriptors, &profiles, &global_preset_id);
        if plan.is_empty() {
            anyhow::bail!("surface planner produced zero targets for active displays");
        }
        Ok(plan)
    }

    fn create_monitor_surface(
        &self,
        event_loop: &ActiveEventLoop,
        entry: &SurfacePlanEntry,
        hierarchy: &aerowall_win32::shell::DesktopHierarchy,
        existing_gpu: Option<&SharedGpuContext>,
    ) -> anyhow::Result<(Option<SharedGpuContext>, MonitorSurface)> {
        let width = entry.target_width.max(1);
        let height = entry.target_height.max(1);
        let target_bounds = PixelRect::new(
            entry.target_left,
            entry.target_top,
            entry
                .target_left
                .saturating_add(i32::try_from(width).unwrap_or(i32::MAX)),
            entry
                .target_top
                .saturating_add(i32::try_from(height).unwrap_or(i32::MAX)),
        );

        let attrs = WindowAttributes::default()
            .with_title(format!("AeroWall Surface [{}]", entry.surface_key))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(width, height))
            .with_position(PhysicalPosition::new(entry.target_left, entry.target_top));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .context("winit failed to create wallpaper window")?,
        );

        let raw_hwnd = extract_win32_hwnd(&window)?;
        let strategy = select_strategy(&self.os_version, hierarchy);
        let attached = strategy
            .attach(raw_hwnd, target_bounds, hierarchy)
            .with_context(|| {
                format!(
                    "failed to attach surface '{}' to desktop shell",
                    entry.surface_key
                )
            })?;

        // NOTE: Do NOT call `window.set_visible(true)` after `strategy.attach()`:
        // `SetWindowPos(..., SWP_SHOWWINDOW)` already displays the child window, while
        // `winit::Window::set_visible(true)` would clobber `WS_CHILD` and `WS_EX_TOOLWINDOW`.

        let (created_gpu, mut renderer) = if let Some(gpu) = existing_gpu {
            (None, gpu.create_surface_renderer(&window)?)
        } else {
            let (gpu, first_renderer) =
                SharedGpuContext::new_with_first_surface(&window, self.config.graphics_backend)?;
            (Some(gpu), first_renderer)
        };

        let gpu_ref = existing_gpu.or(created_gpu.as_ref());
        let initial_weather = match self.state.lock() {
            Ok(guard) => {
                let bundle = guard.bundle_for_preset(&entry.preset_id);
                if let Some(gpu) = gpu_ref {
                    renderer.sync_custom_background(
                        gpu,
                        bundle.preset.art_style,
                        bundle.preset.bg_image_path.as_deref(),
                    );
                }
                guard.effective_weather_params_for_preset(&entry.preset_id)
            }
            Err(_) => aerowall_core::weather::ResolvedWeatherParams::default(),
        };

        info!(
            surface_key = %entry.surface_key,
            backend = ?attached.backend,
            bounds = format_args!("{}x{} @ ({},{})", width, height, entry.target_left, entry.target_top),
            dpi_scale = entry.monitor_rect.dpi_scale,
            preset_id = %entry.preset_id,
            "attached wallpaper monitor surface"
        );

        let surface = MonitorSurface {
            surface_key: entry.surface_key.clone(),
            monitor_ids: entry.monitor_ids.clone(),
            target_bounds,
            monitor_rect: entry.monitor_rect,
            preset_id: entry.preset_id.clone(),
            transition: WeatherTransition::new(&initial_weather),
            last_frame_at: Instant::now(),
            frame_tracker: FrameTimeTracker::new(),
            renderer,
            strategy,
            attached,
            window,
        };

        Ok((created_gpu, surface))
    }

    fn rebuild_surfaces_if_requested(&mut self, event_loop: &ActiveEventLoop) {
        let requested = match self.state.lock() {
            Ok(mut guard) => {
                let flag = guard.topology_rebuild_requested;
                guard.topology_rebuild_requested = false;
                flag
            }
            Err(_) => false,
        };
        if !requested {
            return;
        }

        let monitors = match enumerate_monitors() {
            Ok(list) if !list.is_empty() => list,
            _ => return,
        };
        if let Ok(mut guard) = self.state.lock() {
            guard.sync_monitors_to_db(&monitors);
        }

        let Ok(plan) = self.build_surface_plan(&monitors) else {
            return;
        };
        let Ok(hierarchy) = inspect_desktop_hierarchy() else {
            return;
        };

        // Detach and drop old surfaces cleanly before attaching new topology.
        if let Some(session) = self.session.as_mut() {
            for old in session.surfaces.drain(..) {
                old.detach_cleanly();
                drop(old);
            }
        }

        let mut rebuilt = Vec::with_capacity(plan.len());
        let gpu_ref = self.session.as_ref().map(|s| &s.gpu);
        for entry in plan {
            match self.create_monitor_surface(event_loop, &entry, &hierarchy, gpu_ref) {
                Ok((_, surface)) => rebuilt.push(surface),
                Err(err) => {
                    error!(
                        surface_key = %entry.surface_key,
                        "failed rebuilding monitor surface after topology/mode change: {err}"
                    );
                }
            }
        }

        if let Some(session) = self.session.as_mut() {
            session.surfaces = rebuilt;
            session.next_frame_at = Instant::now();
            info!(
                surface_count = session.surfaces.len(),
                "rebuilt multi-monitor surfaces cleanly"
            );
        }
    }

    fn initiate_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;

        let (ws_mb, priv_mb) = current_memory_mb();
        let handles = query_current_process_handle_count().unwrap_or(0);
        if let Some(session) = self.session.as_ref() {
            for surface in &session.surfaces {
                if let Some(stats) = surface.frame_tracker.summary() {
                    info!(
                        surface_key = %surface.surface_key,
                        samples = stats.sample_count,
                        delivered_fps = format_args!("{:.2}", stats.delivered_fps),
                        frame_ms_avg = format_args!("{:.2}", stats.frame_ms_avg),
                        frame_ms_p95 = format_args!("{:.2}", stats.frame_ms_p95),
                        frame_ms_p99 = format_args!("{:.2}", stats.frame_ms_p99),
                        "frame pacing summary"
                    );
                }
            }
        }
        info!(
            handle_count = handles,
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
            for surface in session.surfaces.drain(..) {
                surface.detach_cleanly();
                drop(surface);
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn handle_tray_action(&mut self, event_loop: &ActiveEventLoop, action: TrayAction) {
        match action {
            TrayAction::OpenStudio => spawn_studio_app(false),
            TrayAction::EditLayout => spawn_studio_app(true),
            TrayAction::ToggleWidgetsVisibility => {
                let new_visible = match self.state.lock() {
                    Ok(mut guard) => match guard.toggle_all_widgets_visibility() {
                        Ok(visible) => Some(visible),
                        Err(err) => {
                            warn!("failed toggling desktop clock & widgets visibility: {err}");
                            None
                        }
                    },
                    Err(_) => None,
                };
                if let Some(visible) = new_visible
                    && let Some(session) = self.session.as_mut()
                {
                    if let Some(ref tray) = session.tray {
                        tray.sync_widgets_checked(visible);
                    }
                    session.next_frame_at = Instant::now();
                    for s in &session.surfaces {
                        s.window.request_redraw();
                    }
                    info!(visible, "toggled desktop clock & widgets via tray");
                }
            }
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
                    for s in &session.surfaces {
                        s.window.request_redraw();
                    }
                }
                info!(paused = new_paused, "toggled wallpaper pause via tray");
            }
            TrayAction::SwitchPreset(preset_id) => {
                let updated = match self.state.lock() {
                    Ok(mut guard) => match guard.switch_preset(&preset_id) {
                        Ok(()) => {
                            guard.topology_rebuild_requested = true;
                            Some((
                                guard.list_preset_summaries(),
                                guard.active_bundle.preset.preset_id.clone(),
                            ))
                        }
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

        let needs_recovery = session
            .surfaces
            .iter()
            .any(|s| !is_window_valid(s.attached.host_parent_hwnd));
        if !needs_recovery {
            return;
        }

        warn!("desktop shell host parent became invalid (explorer.exe restart); reattaching");
        if let Ok(mut guard) = self.state.lock() {
            guard.runtime_state = EngineRuntimeState::Recovery;
        }

        match inspect_desktop_hierarchy() {
            Ok(hierarchy) => {
                for surface in &mut session.surfaces {
                    let strategy = select_strategy(&self.os_version, &hierarchy);
                    match strategy.attach(
                        surface.attached.wallpaper_hwnd,
                        surface.target_bounds,
                        &hierarchy,
                    ) {
                        Ok(new_attached) => {
                            surface.strategy = strategy;
                            surface.attached = new_attached;
                            surface.renderer.reconfigure(&session.gpu);
                        }
                        Err(err) => {
                            error!(
                                surface_key = %surface.surface_key,
                                "failed to reattach wallpaper after shell restart: {err}"
                            );
                        }
                    }
                }
                if let Ok(mut guard) = self.state.lock() {
                    guard.recompute_runtime_state();
                }
                info!("reattached all monitor surfaces to Windows desktop shell");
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
                self.rebuild_surfaces_if_requested(event_loop);
                if let Some(session) = self.session.as_mut() {
                    if let Ok(guard) = self.state.lock()
                        && let Some(ref tray) = session.tray
                    {
                        tray.sync_pause_label(guard.paused_by_user);
                        tray.sync_widgets_checked(guard.any_widget_enabled());
                    }
                    session.next_frame_at = Instant::now();
                    for s in &session.surfaces {
                        s.window.request_redraw();
                    }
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
        window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.initiate_shutdown(event_loop);
            }
            WindowEvent::Resized(new_size) => {
                if let Some(session) = self.session.as_mut()
                    && let Some(surface) = session
                        .surfaces
                        .iter_mut()
                        .find(|s| s.window.id() == window_id)
                {
                    surface
                        .renderer
                        .resize(&session.gpu, new_size.width, new_size.height);
                    #[allow(clippy::cast_precision_loss)]
                    if new_size.width > 0 && new_size.height > 0 {
                        surface.monitor_rect.width_px = new_size.width as f32;
                        surface.monitor_rect.height_px = new_size.height as f32;
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(session) = self.session.as_mut()
                    && let Some(surface) = session
                        .surfaces
                        .iter_mut()
                        .find(|s| s.window.id() == window_id)
                {
                    #[allow(clippy::cast_possible_truncation)]
                    let scale = scale_factor as f32;
                    if scale.is_finite() && scale > 0.0 {
                        surface.monitor_rect.dpi_scale = scale;
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                let Some(surface_idx) = session
                    .surfaces
                    .iter()
                    .position(|s| s.window.id() == window_id)
                else {
                    return;
                };

                let (preset_id, monitor_ids, primary_mid) = {
                    let s = &session.surfaces[surface_idx];
                    (
                        s.preset_id.clone(),
                        s.monitor_ids.clone(),
                        s.monitor_ids.first().cloned(),
                    )
                };

                let (
                    surface_paused,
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
                        let bundle = guard.bundle_for_preset(&preset_id);
                        (
                            guard.is_surface_paused(&monitor_ids),
                            guard.particle_density_scale(),
                            guard.effective_weather_params_for_preset(&preset_id),
                            guard.last_update_was_slider,
                            guard.time_override_hours,
                            sr,
                            ss,
                            bundle.preset.art_style,
                            bundle.preset.bg_fit_mode,
                            bundle.preset.bg_image_path.clone(),
                            guard.widgets_for_surface(&preset_id, primary_mid.as_deref()),
                            temp,
                            city,
                        )
                    }
                    Err(_) => return,
                };

                if surface_paused {
                    return;
                }

                let surface = &mut session.surfaces[surface_idx];
                surface.renderer.sync_custom_background(
                    &session.gpu,
                    art_style,
                    bg_image_path.as_deref(),
                );

                let now = Instant::now();
                let dt_secs = surface.frame_tracker.record_frame(now);
                surface.last_frame_at = now;

                let duration = if is_slider {
                    SLIDER_TRANSITION_DURATION_SECS
                } else {
                    WEATHER_TRANSITION_DURATION_SECS
                };
                surface.transition.set_target(&weather, duration);
                let _ = surface.transition.advance(dt_secs);

                let (w, h) = surface.renderer.size();
                let (bg_size, has_custom_bg) = surface.renderer.background_state();
                let uniforms = WeatherUniforms::build(
                    self.start_time.elapsed().as_secs_f32(),
                    compute_day_progress(override_hours, sunrise_min, sunset_min),
                    surface.transition.current(),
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

                match surface.renderer.render(
                    &mut session.gpu,
                    &uniforms,
                    particle_density_scale,
                    &widgets,
                    &widget_ctx,
                    &surface.monitor_rect,
                ) {
                    Ok(()) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        surface.renderer.reconfigure(&session.gpu);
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
                        surface.renderer.reconfigure(&session.gpu);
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

        self.rebuild_surfaces_if_requested(event_loop);
        self.maybe_recover_shell();

        let (all_paused, target_fps, active_surface_indices) = {
            let Some(session) = self.session.as_ref() else {
                return;
            };
            match self.state.lock() {
                Ok(guard) => {
                    let indices: Vec<usize> = session
                        .surfaces
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| !guard.is_surface_paused(&s.monitor_ids))
                        .map(|(i, _)| i)
                        .collect();
                    let fps = if indices.is_empty() {
                        0
                    } else {
                        guard.effective_target_fps()
                    };
                    (indices.is_empty() || fps == 0, fps, indices)
                }
                Err(_) => (true, 0, Vec::new()),
            }
        };

        if all_paused || target_fps == 0 {
            if let Some(session) = self.session.as_mut() {
                for surface in &mut session.surfaces {
                    surface.frame_tracker.reset_gap();
                }
            }
            if !self.trimmed_while_paused {
                self.trimmed_while_paused = true;
                let _ = trim_current_process_working_set();
                let (ws_mb, priv_mb) = current_memory_mb();
                let handles = query_current_process_handle_count().unwrap_or(0);
                info!(
                    handle_count = handles,
                    paused_trim_working_set_mb = format_args!("{ws_mb:.2}"),
                    paused_trim_private_usage_mb = format_args!("{priv_mb:.2}"),
                    "trimmed working set while engine is Paused"
                );
            }
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        self.trimmed_while_paused = false;

        let Some(session) = self.session.as_mut() else {
            return;
        };

        // Silky VSync frame pacing (ADR-018):
        // - For standard >= 60 FPS desktop smoothness, let DXGI `PresentMode::Fifo` +
        //   `desired_maximum_frame_latency = 2` pace strictly to DWM VSync via `request_redraw()`
        //   and `ControlFlow::Wait` (avoiding Windows' 15.625ms `WaitUntil` timer quantization!).
        // - For EcoMode (<= 30 FPS) or custom lower limits, use drift-free `WaitUntil` scheduling.
        if target_fps >= 60 {
            for idx in active_surface_indices {
                if let Some(surface) = session.surfaces.get(idx) {
                    surface.window.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }

        let now = Instant::now();
        if now >= session.next_frame_at {
            for idx in active_surface_indices {
                if let Some(surface) = session.surfaces.get(idx) {
                    surface.window.request_redraw();
                }
            }
            let frame_interval = Duration::from_micros(1_000_000 / u64::from(target_fps.max(1)));
            session.next_frame_at =
                (session.next_frame_at + frame_interval).max(now + Duration::from_millis(1));
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(session.next_frame_at));
    }
}

/// Runs the `aerowall-engine` multi-monitor desktop wallpaper event loop until cleanly shut down.
///
/// # Errors
/// Returns an error if event loop creation, window/shell attachment, or GPU initialization fails.
pub fn run_engine(
    config: EngineConfig,
    os_version: WindowsVersion,
    initial_monitors: Vec<MonitorInfo>,
    state: Arc<Mutex<EngineState>>,
) -> anyhow::Result<()> {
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

    let ctrlc_proxy = proxy.clone();
    let _ = ctrlc::set_handler(move || {
        let _ = ctrlc_proxy.send_event(EngineUserEvent::Shutdown);
    });

    let mut app = EngineApp {
        config,
        os_version,
        initial_monitors,
        state,
        proxy,
        start_time: Instant::now(),
        session: None,
        startup_error: None,
        shutting_down: false,
        trimmed_while_paused: false,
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
