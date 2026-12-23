// AeroWall v1.1.0 — Native-Resolution Composite Pass (`composite.wgsl`)
// Performs a single hardware-bilinear texture fetch of the 0.5x atmospheric render target,
// composites razor-sharp native CUSTOM_BG photos when active, applies PIXEL_ART quantization
// when enabled, and adds triangular-PDF 8-bit dithering to eliminate gradient banding.

struct WeatherUniforms {
    time_seconds: f32,
    day_progress: f32,
    cloud_density: f32,
    rain_intensity: f32,
    snow_intensity: f32,
    wind_speed: f32,
    wind_angle_rad: f32,
    fog_level: f32,
    sky_tint: vec4<f32>,
    resolution: vec2<f32>,
    bg_size: vec2<f32>,
    art_style_id: u32,
    bg_fit_mode_id: u32,
    has_custom_bg: u32,
    thunder_strength: f32,
};

@group(0) @binding(0)
var<uniform> u: WeatherUniforms;

@group(0) @binding(1)
var atmo_tex: texture_2d<f32>;

@group(0) @binding(2)
var bg_tex: texture_2d<f32>;

@group(0) @binding(3)
var linear_sampler: sampler;

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv_tl: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    var out: VertexOut;
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    out.clip_position = vec4<f32>(x, y, 0.0, 1.0);
    // Top-left UV convention for texture sampling: (0,0) top-left, (1,1) bottom-right
    out.uv_tl = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn map_custom_bg_uv(screen_uv_tl: vec2<f32>) -> vec2<f32> {
    let sw = max(u.resolution.x, 1.0);
    let sh = max(u.resolution.y, 1.0);
    let iw = max(u.bg_size.x, 1.0);
    let ih = max(u.bg_size.y, 1.0);
    let s_aspect = sw / sh;
    let i_aspect = iw / ih;
    let c = screen_uv_tl - vec2<f32>(0.5, 0.5);

    var mapped = c;
    if (u.bg_fit_mode_id == 0u) {
        // FILL (cover)
        if (s_aspect > i_aspect) {
            mapped = vec2<f32>(c.x, c.y * (i_aspect / s_aspect));
        } else {
            mapped = vec2<f32>(c.x * (s_aspect / i_aspect), c.y);
        }
    } else if (u.bg_fit_mode_id == 1u) {
        // FIT (contain)
        if (s_aspect > i_aspect) {
            mapped = vec2<f32>(c.x * (s_aspect / i_aspect), c.y);
        } else {
            mapped = vec2<f32>(c.x, c.y * (i_aspect / s_aspect));
        }
    } else {
        // CENTER (1:1 native pixel scale)
        mapped = vec2<f32>(c.x * (sw / iw), c.y * (sh / ih));
    }
    return mapped + vec2<f32>(0.5, 0.5);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    var sample_uv = in.uv_tl;

    // PIXEL_ART mode (art_style_id == 1): snap UV cleanly to 240p retro grid
    if (u.art_style_id == 1u) {
        let aspect = u.resolution.x / max(u.resolution.y, 1.0);
        let grid_y = 240.0;
        let grid_x = floor(grid_y * aspect);
        let grid = vec2<f32>(max(grid_x, 1.0), grid_y);
        sample_uv = (floor(sample_uv * grid) + 0.5) / grid;
    }

    let atmo = textureSample(atmo_tex, linear_sampler, sample_uv);
    var color = atmo.rgb;

    // CUSTOM_BG mode (art_style_id == 2 && has_custom_bg == 1):
    // Sample user photo at crisp native resolution and blend soft clouds/haze over it.
    if (u.art_style_id == 2u && u.has_custom_bg == 1u) {
        let bg_uv = map_custom_bg_uv(in.uv_tl);
        if (bg_uv.x >= 0.0 && bg_uv.x <= 1.0 && bg_uv.y >= 0.0 && bg_uv.y <= 1.0) {
            let photo = textureSample(bg_tex, linear_sampler, bg_uv);
            let base = mix(color, photo.rgb, photo.a);
            let overlay_alpha = clamp(atmo.a, 0.0, 0.55);
            color = mix(base, atmo.rgb, overlay_alpha);
        }
    }

    // PIXEL_ART palette quantization OR triangular-PDF 8-bit dithering (zero gradient banding)
    if (u.art_style_id == 1u) {
        let levels = 20.0;
        color = floor(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)) * levels + 0.5) / levels;
    } else {
        let d1 = hash21(in.clip_position.xy + fract(u.time_seconds * 0.013));
        let d2 = hash21(in.clip_position.xy + 19.31);
        let dither = (d1 - d2) / 255.0;
        color = clamp(color + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return vec4<f32>(color, 1.0);
}
