//! Lightweight CLI configuration parser for `aerowall-studio`.

use std::path::PathBuf;

use aerowall_core::ipc::DEFAULT_PIPE_NAME;
use anyhow::{Context, bail};

/// Default Single-Instance mutex name for `aerowall-studio` (distinct from `aerowall-engine`).
pub const DEFAULT_STUDIO_MUTEX_NAME: &str = r"Local\AeroWall_Studio_SingleInstance_Mutex";

/// Runtime configuration parsed from CLI flags and `%LOCALAPPDATA%\AeroWall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioConfig {
    /// Path to shared SQLite WAL database (`aerowall.db`).
    pub db_path: PathBuf,
    /// Windows Named Pipe path for `aerowall-engine` IPC.
    pub pipe_name: String,
    /// Windows Named Mutex path for Studio Single-Instance enforcement.
    pub mutex_name: String,
    /// Opens Studio focused on the Widgets tab (will launch Transparent Edit Overlay in `TASK-4.2`).
    pub edit_layout: bool,
    /// Optional auto-close timer in milliseconds for automated UI smoke tests.
    pub smoke_exit_after_ms: Option<u64>,
}

impl StudioConfig {
    /// Returns default `%LOCALAPPDATA%\AeroWall` base directory.
    #[must_use]
    pub fn default_app_data_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join("AeroWall")
    }

    /// Parses [`StudioConfig`] from `std::env::args()`.
    ///
    /// # Errors
    /// Returns an error if an unrecognized flag or invalid flag value is passed.
    pub fn from_env_args() -> anyhow::Result<Self> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse_args(&args)
    }

    /// Parses [`StudioConfig`] from a slice of CLI arguments (excluding binary name).
    ///
    /// # Errors
    /// Returns an error if a flag is missing its value or fails parsing.
    pub fn parse_args(args: &[String]) -> anyhow::Result<Self> {
        let base_dir = Self::default_app_data_dir();
        let mut config = Self {
            db_path: base_dir.join("aerowall.db"),
            pipe_name: DEFAULT_PIPE_NAME.to_owned(),
            mutex_name: DEFAULT_STUDIO_MUTEX_NAME.to_owned(),
            edit_layout: false,
            smoke_exit_after_ms: None,
        };

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--db-path" => {
                    let val = next_arg(args, &mut i, "--db-path")?;
                    config.db_path = PathBuf::from(val);
                }
                "--pipe-name" => {
                    let val = next_arg(args, &mut i, "--pipe-name")?;
                    val.clone_into(&mut config.pipe_name);
                }
                "--mutex-name" => {
                    let val = next_arg(args, &mut i, "--mutex-name")?;
                    val.clone_into(&mut config.mutex_name);
                }
                "--edit-layout" => {
                    config.edit_layout = true;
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
