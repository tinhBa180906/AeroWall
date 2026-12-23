//! Presets tab: CRUD (Create, Duplicate, Rename, Delete, Set Active/Default),
//! native Windows `.awpreset` JSON/TOML Import/Export (`rfd`), and `AWP1:` Base64 sharing (`FR-SYS-01`).

use aerowall_core::ipc::IpcRequest;
use aerowall_core::models::MultiMonitorMode;
use eframe::egui::{self, RichText};

use crate::controller::StudioController;
use crate::ipc_client::StudioIpcClient;
use crate::ui::StudioUiState;
use crate::ui::theme::{ACCENT, STATUS_OK, full_width_card};

/// Renders the **Presets** manager & sharing tab.
#[allow(clippy::too_many_lines)]
pub fn show(
    ui: &mut egui::Ui,
    controller: &mut StudioController,
    ipc: &StudioIpcClient,
    state: &mut StudioUiState,
) {
    let active_id = controller.active_bundle.preset.preset_id.clone();
    let presets_snapshot = controller.presets.clone();

    // 1. Preset List & Quick Actions
    full_width_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Saved Presets").strong().size(15.0));
            if controller.settings.multi_monitor_mode == MultiMonitorMode::Independent
                && !controller.monitor_profiles.is_empty()
            {
                ui.add_space(12.0);
                let selected_label = state
                    .selected_monitor_id
                    .as_deref()
                    .unwrap_or("Global (All / Default)");
                egui::ComboBox::from_label("Target Monitor")
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.selected_monitor_id,
                            None,
                            "Global (All / Default)",
                        );
                        for mon in &controller.monitor_profiles {
                            let label = format!(
                                "{} ({} @ {:.0}%)",
                                mon.monitor_id,
                                mon.resolution,
                                mon.dpi_scale * 100.0
                            );
                            ui.selectable_value(
                                &mut state.selected_monitor_id,
                                Some(mon.monitor_id.clone()),
                                label,
                            );
                        }
                    });
            }
        });
        ui.add_space(6.0);

        for preset in &presets_snapshot {
            let is_active = if let Some(ref mid) = state.selected_monitor_id {
                controller
                    .monitor_profiles
                    .iter()
                    .find(|m| &m.monitor_id == mid)
                    .and_then(|m| m.active_preset_id.as_deref())
                    .map_or(preset.preset_id == active_id, |pid| pid == preset.preset_id)
            } else {
                preset.preset_id == active_id
            };
            ui.horizontal(|ui| {
                let badge = if is_active { "● " } else { "○ " };
                let text = if preset.is_default {
                    format!("{badge}{}  [Default]", preset.name)
                } else {
                    format!("{badge}{}", preset.name)
                };

                let btn_text = if is_active {
                    RichText::new(text).color(STATUS_OK).strong()
                } else {
                    RichText::new(text)
                };

                if ui.selectable_label(is_active, btn_text).clicked() && !is_active {
                    if let Some(ref mid) = state.selected_monitor_id.clone() {
                        match controller.assign_monitor_preset(mid, Some(&preset.preset_id)) {
                            Ok(()) => {
                                ipc.send_command(IpcRequest::SetActivePreset {
                                    preset_id: preset.preset_id.clone(),
                                    monitor_id: Some(mid.clone()),
                                });
                                state.set_info(format!(
                                    "Assigned preset '{}' to monitor {mid}",
                                    preset.name
                                ));
                            }
                            Err(err) => {
                                state.set_error(format!("Failed assigning monitor preset: {err}"));
                            }
                        }
                    } else {
                        match controller.select_active_preset(&preset.preset_id) {
                            Ok(()) => {
                                state
                                    .rename_preset_buf
                                    .clone_from(&controller.active_bundle.preset.name);
                                ipc.send_command(IpcRequest::SetActivePreset {
                                    preset_id: preset.preset_id.clone(),
                                    monitor_id: None,
                                });
                                state.set_info(format!("Activated preset '{}'", preset.name));
                            }
                            Err(err) => state.set_error(format!("Failed switching preset: {err}")),
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_delete = presets_snapshot.len() > 1;
                    if ui
                        .add_enabled(can_delete, egui::Button::new("Delete"))
                        .clicked()
                    {
                        match controller.delete_preset(&preset.preset_id) {
                            Ok(()) => {
                                state
                                    .rename_preset_buf
                                    .clone_from(&controller.active_bundle.preset.name);
                                ipc.send_command(IpcRequest::ReloadConfig);
                                state.set_info(format!("Deleted preset '{}'", preset.name));
                            }
                            Err(err) => state.set_error(format!("Cannot delete preset: {err}")),
                        }
                    }

                    if !preset.is_default && ui.button("Set Default").clicked() {
                        match controller.set_default_preset(&preset.preset_id) {
                            Ok(()) => {
                                ipc.send_command(IpcRequest::ReloadConfig);
                                state.set_info(format!("Set '{}' as default", preset.name));
                            }
                            Err(err) => state.set_error(format!("Failed setting default: {err}")),
                        }
                    }

                    if ui.button("Duplicate").clicked() {
                        let copy_name = format!("{} (Copy)", preset.name);
                        match controller.duplicate_preset(&preset.preset_id, &copy_name) {
                            Ok(dup) => {
                                state.rename_preset_buf.clone_from(&dup.name);
                                ipc.send_command(IpcRequest::SetActivePreset {
                                    preset_id: dup.preset_id,
                                    monitor_id: None,
                                });
                                state.set_info(format!("Duplicated as '{}'", dup.name));
                            }
                            Err(err) => state.set_error(format!("Duplicate failed: {err}")),
                        }
                    }
                });
            });
        }

        ui.separator();

        // Rename Active Preset
        ui.horizontal(|ui| {
            ui.label("Rename Active:");
            ui.add(egui::TextEdit::singleline(&mut state.rename_preset_buf).desired_width(200.0));
            if ui.button("Save Name").clicked() {
                let target_id = controller.active_bundle.preset.preset_id.clone();
                match controller.rename_preset(&target_id, &state.rename_preset_buf) {
                    Ok(()) => {
                        ipc.send_command(IpcRequest::ReloadConfig);
                        state.set_info("Renamed preset");
                    }
                    Err(err) => state.set_error(format!("Rename failed: {err}")),
                }
            }
        });

        // Create New Preset
        ui.horizontal(|ui| {
            ui.label("New Preset:");
            ui.add(
                egui::TextEdit::singleline(&mut state.new_preset_name)
                    .hint_text("e.g. Tokyo Rainy Night")
                    .desired_width(200.0),
            );
            if ui.button(RichText::new("+ Create").color(ACCENT)).clicked() {
                match controller.create_preset(&state.new_preset_name) {
                    Ok(created) => {
                        state.new_preset_name.clear();
                        state.rename_preset_buf.clone_from(&created.name);
                        ipc.send_command(IpcRequest::SetActivePreset {
                            preset_id: created.preset_id,
                            monitor_id: None,
                        });
                        state.set_info(format!("Created preset '{}'", created.name));
                    }
                    Err(err) => state.set_error(format!("Create failed: {err}")),
                }
            }
        });
    });

    ui.add_space(10.0);

    // 2. Import / Export `.awpreset` & `AWP1:` Base64 Share Strings (FR-SYS-01)
    full_width_card(ui, |ui| {
        ui.label(
            RichText::new("Import / Export & Sharing")
                .strong()
                .size(15.0),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            if ui.button("Export .awpreset File...").clicked() {
                let default_file = format!(
                    "{}.awpreset",
                    controller
                        .active_bundle
                        .preset
                        .name
                        .replace([' ', '/', '\\'], "_")
                );
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&default_file)
                    .add_filter("AeroWall Preset (JSON)", &["awpreset", "json"])
                    .add_filter("TOML Preset", &["toml"])
                    .save_file()
                {
                    let target_id = controller.active_bundle.preset.preset_id.clone();
                    match controller.export_preset_to_file(&target_id, &path) {
                        Ok(()) => state.set_info(format!("Exported to {}", path.display())),
                        Err(err) => state.set_error(format!("Export failed: {err}")),
                    }
                }
            }

            if ui.button("Import .awpreset File...").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("AeroWall Preset", &["awpreset", "json", "toml"])
                    .pick_file()
            {
                match controller.import_preset_from_file(&path) {
                    Ok(imported) => {
                        state.rename_preset_buf.clone_from(&imported.name);
                        ipc.send_command(IpcRequest::ReloadConfig);
                        state.set_info(format!("Imported preset '{}'", imported.name));
                    }
                    Err(err) => state.set_error(format!("Import rejected: {err}")),
                }
            }
        });

        ui.separator();
        ui.label("Base64 Share Code (`AWP1:...`):");
        ui.add(
            egui::TextEdit::multiline(&mut state.share_code_buf)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Paste an AWP1:... share code to import, or click Generate to export active preset"),
        );

        ui.horizontal(|ui| {
            if ui.button("Generate Share Code").clicked() {
                let target_id = controller.active_bundle.preset.preset_id.clone();
                match controller.export_preset_base64(&target_id) {
                    Ok(code) => {
                        state.share_code_buf = code;
                        ui.ctx().copy_text(state.share_code_buf.clone());
                        state.set_info("Generated AWP1 share code and copied to clipboard");
                    }
                    Err(err) => state.set_error(format!("Share code generation failed: {err}")),
                }
            }

            if ui.button("Import from Share Code").clicked() {
                match controller.import_preset_base64(&state.share_code_buf) {
                    Ok(imported) => {
                        state.rename_preset_buf.clone_from(&imported.name);
                        ipc.send_command(IpcRequest::ReloadConfig);
                        state.set_info(format!("Imported '{}' from share code", imported.name));
                    }
                    Err(err) => state.set_error(format!("Invalid share code: {err}")),
                }
            }
        });
    });
}
