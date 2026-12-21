// AeroWall Phase 2 — Pass 1: Atmospheric Sky, Multi-Octave FBM Clouds, Fog,
// Thunderstorm Flash, and Art Styles (MINIMAL_ATMOSPHERE / PIXEL_ART / CUSTOM_BG).
// Note: All helper functions return structs/scalars (no fixed-size array returns)
// for 100% DX12 FXC + Vulkan + GL Naga portability.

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
var bg_tex: texture_2d<f32>;

@group(0) @binding(2)
var bg_sampler: sampler;

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    var out: VertexOut;
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    out.clip_position = vec4<f32>(x, y, 0.0, 1.0);
    // uv.y = 0.0 at bottom (horizon), 1.0 at top (zenith)
    out.uv = vec2<f32>((x + 1.0) * 0.5, (y + 1.0) * 0.5);
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);

    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));

    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

// 4-octave FBM procedural cloud noise
fn fbm_clouds(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);

    val += amp * value_noise(p);
    p = rot * p * 2.03 + vec2<f32>(17.1, 31.7);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.05 + vec2<f32>(11.3, 23.9);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.02 + vec2<f32>(5.7, 41.2);
    amp *= 0.50;

    val += amp * value_noise(p);
    return val;
}

struct SkyPalette {
    horizon: vec3<f32>,
    zenith: vec3<f32>,
    cloud_light: vec3<f32>,
    cloud_shadow: vec3<f32>,
};

