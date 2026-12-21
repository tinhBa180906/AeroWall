//! Lightweight CLI configuration parser for `aerowall-engine`.

use std::path::PathBuf;

use aerowall_core::ipc::DEFAULT_PIPE_NAME;
use aerowall_win32::single_instance::DEFAULT_MUTEX_NAME;
use anyhow::{Context, bail};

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
    /// Optional time-of-day override in hours (`0.0..24.0`) for deterministic sky testing.
    pub time_override_hours: Option<f32>,
    /// Optional auto-shutdown timer in milliseconds for automated smoke tests.
    pub smoke_exit_after_ms: Option<u64>,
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
