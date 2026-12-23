//! `HiDPI` desktop widget typography renderer powered by `glyphon` + `cosmic-text`.
//!
//! Renders Sub-pass 2c inside `WallpaperSurfaceRenderer`'s native composite pass with:
//! - Shared `aerowall_core::layout` positioning & Safe-Area clamping (`TR-03`),
//! - Apple-inspired 3-layer Liquid Glass optical clock styling (`FEAT-1.1.0`),
//! - Zero-waste frame fingerprinting (skips `text_renderer.prepare()` completely on unchanged
//!   frames so steady-state 60 FPS rendering incurs zero CPU shaping or glyph uploads),
//! - Periodic `TextAtlas::trim()` to prevent GPU memory creep (`NFR-REL-01`).

use std::collections::{HashMap, HashSet};
use std::fmt;

use aerowall_core::layout::{MonitorRect, clamp_to_safe_area, normalized_to_physical};
use aerowall_core::models::{TextAlign, WidgetAnchor, WidgetLayout, WidgetType};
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct WidgetRenderFingerprint {
    widget_id: String,
    widget_type: WidgetType,
    shape_key: WidgetShapeKey,
    pos_x_bits: u32,
    pos_y_bits: u32,
    anchor: WidgetAnchor,
    color_hex: String,
    opacity_bits: u32,
    shadow_enabled: bool,
    shadow_color: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FramePrepareFingerprint {
    surface_width: u32,
    surface_height: u32,
    dpi_scale_bits: u32,
    safe_left_bits: u32,
    safe_top_bits: u32,
    safe_right_bits: u32,
    safe_bottom_bits: u32,
    widgets: Vec<WidgetRenderFingerprint>,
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
    pub(crate) has_segoe_variable_display: bool,
}

impl fmt::Debug for SharedTextResources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedTextResources")
            .field(
                "has_segoe_variable_display",
                &self.has_segoe_variable_display,
            )
            .finish_non_exhaustive()
    }
}

impl SharedTextResources {
    /// Discovers Windows system fonts once and creates the shared `glyphon::Cache`.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let font_system = FontSystem::new();
        let has_segoe_variable_display = font_system.db().faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("Segoe UI Variable Display"))
        });
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            gpu_cache: Cache::new(device),
            has_segoe_variable_display,
        }
    }
}

