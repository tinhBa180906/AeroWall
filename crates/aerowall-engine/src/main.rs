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
    let mut engine_state =
        EngineState::load_from_db(config.db_path.clone(), config.time_override_hours)
            .context("failed to load initial EngineState from SQLite")?;
    engine_state.apply_cli_previews(config.weather_preview, config.art_style_preview);
    let shared_state = Arc::new(Mutex::new(engine_state));

    // 5. Query unshimmed OS build and native physical monitor layout.
    let os_version = query_windows_version().context("failed querying Windows build version")?;
    let monitors = enumerate_monitors().context("failed enumerating Windows display monitors")?;
    if monitors.is_empty() {
        anyhow::bail!("no active display monitor available");
    }

    // 6. Run desktop-attached multi-monitor wgpu + Named Pipe event loop.
    app::run_engine(config, os_version, monitors, shared_state)
}

#[cfg(test)]
mod tests {
    use aerowall_core::models::{ArtStyle, BgFitMode};
    use aerowall_core::weather::ResolvedWeatherParams;
    use aerowall_engine::config::{ArtStylePreview, EngineConfig, WeatherPreview};
    use aerowall_engine::renderer::sky::{
        ATMOSPHERE_WGSL_SOURCE, PARTICLES_WGSL_SOURCE, WeatherUniforms, compute_day_progress,
        parse_hex_rgb_linear,
    };
    use aerowall_engine::renderer::transition::InterpolatedWeather;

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
            "--weather-preview",
            "storm",
            "--art-style-preview",
            "pixel",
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
            assert_eq!(parsed.weather_preview, Some(WeatherPreview::Storm));
            assert_eq!(parsed.art_style_preview, Some(ArtStylePreview::Pixel));
        }
    }

    #[test]
    fn weather_uniforms_and_day_progress_are_aligned_and_bounded() {
        assert_eq!(std::mem::size_of::<WeatherUniforms>(), 80);
        assert_eq!(std::mem::size_of::<WeatherUniforms>() % 16, 0);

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

        let weather = InterpolatedWeather::from_resolved(&ResolvedWeatherParams::default());
        let uniforms = WeatherUniforms::build(
            1.5,
            noon,
            &weather,
            1920,
            1080,
            (1, 1),
            ArtStyle::MinimalAtmosphere,
            BgFitMode::Fill,
            false,
        );
        assert!((uniforms.resolution[0] - 1920.0).abs() < f32::EPSILON);
        assert!((uniforms.resolution[1] - 1080.0).abs() < f32::EPSILON);
    }

    #[test]
    fn wgsl_shaders_contain_required_entry_points_and_uniforms() {
        use aerowall_engine::renderer::COMPOSITE_WGSL_SOURCE;

        assert!(ATMOSPHERE_WGSL_SOURCE.contains("struct WeatherUniforms"));
        assert!(ATMOSPHERE_WGSL_SOURCE.contains("fn sample_cloud_density"));
        assert!(ATMOSPHERE_WGSL_SOURCE.contains("fn vs_main"));
        assert!(ATMOSPHERE_WGSL_SOURCE.contains("fn fs_main"));

        assert!(COMPOSITE_WGSL_SOURCE.contains("struct WeatherUniforms"));
        assert!(COMPOSITE_WGSL_SOURCE.contains("var atmo_tex"));
        assert!(COMPOSITE_WGSL_SOURCE.contains("fn vs_main"));
        assert!(COMPOSITE_WGSL_SOURCE.contains("fn fs_main"));

        assert!(PARTICLES_WGSL_SOURCE.contains("struct WeatherUniforms"));
        assert!(PARTICLES_WGSL_SOURCE.contains("struct ParticleSeed"));
        assert!(PARTICLES_WGSL_SOURCE.contains("fn vs_main"));
        assert!(PARTICLES_WGSL_SOURCE.contains("fn fs_main"));
    }
}
