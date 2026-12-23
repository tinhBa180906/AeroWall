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

use crate::config::GraphicsBackendPreference;
use crate::renderer::background::load_background_image;
use crate::renderer::transition::InterpolatedWeather;
use crate::renderer::widget_format::WidgetDataContext;
use crate::renderer::widgets::{SharedTextResources, WidgetRenderer};

/// Embedded WGSL source for Pass 1 (half-res volumetric sky + clouds + atmospheric haze).
pub const ATMOSPHERE_WGSL_SOURCE: &str = include_str!("shaders/atmosphere.wgsl");

/// Embedded WGSL source for Pass 2a (native-res bilinear upscale + dithering + native `CUSTOM_BG`).
pub const COMPOSITE_WGSL_SOURCE: &str = include_str!("shaders/composite.wgsl");

/// Embedded WGSL source for Pass 2b (`2,400`-capacity stateless GPU-instanced `DoF` rain/snow particles).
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
                0.14,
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
        // Stratified 3-layer depth distribution for cinematic Depth-of-Field:
        // ~60% far background, ~33% natural mid-ground, ~7% sparse foreground bokeh.
        let tier = next_unit();
        let u = next_unit();
        let depth = if tier < 0.60 {
            0.15 + u * 0.27
        } else if tier < 0.93 {
            0.42 + u * 0.36
        } else {
            0.78 + u * 0.22
        };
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

/// Computes perceptually balanced GPU particle instances for cinematic rain and snow rendering.
///
/// Retains the full `PARTICLE_COUNT = 2,400` GPU buffer capacity (`FR-RENDER-01`) while mapping
/// slider curves with `pow(intensity, 1.35)` so snow renders as an airy `~110..560` flake field
/// (eliminating polka-dot clutter) and rain renders as `~200..960` crisp velocity-aligned streaks.
#[must_use]
pub fn cinematic_particle_instance_count(
    rain_intensity: f32,
    snow_intensity: f32,
    density_scale: f32,
) -> u32 {
    let rain = rain_intensity.clamp(0.0, 1.0);
    let snow = snow_intensity.clamp(0.0, 1.0);
    let scale = density_scale.clamp(0.0, 1.0);
    if (rain < 0.005 && snow < 0.005) || scale <= 0.0 {
        return 0;
    }

    let rain_target = if rain >= 0.005 {
        200.0 + rain.powf(1.35) * 760.0
    } else {
        0.0
    };
    let snow_target = if snow >= 0.005 {
        110.0 + snow.powf(1.35) * 450.0
    } else {
        0.0
    };

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = ((rain_target + snow_target) * scale).round() as u32;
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

/// Single shared `wgpu` GPU device, pipelines, particle vertex buffer, and `glyphon`
/// font system reused across all monitor surfaces (prevents multiplying DX12/font RAM).
#[derive(Debug)]
pub struct SharedGpuContext {
    instance: wgpu::Instance,
    adapter_info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_format: wgpu::TextureFormat,
    alpha_mode: wgpu::CompositeAlphaMode,
    atmosphere_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    atmosphere_bgl: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,
    particle_bgl: wgpu::BindGroupLayout,
    particle_buffer: wgpu::Buffer,
    bg_sampler: wgpu::Sampler,
    fallback_bg_view: wgpu::TextureView,
    shared_text: SharedTextResources,
}

impl SharedGpuContext {
    /// Initializes the single `wgpu` context (`DX12 -> Vulkan -> GL`, `LowPower`,
    /// `MemoryHints::MemoryUsage`, `sRGB` surface, `2,400` particle seeds) and creates
    /// the first [`WallpaperSurfaceRenderer`] for `first_window`.
    ///
    /// # Errors
    /// Returns an error if no compatible GPU adapter or surface format is found.
    #[allow(clippy::too_many_lines)]
    pub fn new_with_first_surface(
        first_window: &Arc<Window>,
        backend_pref: GraphicsBackendPreference,
    ) -> anyhow::Result<(Self, WallpaperSurfaceRenderer)> {
        let (instance, surface, adapter) =
            create_instance_surface_and_adapter(first_window, backend_pref)?;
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

        let fallback_bg_view = create_rgba_texture_view(&device, &queue, 1, 1, &[0, 0, 0, 0]);

        let atmosphere_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aerowall-atmosphere-bgl"),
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

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aerowall-composite-bgl"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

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

        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aerowall-composite-wgsl"),
            source: wgpu::ShaderSource::Wgsl(COMPOSITE_WGSL_SOURCE.into()),
        });

        let composite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aerowall-composite-pl"),
            bind_group_layouts: &[&composite_bgl],
            push_constant_ranges: &[],
        });

        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aerowall-composite-pipeline"),
            layout: Some(&composite_pl),
            vertex: wgpu::VertexState {
                module: &composite_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &composite_shader,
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

        let shared_text = SharedTextResources::new(&device);
        let ctx = Self {
            instance,
            adapter_info,
            device,
            queue,
            surface_format: format,
            alpha_mode,
            atmosphere_pipeline,
            composite_pipeline,
            particle_pipeline,
            atmosphere_bgl,
            composite_bgl,
            particle_bgl,
            particle_buffer,
            bg_sampler,
            fallback_bg_view,
            shared_text,
        };

        let size = first_window.inner_size();
        let first_renderer = ctx.create_surface_renderer_from_surface(
            surface,
            size.width.max(1),
            size.height.max(1),
        );

        Ok((ctx, first_renderer))
    }

    /// Creates an additional per-monitor [`WallpaperSurfaceRenderer`] reusing this shared GPU device.
    ///
    /// # Errors
    /// Returns an error if `wgpu::Instance::create_surface` fails for `window`.
    pub fn create_surface_renderer(
        &self,
        window: &Arc<Window>,
    ) -> anyhow::Result<WallpaperSurfaceRenderer> {
        let surface = self
            .instance
            .create_surface(Arc::clone(window))
            .context("wgpu::Instance::create_surface failed for monitor window")?;
        let size = window.inner_size();
        Ok(self.create_surface_renderer_from_surface(
            surface,
            size.width.max(1),
            size.height.max(1),
        ))
    }

    fn create_surface_renderer_from_surface(
        &self,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> WallpaperSurfaceRenderer {
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: self.surface_format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: self.alpha_mode,
            view_formats: vec![],
            // Double-buffered DXGI flip-model pipelining prevents CPU/GPU lockstep stalls (ADR-018).
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&self.device, &config);

        let uniform_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aerowall-weather-uniforms"),
            size: std::mem::size_of::<WeatherUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (atmo_texture, atmo_view) = create_half_res_atmo_target(
            &self.device,
            self.surface_format,
            config.width,
            config.height,
        );

        let atmosphere_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aerowall-atmosphere-bg"),
            layout: &self.atmosphere_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let composite_bind_group = create_composite_bind_group(
            &self.device,
            &self.composite_bgl,
            &uniform_buffer,
            &atmo_view,
            &self.fallback_bg_view,
            &self.bg_sampler,
        );

        let particle_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aerowall-particle-bg"),
            layout: &self.particle_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let widgets = WidgetRenderer::new(
            &self.device,
            &self.queue,
            &self.shared_text,
            self.surface_format,
            width,
            height,
        );

        WallpaperSurfaceRenderer {
            surface,
            config,
            uniform_buffer,
            atmo_texture,
            atmo_view,
            atmosphere_bind_group,
            composite_bind_group,
            particle_bind_group,
            custom_bg_view: None,
            widgets,
            loaded_bg_path: None,
            bg_dimensions: (1, 1),
            has_custom_bg: false,
        }
    }

    /// Returns metadata for the selected GPU adapter and graphics backend.
    #[must_use]
    pub const fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Returns the configured swapchain surface texture format.
    #[must_use]
    pub const fn surface_format(&self) -> wgpu::TextureFormat {
        self.surface_format
    }
}

