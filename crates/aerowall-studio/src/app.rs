//! `eframe::App` shell for `aerowall-studio` (Process 2 on-demand UI).
//!
//! Enforces `GAP-01`: closing the window flushes pending SQLite writes, stops all
//! background worker threads cleanly, and exits Process 2 completely.

use std::time::{Duration, Instant};

use aerowall_core::ipc::{EngineRuntimeState, IpcRequest};
use eframe::egui::{self, RichText};
use tracing::{info, warn};

use crate::config::StudioConfig;
use crate::controller::StudioController;
use crate::geocoding::{GeocodingClient, GeocodingDebouncer, GeocodingWorker};
use crate::ipc_client::StudioIpcClient;
use crate::ui::theme::{
    ACCENT, PANEL_BG, STATUS_ERR, STATUS_OK, STATUS_WARN, configure_studio_theme_and_fonts,
};
use crate::ui::{StudioTab, StudioUiState, presets_tab, system_tab, weather_tab, widgets_tab};

/// Top-level `eframe` application owning the controller, IPC worker, and Geocoding worker.
#[derive(Debug)]
pub struct AeroWallStudioApp {
    config: StudioConfig,
    controller: StudioController,
    ipc: StudioIpcClient,
    debouncer: GeocodingDebouncer,
    geocoding: Option<GeocodingWorker>,
    ui_state: StudioUiState,
    was_focused: bool,
    started_at: Instant,
    smoke_exit_after: Option<Duration>,
    smoke_close_sent: bool,
}

impl AeroWallStudioApp {
    /// Initializes Studio state, SQLite WAL controller, non-blocking IPC client,
    /// and Open-Meteo Geocoding worker.
    ///
    /// # Errors
    /// Returns an error if SQLite storage or the IPC worker cannot be initialized.
    pub fn new(cc: &eframe::CreationContext<'_>, config: StudioConfig) -> anyhow::Result<Self> {
        configure_studio_theme_and_fonts(&cc.egui_ctx);

        let mut controller = StudioController::open(&config.db_path)?;
        // Synchronize startup checkbox with actual HKCU Registry state on launch.
        if let Ok(hkcu_enabled) = aerowall_win32::startup::is_startup_enabled() {
            controller.settings.auto_start = hkcu_enabled;
        }

        let ipc = StudioIpcClient::start(&config.pipe_name)?;
        let geocoding = match GeocodingClient::new().and_then(GeocodingWorker::start) {
            Ok(worker) => Some(worker),
            Err(err) => {
                warn!("failed starting Open-Meteo Geocoding worker: {err}");
                None
            }
        };

        let initial_preset_name = controller.active_bundle.preset.name.clone();
        let ui_state = StudioUiState::new(config.edit_layout, &initial_preset_name);
        let smoke_exit_after = config.smoke_exit_after_ms.map(Duration::from_millis);

        Ok(Self {
            config,
            controller,
            ipc,
            debouncer: GeocodingDebouncer::new(),
            geocoding,
            ui_state,
            was_focused: true,
            started_at: Instant::now(),
            smoke_exit_after,
            smoke_close_sent: false,
        })
    }
}

impl eframe::App for AeroWallStudioApp {
    #[allow(clippy::too_many_lines)]
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();

        // 1. Automated UI smoke test timer (--smoke-exit-after-ms)
        if let Some(limit) = self.smoke_exit_after {
            if !self.smoke_close_sent && self.started_at.elapsed() >= limit {
                self.smoke_close_sent = true;
                info!("Studio smoke timer elapsed; requesting clean viewport close");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        // 2. Poll 400ms Geocoding debouncer (GAP-07)
        if let Some(query) = self.debouncer.poll_ready(now)
            && let Some(ref worker) = self.geocoding
        {
            worker.submit_query(query);
        }

        // 3. Flush debounced SQLite slider saves (300ms after last drag)
        if let Err(err) = self.controller.flush_due_saves(now) {
            self.ui_state
                .set_error(format!("Auto-save to SQLite failed: {err}"));
        }

        // 3b. Refresh from SQLite when regaining window focus (e.g. after Edit Overlay Save)
        let is_focused = ctx.input(|i| i.focused);
        if is_focused && !self.was_focused {
            let _ = self.controller.flush_all_pending_saves();
            if self.controller.reload_all().is_ok() {
                self.ui_state
                    .rename_preset_buf
                    .clone_from(&self.controller.active_bundle.preset.name);
            }
        }
        self.was_focused = is_focused;

        // Keep UI responsive for periodic status updates / debouncers without spinning CPU.
        ctx.request_repaint_after(Duration::from_millis(250));

        let engine_status = self.ipc.status();

        // 4. Header bar with live Engine Status pill, active preset, and Pause/Resume
        egui::TopBottomPanel::top("studio_header")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(12, 17, 29))
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("AeroWall Studio")
                            .strong()
                            .size(19.0)
                            .color(ACCENT),
                    );
                    ui.label(
                        RichText::new(format!("v{}", aerowall_core::version()))
                            .weak()
                            .size(12.0),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(&self.controller.active_bundle.preset.name)
                            .strong()
                            .size(13.0),
                    );
                    if let Some(ref loc) = self.controller.active_location {
                        ui.label(RichText::new(format!("· {}", loc.city_name)).weak());
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_paused = engine_status
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.paused_by_user);
                        if ui
                            .button(if is_paused { "▶ Resume" } else { "⏸ Pause" })
                            .clicked()
                        {
                            self.ipc.send_command(IpcRequest::SetPaused(!is_paused));
                        }

