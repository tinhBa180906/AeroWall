//! Widgets tab: Clock, Date, and Weather Badge typography inspector, WCAG low-contrast
//! warning (`NFR-USE-01`), live IPC hot-reload, and Edit Overlay launcher (`FR-WIDGET-01..03`).

use std::time::Instant;

use aerowall_core::models::{TempUnit, TextAlign, TimeFormat, WidgetAnchor, WidgetType};
use eframe::egui::{self, RichText};

use crate::config::{StudioConfig, spawn_edit_overlay_process};
use crate::controller::{
    StudioController, WidgetPositionPreset, apply_widget_position_preset,
    compute_hex_contrast_ratio, format_rgb_hex, is_low_contrast, parse_hex_rgb,
};
use crate::ipc_client::StudioIpcClient;
use crate::ui::StudioUiState;
use crate::ui::theme::{ACCENT, STATUS_WARN, full_width_card};

/// Renders the **Widgets** inspector tab.
#[allow(clippy::too_many_lines)]
pub fn show(
    ui: &mut egui::Ui,
    config: &StudioConfig,
    controller: &mut StudioController,
    ipc: &StudioIpcClient,
    state: &mut StudioUiState,
) {
    // 1. Selector + Edit Overlay Launcher
    full_width_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Widget Inspector").strong().size(15.0));
            ui.add_space(10.0);
            ui.selectable_value(&mut state.selected_widget, WidgetType::Clock, "Clock");
            ui.selectable_value(&mut state.selected_widget, WidgetType::Date, "Date");
            ui.selectable_value(
                &mut state.selected_widget,
                WidgetType::WeatherBadge,
                "Weather Badge",
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("✦ Launch Desktop Edit Overlay").color(ACCENT))
                    .clicked()
                {
                    let _ = controller.flush_all_pending_saves();
                    match spawn_edit_overlay_process(config, state.selected_monitor_id.as_deref()) {
                        Ok(()) => {
                            state.set_info(
                                "Launched Transparent Desktop Edit Overlay — press Enter to save or Esc to cancel.",
                            );
                        }
                        Err(err) => state.set_error(err),
                    }
                }

                if ui
                    .button("↺ Reset Lock-Screen Layout")
                    .on_hover_text("Reset Date, Clock, and Weather Badge to the centered Apple Lock-Screen layout")
                    .clicked()
                {
                    let now = Instant::now();
                    let mut reset_ids = Vec::with_capacity(controller.active_bundle.widgets.len());
                    for w in &mut controller.active_bundle.widgets {
                        match w.widget_type {
                            WidgetType::Date => {
                                w.pos_x_pct = 0.50;
                                w.pos_y_pct = 0.21;
                                w.anchor = WidgetAnchor::Center;
                                "Segoe UI Variable Display".clone_into(&mut w.font_family);
                                w.font_size = 20;
                                w.font_weight = 600;
                                w.text_align = TextAlign::Center;
                                "#F4F7FB".clone_into(&mut w.color_hex);
                                w.opacity = 0.88;
                                w.shadow_enabled = true;
                            }
                            WidgetType::Clock => {
                                w.pos_x_pct = 0.50;
                                w.pos_y_pct = 0.31;
                                w.anchor = WidgetAnchor::Center;
                                "Segoe UI Variable Display".clone_into(&mut w.font_family);
                                w.font_size = 112;
                                w.font_weight = 700;
                                w.text_align = TextAlign::Center;
                                "#FFFFFF".clone_into(&mut w.color_hex);
                                w.opacity = 0.88;
                                w.shadow_enabled = true;
                            }
                            WidgetType::WeatherBadge => {
                                w.pos_x_pct = 0.50;
                                w.pos_y_pct = 0.43;
                                w.anchor = WidgetAnchor::Center;
                                "Segoe UI Variable Display".clone_into(&mut w.font_family);
                                w.font_size = 18;
                                w.font_weight = 500;
                                w.text_align = TextAlign::Center;
                                "#F0F4F8".clone_into(&mut w.color_hex);
                                w.opacity = 0.82;
                                w.shadow_enabled = true;
                            }
                        }
                        reset_ids.push(w.widget_id.clone());
                        ipc.send_live_widget(w.clone());
                    }
                    for id in reset_ids {
                        controller.mark_widget_dirty(&id, now);
                    }
                    let _ = controller.flush_all_pending_saves();
                    state.set_info("Reset widgets to Apple Lock-Screen centered layout.");
                }

                if !controller.monitor_profiles.is_empty() {
                    let mon_label = state.selected_monitor_id.as_deref().unwrap_or("Primary");
                    egui::ComboBox::from_id_salt("widgets_target_monitor")
                        .width(120.0)
                        .selected_text(mon_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut state.selected_monitor_id, None, "Primary");
                            for mon in &controller.monitor_profiles {
                                ui.selectable_value(
                                    &mut state.selected_monitor_id,
                                    Some(mon.monitor_id.clone()),
                                    &mon.monitor_id,
                                );
                            }
                        });
                }
            });
        });
    });

    ui.add_space(10.0);

    let sky_tint = controller.active_bundle.weather_override.sky_tint.clone();
    let Some(widget) = controller
        .active_bundle
        .widgets
        .iter_mut()
        .find(|w| w.widget_type == state.selected_widget)
    else {
        full_width_card(ui, |ui| {
            ui.label("Selected widget is not present in this preset.");
        });
        return;
    };

    let mut changed = false;

    full_width_card(ui, |ui| {
        changed |= ui.checkbox(&mut widget.enabled, "Enable Widget").changed();
        ui.separator();

        // Type-specific display options
        match widget.widget_type {
            WidgetType::Clock => {
                ui.horizontal(|ui| {
                    ui.label("Time Format:");
                    changed |= ui
                        .selectable_value(&mut widget.time_format, TimeFormat::H24, "24-Hour")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut widget.time_format, TimeFormat::H12, "12-Hour")
                        .changed();
                    changed |= ui
                        .checkbox(&mut widget.show_seconds, "Show Seconds")
                        .changed();
                });
            }
            WidgetType::Date => {
                ui.horizontal(|ui| {
                    ui.label("Date Format (strftime):");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut widget.date_format)
                                .desired_width(220.0),
                        )
                        .changed();
                });
            }
            WidgetType::WeatherBadge => {
                ui.horizontal(|ui| {
                    ui.label("Temperature Unit:");
                    changed |= ui
                        .selectable_value(&mut widget.temp_unit, TempUnit::C, "Celsius (°C)")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut widget.temp_unit, TempUnit::F, "Fahrenheit (°F)")
                        .changed();
                });
            }
        }

        ui.separator();
        ui.label(RichText::new("Quick Position Presets").strong());
        ui.horizontal_wrapped(|ui| {
            for preset in WidgetPositionPreset::ALL {
                if ui.button(preset.label()).clicked() {
                    apply_widget_position_preset(widget, preset);
                    changed = true;
                }
            }
        });

        ui.separator();
        ui.label(RichText::new("Typography & Color").strong());

        ui.horizontal(|ui| {
            ui.label("Font Family:");
            changed |= ui
                .add(egui::TextEdit::singleline(&mut widget.font_family).desired_width(180.0))
                .changed();
            for preset_font in ["Segoe UI", "Cascadia Mono", "Consolas", "Georgia"] {
                if ui.small_button(preset_font).clicked() {
                    preset_font.clone_into(&mut widget.font_family);
                    changed = true;
                }
            }
        });

        changed |= ui
            .add(egui::Slider::new(&mut widget.font_size, 16..=240).text("Font Size (pt)"))
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut widget.font_weight, 100..=900)
                    .step_by(100.0)
                    .text("Font Weight"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Text Align:");
            changed |= ui
                .selectable_value(&mut widget.text_align, TextAlign::Left, "Left")
                .changed();
            changed |= ui
                .selectable_value(&mut widget.text_align, TextAlign::Center, "Center")
                .changed();
            changed |= ui
                .selectable_value(&mut widget.text_align, TextAlign::Right, "Right")
                .changed();
        });

        ui.horizontal(|ui| {
            ui.label("Text Color:");
            let mut rgb = parse_hex_rgb(&widget.color_hex).unwrap_or([255, 255, 255]);
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                widget.color_hex = format_rgb_hex(rgb);
                changed = true;
            }
            ui.label(RichText::new(&widget.color_hex).monospace().weak());

            ui.add_space(14.0);
            changed |= ui
                .add(egui::Slider::new(&mut widget.opacity, 0.1..=1.0).text("Opacity"))
                .changed();
        });

        // WCAG Contrast Warning (NFR-USE-01)
        if is_low_contrast(&widget.color_hex, &sky_tint) {
            let ratio = compute_hex_contrast_ratio(&widget.color_hex, &sky_tint).unwrap_or(1.0);
            ui.label(
                RichText::new(format!(
                    "⚠ Low contrast ({ratio:.2}:1 against sky tint {sky_tint}). Enable Drop Shadow or choose a brighter/darker text color for readability."
                ))
                .color(STATUS_WARN),
            );
        }

        ui.horizontal(|ui| {
            changed |= ui
                .checkbox(&mut widget.shadow_enabled, "Drop Shadow")
                .changed();
            if widget.shadow_enabled {
                let mut shadow_rgb = parse_hex_rgb(&widget.shadow_color).unwrap_or([0, 0, 0]);
                if ui.color_edit_button_srgb(&mut shadow_rgb).changed() {
                    widget.shadow_color = format_rgb_hex(shadow_rgb);
                    changed = true;
                }
                ui.label(RichText::new(&widget.shadow_color).monospace().weak());
            }
        });

        ui.separator();
        ui.label(RichText::new("Normalized Position & Anchor").strong());

        changed |= ui
            .add(egui::Slider::new(&mut widget.pos_x_pct, 0.0..=1.0).text("Position X (%)"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut widget.pos_y_pct, 0.0..=1.0).text("Position Y (%)"))
            .changed();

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
    });

    if changed {
        let updated_widget = widget.clone();
        let widget_id = updated_widget.widget_id.clone();
        controller.mark_widget_dirty(&widget_id, Instant::now());
        ipc.send_live_widget(updated_widget);
    }
}
