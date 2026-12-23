//! Borderless, transparent, always-on-top Desktop Edit Overlay (`aerowall-studio --edit-layout`)
//! implementing `UC-03`, `FR-WIDGET-02`, and `FR-WIDGET-03`.

use std::time::{Duration, Instant};

use aerowall_core::ipc::IpcRequest;
use aerowall_core::layout::{MonitorRect, SafeInsets};
use aerowall_core::models::{TextAlign, WidgetAnchor, WidgetType};
use aerowall_win32::display::{MonitorInfo, PixelRect, enumerate_monitors};
use aerowall_win32::ipc::NamedPipeClient;
use eframe::egui::{self, Color32, CornerRadius, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use tracing::{debug, info};

use crate::config::StudioConfig;
use crate::controller::{
    compute_hex_contrast_ratio, format_rgb_hex, is_low_contrast, parse_hex_rgb,
};
use crate::ipc_client::StudioIpcClient;
use crate::overlay_state::OverlayState;
use crate::ui::theme::{
    ACCENT, STATUS_ERR, STATUS_OK, STATUS_WARN, configure_studio_theme_and_fonts,
};

const SYNC_IPC_TIMEOUT: Duration = Duration::from_millis(300);

/// Resolves the target Windows monitor for `--monitor-id`, falling back gracefully
/// to the primary monitor (or `1920x1080 @ 1.0x`) if unset or disconnected.
#[must_use]
pub fn resolve_target_monitor(target_monitor_id: Option<&str>) -> MonitorInfo {
    if let Ok(monitors) = enumerate_monitors() {
        if let Some(target_id) = target_monitor_id
            && let Some(found) = monitors.iter().find(|m| m.monitor_id == target_id)
        {
            return found.clone();
        }
        if let Some(primary) = monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first())
        {
            return primary.clone();
        }
    }

    MonitorInfo {
        monitor_id: r"\\.\DISPLAY1".to_owned(),
        device_name: r"\\.\DISPLAY1".to_owned(),
        bounds: PixelRect::new(0, 0, 1920, 1080),
        work_area: PixelRect::new(0, 0, 1920, 1040),
        dpi_x: 96,
        dpi_y: 96,
        dpi_scale: 1.0,
        is_primary: true,
    }
}

/// Resolves the primary Windows monitor for sizing the Transparent Edit Overlay.
#[must_use]
pub fn resolve_primary_monitor() -> MonitorInfo {
    resolve_target_monitor(None)
}

/// Computes `(logical_pos, logical_size)` for the borderless transparent overlay viewport.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn overlay_viewport_logical_bounds(monitor: &MonitorInfo) -> ([f32; 2], [f32; 2]) {
    let scale = monitor.dpi_scale.max(f32::EPSILON);
    let x = monitor.bounds.left as f32 / scale;
    let y = monitor.bounds.top as f32 / scale;
    let w = (monitor.bounds.width().max(1) as f32) / scale;
    let h = (monitor.bounds.height().max(1) as f32) / scale;
    ([x, y], [w, h])
}

/// Transparent Desktop Edit Overlay `eframe::App`.
#[derive(Debug)]
pub struct OverlayApp {
    state: OverlayState,
    ipc: StudioIpcClient,
    pipe_name: String,
    error_banner: Option<String>,
    started_at: Instant,
    smoke_exit_after: Option<Duration>,
    smoke_close_sent: bool,
    exit_edit_sent: bool,
}

