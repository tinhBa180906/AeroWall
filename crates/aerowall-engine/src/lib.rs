//! Library facade for `aerowall-engine` subsystems (enables clean integration tests).

#![forbid(unsafe_code)]

pub mod app;
pub mod config;
pub mod ipc_bridge;
pub mod logging;
pub mod renderer;
pub mod state;
pub mod time_guard;
pub mod tray;
pub mod watchdog_worker;
pub mod weather;
