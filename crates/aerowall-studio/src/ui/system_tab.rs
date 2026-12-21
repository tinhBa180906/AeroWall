//! System & Power tab: Engine status & Pause/Resume, FPS Limit, Weather Sync Interval,
//! Auto-Pause mode + Whitelist CRUD, Battery Eco Mode, Multi-Monitor Mode, and HKCU Startup (`FR-SYS-03`).

use aerowall_core::ipc::{EngineRuntimeState, IpcRequest};
use aerowall_core::models::{AutoPauseMode, MultiMonitorMode, WhitelistMatchRule};
use eframe::egui::{self, RichText};

use crate::controller::StudioController;
use crate::ipc_client::{EngineConnectionStatus, StudioIpcClient};
use crate::ui::StudioUiState;
use crate::ui::theme::{ACCENT, STATUS_ERR, STATUS_OK, STATUS_WARN, card_frame};

/// Renders the **System & Power** tab.
#[allow(clippy::too_many_lines)]
pub fn show(
    ui: &mut egui::Ui,
    controller: &mut StudioController,
    ipc: &StudioIpcClient,
    engine_status: &EngineConnectionStatus,
    state: &mut StudioUiState,
) {
    // 1. Live Engine Connection & Quick Controls
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Engine Daemon Status").strong().size(15.0));
            ui.add_space(10.0);

            let (label, color) = match engine_status.snapshot.as_ref() {
                Some(snap) if engine_status.connected => match snap.state {
                    EngineRuntimeState::ActiveRender => {
                        (format!("Active ({} FPS)", snap.target_fps), STATUS_OK)
                    }
                    EngineRuntimeState::EcoMode => {
                        (format!("Eco Mode ({} FPS)", snap.target_fps), STATUS_WARN)
                    }
                    EngineRuntimeState::Paused => ("Paused (0 FPS)".to_owned(), STATUS_WARN),
                    EngineRuntimeState::EditPreview => ("Edit Preview".to_owned(), ACCENT),
                    EngineRuntimeState::Initializing => ("Initializing".to_owned(), ACCENT),
                    EngineRuntimeState::Recovery => ("Recovering Shell".to_owned(), STATUS_WARN),
                },
                _ => ("Engine Offline".to_owned(), STATUS_ERR),
            };
            ui.label(RichText::new(label).color(color).strong());

            if let Some(rtt_us) = engine_status.last_rtt_us
                && engine_status.connected
            {
                #[allow(clippy::cast_precision_loss)]
                let rtt_ms = rtt_us as f64 / 1_000.0;
                ui.label(RichText::new(format!("(IPC {rtt_ms:.2} ms)")).weak());
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Reload Engine Config").clicked() {
                    ipc.send_command(IpcRequest::ReloadConfig);
                    state.set_info("Sent ReloadConfig to aerowall-engine");
                }
                let is_user_paused = engine_status
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.paused_by_user);
                let pause_btn = if is_user_paused {
                    "Resume Wallpaper"
                } else {
                    "Pause Wallpaper"
                };
                if ui.button(pause_btn).clicked() {
                    ipc.send_command(IpcRequest::SetPaused(!is_user_paused));
                }
            });
        });
    });

    ui.add_space(10.0);

    // 2. Performance, Weather Sync, Multi-Monitor & HKCU Startup
    let mut settings_changed = false;
    card_frame().show(ui, |ui| {
        ui.label(
            RichText::new("Performance, Power & Startup")
                .strong()
                .size(15.0),
        );
        ui.add_space(6.0);

        settings_changed |= ui
            .add(
                egui::Slider::new(&mut controller.settings.fps_limit, 15..=144)
                    .text("Target FPS Limit"),
            )
            .changed();
        settings_changed |= ui
            .add(
                egui::Slider::new(&mut controller.settings.weather_sync_interval_min, 5..=60)
                    .text("Weather Sync Interval (min)"),
            )
            .changed();

        settings_changed |= ui
            .checkbox(
                &mut controller.settings.battery_eco_mode,
                "Battery Eco Mode (cap <= 30 FPS & reduce particles by 40% on battery)",
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Multi-Monitor Mode:");
            let mm = &mut controller.settings.multi_monitor_mode;
            settings_changed |= ui
                .selectable_value(mm, MultiMonitorMode::Independent, "Independent")
                .changed();
            settings_changed |= ui
                .selectable_value(mm, MultiMonitorMode::Clone, "Clone")
                .changed();
            settings_changed |= ui
                .selectable_value(mm, MultiMonitorMode::Span, "Span")
                .changed();
        });

        ui.separator();

        let mut auto_start = controller.settings.auto_start;
        if ui
            .checkbox(
                &mut auto_start,
                "Launch AeroWall automatically at Windows Startup (HKCU, zero UAC)",
            )
            .changed()
        {
            match controller.set_auto_start(auto_start) {
                Ok(()) => {
                    ipc.send_command(IpcRequest::ReloadConfig);
                    state.set_info(if auto_start {
                        "Enabled Launch at Windows Startup (HKCU)"
                    } else {
                        "Disabled Launch at Windows Startup"
                    });
                }
                Err(err) => {
                    state.set_error(format!("Failed updating HKCU startup: {err}"));
                }
            }
        }
    });

    ui.add_space(10.0);

    // 3. Auto-Pause Watchdog & Whitelist CRUD (FR-SYS-03, GAP-05)
    card_frame().show(ui, |ui| {
        ui.label(
            RichText::new("Auto-Pause Watchdog & Whitelist")
                .strong()
                .size(15.0),
        );
        ui.add_space(6.0);

        settings_changed |= ui
            .checkbox(
                &mut controller.settings.auto_pause_fullscreen,
                "Auto-Pause rendering (0 FPS / 0% GPU) when apps cover the desktop",
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Auto-Pause Mode:");
            let mode = &mut controller.settings.autopause_mode;
            settings_changed |= ui
                .selectable_value(mode, AutoPauseMode::Fullscreen, "Fullscreen / Borderless")
                .changed();
            settings_changed |= ui
                .selectable_value(mode, AutoPauseMode::Maximized, "Maximized Windows")
                .changed();
            settings_changed |= ui
                .selectable_value(mode, AutoPauseMode::PerMonitor, "Per-Monitor")
                .changed();
        });

        ui.separator();
        ui.label(RichText::new("Whitelisted Processes (Never Trigger Auto-Pause)").strong());

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.whitelist_process_input)
                    .hint_text("e.g. spotify.exe")
                    .desired_width(180.0),
            );
            egui::ComboBox::from_id_salt("whitelist_rule_combo")
                .selected_text(state.whitelist_rule_input.as_str())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.whitelist_rule_input,
                        WhitelistMatchRule::Exact,
                        "EXACT",
                    );
                    ui.selectable_value(
                        &mut state.whitelist_rule_input,
                        WhitelistMatchRule::Prefix,
                        "PREFIX",
                    );
                    ui.selectable_value(
                        &mut state.whitelist_rule_input,
                        WhitelistMatchRule::Contains,
                        "CONTAINS",
                    );
                });

            if ui.button("+ Add").clicked() {
                match controller
                    .add_whitelist_entry(&state.whitelist_process_input, state.whitelist_rule_input)
                {
                    Ok(_) => {
                        state.whitelist_process_input.clear();
                        ipc.send_command(IpcRequest::ReloadConfig);
                        state.set_info("Added process to Auto-Pause whitelist");
                    }
                    Err(err) => state.set_error(format!("Whitelist add failed: {err}")),
                }
            }
        });

        let entries = controller.whitelist.clone();
        if entries.is_empty() {
            ui.label(RichText::new("No whitelisted processes configured.").weak());
        } else {
            for entry in entries {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&entry.process_name).monospace());
                    ui.label(RichText::new(format!("[{}]", entry.match_rule.as_str())).weak());
                    if ui.small_button("Remove").clicked() {
                        match controller.remove_whitelist_entry(entry.whitelist_id) {
                            Ok(()) => {
                                ipc.send_command(IpcRequest::ReloadConfig);
                                state.set_info(format!(
                                    "Removed '{}' from whitelist",
                                    entry.process_name
                                ));
                            }
                            Err(err) => state.set_error(format!("Remove failed: {err}")),
                        }
                    }
                });
            }
        }
    });

    if settings_changed {
        if let Err(err) = controller.save_settings() {
            state.set_error(format!("Failed saving settings: {err}"));
        } else {
            ipc.send_command(IpcRequest::ReloadConfig);
        }
    }
}
