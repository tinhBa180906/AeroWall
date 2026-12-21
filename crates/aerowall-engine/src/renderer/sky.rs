//! Two-pipeline single-pass `wgpu` Atmospheric Weather Renderer (`DX12 -> Vulkan -> GL`,
//! `LowPower`, `MemoryHints::MemoryUsage`, `sRGB`, `2,400` GPU-instanced particles).

use std::path::Path;
use std::sync::Arc;

use aerowall_core::layout::MonitorRect;
use aerowall_core::models::{ArtStyle, BgFitMode, WidgetLayout};
use aerowall_core::weather::compute_solar_day_progress;
use anyhow::{Context, bail};
use bytemuck::{Pod, Zeroable};
use chrono::{Local, Timelike};
use tracing::{info, warn};
use winit::window::Window;

use crate::renderer::background::load_background_image;
use crate::renderer::transition::InterpolatedWeather;
use crate::renderer::widget_format::WidgetDataContext;
use crate::renderer::widgets::WidgetRenderer;

/// Embedded WGSL source for Pass 1 (sky + FBM clouds + fog + storm + art styles + `CUSTOM_BG`).
pub const ATMOSPHERE_WGSL_SOURCE: &str = include_str!("shaders/atmosphere.wgsl");

/// Embedded WGSL source for Pass 2 (`2,400` stateless GPU-instanced rain/snow particles).
pub const PARTICLES_WGSL_SOURCE: &str = include_str!("shaders/particles.wgsl");

/// Maximum simultaneous GPU-instanced weather particles (`>= 2,000` per `FR-RENDER-01`).
pub const PARTICLE_COUNT: u32 = 2_400;

/// GPU uniform buffer shared by `atmosphere.wgsl` and `particles.wgsl` (80 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct WeatherUniforms {
    /// Monotonic animation time in seconds.
    pub time_seconds: f32,
    /// Normalized local solar day progress in `[0.0, 1.0)`.
    pub day_progress: f32,
    /// Cloud coverage density (`0.0..=1.0`).
    pub cloud_density: f32,
    /// Rain particle intensity (`0.0..=1.0`).
    pub rain_intensity: f32,
    /// Snow particle intensity (`0.0..=1.0`).
    pub snow_intensity: f32,
    /// Normalized wind speed (`0.0..=1.0`).
    pub wind_speed: f32,
    /// Wind slant angle in radians (`-45..=45` deg converted to radians).
    pub wind_angle_rad: f32,
    /// Atmospheric fog haze (`0.0..=1.0`).
    pub fog_level: f32,
    /// Linearized `sky_tint` RGB + blend strength in alpha channel.
    pub sky_tint: [f32; 4],
    /// Physical surface resolution `[width, height]`.
    pub resolution: [f32; 2],
    /// Loaded `CUSTOM_BG` texture dimensions `[width, height]`.
    pub bg_size: [f32; 2],
    /// `0 = MinimalAtmosphere`, `1 = PixelArt`, `2 = CustomBg`.
    pub art_style_id: u32,
    /// `0 = Fill`, `1 = Fit`, `2 = Center`.
    pub bg_fit_mode_id: u32,
    /// `1` if a valid `CUSTOM_BG` texture is bound, `0` otherwise.
    pub has_custom_bg: u32,
    /// Thunderstorm lightning accent intensity (`0.0..=1.0`).
    pub thunder_strength: f32,
}

impl WeatherUniforms {
    /// Builds [`WeatherUniforms`] from interpolated weather state and art/background settings.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        time_seconds: f32,
        day_progress: f32,
        weather: &InterpolatedWeather,
        width: u32,
        height: u32,
        bg_size: (u32, u32),
        art_style: ArtStyle,
        bg_fit_mode: BgFitMode,
        has_custom_bg: bool,
    ) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let resolution = [width.max(1) as f32, height.max(1) as f32];
        #[allow(clippy::cast_precision_loss)]
        let bg_dims = [bg_size.0.max(1) as f32, bg_size.1.max(1) as f32];

        let art_style_id = match art_style {
            ArtStyle::MinimalAtmosphere => 0,
            ArtStyle::PixelArt => 1,
            ArtStyle::CustomBg => 2,
        };
        let bg_fit_mode_id = match bg_fit_mode {
            BgFitMode::Fill => 0,
            BgFitMode::Fit => 1,
            BgFitMode::Center => 2,
        };

        Self {
            time_seconds,
            day_progress: day_progress.rem_euclid(1.0),
            cloud_density: weather.cloud_density.clamp(0.0, 1.0),
            rain_intensity: weather.rain_intensity.clamp(0.0, 1.0),
            snow_intensity: weather.snow_intensity.clamp(0.0, 1.0),
            wind_speed: weather.wind_speed.clamp(0.0, 1.0),
            wind_angle_rad: weather.wind_angle_deg.clamp(-45.0, 45.0).to_radians(),
            fog_level: weather.fog_level.clamp(0.0, 1.0),
            sky_tint: [
                weather.sky_tint_rgb[0],
                weather.sky_tint_rgb[1],
                weather.sky_tint_rgb[2],
                0.22,
            ],
            resolution,
            bg_size: bg_dims,
            art_style_id,
            bg_fit_mode_id,
            has_custom_bg: u32::from(has_custom_bg),
            thunder_strength: weather.thunder_strength.clamp(0.0, 1.0),
        }
    }
}

