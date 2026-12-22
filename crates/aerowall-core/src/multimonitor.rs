//! Pure, deterministic multi-monitor surface planning, topology fingerprinting,
//! and widget selection (`FR-SHELL-03`, `TR-03`).

use crate::layout::{MonitorRect, SafeInsets};
use crate::models::{MonitorProfile, MultiMonitorMode, WidgetLayout};

/// Canonical surface key used when [`MultiMonitorMode::Span`] combines all displays.
pub const SPAN_SURFACE_KEY: &str = "__SPAN__";

/// OS-agnostic physical monitor descriptor consumed by [`plan_surfaces`] and [`topology_fingerprint`].
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorDescriptor {
    /// Stable monitor identifier (e.g. `\\.\DISPLAY1`).
    pub monitor_id: String,
    /// Raw display device name.
    pub device_name: String,
    /// Virtual desktop left X coordinate in physical pixels (may be negative!).
    pub left: i32,
    /// Virtual desktop top Y coordinate in physical pixels (may be negative!).
    pub top: i32,
    /// Physical width in pixels.
    pub width: u32,
    /// Physical height in pixels.
    pub height: u32,
    /// Effective DPI scaling factor (e.g. `1.0`, `1.25`, `1.5`).
    pub dpi_scale: f32,
    /// Whether this monitor is the primary Windows display.
    pub is_primary: bool,
    /// Taskbar / docked work-area safe insets in physical pixels.
    pub work_area_insets: SafeInsets,
}

impl MonitorDescriptor {
    /// Converts this monitor descriptor into a [`MonitorRect`].
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn to_monitor_rect(&self) -> MonitorRect {
        MonitorRect::new(
            self.width.max(1) as f32,
            self.height.max(1) as f32,
            self.dpi_scale.max(0.5),
            self.work_area_insets,
        )
    }
}

/// Planned wallpaper surface target produced by [`plan_surfaces`].
#[derive(Debug, Clone, PartialEq)]
pub struct SurfacePlanEntry {
    /// Unique key identifying this surface (`monitor_id` or [`SPAN_SURFACE_KEY`]).
    pub surface_key: String,
    /// Monitor IDs covered by this surface (1 for `Independent`/`Clone`, N for `Span`).
    pub monitor_ids: Vec<String>,
    /// Virtual desktop left X coordinate in physical pixels.
    pub target_left: i32,
    /// Virtual desktop top Y coordinate in physical pixels.
    pub target_top: i32,
    /// Target physical width in pixels.
    pub target_width: u32,
    /// Target physical height in pixels.
    pub target_height: u32,
    /// Surface geometry, DPI scale, and safe insets for widget positioning.
    pub monitor_rect: MonitorRect,
    /// Resolved preset UUID to render on this surface.
    pub preset_id: String,
}

