//! `AeroWall` Studio (`aerowall-studio.exe`) — Process 2 on-demand `egui`/`eframe` UI.
//!
//! Exits completely when closed (`GAP-01`), freeing 100% of UI RAM while Process 1
//! (`aerowall-engine.exe`) and its System Tray remain running undisturbed.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use aerowall_studio::app::AeroWallStudioApp;
use aerowall_studio::config::StudioConfig;
use aerowall_win32::display::enable_per_monitor_dpi_awareness;
use aerowall_win32::single_instance::{SingleInstanceAcquisition, SingleInstanceGuard};
use eframe::egui;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    let dpi_v2_set = enable_per_monitor_dpi_awareness();

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        .try_init();

    let config = match StudioConfig::from_env_args() {
        Ok(cfg) => cfg,
        Err(err) => {
            error!("invalid aerowall-studio CLI arguments: {err:#}");
            return ExitCode::FAILURE;
        }
    };

    let _single_instance = match SingleInstanceGuard::acquire(&config.mutex_name) {
        Ok(SingleInstanceAcquisition::Acquired(guard)) => guard,
        Ok(SingleInstanceAcquisition::AlreadyRunning) => {
            info!(
                mutex = %config.mutex_name,
                "aerowall-studio is already running; exiting duplicate instance cleanly"
            );
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            error!("failed acquiring Studio single-instance mutex: {err}");
            return ExitCode::FAILURE;
        }
    };

    info!(
        version = aerowall_core::version(),
        dpi_v2_set,
        db_path = %config.db_path.display(),
        pipe_name = %config.pipe_name,
        edit_layout = config.edit_layout,
        "starting aerowall-studio"
    );

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AeroWall Studio")
            .with_inner_size([860.0, 640.0])
            .with_min_inner_size([680.0, 500.0]),
        ..eframe::NativeOptions::default()
    };

    let run_result = eframe::run_native(
        "AeroWall Studio",
        options,
        Box::new(move |cc| {
            AeroWallStudioApp::new(cc, &config)
                .map(|app| Box::new(app) as Box<dyn eframe::App>)
                .map_err(|err| Box::<dyn std::error::Error + Send + Sync>::from(err.to_string()))
        }),
    );

    match run_result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("aerowall-studio exited with eframe error: {err}");
            ExitCode::FAILURE
        }
    }
}