impl OverlayApp {
    /// Initializes the Transparent Edit Overlay, loads active preset widgets, and enters
    /// `EditPreview` mode on `aerowall-engine`.
    ///
    /// # Errors
    /// Returns an error if SQLite storage or the IPC worker cannot be initialized.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: &StudioConfig,
        monitor: &MonitorInfo,
    ) -> anyhow::Result<Self> {
        configure_studio_theme_and_fonts(&cc.egui_ctx);

        let monitor_rect = monitor.to_monitor_rect();
        let state = OverlayState::open(&config.db_path, monitor.monitor_id.clone(), monitor_rect)?;
        let ipc = StudioIpcClient::start(&config.pipe_name)?;

        // Enter EditPreview immediately so aerowall-engine stays live underneath the overlay.
        match NamedPipeClient::send(
            &config.pipe_name,
            IpcRequest::EnterEditMode {
                monitor_id: Some(monitor.monitor_id.clone()),
            },
            SYNC_IPC_TIMEOUT,
        ) {
            Ok(_) => info!(
                monitor_id = %monitor.monitor_id,
                "entered Engine EditPreview mode for Transparent Edit Overlay"
            ),
            Err(err) => debug!("EnterEditMode IPC skipped (engine offline): {err}"),
        }

        let (logical_pos, logical_size) = overlay_viewport_logical_bounds(monitor);
        info!(
            monitor_id = %monitor.monitor_id,
            physical_res = format_args!("{}x{}", monitor.bounds.width(), monitor.bounds.height()),
            dpi_scale = monitor.dpi_scale,
            logical_viewport = format_args!("{:.0}x{:.0} @ ({:.0},{:.0})", logical_size[0], logical_size[1], logical_pos[0], logical_pos[1]),
            "Transparent Edit Overlay initialized"
        );

        Ok(Self {
            state,
            ipc,
            pipe_name: config.pipe_name.clone(),
            error_banner: None,
            started_at: Instant::now(),
            smoke_exit_after: config.smoke_exit_after_ms.map(Duration::from_millis),
            smoke_close_sent: false,
            exit_edit_sent: false,
        })
    }

    fn send_exit_edit_mode_once(&mut self) {
        if self.exit_edit_sent {
            return;
        }
        self.exit_edit_sent = true;
        self.ipc.stop_and_join();

        match NamedPipeClient::send(
            &self.pipe_name,
            IpcRequest::ExitEditMode {
                commit_reload: true,
            },
            SYNC_IPC_TIMEOUT,
        ) {
            Ok(_) => info!(
                saved = self.state.saved_committed,
                "sent ExitEditMode(commit_reload=true) to aerowall-engine"
            ),
            Err(err) => debug!("ExitEditMode IPC skipped (engine offline): {err}"),
        }
    }

    fn save_and_close(&mut self, ctx: &egui::Context) {
        match self.state.commit_save() {
            Ok(()) => {
                info!("saved edited widget layouts to SQLite");
                self.send_exit_edit_mode_once();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(err) => {
                self.error_banner = Some(format!("Save failed: {err}"));
            }
        }
    }

    fn cancel_and_close(&mut self, ctx: &egui::Context) {
        info!("cancelled Edit Overlay session without writing to SQLite");
        self.send_exit_edit_mode_once();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        let (enter, escape, shift, up, down, left, right) = ctx.input(|i| {
            (
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.modifiers.shift,
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
            )
        });

        if escape {
            self.cancel_and_close(ctx);
            return;
        }
        if enter {
            self.save_and_close(ctx);
            return;
        }

        let step = if shift { 10.0 } else { 1.0 };
        let dx = if right {
            step
        } else if left {
            -step
        } else {
            0.0
        };
        let dy = if down {
            step
        } else if up {
            -step
        } else {
            0.0
        };

        if (dx != 0.0 || dy != 0.0) && !self.state.widgets.is_empty() {
            let idx = self.state.selected_index.min(self.state.widgets.len() - 1);
            // Precision nudging disables magnetic snap temporarily so 1px moves never fight grid.
            let prev_snap = self.state.snap_to_grid;
            self.state.snap_to_grid = false;
            if let Some(updated) = self.state.apply_drag_delta_logical(idx, [dx, dy], false) {
                self.ipc.send_live_widget(updated);
            }
            self.state.snap_to_grid = prev_snap;
        }
    }

    #[allow(clippy::too_many_lines)]
    fn draw_overlay_canvas(&mut self, ctx: &egui::Context) {
        let shift_held = ctx.input(|i| i.modifiers.shift);

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let screen_rect = ui.max_rect();
                let painter = ui.painter();

                // 1. Subtle translucent dark veil so live wallpaper remains clearly visible.
                painter.rect_filled(
                    screen_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(10, 14, 24, 52),
                );

                // 2. Optional Snap-to-Grid lines
                if self.state.show_grid && self.state.grid_step_pct > 0.0 {
                    let grid_color = Color32::from_rgba_unmultiplied(255, 255, 255, 26);
                    let grid_stroke = Stroke::new(1.0_f32, grid_color);
                    let mut pct = self.state.grid_step_pct;
                    while pct < 0.999 {
                        let x = screen_rect.left() + pct * screen_rect.width();
                        let y = screen_rect.top() + pct * screen_rect.height();
                        painter.line_segment(
                            [
                                Pos2::new(x, screen_rect.top()),
                                Pos2::new(x, screen_rect.bottom()),
                            ],
                            grid_stroke,
                        );
                        painter.line_segment(
                            [
                                Pos2::new(screen_rect.left(), y),
                                Pos2::new(screen_rect.right(), y),
                            ],
                            grid_stroke,
                        );
                        pct += self.state.grid_step_pct;
                    }
                }

                // 3. Safe-Area boundary frame (excluding Windows Taskbar SafeInsets)
                let safe_rect = safe_area_logical_rect(screen_rect, &self.state.monitor_rect);
                painter.rect_stroke(
                    safe_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(56, 189, 248, 95)),
                    egui::StrokeKind::Inside,
                );

                // 4. Active Center Alignment Guides (X = 0.5 / Y = 0.5)
                if self.state.active_center_x_guide {
                    let cx = screen_rect.center().x;
                    painter.line_segment(
                        [
                            Pos2::new(cx, screen_rect.top()),
                            Pos2::new(cx, screen_rect.bottom()),
                        ],
                        Stroke::new(1.5_f32, ACCENT),
                    );
                }
                if self.state.active_center_y_guide {
                    let cy = screen_rect.center().y;
                    painter.line_segment(
                        [
                            Pos2::new(screen_rect.left(), cy),
                            Pos2::new(screen_rect.right(), cy),
                        ],
                        Stroke::new(1.5_f32, STATUS_WARN),
                    );
                }

                // 5. Interactive Widget Drag Bounding Boxes
                let count = self.state.widgets.len();
                for idx in 0..count {
                    let widget = self.state.widgets[idx].clone();
                    if !widget.enabled {
                        continue;
                    }

                    let ([lx, ly], [lw, lh]) = self.state.widget_logical_rect(&widget);
                    let box_rect = Rect::from_min_size(
                        Pos2::new(screen_rect.left() + lx, screen_rect.top() + ly),
                        Vec2::new(lw, lh),
                    );
                    let is_selected = idx == self.state.selected_index;

                    let id = ui.make_persistent_id(("overlay_widget_box", &widget.widget_id));
                    let resp = ui.interact(box_rect, id, Sense::click_and_drag());

                    if resp.clicked() || resp.drag_started() {
                        self.state.selected_index = idx;
                    }
                    if resp.dragged() {
                        let delta = resp.drag_delta();
                        if delta.x != 0.0 || delta.y != 0.0 {
                            if let Some(updated) = self.state.apply_drag_delta_logical(
                                idx,
                                [delta.x, delta.y],
                                shift_held,
                            ) {
                                self.ipc.send_live_widget(updated);
                            }
                        }
                    }
                    if resp.drag_stopped() {
                        self.state.clear_active_guides();
                    }

                    let fill = if is_selected {
                        Color32::from_rgba_unmultiplied(56, 189, 248, 34)
                    } else if resp.hovered() {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 24)
                    } else {
                        Color32::from_rgba_unmultiplied(15, 23, 42, 22)
                    };
                    let stroke = if is_selected {
                        Stroke::new(2.0_f32, ACCENT)
                    } else {
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(226, 232, 240, 150))
                    };

                    painter.rect(
                        box_rect,
                        CornerRadius::same(6),
                        fill,
                        stroke,
                        egui::StrokeKind::Outside,
                    );

                    // Corner handle dots for selected widget
                    if is_selected {
                        for corner in [
                            box_rect.left_top(),
                            box_rect.right_top(),
                            box_rect.left_bottom(),
                            box_rect.right_bottom(),
                        ] {
                            painter.circle_filled(corner, 4.0, ACCENT);
                        }
                    }

                    // Label pill above bounding box
                    let label = format!(
                        "{} · {:.0}% × {:.0}%",
                        widget.widget_type.as_str(),
                        widget.pos_x_pct * 100.0,
                        widget.pos_y_pct * 100.0
                    );
                    let pill_pos = Pos2::new(
                        box_rect.left(),
                        (box_rect.top() - 22.0).max(screen_rect.top() + 4.0),
                    );
                    painter.text(
                        pill_pos,
                        egui::Align2::LEFT_TOP,
                        label,
                        egui::FontId::proportional(12.0),
                        if is_selected { ACCENT } else { Color32::WHITE },
                    );

                    if resp.hovered() || resp.dragged() {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }
                }
            });
    }

    #[allow(clippy::too_many_lines)]
    fn draw_floating_toolbar(&mut self, ctx: &egui::Context) {
        let mut save_clicked = false;
        let mut cancel_clicked = false;

        egui::Window::new("AeroWall Layout Overlay")
            .default_pos(Pos2::new(28.0, 28.0))
            .default_width(340.0)
            .movable(true)
            .collapsible(true)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Drag any widget box to move · Shift = Snap · Enter = Save · Esc = Cancel",
                    )
                    .weak()
                    .size(11.5),
                );
                ui.separator();

                // Widget selector tabs
                ui.horizontal(|ui| {
                    for (idx, w) in self.state.widgets.iter().enumerate() {
                        let name = match w.widget_type {
                            WidgetType::Clock => "Clock",
                            WidgetType::Date => "Date",
                            WidgetType::WeatherBadge => "Weather",
                        };
                        ui.selectable_value(&mut self.state.selected_index, idx, name);
                    }
                });

                let sky_tint = self.state.sky_tint_hex.clone();
                let mut edited_widget = None;
                if let Some(widget) = self.state.widgets.get_mut(self.state.selected_index) {
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut widget.enabled, "Show Widget on Desktop")
                        .changed();

                    ui.horizontal(|ui| {
                        ui.label("Font:");
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut widget.font_family)
                                    .desired_width(140.0),
                            )
                            .changed();
                    });

                    changed |= ui
                        .add(egui::Slider::new(&mut widget.font_size, 16..=240).text("Size"))
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut widget.font_weight, 100..=900)
                                .step_by(100.0)
                                .text("Weight"),
                        )
                        .changed();

                    ui.horizontal(|ui| {
                        ui.label("Align:");
                        changed |= ui
                            .selectable_value(&mut widget.text_align, TextAlign::Left, "L")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut widget.text_align, TextAlign::Center, "C")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut widget.text_align, TextAlign::Right, "R")
                            .changed();
                    });

                    egui::ComboBox::from_label("Anchor")
                        .selected_text(widget.anchor.as_str())
                        .show_ui(ui, |ui| {
                            for anchor in [
                                WidgetAnchor::TopLeft,
                                WidgetAnchor::TopCenter,
                                WidgetAnchor::TopRight,
                                WidgetAnchor::CenterLeft,
                                WidgetAnchor::Center,
                                WidgetAnchor::CenterRight,
                                WidgetAnchor::BottomLeft,
                                WidgetAnchor::BottomCenter,
                                WidgetAnchor::BottomRight,
                            ] {
                                changed |= ui
                                    .selectable_value(&mut widget.anchor, anchor, anchor.as_str())
                                    .changed();
                            }
                        });

                    ui.horizontal(|ui| {
                        ui.label("Color:");
                        let mut rgb = parse_hex_rgb(&widget.color_hex).unwrap_or([255, 255, 255]);
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            widget.color_hex = format_rgb_hex(rgb);
                            changed = true;
                        }
                        changed |= ui
                            .add(egui::Slider::new(&mut widget.opacity, 0.1..=1.0).text("Alpha"))
                            .changed();
                    });

                    if is_low_contrast(&widget.color_hex, &sky_tint) {
                        let ratio =
                            compute_hex_contrast_ratio(&widget.color_hex, &sky_tint).unwrap_or(1.0);
                        ui.label(
                            RichText::new(format!("⚠ Low contrast ({ratio:.2}:1 vs {sky_tint})"))
                                .color(STATUS_WARN)
                                .size(12.0),
                        );
                    }

                    ui.horizontal(|ui| {
                        changed |= ui
                            .checkbox(&mut widget.shadow_enabled, "Drop Shadow")
                            .changed();
                        if widget.shadow_enabled {
                            let mut srgb = parse_hex_rgb(&widget.shadow_color).unwrap_or([0, 0, 0]);
                            if ui.color_edit_button_srgb(&mut srgb).changed() {
                                widget.shadow_color = format_rgb_hex(srgb);
                                changed = true;
                            }
                        }
                    });

                    if changed {
                        edited_widget = Some(widget.clone());
                    }
                }

                if let Some(updated) = edited_widget {
                    self.ipc.send_live_widget(updated);
                }

                ui.separator();

                // Grid & Snap controls
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.state.show_grid, "Grid");
                    ui.checkbox(&mut self.state.snap_to_grid, "Snap (Shift)");
                    egui::ComboBox::from_id_salt("overlay_grid_step")
                        .width(68.0)
                        .selected_text(format!("{:.1}%", self.state.grid_step_pct * 100.0))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.state.grid_step_pct, 0.025, "2.5%");
                            ui.selectable_value(&mut self.state.grid_step_pct, 0.05, "5.0%");
                            ui.selectable_value(&mut self.state.grid_step_pct, 0.10, "10.0%");
                        });
                });

                if let Some(ref err) = self.error_banner {
                    ui.label(RichText::new(err).color(STATUS_ERR));
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("✓ Save (Enter)").color(STATUS_OK).strong())
                        .clicked()
                    {
                        save_clicked = true;
                    }
                    if ui.button("✕ Cancel (Esc)").clicked() {
                        cancel_clicked = true;
                    }
                    if ui.button("↺ Reset").clicked() {
                        if let Some(orig) = self.state.reset_selected_to_original() {
                            self.ipc.send_live_widget(orig);
                        }
                    }
                });
            });

        if save_clicked {
            self.save_and_close(ctx);
        } else if cancel_clicked {
            self.cancel_and_close(ctx);
        }
    }
}

