//! Resolution-independent normalized widget coordinate & DPI layout math.
//!
//! Shared by both `aerowall-engine` and `aerowall-studio` to eliminate
//! DPI drift between the Transparent Edit Overlay and the rendered wallpaper
//! (`FR-WIDGET-02`, `TR-03`).

use crate::models::WidgetAnchor;

/// Insets in physical pixels reserved by OS chrome (e.g. Windows taskbar).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SafeInsets {
    /// Left inset in physical pixels.
    pub left: f32,
    /// Top inset in physical pixels.
    pub top: f32,
    /// Right inset in physical pixels.
    pub right: f32,
    /// Bottom inset in physical pixels (typically taskbar height).
    pub bottom: f32,
}

impl SafeInsets {
    /// Creates symmetric or explicit safe insets in physical pixels.
    #[must_use]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Scales logical-pixel insets into physical pixels by `dpi_scale`.
    #[must_use]
    pub fn from_logical(left: f32, top: f32, right: f32, bottom: f32, dpi_scale: f32) -> Self {
        let scale = dpi_scale.max(f32::EPSILON);
        Self {
            left: left * scale,
            top: top * scale,
            right: right * scale,
            bottom: bottom * scale,
        }
    }
}

/// Physical monitor geometry, DPI scale, and safe-area insets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorRect {
    /// Physical monitor width in pixels.
    pub width_px: f32,
    /// Physical monitor height in pixels.
    pub height_px: f32,
    /// Display DPI scaling factor (e.g. `1.0`, `1.25`, `1.5`).
    pub dpi_scale: f32,
    /// Non-drawable safe-area insets in physical pixels (e.g. taskbar).
    pub safe_insets: SafeInsets,
}

impl MonitorRect {
    /// Constructs a `MonitorRect` from physical pixel dimensions and DPI scale.
    #[must_use]
    pub const fn new(
        width_px: f32,
        height_px: f32,
        dpi_scale: f32,
        safe_insets: SafeInsets,
    ) -> Self {
        Self {
            width_px,
            height_px,
            dpi_scale,
            safe_insets,
        }
    }

    /// Converts a logical pixel dimension `(w, h)` into physical pixels for this monitor.
    #[must_use]
    pub fn logical_to_physical_size(&self, logical_size: (f32, f32)) -> (f32, f32) {
        let scale = self.dpi_scale.max(f32::EPSILON);
        (logical_size.0 * scale, logical_size.1 * scale)
    }

    /// Converts a physical pixel dimension `(w, h)` into logical pixels for this monitor.
    #[must_use]
    pub fn physical_to_logical_size(&self, physical_size: (f32, f32)) -> (f32, f32) {
        let scale = self.dpi_scale.max(f32::EPSILON);
        (physical_size.0 / scale, physical_size.1 / scale)
    }
}

/// Converts normalized anchor coordinates `(pos_x_pct, pos_y_pct)` in `[0.0, 1.0]`
/// into the widget's top-left physical pixel coordinates `(x_px, y_px)`.
#[must_use]
#[allow(clippy::similar_names)]
pub fn normalized_to_physical(
    pos_x_pct: f32,
    pos_y_pct: f32,
    widget_size_px: (f32, f32),
    anchor: WidgetAnchor,
    monitor: &MonitorRect,
) -> (f32, f32) {
    let (ax, ay) = anchor.factors();
    let x_px = pos_x_pct * monitor.width_px - ax * widget_size_px.0;
    let y_px = pos_y_pct * monitor.height_px - ay * widget_size_px.1;
    (x_px, y_px)
}

/// Converts a widget's top-left physical pixel coordinates `(x_px, y_px)` back
/// into normalized anchor coordinates `(pos_x_pct, pos_y_pct)`.
#[must_use]
#[allow(clippy::similar_names)]
pub fn physical_to_normalized(
    x_px: f32,
    y_px: f32,
    widget_size_px: (f32, f32),
    anchor: WidgetAnchor,
    monitor: &MonitorRect,
) -> (f32, f32) {
    let (ax, ay) = anchor.factors();
    let w = monitor.width_px.max(f32::EPSILON);
    let h = monitor.height_px.max(f32::EPSILON);
    let pos_x_pct = (x_px + ax * widget_size_px.0) / w;
    let pos_y_pct = (y_px + ay * widget_size_px.1) / h;
    (pos_x_pct, pos_y_pct)
}

/// Clamps a widget's top-left physical pixel position `(x_px, y_px)` so the
/// entire widget stays inside the monitor's safe work area (preventing negative
/// coordinates or taskbar overlap per `UC-03 A2`).
#[must_use]
pub fn clamp_to_safe_area(
    x_px: f32,
    y_px: f32,
    widget_size_px: (f32, f32),
    monitor: &MonitorRect,
) -> (f32, f32) {
    let min_x = monitor.safe_insets.left.max(0.0);
    let min_y = monitor.safe_insets.top.max(0.0);
    let max_x = (monitor.width_px - monitor.safe_insets.right.max(0.0) - widget_size_px.0.max(0.0))
        .max(min_x);
    let max_y =
        (monitor.height_px - monitor.safe_insets.bottom.max(0.0) - widget_size_px.1.max(0.0))
            .max(min_y);

    (x_px.clamp(min_x, max_x), y_px.clamp(min_y, max_y))
}

/// Snaps a normalized coordinate `pos_pct` to the nearest multiple of
/// `grid_step_pct` when within `threshold_pct`.
#[must_use]
pub fn snap_to_grid(pos_pct: f32, grid_step_pct: f32, threshold_pct: f32) -> f32 {
    if !grid_step_pct.is_finite() || grid_step_pct <= 0.0 || threshold_pct < 0.0 {
        return pos_pct.clamp(0.0, 1.0);
    }
    let nearest = (pos_pct / grid_step_pct).round() * grid_step_pct;
    if (pos_pct - nearest).abs() <= threshold_pct {
        nearest.clamp(0.0, 1.0)
    } else {
        pos_pct.clamp(0.0, 1.0)
    }
}

/// Result of horizontal/vertical center alignment guide detection (`0.5` snap).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CenterGuides {
    /// True when the widget snapped to the vertical center line (`x = 0.5`).
    pub vertical_center_active: bool,
    /// True when the widget snapped to the horizontal center line (`y = 0.5`).
    pub horizontal_center_active: bool,
    /// Resulting normalized X coordinate after optional center snapping.
    pub snapped_x_pct: f32,
    /// Resulting normalized Y coordinate after optional center snapping.
    pub snapped_y_pct: f32,
}

/// Detects whether `(pos_x_pct, pos_y_pct)` is within `threshold_pct` of the
/// monitor's horizontal or vertical center (`0.5`) and returns snapped values.
#[must_use]
#[allow(clippy::similar_names)]
pub fn detect_center_guides(pos_x_pct: f32, pos_y_pct: f32, threshold_pct: f32) -> CenterGuides {
    let thresh = threshold_pct.max(0.0);
    let vertical_center_active = (pos_x_pct - 0.5).abs() <= thresh;
    let horizontal_center_active = (pos_y_pct - 0.5).abs() <= thresh;
    CenterGuides {
        vertical_center_active,
        horizontal_center_active,
        snapped_x_pct: if vertical_center_active {
            0.5
        } else {
            pos_x_pct.clamp(0.0, 1.0)
        },
        snapped_y_pct: if horizontal_center_active {
            0.5
        } else {
            pos_y_pct.clamp(0.0, 1.0)
        },
    }
}