/// Computes the deterministic list of wallpaper surfaces to attach and render for
/// `mode` across `monitors`, resolving per-monitor preset overrides from `profiles`.
///
/// Properly handles negative virtual-desktop coordinates (e.g. a secondary monitor
/// positioned to the left of or above the primary display) and returns an empty `Vec`
/// if `monitors` is empty.
#[must_use]
pub fn plan_surfaces(
    mode: MultiMonitorMode,
    monitors: &[MonitorDescriptor],
    profiles: &[MonitorProfile],
    global_preset_id: &str,
) -> Vec<SurfacePlanEntry> {
    if monitors.is_empty() {
        return Vec::new();
    }

    match mode {
        MultiMonitorMode::Independent => monitors
            .iter()
            .map(|m| {
                let resolved_preset = profiles
                    .iter()
                    .find(|p| p.monitor_id == m.monitor_id)
                    .and_then(|p| p.active_preset_id.as_deref())
                    .filter(|id| !id.trim().is_empty())
                    .unwrap_or(global_preset_id);

                SurfacePlanEntry {
                    surface_key: m.monitor_id.clone(),
                    monitor_ids: vec![m.monitor_id.clone()],
                    target_left: m.left,
                    target_top: m.top,
                    target_width: m.width.max(1),
                    target_height: m.height.max(1),
                    monitor_rect: m.to_monitor_rect(),
                    preset_id: resolved_preset.to_owned(),
                }
            })
            .collect(),

        MultiMonitorMode::Clone => monitors
            .iter()
            .map(|m| SurfacePlanEntry {
                surface_key: m.monitor_id.clone(),
                monitor_ids: vec![m.monitor_id.clone()],
                target_left: m.left,
                target_top: m.top,
                target_width: m.width.max(1),
                target_height: m.height.max(1),
                monitor_rect: m.to_monitor_rect(),
                preset_id: global_preset_id.to_owned(),
            })
            .collect(),

        MultiMonitorMode::Span => {
            let mut min_left = i64::MAX;
            let mut min_top = i64::MAX;
            let mut max_right = i64::MIN;
            let mut max_bottom = i64::MIN;

            for m in monitors {
                let left = i64::from(m.left);
                let top = i64::from(m.top);
                let right = left.saturating_add(i64::from(m.width.max(1)));
                let bottom = top.saturating_add(i64::from(m.height.max(1)));
                min_left = min_left.min(left);
                min_top = min_top.min(top);
                max_right = max_right.max(right);
                max_bottom = max_bottom.max(bottom);
            }

            let primary = monitors
                .iter()
                .find(|m| m.is_primary)
                .unwrap_or(&monitors[0]);

            #[allow(clippy::cast_possible_truncation)]
            let target_left = min_left.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            #[allow(clippy::cast_possible_truncation)]
            let target_top = min_top.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let target_width = (max_right - min_left).clamp(1, i64::from(u32::MAX)) as u32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let target_height = (max_bottom - min_top).clamp(1, i64::from(u32::MAX)) as u32;

            #[allow(clippy::cast_precision_loss)]
            let monitor_rect = MonitorRect::new(
                target_width as f32,
                target_height as f32,
                primary.dpi_scale.max(0.5),
                primary.work_area_insets,
            );

            vec![SurfacePlanEntry {
                surface_key: SPAN_SURFACE_KEY.to_owned(),
                monitor_ids: monitors.iter().map(|m| m.monitor_id.clone()).collect(),
                target_left,
                target_top,
                target_width,
                target_height,
                monitor_rect,
                preset_id: global_preset_id.to_owned(),
            }]
        }
    }
}

/// Computes an order-independent canonical fingerprint of the connected display topology
/// (`monitor_id`, position, resolution, and DPI scale) for hot-plug / DPI change detection.
#[must_use]
pub fn topology_fingerprint(monitors: &[MonitorDescriptor]) -> String {
    let mut entries: Vec<String> = monitors
        .iter()
        .map(|m| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let dpi_millis = (m.dpi_scale.max(0.0) * 1000.0).round() as u32;
            format!(
                "{}@{},{}:{}x{}@{}",
                m.monitor_id, m.left, m.top, m.width, m.height, dpi_millis
            )
        })
        .collect();
    entries.sort();
    entries.join(";")
}

/// Returns widgets sorted deterministically for rendering on a target monitor surface.
///
/// In `AeroWall` ERD v1.3, each `Preset` owns its own `WidgetLayout` list (and in
/// `Independent` mode each monitor resolves its own `Preset`), so every monitor surface
/// receives its resolved preset's widgets cleanly without manual reconfiguration.
#[must_use]
pub fn select_widgets_for_monitor(
    widgets: &[WidgetLayout],
    _monitor_id: Option<&str>,
) -> Vec<WidgetLayout> {
    let mut selected = widgets.to_vec();
    selected.sort_by(|a, b| {
        a.widget_type
            .as_str()
            .cmp(b.widget_type.as_str())
            .then_with(|| a.widget_id.cmp(&b.widget_id))
    });
    selected
}