impl eframe::App for OverlayApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(limit) = self.smoke_exit_after {
            if !self.smoke_close_sent && self.started_at.elapsed() >= limit {
                self.smoke_close_sent = true;
                info!("Overlay smoke timer elapsed; closing cleanly");
                self.cancel_and_close(ctx);
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        self.handle_keyboard_shortcuts(ctx);
        self.draw_overlay_canvas(ctx);
        self.draw_floating_toolbar(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Safety net: guarantees aerowall-engine leaves EditPreview even on Alt+F4 or crash-free close.
        self.send_exit_edit_mode_once();
        if let Ok(mem) = aerowall_win32::memory::query_current_process_memory() {
            info!(
                working_set_mb = format_args!("{:.2}", mem.working_set_mb()),
                private_usage_mb = format_args!("{:.2}", mem.private_usage_mb()),
                "Transparent Edit Overlay exited cleanly"
            );
        }
    }
}

fn safe_area_logical_rect(screen_rect: Rect, monitor: &MonitorRect) -> Rect {
    let SafeInsets {
        left,
        top,
        right,
        bottom,
    } = monitor.safe_insets;
    let (l, t) = monitor.physical_to_logical_size((left.max(0.0), top.max(0.0)));
    let (r, b) = monitor.physical_to_logical_size((right.max(0.0), bottom.max(0.0)));
    Rect::from_min_max(
        Pos2::new(screen_rect.left() + l, screen_rect.top() + t),
        Pos2::new(
            (screen_rect.right() - r).max(screen_rect.left() + l + 1.0),
            (screen_rect.bottom() - b).max(screen_rect.top() + t + 1.0),
        ),
    )
}
