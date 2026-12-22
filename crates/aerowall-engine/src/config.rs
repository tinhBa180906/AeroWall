//! Lightweight CLI configuration parser for `aerowall-engine`.

use std::path::PathBuf;

use aerowall_core::ipc::DEFAULT_PIPE_NAME;
use aerowall_win32::single_instance::DEFAULT_MUTEX_NAME;
use anyhow::{Context, bail};

/// Optional non-persisted CLI weather preview preset for testing/demos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherPreview {
    /// Clear sky with zero precipitation.
    Clear,
    /// Overcast multi-octave FBM clouds.
    Cloudy,
    /// Steady slanted rain (`~1,800` particles).
    Rain,
    /// Soft swaying snowfall (`~2,040` particles).
    Snow,
    /// Heavy thunderstorm (`2,400` particles + dark clouds + lightning accent).
    Storm,
}

/// Optional non-persisted CLI art style override for testing/demos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtStylePreview {
    /// Smooth `MINIMAL_ATMOSPHERE` rendering.
    Minimal,
    /// Retro pixel-quantized `PIXEL_ART` rendering.
    Pixel,
}

/// Graphics backend selection preference (`--graphics-backend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicsBackendPreference {
    /// Automatic priority fallback chain (`TD-01` tuned).
    #[default]
    Auto,
    /// Force DirectX 12 (`wgpu::Backends::DX12`).
    Dx12,
    /// Force Vulkan (`wgpu::Backends::VULKAN`).
    Vulkan,
    /// Force OpenGL (`wgpu::Backends::GL`).
    Gl,
}

/// Runtime configuration parsed from CLI flags and `%LOCALAPPDATA%\AeroWall`.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// Path to SQLite WAL database (`aerowall.db`).
    pub db_path: PathBuf,
    /// Directory for rolling daily log files.
    pub log_dir: PathBuf,
    /// Windows Named Pipe path for IPC server.
    pub pipe_name: String,
    /// Windows Named Mutex path for Single-Instance enforcement.
    pub mutex_name: String,
    /// Optional time-of-day override in hours (`0.0..=24.0`) for deterministic sky testing.
    pub time_override_hours: Option<f32>,
    /// Optional auto-shutdown timer in milliseconds for automated smoke tests.
    pub smoke_exit_after_ms: Option<u64>,
    /// Optional non-persisted weather preview override (`--weather-preview`).
    pub weather_preview: Option<WeatherPreview>,
    /// Optional non-persisted art style preview override (`--art-style-preview`).
    pub art_style_preview: Option<ArtStylePreview>,
    /// Preferred `wgpu` graphics backend (`auto|dx12|vulkan|gl`).
    pub graphics_backend: GraphicsBackendPreference,
    /// Disables Windows System Tray icon creation (useful for headless/CI smoke tests).
    pub no_tray: bool,
}

impl EngineConfig {
    /// Returns default `%LOCALAPPDATA%\AeroWall` base directory.
    #[must_use]
    pub fn default_app_data_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join("AeroWall")
    }

    /// Parses [`EngineConfig`] from `std::env::args()`.
    ///
    /// # Errors
    /// Returns an error if an unrecognized flag or invalid flag value is passed.
    pub fn from_env_args() -> anyhow::Result<Self> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse_args(&args)
    }

    /// Parses [`EngineConfig`] from a slice of CLI arguments (excluding binary name).
    ///
    /// # Errors
    /// Returns an error if a flag is missing its value or fails parsing.
    pub fn parse_args(args: &[String]) -> anyhow::Result<Self> {
        let base_dir = Self::default_app_data_dir();
        let mut config = Self {
            db_path: base_dir.join("aerowall.db"),
            log_dir: base_dir.join("logs"),
            pipe_name: DEFAULT_PIPE_NAME.to_owned(),
            mutex_name: DEFAULT_MUTEX_NAME.to_owned(),
            time_override_hours: None,
            smoke_exit_after_ms: None,
            weather_preview: None,
            art_style_preview: None,
            graphics_backend: GraphicsBackendPreference::Auto,
            no_tray: false,
        };

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--db-path" => {
                    let val = next_arg(args, &mut i, "--db-path")?;
                    config.db_path = PathBuf::from(val);
                }
                "--log-dir" => {
                    let val = next_arg(args, &mut i, "--log-dir")?;
                    config.log_dir = PathBuf::from(val);
                }
                "--pipe-name" => {
                    let val = next_arg(args, &mut i, "--pipe-name")?;
                    val.clone_into(&mut config.pipe_name);
                }
                "--mutex-name" => {
                    let val = next_arg(args, &mut i, "--mutex-name")?;
                    val.clone_into(&mut config.mutex_name);
                }
                "--time-override-hours" => {
                    let val = next_arg(args, &mut i, "--time-override-hours")?;
                    let hours: f32 = val
                        .parse()
                        .with_context(|| format!("invalid --time-override-hours '{val}'"))?;
                    if !hours.is_finite() || !(0.0..=24.0).contains(&hours) {
                        bail!("--time-override-hours must be within 0.0..=24.0 (got {hours})");
                    }
                    config.time_override_hours = Some(hours);
                }
                "--smoke-exit-after-ms" => {
                    let val = next_arg(args, &mut i, "--smoke-exit-after-ms")?;
                    let ms: u64 = val
                        .parse()
                        .with_context(|| format!("invalid --smoke-exit-after-ms '{val}'"))?;
                    config.smoke_exit_after_ms = Some(ms);
                }
                "--weather-preview" => {
                    let val = next_arg(args, &mut i, "--weather-preview")?;
                    config.weather_preview = Some(match val.to_ascii_lowercase().as_str() {
                        "clear" => WeatherPreview::Clear,
                        "cloudy" => WeatherPreview::Cloudy,
                        "rain" => WeatherPreview::Rain,
                        "snow" => WeatherPreview::Snow,
                        "storm" => WeatherPreview::Storm,
                        other => bail!(
                            "invalid --weather-preview '{other}' (expected clear|cloudy|rain|snow|storm)"
                        ),
                    });
                }
                "--art-style-preview" => {
                    let val = next_arg(args, &mut i, "--art-style-preview")?;
                    config.art_style_preview = Some(match val.to_ascii_lowercase().as_str() {
                        "minimal" => ArtStylePreview::Minimal,
                        "pixel" => ArtStylePreview::Pixel,
                        other => {
                            bail!("invalid --art-style-preview '{other}' (expected minimal|pixel)")
                        }
                    });
                }
                "--graphics-backend" => {
                    let val = next_arg(args, &mut i, "--graphics-backend")?;
                    config.graphics_backend = match val.to_ascii_lowercase().as_str() {
                        "auto" => GraphicsBackendPreference::Auto,
                        "dx12" => GraphicsBackendPreference::Dx12,
                        "vulkan" => GraphicsBackendPreference::Vulkan,
                        "gl" => GraphicsBackendPreference::Gl,
                        other => bail!(
                            "invalid --graphics-backend '{other}' (expected auto|dx12|vulkan|gl)"
                        ),
                    };
                }
                "--no-tray" => {
                    config.no_tray = true;
                }
                unknown => {
                    bail!("unrecognized CLI flag: '{unknown}'");
                }
            }
            i += 1;
        }

        Ok(config)
    }
}

fn next_arg<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> anyhow::Result<&'a str> {
    *idx += 1;
    args.get(*idx)
        .map(String::as_str)
        .with_context(|| format!("missing value for CLI flag {flag}"))
}