/// Per-surface `wgpu` swapchain, half-res atmospheric target, uniforms, custom background
/// binding, and `glyphon` widget pass.
#[derive(Debug)]
pub struct WallpaperSurfaceRenderer {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    uniform_buffer: wgpu::Buffer,
    #[allow(dead_code)]
    atmo_texture: wgpu::Texture,
    atmo_view: wgpu::TextureView,
    atmosphere_bind_group: wgpu::BindGroup,
    composite_bind_group: wgpu::BindGroup,
    particle_bind_group: wgpu::BindGroup,
    custom_bg_view: Option<wgpu::TextureView>,
    widgets: WidgetRenderer,
    loaded_bg_path: Option<String>,
    bg_dimensions: (u32, u32),
    has_custom_bg: bool,
}

impl WallpaperSurfaceRenderer {
    /// Synchronizes the bound `CUSTOM_BG` texture on demand when `art_style` or `bg_image_path` changes.
    pub fn sync_custom_background(
        &mut self,
        gpu: &SharedGpuContext,
        art_style: ArtStyle,
        bg_image_path: Option<&str>,
    ) {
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
                        &gpu.device,
                        &gpu.queue,
                        img.width,
                        img.height,
                        &img.rgba8,
                    );
                    self.composite_bind_group = create_composite_bind_group(
                        &gpu.device,
                        &gpu.composite_bgl,
                        &self.uniform_buffer,
                        &self.atmo_view,
                        &view,
                        &gpu.bg_sampler,
                    );
                    self.custom_bg_view = Some(view);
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

        self.custom_bg_view = None;
        self.composite_bind_group = create_composite_bind_group(
            &gpu.device,
            &gpu.composite_bgl,
            &self.uniform_buffer,
            &self.atmo_view,
            &gpu.fallback_bg_view,
            &gpu.bg_sampler,
        );
        self.bg_dimensions = (1, 1);
        self.has_custom_bg = false;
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