fn sky_palette(day_t: f32) -> SkyPalette {
    let night_zenith  = vec3<f32>(0.015, 0.025, 0.075);
    let night_horizon = vec3<f32>(0.045, 0.075, 0.165);
    let night_cl_hi   = vec3<f32>(0.180, 0.230, 0.340);
    let night_cl_lo   = vec3<f32>(0.045, 0.060, 0.115);

    let dawn_zenith   = vec3<f32>(0.105, 0.195, 0.365);
    let dawn_horizon  = vec3<f32>(0.880, 0.440, 0.320);
    let dawn_cl_hi    = vec3<f32>(0.980, 0.680, 0.520);
    let dawn_cl_lo    = vec3<f32>(0.340, 0.300, 0.420);

    let day_zenith    = vec3<f32>(0.055, 0.240, 0.580);
    let day_horizon   = vec3<f32>(0.480, 0.720, 0.910);
    let day_cl_hi     = vec3<f32>(0.940, 0.960, 0.990);
    let day_cl_lo     = vec3<f32>(0.420, 0.500, 0.620);

    let dusk_zenith   = vec3<f32>(0.075, 0.060, 0.210);
    let dusk_horizon  = vec3<f32>(0.820, 0.280, 0.180);
    let dusk_cl_hi    = vec3<f32>(0.950, 0.500, 0.340);
    let dusk_cl_lo    = vec3<f32>(0.240, 0.180, 0.320);

    var zenith: vec3<f32>;
    var horizon: vec3<f32>;
    var cl_hi: vec3<f32>;
    var cl_lo: vec3<f32>;

    if (day_t < 0.21) {
        zenith = night_zenith;
        horizon = night_horizon;
        cl_hi = night_cl_hi;
        cl_lo = night_cl_lo;
    } else if (day_t < 0.29) {
        let t = smoothstep(0.21, 0.29, day_t);
        zenith = mix(night_zenith, dawn_zenith, t);
        horizon = mix(night_horizon, dawn_horizon, t);
        cl_hi = mix(night_cl_hi, dawn_cl_hi, t);
        cl_lo = mix(night_cl_lo, dawn_cl_lo, t);
    } else if (day_t < 0.37) {
        let t = smoothstep(0.29, 0.37, day_t);
        zenith = mix(dawn_zenith, day_zenith, t);
        horizon = mix(dawn_horizon, day_horizon, t);
        cl_hi = mix(dawn_cl_hi, day_cl_hi, t);
        cl_lo = mix(dawn_cl_lo, day_cl_lo, t);
    } else if (day_t < 0.71) {
        zenith = day_zenith;
        horizon = day_horizon;
        cl_hi = day_cl_hi;
        cl_lo = day_cl_lo;
    } else if (day_t < 0.79) {
        let t = smoothstep(0.71, 0.79, day_t);
        zenith = mix(day_zenith, dusk_zenith, t);
        horizon = mix(day_horizon, dusk_horizon, t);
        cl_hi = mix(day_cl_hi, dusk_cl_hi, t);
        cl_lo = mix(day_cl_lo, dusk_cl_lo, t);
    } else if (day_t < 0.87) {
        let t = smoothstep(0.79, 0.87, day_t);
        zenith = mix(dusk_zenith, night_zenith, t);
        horizon = mix(dusk_horizon, night_horizon, t);
        cl_hi = mix(dusk_cl_hi, night_cl_hi, t);
        cl_lo = mix(dusk_cl_lo, night_cl_lo, t);
    } else {
        zenith = night_zenith;
        horizon = night_horizon;
        cl_hi = night_cl_hi;
        cl_lo = night_cl_lo;
    }

    return SkyPalette(horizon, zenith, cl_hi, cl_lo);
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
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    var uv = in.uv;

    // PIXEL_ART mode (art_style_id == 1): crisp retro pixel grid quantization
    if (u.art_style_id == 1u) {
        let grid_y = 240.0;
        let grid_x = floor(grid_y * aspect);
        let grid = vec2<f32>(max(grid_x, 1.0), grid_y);
        uv = (floor(uv * grid) + 0.5) / grid;
    }

    let day_t = fract(u.day_progress);
    let palette = sky_palette(day_t);

    // 1. Base procedural sky gradient
    let grad = pow(clamp(uv.y, 0.0, 1.0), 0.72);
    var color = mix(palette.horizon, palette.zenith, grad);

    // Subtle solar glow arc during daytime
    let sun_phase = clamp((day_t - 0.24) / 0.52, 0.0, 1.0);
    let sun_vis = sin(sun_phase * 3.14159265);
    if (sun_vis > 0.01) {
        let sun_pos = vec2<f32>(0.15 + 0.70 * sun_phase, 0.14 + 0.58 * sun_vis);
        var delta = uv - sun_pos;
        delta.x *= aspect;
        let dist = length(delta);
        let glow = exp(-dist * 3.8) * 0.22 * sun_vis * (1.0 - u.cloud_density * 0.7);
        let sun_color = mix(vec3<f32>(1.0, 0.62, 0.36), vec3<f32>(1.0, 0.96, 0.88), sun_vis);
        color += sun_color * glow;
    }

    // Gentle procedural starfield twinkle at night
    let night_factor = 1.0 - smoothstep(0.19, 0.31, day_t) + smoothstep(0.77, 0.87, day_t);
    let clamped_night = clamp(night_factor, 0.0, 1.0);
    if (clamped_night > 0.02 && uv.y > 0.25) {
        let cell = floor(uv * vec2<f32>(180.0, 100.0));
        let rnd = hash21(cell);
        if (rnd > 0.992) {
            let twinkle = 0.55 + 0.45 * sin(u.time_seconds * (1.5 + rnd * 3.0) + rnd * 40.0);
            let fade = smoothstep(0.25, 0.65, uv.y) * clamped_night * (1.0 - u.cloud_density * 0.85);
            color += vec3<f32>(0.85, 0.90, 1.0) * twinkle * fade * 0.45;
        }
    }

    // 2. CUSTOM_BG layer (art_style_id == 2 && has_custom_bg == 1)
    if (u.art_style_id == 2u && u.has_custom_bg == 1u) {
        let screen_uv_tl = vec2<f32>(uv.x, 1.0 - uv.y);
        let bg_uv = map_custom_bg_uv(screen_uv_tl);
        if (bg_uv.x >= 0.0 && bg_uv.x <= 1.0 && bg_uv.y >= 0.0 && bg_uv.y <= 1.0) {
            let sampled = textureSample(bg_tex, bg_sampler, bg_uv);
            color = mix(color, sampled.rgb, sampled.a);
        }
    }

    // 3. Animated multi-octave FBM procedural clouds
    if (u.cloud_density > 0.02) {
        let wind_dir = vec2<f32>(sin(u.wind_angle_rad) + 0.35, 0.08);
        let drift = wind_dir * u.time_seconds * (0.015 + u.wind_speed * 0.055);
        // Perspective-softened sky plane
        let cloud_uv = vec2<f32>(uv.x * aspect * 2.2, uv.y * 2.8) + drift;
        let n1 = fbm_clouds(cloud_uv);
        let n2 = fbm_clouds(cloud_uv * 1.9 - drift * 0.6);
        let raw_cloud = n1 * 0.68 + n2 * 0.32;

        // Higher cloud_density lowers coverage threshold cleanly
        let threshold = mix(0.76, 0.24, clamp(u.cloud_density, 0.0, 1.0));
        let coverage = smoothstep(threshold, threshold + 0.32, raw_cloud);
        let horizon_fade = smoothstep(0.05, 0.38, uv.y);
        let cloud_alpha = coverage * horizon_fade * clamp(u.cloud_density * 1.15, 0.0, 0.92);

        // Darken storm/rain clouds dynamically
        let storm_darken = 1.0 - clamp(u.rain_intensity * 0.35 + u.thunder_strength * 0.20, 0.0, 0.50);
        let lit_mix = clamp(n2 * 1.15 + 0.15, 0.0, 1.0);
        let cloud_col = mix(palette.cloud_shadow, palette.cloud_light, lit_mix) * storm_darken;

        // Keep CUSTOM_BG legible by reducing cloud opacity slightly in CUSTOM_BG mode
        let style_cloud_scale = select(1.0, 0.45, u.art_style_id == 2u && u.has_custom_bg == 1u);
        color = mix(color, cloud_col, cloud_alpha * style_cloud_scale);
    }

    // 4. Subtle atmospheric horizon fog haze
    let haze_amount = clamp(u.fog_level * 0.65 + u.cloud_density * 0.08, 0.0, 0.75);
    let haze_color = mix(palette.horizon, vec3<f32>(0.50, 0.56, 0.64), 0.40);
    color = mix(color, haze_color, haze_amount * (1.0 - uv.y * 0.68));

    // 5. Subtle diffuse thunderstorm lightning accent
    if (u.thunder_strength > 0.05) {
        let cycle = fract(u.time_seconds * 0.19);
        let pulse = exp(-pow((cycle - 0.82) * 32.0, 2.0)) * 0.28 * u.thunder_strength;
        let upper_sky = smoothstep(0.20, 0.95, uv.y);
        color += vec3<f32>(0.78, 0.86, 1.0) * pulse * upper_sky;
    }

    // 6. Gentle blend with preset sky_tint
    color = mix(color, color * 0.58 + u.sky_tint.rgb * 0.42, clamp(u.sky_tint.a, 0.0, 0.35));

    // 7. PIXEL_ART palette step quantization OR triangular-PDF dithering
    if (u.art_style_id == 1u) {
        let levels = 20.0;
        color = floor(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)) * levels + 0.5) / levels;
    } else {
        let d1 = hash21(in.clip_position.xy + fract(u.time_seconds * 0.01));
        let d2 = hash21(in.clip_position.xy + 19.31);
        let dither = (d1 - d2) / 255.0;
        color = clamp(color + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return vec4<f32>(color, 1.0);
}
