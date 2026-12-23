//! Weather & Scene tab: Real-Time vs Manual Override, `400 ms` debounced Open-Meteo
//! Geocoding search, Basic quick scenes + sliders, and collapsible Advanced Atmosphere & Art Style.

use std::time::Instant;

use aerowall_core::ipc::IpcRequest;
use aerowall_core::models::{ArtStyle, BgFitMode, WeatherMode, WidgetType};
use aerowall_core::weather::GEOCODING_MIN_QUERY_CHARS;
use eframe::egui::{self, Color32, RichText};

use crate::config::{StudioConfig, spawn_edit_overlay_process};
use crate::controller::{StudioController, format_rgb_hex, parse_hex_rgb};
use crate::geocoding::{GeocodingDebouncer, GeocodingWorker};
use crate::ipc_client::StudioIpcClient;
use crate::ui::StudioUiState;
use crate::ui::theme::{ACCENT, STATUS_ERR, STATUS_OK, full_width_card};

/// Renders the **Weather & Scene** tab.
#[allow(clippy::too_many_lines)]
pub fn show(
    ui: &mut egui::Ui,
    config: &StudioConfig,
    controller: &mut StudioController,
    ipc: &StudioIpcClient,
    debouncer: &mut GeocodingDebouncer,
    geocoding: Option<&GeocodingWorker>,
    state: &mut StudioUiState,
) {
    // 0. Prominent Quick Desktop Clock & Widgets Bar (FEAT-1.2.0)
    full_width_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Desktop Clock & Widgets").strong().size(14.5));
            ui.add_space(6.0);

            let now = Instant::now();
            let mut toggled_ids: Vec<String> = Vec::new();
            for (wt, label) in [
                (WidgetType::Clock, "Clock"),
                (WidgetType::Date, "Date"),
                (WidgetType::WeatherBadge, "Weather"),
            ] {
                if let Some(w) = controller
                    .active_bundle
                    .widgets
                    .iter_mut()
                    .find(|w| w.widget_type == wt)
                {
                    let btn_label = if w.enabled {
                        format!("✓ {label}")
                    } else {
                        format!("○ {label}")
                    };
                    let resp = ui.selectable_label(w.enabled, btn_label);
                    if resp.clicked() {
                        w.enabled = !w.enabled;
                        ipc.send_live_widget(w.clone());
                        toggled_ids.push(w.widget_id.clone());
                    }
                }
            }

            let any_enabled = controller.active_bundle.widgets.iter().any(|w| w.enabled);
            let master_label = if any_enabled { "Hide All" } else { "Show All" };
            if ui.button(master_label).clicked() {
                let target = !any_enabled;
                for w in &mut controller.active_bundle.widgets {
                    w.enabled = target;
                    ipc.send_live_widget(w.clone());
                    toggled_ids.push(w.widget_id.clone());
                }
            }

            if !toggled_ids.is_empty() {
                for id in toggled_ids {
                    controller.mark_widget_dirty(&id, now);
                }
                let _ = controller.flush_all_pending_saves();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("✥ Move Clock on Desktop").color(ACCENT))
                    .clicked()
                {
                    let _ = controller.flush_all_pending_saves();
                    match spawn_edit_overlay_process(config, state.selected_monitor_id.as_deref()) {
                        Ok(()) => {
                            state.set_info(
                                "Launched Transparent Desktop Edit Overlay — drag Clock to move, Enter to save, Esc to cancel.",
                            );
                        }
                        Err(err) => state.set_error(err),
                    }
                }
            });
        });
    });

    ui.add_space(10.0);

    // 1. Weather Mode + Real-Time City Search Card
    full_width_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Weather Mode").strong().size(15.0));
            ui.add_space(12.0);
            let mut mode = controller.active_bundle.preset.weather_mode;
            let changed_rt = ui
                .selectable_value(&mut mode, WeatherMode::Realtime, "Real-Time (Open-Meteo)")
                .changed();
            let changed_ov = ui
                .selectable_value(&mut mode, WeatherMode::Override, "Manual Override")
                .changed();
            if changed_rt || changed_ov {
                controller.active_bundle.preset.weather_mode = mode;
                if let Err(err) = controller.save_active_preset_metadata() {
                    state.set_error(format!("Failed saving weather mode: {err}"));
                } else {
                    ipc.send_command(IpcRequest::ReloadConfig);
                    state.set_info(format!("Switched weather mode to {}", mode.as_str()));
                }
            }
        });

        ui.add_space(6.0);
        if let Some(ref loc) = controller.active_location {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Active Location:").weak());
                ui.label(RichText::new(&loc.city_name).color(STATUS_OK).strong());
                ui.label(
                    RichText::new(format!("({:.3}, {:.3})", loc.latitude, loc.longitude)).weak(),
                );
            });
        } else {
            ui.label(
                RichText::new("No city selected yet — search below to enable Real-Time weather.")
                    .weak(),
            );
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Search City:");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.city_query)
                    .hint_text("Type at least 2 chars (e.g. Hà Nội, Tokyo, London)...")
                    .desired_width(280.0),
            );
            if resp.changed() {
                let now = Instant::now();
                if state.city_query.trim().chars().count() < GEOCODING_MIN_QUERY_CHARS {
                    debouncer.clear();
                    if let Some(worker) = geocoding {
                        worker.clear_results();
                    }
                } else {
                    debouncer.on_input_changed(&state.city_query, now);
                }
            }
            if ui.button("Clear").clicked() {
                state.city_query.clear();
                debouncer.clear();
                if let Some(worker) = geocoding {
                    worker.clear_results();
                }
            }
        });

        if let Some(worker) = geocoding {
            let gstate = worker.state();
            if gstate.searching {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Searching Open-Meteo Geocoding...").weak());
                });
            }
            if let Some(ref err) = gstate.error {
                ui.label(RichText::new(format!("Geocoding error: {err}")).color(STATUS_ERR));
            }
            if !gstate.results.is_empty() {
                ui.add_space(4.0);
                for candidate in &gstate.results {
                    let label = match (&candidate.admin1, &candidate.country) {
                        (Some(a), Some(c)) if !a.is_empty() && !c.is_empty() => {
                            format!(
                                "{} — {}, {} ({:.2}, {:.2})",
                                candidate.name, a, c, candidate.latitude, candidate.longitude
                            )
                        }
                        (_, Some(c)) if !c.is_empty() => {
                            format!(
                                "{} — {} ({:.2}, {:.2})",
                                candidate.name, c, candidate.latitude, candidate.longitude
                            )
                        }
                        _ => format!(
                            "{} ({:.2}, {:.2})",
                            candidate.name, candidate.latitude, candidate.longitude
                        ),
                    };
                    if ui.button(label).clicked() {
                        match controller.select_geocoding_candidate(candidate) {
                            Ok(saved) => {
                                controller.active_bundle.preset.weather_mode =
                                    WeatherMode::Realtime;
                                let _ = controller.save_active_preset_metadata();
                                ipc.send_command(IpcRequest::ReloadConfig);
                                state.city_query.clear();
                                debouncer.clear();
                                worker.clear_results();
                                state.set_info(format!("Location set to {}", saved.city_name));
                            }
                            Err(err) => {
                                state.set_error(format!("Failed saving location: {err}"));
                            }
                        }
                    }
                }
            }
        }
    });

    ui.add_space(10.0);

    // 2. Basic Scene Presets & Primary Sliders (RISK-03 Basic Layer)
    let mut override_changed = false;
    full_width_card(ui, |ui| {
        ui.label(
            RichText::new("Quick Weather Scenes (Manual Override)")
                .strong()
                .size(15.0),
        );
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            if ui.button("☀ Clear").clicked() {
                let ov = &mut controller.active_bundle.weather_override;
                ov.cloud_density = 0.08;
                ov.rain_intensity = 0.0;
                ov.snow_intensity = 0.0;
                ov.fog_level = 0.0;
                ov.wind_speed = 0.10;
                "#4A90E2".clone_into(&mut ov.sky_tint);
                override_changed = true;
            }
            if ui.button("☁ Cloudy").clicked() {
                let ov = &mut controller.active_bundle.weather_override;
                ov.cloud_density = 0.80;
                ov.rain_intensity = 0.0;
                ov.snow_intensity = 0.0;
                ov.fog_level = 0.15;
                ov.wind_speed = 0.28;
                "#7C8EA3".clone_into(&mut ov.sky_tint);
                override_changed = true;
            }
            if ui.button("🌧 Rain").clicked() {
                let ov = &mut controller.active_bundle.weather_override;
                ov.cloud_density = 0.88;
                ov.rain_intensity = 0.75;
                ov.snow_intensity = 0.0;
                ov.fog_level = 0.30;
                ov.wind_speed = 0.55;
                ov.wind_angle = -18;
                "#43586E".clone_into(&mut ov.sky_tint);
                override_changed = true;
            }
            if ui.button("❄ Snow").clicked() {
                let ov = &mut controller.active_bundle.weather_override;
                ov.cloud_density = 0.78;
                ov.rain_intensity = 0.0;
                ov.snow_intensity = 0.85;
                ov.fog_level = 0.35;
                ov.wind_speed = 0.25;
                ov.wind_angle = 10;
                "#8EA5BC".clone_into(&mut ov.sky_tint);
                override_changed = true;
            }
        });

        ui.add_space(8.0);
        let ov = &mut controller.active_bundle.weather_override;
        override_changed |= ui
            .add(egui::Slider::new(&mut ov.cloud_density, 0.0..=1.0).text("Cloud Density"))
            .changed();
        override_changed |= ui
            .add(egui::Slider::new(&mut ov.rain_intensity, 0.0..=1.0).text("Rain Intensity"))
            .changed();
        override_changed |= ui
            .add(egui::Slider::new(&mut ov.snow_intensity, 0.0..=1.0).text("Snow Intensity"))
            .changed();
    });

    ui.add_space(10.0);

    // 3. Collapsible Advanced Atmosphere, Art Style & Custom Background (RISK-03 Advanced Layer)
    full_width_card(ui, |ui| {
        egui::CollapsingHeader::new(
            RichText::new("Advanced Atmosphere, Art Style & Custom Background")
                .strong()
                .color(ACCENT),
        )
        .default_open(false)
        .show(ui, |ui| {
            let ov = &mut controller.active_bundle.weather_override;
            override_changed |= ui
                .add(egui::Slider::new(&mut ov.wind_speed, 0.0..=1.0).text("Wind Speed"))
                .changed();
            override_changed |= ui
                .add(egui::Slider::new(&mut ov.wind_angle, -45..=45).text("Wind Angle (°)"))
                .changed();
            override_changed |= ui
                .add(egui::Slider::new(&mut ov.fog_level, 0.0..=1.0).text("Fog Level"))
                .changed();

            ui.horizontal(|ui| {
                ui.label("Sky Tint:");
                let mut rgb = parse_hex_rgb(&ov.sky_tint).unwrap_or([74, 144, 226]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    ov.sky_tint = format_rgb_hex(rgb);
                    override_changed = true;
                }
                ui.label(RichText::new(&ov.sky_tint).monospace().weak());
            });

            ui.separator();

            // Art Style & Custom Background Layer (FR-RENDER-02, FR-RENDER-03)
            let mut art_changed = false;
            ui.horizontal(|ui| {
                ui.label("Art Style:");
                let style = &mut controller.active_bundle.preset.art_style;
                art_changed |= ui
                    .selectable_value(style, ArtStyle::MinimalAtmosphere, "Minimal Atmosphere")
                    .changed();
                art_changed |= ui
                    .selectable_value(style, ArtStyle::PixelArt, "Pixel Art")
                    .changed();
                art_changed |= ui
                    .selectable_value(style, ArtStyle::CustomBg, "Custom Background")
                    .changed();
            });

            if controller.active_bundle.preset.art_style == ArtStyle::CustomBg {
                ui.horizontal(|ui| {
                    let current_path = controller
                        .active_bundle
                        .preset
                        .bg_image_path
                        .as_deref()
                        .unwrap_or("(none selected)");
                    ui.label(format!("Image: {current_path}"));
                    if ui.button("Browse Image...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                    {
                        controller.active_bundle.preset.bg_image_path =
                            Some(path.display().to_string());
                        art_changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Fit Mode:");
                    let fit = &mut controller.active_bundle.preset.bg_fit_mode;
                    art_changed |= ui.selectable_value(fit, BgFitMode::Fill, "Fill").changed();
                    art_changed |= ui.selectable_value(fit, BgFitMode::Fit, "Fit").changed();
                    art_changed |= ui
                        .selectable_value(fit, BgFitMode::Center, "Center")
                        .changed();
                });
            }

            if art_changed {
                if let Err(err) = controller.save_active_preset_metadata() {
                    state.set_error(format!("Failed saving art style: {err}"));
                } else {
                    ipc.send_command(IpcRequest::ReloadConfig);
                    state.set_info("Updated Art Style / Background");
                }
            }

            ui.separator();

            // Preview Time of Day indicator (FR-WEATHER-02)
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let total_mins = (controller.preview_time_hours * 60.0).round() as u32;
            let hh = (total_mins / 60).min(23);
            let mm = total_mins % 60;
            let phase = match hh {
                5..=7 => "Dawn",
                8..=16 => "Day",
                17..=19 => "Dusk",
                _ => "Night",
            };
            ui.horizontal(|ui| {
                ui.add(
                    egui::Slider::new(&mut controller.preview_time_hours, 0.0..=23.98)
                        .text("Preview Time of Day")
                        .show_value(false),
                );
                ui.label(
                    RichText::new(format!("{hh:02}:{mm:02} ({phase})"))
                        .monospace()
                        .color(Color32::LIGHT_GRAY),
                );
            });
        });
    });

    if override_changed {
        let now = Instant::now();
        if controller.active_bundle.preset.weather_mode != WeatherMode::Override {
            controller.active_bundle.preset.weather_mode = WeatherMode::Override;
            let _ = controller.save_active_preset_metadata();
        }
        controller.mark_override_dirty(now);
        ipc.send_live_weather(controller.active_bundle.weather_override.clone());
    }
}
