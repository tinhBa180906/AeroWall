//! `AeroWall` Engine (`aerowall-engine.exe`) — Process 1 background daemon.
//!
//! Phase 1 Milestone `PoC`: Per-Monitor V2 DPI awareness, rolling tracing logs,
//! Single-Instance Named Mutex, SQLite WAL storage, Win10/Win11 24H2+ desktop
//! attachment, `wgpu` atmospheric sky gradient shader, and Named Pipe IPC server.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aerowall_core::ipc::IpcRequest;
use aerowall_engine::app;
use aerowall_engine::config::EngineConfig;
use aerowall_engine::logging::init_logging;
use aerowall_engine::state::EngineState;
use aerowall_win32::display::{enable_per_monitor_dpi_awareness, enumerate_monitors};
use aerowall_win32::ipc::NamedPipeClient;
use aerowall_win32::os_version::query_windows_version;
use aerowall_win32::single_instance::{
    DEFAULT_MUTEX_NAME, SingleInstanceAcquisition, SingleInstanceGuard,
};
use anyhow::Context;
use tracing::info;

fn main() -> anyhow::Result<()> {
    // 1. Enable Per-Monitor V2 DPI awareness before any display/window query.
    let dpi_v2_set = enable_per_monitor_dpi_awareness();

    // 2. Parse CLI configuration and initialize rolling logs.
    let config = EngineConfig::from_env_args()?;
    let _log_guard = init_logging(&config.log_dir)?;

    info!(
        version = aerowall_core::version(),
        dpi_v2_set,
        db_path = %config.db_path.display(),
        pipe_name = %config.pipe_name,
        "starting aerowall-engine"
    );

    // 3. Enforce Single-Instance Mutex (EC-05).
    let acquisition = if config.mutex_name == DEFAULT_MUTEX_NAME {
        SingleInstanceGuard::acquire_default()?
    } else {
        SingleInstanceGuard::acquire(&config.mutex_name)?
    };

    let _instance_guard = match acquisition {
        SingleInstanceAcquisition::Acquired(guard) => guard,
        SingleInstanceAcquisition::AlreadyRunning => {
            info!("another aerowall-engine instance is already running; notifying via IPC");
            let _ = NamedPipeClient::send(
                &config.pipe_name,
                IpcRequest::OpenStudio,
                Duration::from_millis(500),
            );
            return Ok(());
        }
    };

    // 4. Open SQLite WAL storage and load active preset state.
    let engine_state =
        EngineState::load_from_db(config.db_path.clone(), config.time_override_hours)
            .context("failed to load initial EngineState from SQLite")?;
    let shared_state = Arc::new(Mutex::new(engine_state));

    // 5. Query unshimmed OS build and native physical monitor layout.
    let os_version = query_windows_version().context("failed querying Windows build version")?;
    let monitors = enumerate_monitors().context("failed enumerating Windows display monitors")?;
    let primary_monitor = monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
        .cloned()
        .context("no active display monitor available")?;

    // 6. Run desktop-attached wgpu + Named Pipe event loop.
    app::run_engine(config, os_version, primary_monitor, shared_state)
}

#[cfg(test)]
mod tests {
    use aerowall_core::weather::ResolvedWeatherParams;
    use aerowall_engine::config::EngineConfig;
    use aerowall_engine::renderer::sky::{
        SKY_WGSL_SOURCE, SkyUniforms, compute_day_progress, parse_hex_rgb_linear,
    };

    #[test]
    fn cli_parser_supports_all_smoke_and_override_flags() {
        let args: Vec<String> = [
            "--db-path",
            r"C:\Temp\test.db",
            "--log-dir",
            r"C:\Temp\logs",
            "--pipe-name",
            r"\\.\pipe\aerowall_unit_test",
            "--mutex-name",
            r"Local\AeroWall_Unit_Mutex",
            "--time-override-hours",
            "18.5",
            "--smoke-exit-after-ms",
            "5000",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

        let cfg = EngineConfig::parse_args(&args);
        assert!(cfg.is_ok());
        if let Ok(parsed) = cfg {
            assert_eq!(parsed.pipe_name, r"\\.\pipe\aerowall_unit_test");
            assert_eq!(parsed.time_override_hours, Some(18.5));
            assert_eq!(parsed.smoke_exit_after_ms, Some(5000));
        }
    }

    #[test]
    fn sky_uniforms_and_day_progress_are_aligned_and_bounded() {
        assert_eq!(std::mem::size_of::<SkyUniforms>(), 48);
        assert_eq!(std::mem::size_of::<SkyUniforms>() % 16, 0);

        let midnight = compute_day_progress(Some(0.0), None, None);
        let noon = compute_day_progress(Some(12.0), None, None);
        let dusk = compute_day_progress(Some(18.0), None, None);
        assert!((midnight - 0.0).abs() < 1e-5);
        assert!((noon - 0.5).abs() < 1e-5);
        assert!((dusk - 0.75).abs() < 1e-5);

        let white = parse_hex_rgb_linear("#FFFFFF");
        let black = parse_hex_rgb_linear("#000000");
        assert!((white[0] - 1.0).abs() < 1e-5);
        assert!((black[0] - 0.0).abs() < 1e-5);

        let uniforms = SkyUniforms::build(1.5, noon, &ResolvedWeatherParams::default(), 1920, 1080);
        assert!((uniforms.resolution[0] - 1920.0).abs() < f32::EPSILON);
        assert!((uniforms.resolution[1] - 1080.0).abs() < f32::EPSILON);
    }

    #[test]
    fn sky_wgsl_shader_contains_required_entry_points_and_uniforms() {
        assert!(SKY_WGSL_SOURCE.contains("struct SkyUniforms"));
        assert!(SKY_WGSL_SOURCE.contains("fn vs_main"));
        assert!(SKY_WGSL_SOURCE.contains("fn fs_main"));
    }
}
