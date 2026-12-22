//! `HiDPI` desktop widget typography renderer powered by `glyphon` + `cosmic-text`.
//!
//! Renders Layer 3 inside `SkyRenderer`'s existing single `wgpu::RenderPass`
//! with shared `aerowall_core::layout` positioning, Safe-Area clamping,
//! Drop Shadows, dirty-check shaping cache, and periodic `TextAtlas::trim()`.

use std::collections::{HashMap, HashSet};
use std::fmt;

use aerowall_core::layout::{MonitorRect, clamp_to_safe_area, normalized_to_physical};
use aerowall_core::models::{TextAlign, WidgetLayout};
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight, cosmic_text::Align,
};
use tracing::warn;

use crate::renderer::widget_format::{WidgetDataContext, format_widget_text, parse_hex_rgba};

const ATLAS_TRIM_INTERVAL: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
struct WidgetShapeKey {
    text: String,
    font_family: String,
    font_size: u16,
    font_weight: u16,
    text_align: TextAlign,
    dpi_scale_bits: u32,
    max_width_px: u32,
}

struct CachedWidgetEntry {
    key: WidgetShapeKey,
    buffer: Buffer,
    measured_size_px: (f32, f32),
}

struct PreparedTextDraw {
    widget_id: String,
    left: f32,
    top: f32,
    color: Color,
}

/// Shared `glyphon` / `cosmic-text` font discovery and rasterizer cache owned ONCE by
/// `SharedGpuContext` and reused across all monitor surfaces (prevents multiplying font RAM).
pub struct SharedTextResources {
    pub(crate) font_system: FontSystem,
    pub(crate) swash_cache: SwashCache,
    pub(crate) gpu_cache: Cache,
}

impl fmt::Debug for SharedTextResources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedTextResources")
            .finish_non_exhaustive()
    }
}

impl SharedTextResources {
    /// Discovers Windows system fonts once and creates the shared `glyphon::Cache`.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
            gpu_cache: Cache::new(device),
        }
    }
}

/// Per-surface `glyphon` GPU text atlas, viewport, and shaped buffer cache.
pub struct WidgetRenderer {
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    cache: HashMap<String, CachedWidgetEntry>,
    prepare_count: u64,
    surface_width: u32,
    surface_height: u32,
    has_prepared_areas: bool,
}

impl fmt::Debug for WidgetRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WidgetRenderer")
            .field("cached_widgets", &self.cache.len())
            .field("surface_width", &self.surface_width)
            .field("surface_height", &self.surface_height)
            .finish_non_exhaustive()
    }
}

impl WidgetRenderer {
    /// Creates per-surface `glyphon` viewport/atlas/renderer reusing [`SharedTextResources`].
    #[must_use]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared_text: &SharedTextResources,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let mut viewport = Viewport::new(device, &shared_text.gpu_cache);
        viewport.update(
            queue,
            Resolution {
                width: width.max(1),
                height: height.max(1),
            },
        );
        let mut atlas = TextAtlas::new(device, queue, &shared_text.gpu_cache, surface_format);
        let text_renderer =
            TextRenderer::new(&mut atlas, device, wgpu::MultisampleState::default(), None);