                        let (pill_text, pill_color) = match engine_status.snapshot.as_ref() {
                            Some(snap) if engine_status.connected => match snap.state {
                                EngineRuntimeState::ActiveRender => ("● Active", STATUS_OK),
                                EngineRuntimeState::EcoMode => ("● Eco", STATUS_WARN),
                                EngineRuntimeState::Paused => ("● Paused", STATUS_WARN),
                                EngineRuntimeState::EditPreview => ("● Edit", ACCENT),
                                EngineRuntimeState::Initializing => ("● Init", ACCENT),
                                EngineRuntimeState::Recovery => ("● Recovery", STATUS_WARN),
                            },
                            _ => ("● Offline", STATUS_ERR),
                        };
                        ui.label(RichText::new(pill_text).color(pill_color).strong());
                    });
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.ui_state.active_tab,
                        StudioTab::Weather,
                        "🌤 Weather & Scene",
                    );
                    ui.selectable_value(
                        &mut self.ui_state.active_tab,
                        StudioTab::Widgets,
                        "🕒 Widgets",
                    );
                    ui.selectable_value(
                        &mut self.ui_state.active_tab,
                        StudioTab::Presets,
                        "🎨 Presets",
                    );
                    ui.selectable_value(
                        &mut self.ui_state.active_tab,
                        StudioTab::System,
                        "⚙ System & Power",
                    );
                });
            });

        // 5. Optional feedback toast banner
        if let Some((msg, is_err)) = self.ui_state.banner.clone() {
            egui::TopBottomPanel::bottom("studio_toast")
                .frame(
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(19, 26, 42))
                        .inner_margin(egui::Margin::symmetric(16, 8)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let color = if is_err { STATUS_ERR } else { STATUS_OK };
                        ui.label(RichText::new(msg).color(color));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Dismiss").clicked() {
                                self.ui_state.banner = None;
                            }
                        });
                    });
                });
        }

        // 6. Main scrollable tab body (explicit dark slate PANEL_BG frame)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(PANEL_BG)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(4.0);
                    match self.ui_state.active_tab {
                        StudioTab::Weather => weather_tab::show(
                            ui,
                            &self.config,
                            &mut self.controller,
                            &self.ipc,
                            &mut self.debouncer,
                            self.geocoding.as_ref(),
                            &mut self.ui_state,
                        ),
                        StudioTab::Widgets => {
                            widgets_tab::show(
                                ui,
                                &self.config,
                                &mut self.controller,
                                &self.ipc,
                                &mut self.ui_state,
                            );
                        }
                        StudioTab::Presets => {
                            presets_tab::show(
                                ui,
                                &mut self.controller,
                                &self.ipc,
                                &mut self.ui_state,
                            );
                        }
                        StudioTab::System => system_tab::show(
                            ui,
                            &mut self.controller,
                            &self.ipc,
                            &engine_status,
                            &mut self.ui_state,
                        ),
                    }
                });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Err(err) = self.controller.flush_all_pending_saves() {
            warn!("failed flushing pending SQLite writes on Studio exit: {err}");
        }
        if let Some(mut geo) = self.geocoding.take() {
            geo.stop_and_join();
        }
        self.ipc.stop_and_join();
        if let Ok(mem) = aerowall_win32::memory::query_current_process_memory() {
            info!(
                working_set_mb = format_args!("{:.2}", mem.working_set_mb()),
                private_usage_mb = format_args!("{:.2}", mem.private_usage_mb()),
                "aerowall-studio exiting cleanly (releasing 100% UI RAM)"
            );
        }
    }
}
