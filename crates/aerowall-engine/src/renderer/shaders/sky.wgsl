// AeroWall Phase 1 — Minimalist Atmospheric Time-of-Day Sky Gradient Shader.
// Single full-screen triangle (no vertex buffer), smooth 4-phase solar cycle
// (Night -> Dawn -> Day -> Dusk), subtle starfield twinkle at night, solar halo
// during day, sky_tint blend, and triangular-PDF dithering to eliminate banding.

struct SkyUniforms {
    time_seconds: f32,
    day_progress: f32,
    cloud_density: f32,
    fog_level: f32,
    sky_tint: vec4<f32>,
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> u: SkyUniforms;

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    var out: VertexOut;
    // Oversized full-screen triangle covering NDC [-1, 1] x [-1, 1]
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

struct SkyPalette {
    horizon: vec3<f32>,
    zenith: vec3<f32>,
};

fn sky_palette(day_t: f32) -> SkyPalette {
    // Colors in linear-friendly RGB space (written to sRGB swapchain)
    let night_zenith  = vec3<f32>(0.015, 0.025, 0.075);
    let night_horizon = vec3<f32>(0.045, 0.075, 0.165);

    let dawn_zenith   = vec3<f32>(0.105, 0.195, 0.365);
    let dawn_horizon  = vec3<f32>(0.880, 0.440, 0.320);

    let day_zenith    = vec3<f32>(0.055, 0.240, 0.580);
    let day_horizon   = vec3<f32>(0.480, 0.720, 0.910);

    let dusk_zenith   = vec3<f32>(0.075, 0.060, 0.210);
    let dusk_horizon  = vec3<f32>(0.820, 0.280, 0.180);

    var zenith: vec3<f32>;
    var horizon: vec3<f32>;

    if (day_t < 0.22) {
        zenith = night_zenith;
        horizon = night_horizon;
    } else if (day_t < 0.30) {
        let t = smoothstep(0.22, 0.30, day_t);
        zenith = mix(night_zenith, dawn_zenith, t);
        horizon = mix(night_horizon, dawn_horizon, t);
    } else if (day_t < 0.38) {
        let t = smoothstep(0.30, 0.38, day_t);
        zenith = mix(dawn_zenith, day_zenith, t);
        horizon = mix(dawn_horizon, day_horizon, t);
    } else if (day_t < 0.72) {
        zenith = day_zenith;
        horizon = day_horizon;
    } else if (day_t < 0.80) {
        let t = smoothstep(0.72, 0.80, day_t);
        zenith = mix(day_zenith, dusk_zenith, t);
        horizon = mix(day_horizon, dusk_horizon, t);
    } else if (day_t < 0.88) {
        let t = smoothstep(0.80, 0.88, day_t);
        zenith = mix(dusk_zenith, night_zenith, t);
        horizon = mix(dusk_horizon, night_horizon, t);
    } else {
        zenith = night_zenith;
        horizon = night_horizon;
    }

    return SkyPalette(horizon, zenith);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let day_t = fract(u.day_progress);
    let palette = sky_palette(day_t);
    let horizon = palette.horizon;
    let zenith = palette.zenith;

    // Smooth atmospheric vertical gradient curve
    let grad = pow(clamp(uv.y, 0.0, 1.0), 0.72);
    var color = mix(horizon, zenith, grad);

    // Subtle solar glow arc during daytime (0.25..0.82)
    let sun_phase = clamp((day_t - 0.25) / 0.57, 0.0, 1.0);
    let sun_vis = sin(sun_phase * 3.14159265);
    if (sun_vis > 0.01) {
        let aspect = u.resolution.x / max(u.resolution.y, 1.0);
        let sun_pos = vec2<f32>(0.15 + 0.70 * sun_phase, 0.14 + 0.58 * sun_vis);
        var delta = uv - sun_pos;
        delta.x *= aspect;
        let dist = length(delta);
        let glow = exp(-dist * 3.8) * 0.22 * sun_vis;
        let sun_color = mix(vec3<f32>(1.0, 0.62, 0.36), vec3<f32>(1.0, 0.96, 0.88), sun_vis);
        color += sun_color * glow;
    }

    // Gentle procedural starfield twinkle at night
    let night_factor = 1.0 - smoothstep(0.20, 0.32, day_t) + smoothstep(0.78, 0.88, day_t);
    let clamped_night = clamp(night_factor, 0.0, 1.0);
    if (clamped_night > 0.02 && uv.y > 0.25) {
        let cell = floor(uv * vec2<f32>(180.0, 100.0));
        let rnd = hash21(cell);
        if (rnd > 0.992) {
            let twinkle = 0.55 + 0.45 * sin(u.time_seconds * (1.5 + rnd * 3.0) + rnd * 40.0);
            let fade = smoothstep(0.25, 0.65, uv.y) * clamped_night * (1.0 - u.cloud_density * 0.8);
            color += vec3<f32>(0.85, 0.90, 1.0) * twinkle * fade * 0.45;
        }
    }

    // Subtle atmospheric haze driven by fog_level and cloud_density
    let haze_amount = clamp(u.fog_level * 0.45 + u.cloud_density * 0.12, 0.0, 0.55);
    let haze_color = mix(horizon, vec3<f32>(0.45, 0.52, 0.62), 0.35);
    color = mix(color, haze_color, haze_amount * (1.0 - uv.y * 0.65));

    // Gentle blend with preset sky_tint
    color = mix(color, color * 0.55 + u.sky_tint.rgb * 0.45, clamp(u.sky_tint.a, 0.0, 0.35));

    // Triangular-PDF screen-space dithering (+/- 0.5/255) to eliminate 8-bit banding
    let n1 = hash21(in.clip_position.xy + fract(u.time_seconds * 0.01));
    let n2 = hash21(in.clip_position.xy + 19.31);
    let dither = (n1 - n2) / 255.0;
    color = clamp(color + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(color, 1.0);
}
