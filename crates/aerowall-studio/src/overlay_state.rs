//! Headless-testable state & `HiDPI` drag math for the Transparent Desktop Edit Overlay
//! (`UC-03`, `FR-WIDGET-02`, `TR-03`).
//!
//! Strictly reuses `aerowall_core::layout` so drag coordinates, Snap-to-Grid,
//! Center Alignment Guides, and Safe-Area clamping match `aerowall-engine` with zero DPI drift.

use std::path::Path;

use aerowall_core::db::Storage;
use aerowall_core::layout::{
    MonitorRect, clamp_to_safe_area, detect_center_guides, normalized_to_physical,
    physical_to_normalized, snap_to_grid,
};
use aerowall_core::models::{WidgetLayout, WidgetType};
use anyhow::Context;

/// Default normalized grid step (`5%` of monitor width/height).
pub const DEFAULT_GRID_STEP_PCT: f32 = 0.05;

/// Center alignment guide magnetic snap threshold (`1.5%` from `0.5`).
pub const CENTER_GUIDE_THRESHOLD_PCT: f32 = 0.015;

/// Headless-testable Transparent Edit Overlay session state.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct OverlayState {
    storage: Storage,
    /// Active preset UUID being edited.
    pub preset_id: String,
    /// Active preset `sky_tint` (`#RRGGBB`) for live WCAG contrast checks (`NFR-USE-01`).
    pub sky_tint_hex: String,
    /// Target monitor geometry, DPI scale, and taskbar `SafeInsets`.
    pub monitor_rect: MonitorRect,
    /// Target monitor identifier (e.g. `\\.\DISPLAY1`).
    pub monitor_id: String,
    /// Immutable backup snapshot of widgets before editing (for Cancel / Reset).
    pub original_widgets: Vec<WidgetLayout>,
    /// Working mutable widget layouts updated live during drag/toolbar edits.
    pub widgets: Vec<WidgetLayout>,
    /// Index of the currently selected widget inside `widgets`.
    pub selected_index: usize,
    /// Whether Snap-to-Grid & Center Alignment Guides are enabled by default.
    pub snap_to_grid: bool,
    /// Normalized grid spacing (`0.025`, `0.05`, or `0.10`).
    pub grid_step_pct: f32,
    /// Whether subtle grid overlay lines are drawn.
    pub show_grid: bool,
    /// True while the active drag snapped to vertical center (`X = 0.5`).
    pub active_center_x_guide: bool,
    /// True while the active drag snapped to horizontal center (`Y = 0.5`).
    pub active_center_y_guide: bool,
    /// True once `commit_save()` has persisted changes to SQLite.
    pub saved_committed: bool,
}

impl OverlayState {
    /// Opens SQLite WAL storage at `db_path` and loads the active preset's widgets.
    ///
    /// # Errors
    /// Returns an error if SQLite storage cannot be opened or contains no active preset.
    pub fn open(
        db_path: &Path,
        monitor_id: String,
        monitor_rect: MonitorRect,
    ) -> anyhow::Result<Self> {
        let storage = Storage::open(db_path).with_context(|| {
            format!("failed opening Overlay SQLite DB at {}", db_path.display())
        })?;
        Self::from_storage(storage, monitor_id, monitor_rect)
    }

    /// Creates an [`OverlayState`] from an already-opened [`Storage`] (supports in-memory tests).
    ///
    /// # Errors
    /// Returns an error if settings or active preset bundle cannot be loaded.
    pub fn from_storage(
        storage: Storage,
        monitor_id: String,
        monitor_rect: MonitorRect,
    ) -> anyhow::Result<Self> {
        let settings = storage.get_settings()?;
        let bundle = if let Some(ref active_id) = settings.active_preset_id
            && let Ok(b) = storage.get_preset_bundle(active_id)
        {
            b
        } else {
            let presets = storage.list_presets()?;
            let first = presets
                .first()
                .ok_or_else(|| anyhow::anyhow!("database contains zero presets"))?;
            storage.get_preset_bundle(&first.preset_id)?
        };

        let mut widgets = bundle.widgets;
        widgets.sort_by(|a, b| {
            a.widget_type
                .as_str()
                .cmp(b.widget_type.as_str())
                .then_with(|| a.widget_id.cmp(&b.widget_id))
        });

        Ok(Self {
            storage,
            preset_id: bundle.preset.preset_id,
            sky_tint_hex: bundle.weather_override.sky_tint,
            monitor_rect,
            monitor_id,
            original_widgets: widgets.clone(),
            widgets,
            selected_index: 0,
            snap_to_grid: true,
            grid_step_pct: DEFAULT_GRID_STEP_PCT,
            show_grid: true,
            active_center_x_guide: false,
            active_center_y_guide: false,
            saved_committed: false,
        })
    }

    /// Estimates a widget's bounding box in physical pixels proportional to its `HiDPI` font size.
    #[must_use]
    pub fn estimate_widget_physical_size(&self, widget: &WidgetLayout) -> (f32, f32) {
        let scale = self.monitor_rect.dpi_scale.max(f32::EPSILON);
        let phys_font = (f32::from(widget.font_size) * scale).clamp(12.0, 480.0);

        let raw_h = (phys_font * 1.32).max(28.0 * scale);
        let raw_w = match widget.widget_type {
            WidgetType::Clock => {
                if widget.show_seconds {
                    phys_font * 4.8
                } else {
                    phys_font * 3.4
                }
            }
            WidgetType::Date => phys_font * 9.5,
            WidgetType::WeatherBadge => phys_font * 8.5,
        }
        .max(90.0 * scale);

        let max_w = (self.monitor_rect.width_px
            - self.monitor_rect.safe_insets.left.max(0.0)
            - self.monitor_rect.safe_insets.right.max(0.0))
        .max(32.0);
        let max_h = (self.monitor_rect.height_px
            - self.monitor_rect.safe_insets.top.max(0.0)
            - self.monitor_rect.safe_insets.bottom.max(0.0))
        .max(24.0);

        (raw_w.min(max_w), raw_h.min(max_h))
    }