/// Static per-instance particle seed uploaded ONCE at startup (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ParticleSeed {
    /// Initial horizontal UV seed in `[0.0, 1.0)`.
    pub seed_x: f32,
    /// Initial vertical UV seed in `[0.0, 1.0)`.
    pub seed_y: f32,
    /// Parallax depth factor in `[0.15, 1.0]`.
    pub depth: f32,
    /// Sinusoidal sway phase in `[0.0, 2*PI)`.
    pub phase: f32,
}

/// Deterministically generates `count` evenly distributed [`ParticleSeed`]s using
/// a fast SplitMix-style PRNG (zero external RNG dependencies, reproducible across runs).
#[must_use]
pub fn generate_particle_seeds(count: u32) -> Vec<ParticleSeed> {
    let mut seeds = Vec::with_capacity(count as usize);
    let mut state: u64 = 0xAE0_0A11_2026_0001;

    let mut next_unit = || -> f32 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        #[allow(clippy::cast_precision_loss)]
        let frac = ((z >> 40) as f32) / 16_777_216.0;
        frac.clamp(0.0, 0.999_999)
    };

    for _ in 0..count {
        let seed_x = next_unit();
        let seed_y = next_unit();
        let depth = 0.15 + next_unit() * 0.85;
        let phase = next_unit() * std::f32::consts::TAU;
        seeds.push(ParticleSeed {
            seed_x,
            seed_y,
            depth,
            phase,
        });
    }
    seeds
}

/// Computes how many GPU particle instances to draw for the current rain/snow intensities.
///
/// Returns `0` when both intensities are below `0.005` so clear sunny frames skip the
/// particle draw call completely.
#[must_use]
pub fn active_particle_instance_count(rain_intensity: f32, snow_intensity: f32) -> u32 {
    active_particle_instance_count_scaled(rain_intensity, snow_intensity, 1.0)
}

/// Computes GPU particle instances with an additional density multiplier (e.g. `0.60` in `EcoMode`
/// for 40% reduction per `UC-05` Step 4).
#[must_use]
pub fn active_particle_instance_count_scaled(
    rain_intensity: f32,
    snow_intensity: f32,
    density_scale: f32,
) -> u32 {
    let combined = (rain_intensity.max(0.0) + snow_intensity.max(0.0)).clamp(0.0, 1.0);
    let scale = density_scale.clamp(0.0, 1.0);
    if combined < 0.005 || scale <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let count = (combined * scale * PARTICLE_COUNT as f32).round() as u32;
    count.clamp(1, PARTICLE_COUNT)
}

/// Computes normalized local time-of-day progress in `[0.0, 1.0)` from system clock
/// (anchored to real `sunrise`/`sunset` when available) or `--time-override-hours`.
#[must_use]
pub fn compute_day_progress(
    override_hours: Option<f32>,
    sunrise_minutes: Option<f32>,
    sunset_minutes: Option<f32>,
) -> f32 {
    if let Some(hours) = override_hours {
        return (hours.rem_euclid(24.0)) / 24.0;
    }
    let now = Local::now();
    #[allow(clippy::cast_precision_loss)]
    let local_minutes =
        (now.num_seconds_from_midnight() as f32 + now.nanosecond() as f32 * 1e-9) / 60.0;
    compute_solar_day_progress(local_minutes, sunrise_minutes, sunset_minutes)
}

/// Parses `#RRGGBB` into linear-space RGB `[0.0..=1.0]` for sRGB render targets.
#[must_use]
pub fn parse_hex_rgb_linear(hex: &str) -> [f32; 3] {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return [0.07, 0.28, 0.76];
    }
    let parse_channel = |slice: &str| -> f32 {
        let srgb = f32::from(u8::from_str_radix(slice, 16).unwrap_or(128)) / 255.0;
        srgb.powf(2.2)
    };
    [
        parse_channel(&hex[1..3]),
        parse_channel(&hex[3..5]),
        parse_channel(&hex[5..7]),
    ]
}

