//! Windows Desktop Shell integration (`Progman`/`WorkerW` Strategy Pattern, `TaskbarCreated`,
//! and static wallpaper restoration).

pub mod inspector;
pub mod strategy;

pub use inspector::DesktopHierarchy;
#[cfg(windows)]
pub use inspector::{inspect_desktop_hierarchy, spawn_workerw_via_progman};
pub use strategy::{
    AttachBackend, AttachedWallpaperState, LegacyWorkerWStrategy, WallpaperAttachStrategy,
    Win11_24H2RaisedDesktopStrategy, select_strategy,
};
#[cfg(windows)]
pub use strategy::{
    compute_wallpaper_styles, is_window_valid, refresh_windows_desktop_wallpaper,
    register_taskbar_created_message,
};