    /// Computes a widget's safe-area-clamped `egui` logical top-left `(x, y)` and size `(w, h)`
    /// using `aerowall_core::layout::{normalized_to_physical, clamp_to_safe_area}`.
    #[must_use]
    pub fn widget_logical_rect(&self, widget: &WidgetLayout) -> ([f32; 2], [f32; 2]) {
        let size_px = self.estimate_widget_physical_size(widget);
        let (raw_x, raw_y) = normalized_to_physical(
            widget.pos_x_pct,
            widget.pos_y_pct,
            size_px,
            widget.anchor,
            &self.monitor_rect,
        );
        let (clamped_x, clamped_y) = clamp_to_safe_area(raw_x, raw_y, size_px, &self.monitor_rect);
        let (lx, ly) = self
            .monitor_rect
            .physical_to_logical_size((clamped_x, clamped_y));
        let (lw, lh) = self.monitor_rect.physical_to_logical_size(size_px);
        ([lx, ly], [lw, lh])
    }

    /// Applies a logical-pixel drag delta to `widgets[widget_idx]` with Safe-Area clamping,
    /// optional Snap-to-Grid (`snap_to_grid || shift_held`), and Center Alignment Guides (`0.5` X/Y).
    ///
    /// Returns the updated [`WidgetLayout`] ready to dispatch via `IpcRequest::ApplyLiveWidgetLayout`.
    pub fn apply_drag_delta_logical(
        &mut self,
        widget_idx: usize,
        delta_logical: [f32; 2],
        shift_held: bool,
    ) -> Option<WidgetLayout> {
        let widget = self.widgets.get(widget_idx)?.clone();
        let size_px = self.estimate_widget_physical_size(&widget);

        let (cur_raw_x, cur_raw_y) = normalized_to_physical(
            widget.pos_x_pct,
            widget.pos_y_pct,
            size_px,
            widget.anchor,
            &self.monitor_rect,
        );
        let (cur_x, cur_y) = clamp_to_safe_area(cur_raw_x, cur_raw_y, size_px, &self.monitor_rect);

        let delta_px = self
            .monitor_rect
            .logical_to_physical_size((delta_logical[0], delta_logical[1]));
        let (moved_x, moved_y) = clamp_to_safe_area(
            cur_x + delta_px.0,
            cur_y + delta_px.1,
            size_px,
            &self.monitor_rect,
        );

        let (mut norm_x, mut norm_y) =
            physical_to_normalized(moved_x, moved_y, size_px, widget.anchor, &self.monitor_rect);

        if self.snap_to_grid || shift_held {
            let threshold = self.grid_step_pct * 0.35;
            norm_x = snap_to_grid(norm_x, self.grid_step_pct, threshold);
            norm_y = snap_to_grid(norm_y, self.grid_step_pct, threshold);

            let guides = detect_center_guides(norm_x, norm_y, CENTER_GUIDE_THRESHOLD_PCT);
            norm_x = guides.snapped_x_pct;
            norm_y = guides.snapped_y_pct;
            self.active_center_x_guide = guides.vertical_center_active;
            self.active_center_y_guide = guides.horizontal_center_active;
        } else {
            self.active_center_x_guide = false;
            self.active_center_y_guide = false;
        }

        // Re-clamp after snapping so widget can never overflow SafeInsets (UC-03 A2).
        let (snapped_px_x, snapped_px_y) =
            normalized_to_physical(norm_x, norm_y, size_px, widget.anchor, &self.monitor_rect);
        let (final_px_x, final_px_y) =
            clamp_to_safe_area(snapped_px_x, snapped_px_y, size_px, &self.monitor_rect);
        let (final_norm_x, final_norm_y) = physical_to_normalized(
            final_px_x,
            final_px_y,
            size_px,
            widget.anchor,
            &self.monitor_rect,
        );

        let slot = self.widgets.get_mut(widget_idx)?;
        slot.pos_x_pct = final_norm_x.clamp(0.0, 1.0);
        slot.pos_y_pct = final_norm_y.clamp(0.0, 1.0);
        Some(slot.clone())
    }

    /// Clears active center alignment guide highlights (called when drag ends).
    pub fn clear_active_guides(&mut self) {
        self.active_center_x_guide = false;
        self.active_center_y_guide = false;
    }

    /// Restores the currently selected widget back to its original pre-edit snapshot.
    pub fn reset_selected_to_original(&mut self) -> Option<WidgetLayout> {
        let orig = self.original_widgets.get(self.selected_index)?.clone();
        if let Some(slot) = self.widgets.get_mut(self.selected_index) {
            *slot = orig.clone();
            return Some(orig);
        }
        None
    }

    /// Restores all widgets back to their original pre-edit snapshot.
    pub fn reset_all_to_original(&mut self) {
        self.widgets.clone_from(&self.original_widgets);
        self.clear_active_guides();
    }

    /// Validates and persists all edited widgets to SQLite WAL (`UC-03` Step 5).
    ///
    /// # Errors
    /// Returns an error if any widget fails validation or SQLite write fails.
    pub fn commit_save(&mut self) -> anyhow::Result<()> {
        for widget in &self.widgets {
            widget.validate()?;
        }
        for widget in &self.widgets {
            self.storage.upsert_widget_layout(widget)?;
        }
        self.saved_committed = true;
        Ok(())
    }
}