        Self {
            viewport,
            atlas,
            text_renderer,
            cache: HashMap::new(),
            prepare_count: 0,
            surface_width: width.max(1),
            surface_height: height.max(1),
            has_prepared_areas: false,
        }
    }

    /// Updates `glyphon::Viewport` resolution without recreating font/atlas resources.
    pub fn resize(&mut self, queue: &wgpu::Queue, width: u32, height: u32) {
        self.surface_width = width.max(1);
        self.surface_height = height.max(1);
        self.viewport.update(
            queue,
            Resolution {
                width: self.surface_width,
                height: self.surface_height,
            },
        );
    }

    /// Shapes dirty widgets, positions them via `aerowall_core::layout`, and prepares
    /// foreground + Drop Shadow `TextArea`s for the upcoming render pass.
    #[allow(clippy::too_many_lines)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared_text: &mut SharedTextResources,
        widgets: &[WidgetLayout],
        ctx: &WidgetDataContext,
        monitor_rect: &MonitorRect,
    ) {
        let dpi_scale = monitor_rect.dpi_scale.max(0.5);
        #[allow(clippy::cast_precision_loss)]
        let max_width_f32 = (self.surface_width as f32 * 0.92).max(64.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let max_width_px = max_width_f32.round() as u32;

        let mut active_ids = HashSet::with_capacity(widgets.len());
        let mut draws: Vec<PreparedTextDraw> = Vec::with_capacity(widgets.len() * 2);
        let mut any_dirty = false;

        for layout in widgets {
            if !layout.enabled {
                continue;
            }
            active_ids.insert(layout.widget_id.clone());

            let formatted_text = format_widget_text(layout, ctx);
            let shape_key = WidgetShapeKey {
                text: formatted_text,
                font_family: layout.font_family.clone(),
                font_size: layout.font_size,
                font_weight: layout.font_weight,
                text_align: layout.text_align,
                dpi_scale_bits: dpi_scale.to_bits(),
                max_width_px,
            };

            let needs_reshape = self
                .cache
                .get(&layout.widget_id)
                .is_none_or(|entry| entry.key != shape_key);

            if needs_reshape {
                any_dirty = true;
                let physical_size = (f32::from(layout.font_size) * dpi_scale).clamp(12.0, 480.0);
                let line_height = physical_size * 1.25;
                let mut buffer = Buffer::new(
                    &mut shared_text.font_system,
                    Metrics::new(physical_size, line_height),
                );
                #[allow(clippy::cast_precision_loss)]
                buffer.set_size(
                    &mut shared_text.font_system,
                    Some(max_width_f32),
                    Some(self.surface_height as f32),
                );

                let family_trimmed = layout.font_family.trim();
                let family = if family_trimmed.is_empty()
                    || family_trimmed.eq_ignore_ascii_case("system")
                    || family_trimmed.eq_ignore_ascii_case("default")
                {
                    Family::SansSerif
                } else {
                    Family::Name(family_trimmed)
                };

                let attrs = Attrs::new()
                    .family(family)
                    .weight(Weight(layout.font_weight));
                buffer.set_text(
                    &mut shared_text.font_system,
                    &shape_key.text,
                    attrs,
                    Shaping::Advanced,
                );

                let align = match layout.text_align {
                    TextAlign::Left => Align::Left,
                    TextAlign::Center => Align::Center,
                    TextAlign::Right => Align::Right,
                };
                for line in &mut buffer.lines {
                    line.set_align(Some(align));
                }
                buffer.shape_until_scroll(&mut shared_text.font_system, false);

                let measured_size_px = measure_buffer_bounds(&buffer, line_height);
                // Re-constrain width to measured_w so alignment inside the widget box is exact
                // and coordinates align cleanly with `normalized_to_physical`.
                buffer.set_size(
                    &mut shared_text.font_system,
                    Some(measured_size_px.0.ceil() + 4.0),
                    Some(measured_size_px.1.ceil() + 4.0),
                );
                buffer.shape_until_scroll(&mut shared_text.font_system, false);

                self.cache.insert(
                    layout.widget_id.clone(),
                    CachedWidgetEntry {
                        key: shape_key,
                        buffer,
                        measured_size_px,
                    },
                );
            }

            let Some(entry) = self.cache.get(&layout.widget_id) else {
                continue;
            };

            let (raw_x, raw_y) = normalized_to_physical(
                layout.pos_x_pct,
                layout.pos_y_pct,
                entry.measured_size_px,
                layout.anchor,
                monitor_rect,
            );
            let (clamped_x, clamped_y) =
                clamp_to_safe_area(raw_x, raw_y, entry.measured_size_px, monitor_rect);

            if layout.shadow_enabled {
                let shadow_rgba = parse_hex_rgba(&layout.shadow_color, layout.opacity * 0.65);
                let offset = 2.0 * dpi_scale;
                draws.push(PreparedTextDraw {
                    widget_id: layout.widget_id.clone(),
                    left: clamped_x + offset,
                    top: clamped_y + offset,
                    color: Color::rgba(
                        shadow_rgba[0],
                        shadow_rgba[1],
                        shadow_rgba[2],
                        shadow_rgba[3],
                    ),
                });
            }

            let fg_rgba = parse_hex_rgba(&layout.color_hex, layout.opacity);
            draws.push(PreparedTextDraw {
                widget_id: layout.widget_id.clone(),
                left: clamped_x,
                top: clamped_y,
                color: Color::rgba(fg_rgba[0], fg_rgba[1], fg_rgba[2], fg_rgba[3]),
            });
        }

        // Remove stale entries for disabled/deleted widgets.
        self.cache.retain(|id, _| active_ids.contains(id));

        if draws.is_empty() {
            self.has_prepared_areas = false;
            return;
        }

        #[allow(clippy::cast_possible_wrap)]
        let bounds = TextBounds {
            left: 0,
            top: 0,
            right: self.surface_width as i32,
            bottom: self.surface_height as i32,
        };

        let text_areas: Vec<TextArea<'_>> = draws
            .iter()
            .filter_map(|draw| {
                let entry = self.cache.get(&draw.widget_id)?;
                Some(TextArea {
                    buffer: &entry.buffer,
                    left: draw.left,
                    top: draw.top,
                    scale: 1.0,
                    bounds,
                    default_color: draw.color,
                    custom_glyphs: &[],
                })
            })
            .collect();

        if let Err(err) = self.text_renderer.prepare(
            device,
            queue,
            &mut shared_text.font_system,
            &mut self.atlas,
            &self.viewport,
            text_areas,
            &mut shared_text.swash_cache,
        ) {
            warn!("glyphon TextRenderer::prepare failed (skipping widget layer): {err}");
            self.has_prepared_areas = false;
            return;
        }

        self.has_prepared_areas = true;
        self.prepare_count = self.prepare_count.wrapping_add(1);
        if any_dirty && self.prepare_count % ATLAS_TRIM_INTERVAL == 0 {
            self.atlas.trim();
        }
    }

    /// Renders prepared widgets into an active `wgpu::RenderPass` (Layer 3).
    pub fn render<'pass>(&'pass self, pass: &mut wgpu::RenderPass<'pass>) {
        if !self.has_prepared_areas {
            return;
        }
        if let Err(err) = self.text_renderer.render(&self.atlas, &self.viewport, pass) {
            warn!("glyphon TextRenderer::render failed: {err}");
        }
    }
}

fn measure_buffer_bounds(buffer: &Buffer, fallback_line_height: f32) -> (f32, f32) {
    let mut max_w = 0.0_f32;
    let mut max_h = 0.0_f32;
    for run in buffer.layout_runs() {
        max_w = max_w.max(run.line_w);
        max_h = max_h.max(run.line_top + run.line_height);
    }
    (max_w.max(1.0), max_h.max(fallback_line_height))
}