/// Two-pipeline single-pass `wgpu` weather renderer (`atmosphere.wgsl` + `particles.wgsl`).
#[derive(Debug)]
pub struct SkyRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter_info: wgpu::AdapterInfo,
    atmosphere_pipeline: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    particle_buffer: wgpu::Buffer,
    atmosphere_bgl: wgpu::BindGroupLayout,
    atmosphere_bind_group: wgpu::BindGroup,
    particle_bind_group: wgpu::BindGroup,
    bg_sampler: wgpu::Sampler,
    widgets: WidgetRenderer,
    loaded_bg_path: Option<String>,
    bg_dimensions: (u32, u32),
    has_custom_bg: bool,
}

impl SkyRenderer {
    /// Initializes `wgpu` with `DX12 -> Vulkan -> GL`, `LowPower`, `MemoryHints::MemoryUsage`,
    /// `sRGB` surface (`EC-03`), `desired_maximum_frame_latency = 1`, and `2,400` GPU particle seeds.
    ///
    /// # Errors
    /// Returns an error if no compatible GPU adapter or surface format is found.
    #[allow(clippy::too_many_lines)]
    pub fn new(window: &Arc<Window>) -> anyhow::Result<Self> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let (surface, adapter) = create_surface_and_adapter(window)?;
        let adapter_info = adapter.get_info();

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("aerowall-engine-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
            },
            None,
        ))
        .context("wgpu::Adapter::request_device failed")?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .context("wgpu surface reports zero supported texture formats")?;

        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Opaque);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aerowall-weather-uniforms"),
            size: std::mem::size_of::<WeatherUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let seeds = generate_particle_seeds(PARTICLE_COUNT);
        let seed_bytes = bytemuck::cast_slice(&seeds);
        let particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aerowall-particle-seeds"),
            size: seed_bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&particle_buffer, 0, seed_bytes);

        let bg_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aerowall-bg-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });

        let fallback_view = create_rgba_texture_view(&device, &queue, 1, 1, &[0, 0, 0, 0]);

        let atmosphere_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aerowall-atmosphere-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let atmosphere_bind_group = create_atmosphere_bind_group(
            &device,
            &atmosphere_bgl,
            &uniform_buffer,
            &fallback_view,
            &bg_sampler,
        );

        let particle_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aerowall-particle-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let particle_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aerowall-particle-bg"),
            layout: &particle_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let atmosphere_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aerowall-atmosphere-wgsl"),
            source: wgpu::ShaderSource::Wgsl(ATMOSPHERE_WGSL_SOURCE.into()),
        });

        let atmosphere_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aerowall-atmosphere-pl"),
            bind_group_layouts: &[&atmosphere_bgl],
            push_constant_ranges: &[],
        });

        let atmosphere_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aerowall-atmosphere-pipeline"),
            layout: Some(&atmosphere_pl),
            vertex: wgpu::VertexState {
                module: &atmosphere_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &atmosphere_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aerowall-particles-wgsl"),
            source: wgpu::ShaderSource::Wgsl(PARTICLES_WGSL_SOURCE.into()),
        });

        let particle_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aerowall-particles-pl"),
            bind_group_layouts: &[&particle_bgl],
            push_constant_ranges: &[],
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ParticleSeed>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 4,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        };

        let particle_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aerowall-particles-pipeline"),
            layout: Some(&particle_pl),
            vertex: wgpu::VertexState {
                module: &particle_shader,
                entry_point: Some("vs_main"),
                buffers: &[instance_layout],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &particle_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let widgets = WidgetRenderer::new(&device, &queue, format, width, height);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            adapter_info,
            atmosphere_pipeline,
            particle_pipeline,
            uniform_buffer,
            particle_buffer,
            atmosphere_bgl,
            atmosphere_bind_group,
            particle_bind_group,
            bg_sampler,
            widgets,
            loaded_bg_path: None,
            bg_dimensions: (1, 1),
            has_custom_bg: false,
        })
    }

    /// Synchronizes the bound `CUSTOM_BG` texture on demand when `art_style` or `bg_image_path` changes.
    ///
    /// Falls back gracefully to the `1x1` fallback texture if the file is missing or corrupt.
    pub fn sync_custom_background(&mut self, art_style: ArtStyle, bg_image_path: Option<&str>) {
        let desired_path = if art_style == ArtStyle::CustomBg {
            bg_image_path.map(str::to_owned)
        } else {
            None
        };

        if desired_path == self.loaded_bg_path {
            return;
        }
        self.loaded_bg_path.clone_from(&desired_path);

        if let Some(ref path_str) = desired_path {
            match load_background_image(Path::new(path_str)) {
                Ok(img) => {
                    let view = create_rgba_texture_view(
                        &self.device,
                        &self.queue,
                        img.width,
                        img.height,
                        &img.rgba8,
                    );
                    self.atmosphere_bind_group = create_atmosphere_bind_group(
                        &self.device,
                        &self.atmosphere_bgl,
                        &self.uniform_buffer,
                        &view,
                        &self.bg_sampler,
                    );
                    self.bg_dimensions = (img.width, img.height);
                    self.has_custom_bg = true;
                    info!(
                        path = %path_str,
                        width = img.width,
                        height = img.height,
                        "loaded custom background texture"
                    );
                    return;
                }
                Err(err) => {
                    warn!(
                        path = %path_str,
                        "failed loading custom background image ({err}); falling back to procedural sky"
                    );
                }
            }
        }

        let fallback_view =
            create_rgba_texture_view(&self.device, &self.queue, 1, 1, &[0, 0, 0, 0]);
        self.atmosphere_bind_group = create_atmosphere_bind_group(
            &self.device,
            &self.atmosphere_bgl,
            &self.uniform_buffer,
            &fallback_view,
            &self.bg_sampler,
        );
        self.bg_dimensions = (1, 1);
        self.has_custom_bg = false;
    }

    /// Returns metadata for the selected GPU adapter and graphics backend.
    #[must_use]
    pub const fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Returns the configured swapchain surface texture format.
    #[must_use]
    pub const fn surface_format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// Returns the current configured surface dimensions `(width, height)`.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Returns `(bg_width, bg_height)` and whether a valid custom background texture is bound.
    #[must_use]
    pub const fn background_state(&self) -> ((u32, u32), bool) {
        (self.bg_dimensions, self.has_custom_bg)
    }

    /// Reconfigures the swapchain surface after a resize or `SurfaceError::Lost`/`Outdated`.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.widgets.resize(&self.queue, width, height);
        }
    }

    /// Reconfigures the swapchain surface with its current dimensions.
    pub fn reconfigure(&self) {
        self.surface.configure(&self.device, &self.config);
    }

    /// Uploads `uniforms`, prepares `glyphon` widgets, and renders Pass 1 (atmosphere),
    /// Pass 2 (GPU-instanced particles), and Layer 3 (`HiDPI` widget typography) in a single pass.
    ///
    /// # Errors
    /// Propagates [`wgpu::SurfaceError`] so the event loop can recover cleanly.
    pub fn render(
        &mut self,
        uniforms: &WeatherUniforms,
        particle_density_scale: f32,
        widgets: &[WidgetLayout],
        widget_ctx: &WidgetDataContext,
        monitor_rect: &MonitorRect,
    ) -> Result<(), wgpu::SurfaceError> {
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        self.widgets
            .prepare(&self.device, &self.queue, widgets, widget_ctx, monitor_rect);

        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aerowall-weather-encoder"),
            });

        let active_particles = active_particle_instance_count_scaled(
            uniforms.rain_intensity,
            uniforms.snow_intensity,
            particle_density_scale,
        );

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aerowall-weather-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Pass 1: Full-screen sky + FBM clouds + fog + storm + CUSTOM_BG
            pass.set_pipeline(&self.atmosphere_pipeline);
            pass.set_bind_group(0, &self.atmosphere_bind_group, &[]);
            pass.draw(0..3, 0..1);

            // Pass 2: Stateless GPU-instanced rain/snow particles (0 CPU per-frame sim)
            if active_particles > 0 {
                pass.set_pipeline(&self.particle_pipeline);
                pass.set_bind_group(0, &self.particle_bind_group, &[]);
                pass.set_vertex_buffer(0, self.particle_buffer.slice(..));
                pass.draw(0..6, 0..active_particles);
            }

            // Layer 3: HiDPI glyphon/cosmic-text desktop widgets + Drop Shadow
            self.widgets.render(&mut pass);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn create_rgba_texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba8: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aerowall-custom-bg-texture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba8,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: Some(size.height),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_atmosphere_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    bg_view: &wgpu::TextureView,
    bg_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aerowall-atmosphere-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(bg_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(bg_sampler),
            },
        ],
    })
}

fn create_surface_and_adapter(
    window: &Arc<Window>,
) -> anyhow::Result<(wgpu::Surface<'static>, wgpu::Adapter)> {
    let backend_order = [
        wgpu::Backends::DX12,
        wgpu::Backends::VULKAN,
        wgpu::Backends::GL,
    ];

    for backends in backend_order {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::default()
        });
        let Ok(surface) = instance.create_surface(Arc::clone(window)) else {
            continue;
        };
        if let Some(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            }))
        {
            return Ok((surface, adapter));
        }
    }

    bail!("failed to find a compatible wgpu adapter across DX12, Vulkan, and GL backends")
}
