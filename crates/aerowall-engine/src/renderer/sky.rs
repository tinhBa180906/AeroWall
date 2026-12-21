//! `wgpu` Atmospheric Sky Gradient renderer (`DX12 -> Vulkan -> DX11`, `LowPower`, `sRGB`).

use std::sync::Arc;

use aerowall_core::weather::{ResolvedWeatherParams, compute_solar_day_progress};
use anyhow::{Context, bail};
use bytemuck::{Pod, Zeroable};
use chrono::{Local, Timelike};
use winit::window::Window;

/// Embedded WGSL source for the Phase 1 Minimalist Atmospheric sky shader.
pub const SKY_WGSL_SOURCE: &str = include_str!("shaders/sky.wgsl");

/// GPU uniform buffer matching `SkyUniforms` in `shaders/sky.wgsl` (48 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct SkyUniforms {
    /// Monotonic animation time in seconds.
    pub time_seconds: f32,
    /// Normalized local solar day progress in `[0.0, 1.0)`.
    pub day_progress: f32,
    /// Cloud coverage density (`0.0..=1.0`).
    pub cloud_density: f32,
    /// Atmospheric fog haze (`0.0..=1.0`).
    pub fog_level: f32,
    /// Linearized `sky_tint` RGB + blend strength in alpha channel.
    pub sky_tint: [f32; 4],
    /// Surface physical resolution `[width, height]`.
    pub resolution: [f32; 2],
    /// 16-byte alignment padding.
    _pad: [f32; 2],
}

impl SkyUniforms {
    /// Builds [`SkyUniforms`] from monotonic time, unified [`ResolvedWeatherParams`],
    /// day progress, and physical surface resolution.
    #[must_use]
    pub fn build(
        time_seconds: f32,
        day_progress: f32,
        weather: &ResolvedWeatherParams,
        width: u32,
        height: u32,
    ) -> Self {
        let rgb = parse_hex_rgb_linear(&weather.sky_tint);
        #[allow(clippy::cast_precision_loss)]
        let resolution = [width.max(1) as f32, height.max(1) as f32];
        Self {
            time_seconds,
            day_progress: day_progress.rem_euclid(1.0),
            cloud_density: weather.cloud_density.clamp(0.0, 1.0),
            fog_level: weather.fog_level.clamp(0.0, 1.0),
            sky_tint: [rgb[0], rgb[1], rgb[2], 0.22],
            resolution,
            _pad: [0.0, 0.0],
        }
    }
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
        return [0.07, 0.28, 0.76]; // Fallback atmospheric sky blue
    }
    let parse_channel = |slice: &str| -> f32 {
        let srgb = f32::from(u8::from_str_radix(slice, 16).unwrap_or(128)) / 255.0;
        // Approximate sRGB -> linear conversion
        srgb.powf(2.2)
    };
    [
        parse_channel(&hex[1..3]),
        parse_channel(&hex[3..5]),
        parse_channel(&hex[5..7]),
    ]
}

/// `wgpu` sky renderer bound to a `winit` wallpaper window.
#[derive(Debug)]
pub struct SkyRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter_info: wgpu::AdapterInfo,
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl SkyRenderer {
    /// Initializes `wgpu` with backend priority `DX12 -> Vulkan -> DX11`, `LowPower`
    /// adapter selection, `sRGB` surface format (`EC-03`), and `PresentMode::Fifo`.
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
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aerowall-sky-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SKY_WGSL_SOURCE.into()),
        });

        let initial_uniforms =
            SkyUniforms::build(0.0, 0.5, &ResolvedWeatherParams::default(), width, height);
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aerowall-sky-uniforms"),
            size: std::mem::size_of::<SkyUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(&initial_uniforms));

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aerowall-sky-bgl"),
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

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aerowall-sky-bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aerowall-sky-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aerowall-sky-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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

        Ok(Self {
            surface,
            device,
            queue,
            config,
            adapter_info,
            pipeline,
            uniform_buffer,
            bind_group,
        })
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

    /// Reconfigures the swapchain surface after a resize or `SurfaceError::Lost`/`Outdated`.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Reconfigures the swapchain surface with its current dimensions.
    pub fn reconfigure(&self) {
        self.surface.configure(&self.device, &self.config);
    }

    /// Uploads `uniforms` and renders one full-screen atmospheric sky frame.
    ///
    /// # Errors
    /// Propagates [`wgpu::SurfaceError`] so the event loop can recover cleanly.
    pub fn render(&self, uniforms: &SkyUniforms) -> Result<(), wgpu::SurfaceError> {
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aerowall-sky-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aerowall-sky-pass"),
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn create_surface_and_adapter(
    window: &Arc<Window>,
) -> anyhow::Result<(wgpu::Surface<'static>, wgpu::Adapter)> {
    // Explicit NFR-COMP-01 fallback order: DX12 -> Vulkan -> DX11 (GL/secondary)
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