/// Per-surface `glyphon` GPU text atlas, viewport, and shaped buffer cache.
pub struct WidgetRenderer {
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    cache: HashMap<String, CachedWidgetEntry>,
    last_fingerprint: Option<FramePrepareFingerprint>,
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
            last_fingerprint: None,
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
        self.last_fingerprint = None;
        self.viewport.update(
            queue,
            Resolution {
                width: self.surface_width,
                height: self.surface_height,
            },
        );
    }

    /// Shapes dirty widgets, positions them via `aerowall_core::layout`, and prepares
    /// Liquid Glass / ambient-depth `TextArea`s — skipping `text_renderer.prepare()`
    /// completely on unchanged frames for zero steady-state CPU/GPU overhead.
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

        // Build lightweight frame fingerprint first to short-circuit unchanged steady-state frames.
        let mut widget_fps = Vec::with_capacity(widgets.len());
        for layout in widgets {
            if !layout.enabled {
                continue;
            }
            let formatted_text = format_widget_text(layout, ctx);
            widget_fps.push(WidgetRenderFingerprint {
                widget_id: layout.widget_id.clone(),
                widget_type: layout.widget_type,
                shape_key: WidgetShapeKey {
                    text: formatted_text,
                    font_family: layout.font_family.clone(),
                    font_size: layout.font_size,
                    font_weight: layout.font_weight,
                    text_align: layout.text_align,
                    dpi_scale_bits: dpi_scale.to_bits(),
                    max_width_px,
                },
                pos_x_bits: layout.pos_x_pct.to_bits(),
                pos_y_bits: layout.pos_y_pct.to_bits(),
                anchor: layout.anchor,
                color_hex: layout.color_hex.clone(),
                opacity_bits: layout.opacity.to_bits(),
                shadow_enabled: layout.shadow_enabled,
                shadow_color: layout.shadow_color.clone(),
            });
        }

        let frame_fp = FramePrepareFingerprint {
            surface_width: self.surface_width,
            surface_height: self.surface_height,
            dpi_scale_bits: dpi_scale.to_bits(),
            safe_left_bits: monitor_rect.safe_insets.left.to_bits(),
            safe_top_bits: monitor_rect.safe_insets.top.to_bits(),
            safe_right_bits: monitor_rect.safe_insets.right.to_bits(),
            safe_bottom_bits: monitor_rect.safe_insets.bottom.to_bits(),
            widgets: widget_fps,
        };

        if frame_fp.widgets.is_empty() {
            self.cache.clear();
            self.has_prepared_areas = false;
            self.last_fingerprint = Some(frame_fp);
            return;
        }

        if self.has_prepared_areas && self.last_fingerprint.as_ref() == Some(&frame_fp) {
            return;
        }

        let mut active_ids = HashSet::with_capacity(frame_fp.widgets.len());
        let mut draws: Vec<PreparedTextDraw> = Vec::with_capacity(frame_fp.widgets.len() * 4);
        let mut any_dirty = false;

        for (layout, wfp) in widgets
            .iter()
            .filter(|w| w.enabled)
            .zip(frame_fp.widgets.iter())
        {
            active_ids.insert(layout.widget_id.clone());

            let needs_reshape = self
                .cache
                .get(&layout.widget_id)
                .is_none_or(|entry| entry.key != wfp.shape_key);

            if needs_reshape {
                any_dirty = true;
                let physical_size = (f32::from(layout.font_size) * dpi_scale).clamp(12.0, 480.0);
                let line_height = physical_size * 1.18;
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

                let family = resolve_font_family(
                    &layout.font_family,
                    shared_text.has_segoe_variable_display,
                );

                let attrs = Attrs::new()
                    .family(family)
                    .weight(Weight(layout.font_weight));
                buffer.set_text(
                    &mut shared_text.font_system,
                    &wfp.shape_key.text,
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
                buffer.set_size(
                    &mut shared_text.font_system,
                    Some(measured_size_px.0.ceil() + 6.0),
                    Some(measured_size_px.1.ceil() + 6.0),
                );
                buffer.shape_until_scroll(&mut shared_text.font_system, false);

                self.cache.insert(
                    layout.widget_id.clone(),
                    CachedWidgetEntry {
                        key: wfp.shape_key.clone(),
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

            if layout.widget_type == WidgetType::Clock && layout.shadow_enabled {
                // Apple-inspired translucent Liquid Glass optical clock styling (FEAT-1.2.0):
                // 1. Soft Ambient Depth Shadow (crisp legibility over sunlit cloud tops)
                let ambient = parse_hex_rgba(&layout.shadow_color, layout.opacity * 0.22);
                draws.push(PreparedTextDraw {
                    widget_id: layout.widget_id.clone(),
                    left: clamped_x + 1.5 * dpi_scale,
                    top: clamped_y + 2.5 * dpi_scale,
                    color: Color::rgba(ambient[0], ambient[1], ambient[2], ambient[3]),
                });

                // 2. Crisp Top-Left Specular Glass Rim catching upper sky light
                let rim_tl = parse_hex_rgba("#FFFFFF", layout.opacity * 0.52);
                draws.push(PreparedTextDraw {
                    widget_id: layout.widget_id.clone(),
                    left: clamped_x - 1.2 * dpi_scale,
                    top: clamped_y - 1.2 * dpi_scale,
                    color: Color::rgba(rim_tl[0], rim_tl[1], rim_tl[2], rim_tl[3]),
                });

                // 3. Subtle Lower-Right Cool Glass Rim Reflection
                let rim_br = parse_hex_rgba("#C8DCF0", layout.opacity * 0.22);
                draws.push(PreparedTextDraw {
                    widget_id: layout.widget_id.clone(),
                    left: clamped_x + 1.0 * dpi_scale,
                    top: clamped_y + 1.0 * dpi_scale,
                    color: Color::rgba(rim_br[0], rim_br[1], rim_br[2], rim_br[3]),
                });

                // 4. Genuine Translucent Frosted Core (allows moving clouds to softly bleed through)
                let core = parse_hex_rgba(&layout.color_hex, layout.opacity * 0.62);
                draws.push(PreparedTextDraw {
                    widget_id: layout.widget_id.clone(),
                    left: clamped_x,
                    top: clamped_y,
                    color: Color::rgba(core[0], core[1], core[2], core[3]),
                });
            } else {
                // Refined subtle ambient shadow for Date / WeatherBadge (no harsh offset black)
                if layout.shadow_enabled {
                    let ambient = parse_hex_rgba(&layout.shadow_color, layout.opacity * 0.28);
                    draws.push(PreparedTextDraw {
                        widget_id: layout.widget_id.clone(),
                        left: clamped_x,
                        top: clamped_y + 1.1 * dpi_scale,
                        color: Color::rgba(ambient[0], ambient[1], ambient[2], ambient[3]),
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
        }

        // Remove stale entries for disabled/deleted widgets.
        self.cache.retain(|id, _| active_ids.contains(id));

        if draws.is_empty() {
            self.has_prepared_areas = false;
            self.last_fingerprint = Some(frame_fp);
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
            self.last_fingerprint = None;
            return;
        }

        self.has_prepared_areas = true;
        self.last_fingerprint = Some(frame_fp);
        self.prepare_count = self.prepare_count.wrapping_add(1);
        if any_dirty && self.prepare_count % ATLAS_TRIM_INTERVAL == 0 {
            self.atlas.trim();
        }
    }

    /// Returns `true` when at least one enabled widget is currently prepared for rendering.
    #[must_use]
    pub const fn has_prepared_areas(&self) -> bool {
        self.has_prepared_areas
    }

    /// Renders prepared widgets into an active `wgpu::RenderPass` (Sub-pass 2c).
    pub fn render<'pass>(&'pass self, pass: &mut wgpu::RenderPass<'pass>) {
        if !self.has_prepared_areas {
            return;
        }
        if let Err(err) = self.text_renderer.render(&self.atlas, &self.viewport, pass) {
            warn!("glyphon TextRenderer::render failed: {err}");
        }
    }
}

fn resolve_font_family(font_family: &str, has_segoe_variable_display: bool) -> Family<'_> {
    let trimmed = font_family.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("system")
        || trimmed.eq_ignore_ascii_case("default")
    {
        if has_segoe_variable_display {
            return Family::Name("Segoe UI Variable Display");
        }
        return Family::SansSerif;
    }
    if trimmed.eq_ignore_ascii_case("Segoe UI Variable Display") && !has_segoe_variable_display {
        return Family::Name("Segoe UI");
    }
    Family::Name(trimmed)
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