    /// Reconfigures the swapchain surface and half-res atmospheric render target after a resize.
    pub fn resize(&mut self, gpu: &SharedGpuContext, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&gpu.device, &self.config);
            let (atmo_texture, atmo_view) =
                create_half_res_atmo_target(&gpu.device, gpu.surface_format, width, height);
            let bg_view = self
                .custom_bg_view
                .as_ref()
                .unwrap_or(&gpu.fallback_bg_view);
            self.composite_bind_group = create_composite_bind_group(
                &gpu.device,
                &gpu.composite_bgl,
                &self.uniform_buffer,
                &atmo_view,
                bg_view,
                &gpu.bg_sampler,
            );
            self.atmo_texture = atmo_texture;
            self.atmo_view = atmo_view;
            self.widgets.resize(&gpu.queue, width, height);
        }
    }

    /// Reconfigures the swapchain surface with its current dimensions.
    pub fn reconfigure(&self, gpu: &SharedGpuContext) {
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Uploads `uniforms`, prepares `glyphon` widgets, and renders Pass 1 (atmosphere),
    /// Pass 2 (GPU-instanced particles), and Layer 3 (`HiDPI` widget typography) in a single pass.
    ///
    /// # Errors
    /// Propagates [`wgpu::SurfaceError`] so the event loop can recover cleanly.
    pub fn render(
        &mut self,
        gpu: &mut SharedGpuContext,
        uniforms: &WeatherUniforms,
        particle_density_scale: f32,
        widgets: &[WidgetLayout],
        widget_ctx: &WidgetDataContext,
        monitor_rect: &MonitorRect,
    ) -> Result<(), wgpu::SurfaceError> {
        gpu.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        self.widgets.prepare(
            &gpu.device,
            &gpu.queue,
            &mut gpu.shared_text,
            widgets,
            widget_ctx,
            monitor_rect,
        );

        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aerowall-weather-encoder"),
            });

        let active_particles = cinematic_particle_instance_count(
            uniforms.rain_intensity,
            uniforms.snow_intensity,
            particle_density_scale,
        );

        // Pass 1: Half-resolution (0.5x) atmospheric sky, volumetric clouds & haze (75% less iGPU cost)
        {
            let mut atmo_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aerowall-atmosphere-halfres-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.atmo_view,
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
            atmo_pass.set_pipeline(&gpu.atmosphere_pipeline);
            atmo_pass.set_bind_group(0, &self.atmosphere_bind_group, &[]);
            atmo_pass.draw(0..3, 0..1);
        }

        // Pass 2: Native-resolution composite + Depth-of-Field particles + HiDPI Liquid Glass widgets
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aerowall-native-composite-pass"),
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

            // Sub-pass 2a: 1-fetch bilinear upscale + 8-bit dithering + native CUSTOM_BG
            pass.set_pipeline(&gpu.composite_pipeline);
            pass.set_bind_group(0, &self.composite_bind_group, &[]);
            pass.draw(0..3, 0..1);

            // Sub-pass 2b: Stateless GPU-instanced Depth-of-Field rain/snow particles
            if active_particles > 0 {
                pass.set_pipeline(&gpu.particle_pipeline);
                pass.set_bind_group(0, &self.particle_bind_group, &[]);
                pass.set_vertex_buffer(0, gpu.particle_buffer.slice(..));
                pass.draw(0..6, 0..active_particles);
            }

            // Sub-pass 2c: HiDPI glyphon/cosmic-text Liquid Glass widgets
            self.widgets.render(&mut pass);
        }

        gpu.queue.submit(std::iter::once(encoder.finish()));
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

fn create_half_res_atmo_target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    surface_width: u32,
    surface_height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let atmo_w = (surface_width / 2).max(1);
    let atmo_h = (surface_height / 2).max(1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aerowall-atmosphere-halfres-rt"),
        size: wgpu::Extent3d {
            width: atmo_w,
            height: atmo_h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_composite_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    atmo_view: &wgpu::TextureView,
    bg_view: &wgpu::TextureView,
    linear_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aerowall-composite-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(atmo_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(bg_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
        ],
    })
}

fn create_instance_surface_and_adapter(
    window: &Arc<Window>,
    backend_pref: GraphicsBackendPreference,
) -> anyhow::Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    let backend_order: &[wgpu::Backends] = match backend_pref {
        // Empirical 24H2 desktop compositor verification (ADR-017): DX12 DXGI flip-model
        // composites natively under Windows 11 24H2 Progman (`WS_EX_NOREDIRECTIONBITMAP`),
        // whereas WGL (GL) and Vulkan WSI produced 0.0 pixel delta behind SHELLDLL_DefView.
        GraphicsBackendPreference::Auto => &[
            wgpu::Backends::DX12,
            wgpu::Backends::VULKAN,
            wgpu::Backends::GL,
        ],
        GraphicsBackendPreference::Dx12 => &[wgpu::Backends::DX12],
        GraphicsBackendPreference::Vulkan => &[wgpu::Backends::VULKAN],
        GraphicsBackendPreference::Gl => &[wgpu::Backends::GL],
    };

    for &backends in backend_order {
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
            return Ok((instance, surface, adapter));
        }
    }

    bail!("failed to find a compatible wgpu adapter for preference {backend_pref:?}")
}
