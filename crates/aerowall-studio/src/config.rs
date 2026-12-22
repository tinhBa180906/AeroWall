//! Lightweight CLI configuration parser for `aerowall-studio`.

use std::path::PathBuf;
use std::process::Command;

use aerowall_core::ipc::DEFAULT_PIPE_NAME;
use anyhow::{Context, bail};

/// Default Single-Instance mutex name for `aerowall-studio` Settings UI.
pub const DEFAULT_STUDIO_MUTEX_NAME: &str = r"Local\AeroWall_Studio_SingleInstance_Mutex";

/// Default Single-Instance mutex name for the Transparent Desktop Edit Overlay (`--edit-layout`).
pub const DEFAULT_OVERLAY_MUTEX_NAME: &str = r"Local\AeroWall_Overlay_SingleInstance_Mutex";

/// Runtime configuration parsed from CLI flags and `%LOCALAPPDATA%\AeroWall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioConfig {
    /// Path to shared SQLite WAL database (`aerowall.db`).
    pub db_path: PathBuf,
    /// Windows Named Pipe path for `aerowall-engine` IPC.
    pub pipe_name: String,
    /// Windows Named Mutex path for Single-Instance enforcement.
    pub mutex_name: String,
    /// Whether `--mutex-name` was explicitly supplied on the CLI.
    pub explicit_mutex_name: bool,
    /// Launches the borderless Transparent Desktop Edit Overlay instead of Settings UI.
    pub edit_layout: bool,
    /// Optional target monitor ID (`--monitor-id`) for monitor-targeted Edit Overlay.
    pub monitor_id: Option<String>,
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
            explicit_mutex_name: false,
            edit_layout: false,
            monitor_id: None,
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
                    config.explicit_mutex_name = true;
                }
                "--edit-layout" => {
                    config.edit_layout = true;
                }
                "--monitor-id" => {
                    let val = next_arg(args, &mut i, "--monitor-id")?;
                    config.monitor_id = Some(val.to_owned());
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

    /// Returns the effective Single-Instance mutex name:
    /// - Custom `--mutex-name` if explicitly passed;
    /// - [`DEFAULT_OVERLAY_MUTEX_NAME`] when `--edit-layout` is active;
    /// - [`DEFAULT_STUDIO_MUTEX_NAME`] for normal Studio Settings mode.
    #[must_use]
    pub fn effective_mutex_name(&self) -> &str {
        if self.explicit_mutex_name {
            &self.mutex_name
        } else if self.edit_layout {
            DEFAULT_OVERLAY_MUTEX_NAME
        } else {
            DEFAULT_STUDIO_MUTEX_NAME
        }
    }
}

/// Spawns `aerowall-studio.exe --edit-layout` propagating `--db-path`, `--pipe-name`,
/// and optional `--monitor-id`.
///
/// # Errors
/// Returns a human-readable error string if the current executable cannot be resolved or spawned.
pub fn spawn_edit_overlay_process(
    config: &StudioConfig,
    target_monitor_id: Option<&str>,
) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("failed resolving aerowall-studio executable path: {e}"))?;

    let mut cmd = Command::new(&exe);
    cmd.arg("--edit-layout")
        .arg("--db-path")
        .arg(&config.db_path)
        .arg("--pipe-name")
        .arg(&config.pipe_name);
    if let Some(mid) = target_monitor_id.filter(|s| !s.trim().is_empty()) {
        cmd.arg("--monitor-id").arg(mid);
    }

    cmd.spawn()
        .map_err(|e| format!("failed spawning Edit Overlay process: {e}"))?;

    Ok(())
}

fn next_arg<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> anyhow::Result<&'a str> {
    *idx += 1;
    args.get(*idx)
        .map(String::as_str)
        .with_context(|| format!("missing value for CLI flag {flag}"))
}
