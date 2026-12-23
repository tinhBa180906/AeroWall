// AeroWall v1.1.0 — Pass 2b (Native Resolution): Stratified 3-Layer Depth-of-Field
// Rain & Snow Particle System (GPU-Instanced, 0 CPU Per-Frame Updates).
// - Snow: ~60% delicate far mist flakes, ~33% mid flakes with dual-frequency organic drift,
//   ~7% sparse softly-defocused foreground bokeh flakes (zero polka-dot clutter!).
// - Rain: slender velocity-aligned tapered streaks with soft horizon fade.
// - PIXEL_ART: crisp retro 240p quantization preserved.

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

struct ParticleSeed {
    @location(0) seed_x: f32,
    @location(1) seed_y: f32,
    @location(2) depth: f32,
    @location(3) phase: f32,
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) is_snow: f32,
    @location(3) depth: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) inst_id: u32,
    seed: ParticleSeed,
) -> VertexOut {
    // 6-vertex quad corner coordinates in [-1, 1]^2
    var corner = vec2<f32>(0.0, 0.0);
    if (vid == 0u) {
        corner = vec2<f32>(-1.0, -1.0);
    } else if (vid == 1u) {
        corner = vec2<f32>(1.0, -1.0);
    } else if (vid == 2u) {
        corner = vec2<f32>(1.0, 1.0);
    } else if (vid == 3u) {
        corner = vec2<f32>(-1.0, -1.0);
    } else if (vid == 4u) {
        corner = vec2<f32>(1.0, 1.0);
    } else {
        corner = vec2<f32>(-1.0, 1.0);
    }

    // Proportional rain vs snow split across GPU instances (zero CPU work)
    let total_precip = max(u.rain_intensity + u.snow_intensity, 0.0001);
    let rain_frac = clamp(u.rain_intensity / total_precip, 0.0, 1.0);
    let slot_hash = ((inst_id * 2654435761u) >> 22u) & 1023u;
    let is_rain_slot = f32(slot_hash) < (rain_frac * 1024.0);

    let depth = clamp(seed.depth, 0.15, 1.0);
    let slant = sin(u.wind_angle_rad);
    let res_x = max(u.resolution.x, 1.0);
    let res_y = max(u.resolution.y, 1.0);
    let aspect = res_x / res_y;

    var pos_x = seed.seed_x;
    var pos_y = seed.seed_y;
    var half_w = 0.001;
    var half_h = 0.015;
    var alpha = 0.30;
    var rot_angle = 0.0;
    var is_snow_flag = 0.0;

    if (is_rain_slot) {
        // Slender, velocity-aligned rain streaks stratified across depth
        let fall_speed = (0.68 + 1.20 * depth) * (1.0 + u.wind_speed * 0.35);
        let drift_x = slant * fall_speed * 0.48;
        pos_y = fract(seed.seed_y - u.time_seconds * fall_speed);
        pos_x = fract(seed.seed_x + u.time_seconds * drift_x);

        // Pixel-calibrated slender raindrop dimensions (1.0-1.6 px wide, 14-38 px tall)
        let px_w = mix(0.85, 1.55, depth);
        let px_h = mix(14.0, 38.0, depth);
        half_w = (px_w * 0.5) / res_x;
        half_h = (px_h * 0.5) / res_y;

        // Soften rain near the very bottom horizon for natural mist integration
        let horizon_fade = smoothstep(0.0, 0.10, pos_y);
        let base_alpha = mix(0.14, 0.44, depth);
        alpha = base_alpha * horizon_fade * clamp(0.45 + u.rain_intensity * 0.65, 0.0, 1.0);

        // Align strictly to actual screen-space velocity vector
        rot_angle = atan2(drift_x * aspect, fall_speed);
        is_snow_flag = 0.0;
    } else {
        // 3-Layer Depth-of-Field Snowflakes:
        // Far (0.15..0.42), Mid (0.42..0.78), Foreground Bokeh (0.78..1.00)
        let is_bokeh = depth > 0.78;
        let is_mid = depth > 0.42 && !is_bokeh;

        let fall_speed = (0.032 + 0.095 * depth * depth) * (1.0 + u.wind_speed * 0.25);
        // Dual-frequency organic sway so each flake follows a unique gentle turbulence path
        let sway_1 = sin(u.time_seconds * (0.65 + depth * 0.85) + seed.phase);
        let sway_2 = sin(u.time_seconds * (1.35 + depth * 0.55) + seed.phase * 2.31) * 0.42;
        let sway = (sway_1 + sway_2) * (0.008 + 0.016 * depth);
        let drift_x = slant * (0.025 + 0.085 * u.wind_speed) * (0.4 + 0.6 * depth);

        pos_y = fract(seed.seed_y - u.time_seconds * fall_speed);
        pos_x = fract(seed.seed_x + u.time_seconds * drift_x + sway);

        var px_diameter = 2.0;
        var layer_alpha = 0.24;
        if (is_bokeh) {
            let t = clamp((depth - 0.78) / 0.22, 0.0, 1.0);
            px_diameter = mix(5.8, 9.2, t);
            layer_alpha = mix(0.24, 0.38, t);
        } else if (is_mid) {
            let t = clamp((depth - 0.42) / 0.36, 0.0, 1.0);
            px_diameter = mix(2.5, 4.3, t);
            layer_alpha = mix(0.34, 0.58, t);
        } else {
            let t = clamp((depth - 0.15) / 0.27, 0.0, 1.0);
            px_diameter = mix(1.3, 2.3, t);
            layer_alpha = mix(0.14, 0.28, t);
        }

        // Scale subtly with HiDPI resolution relative to 1080p baseline
        let dpi_scale = clamp(res_y / 1080.0, 0.85, 2.2);
        let radius_px = px_diameter * 0.5 * dpi_scale;
        half_w = radius_px / res_x;
        half_h = radius_px / res_y;

        let edge_fade = smoothstep(0.0, 0.08, pos_y) * smoothstep(1.0, 0.94, pos_y);
        // Subtle crystalline glint modulation on mid-layer snowflakes (FEAT-1.2.0)
        let glint = select(
            1.0,
            0.85 + 0.15 * sin(u.time_seconds * 2.5 + seed.phase),
            is_mid,
        );
        alpha = layer_alpha * edge_fade * glint * clamp(0.55 + u.snow_intensity * 0.55, 0.0, 1.0);
        rot_angle = 0.0;
        is_snow_flag = 1.0;
    }

    // PIXEL_ART snapping for crisp retro particles
    if (u.art_style_id == 1u) {
        let grid_y = 240.0;
        let grid_x = floor(grid_y * aspect);
        pos_x = floor(pos_x * grid_x) / grid_x;
        pos_y = floor(pos_y * grid_y) / grid_y;
    }

    let c = cos(rot_angle);
    let s = sin(rot_angle);
    let scaled = vec2<f32>(corner.x * half_w, corner.y * half_h);
    let rotated = vec2<f32>(
        scaled.x * c - scaled.y * s,
        scaled.x * s + scaled.y * c,
    );

    let ndc = vec2<f32>((pos_x + rotated.x) * 2.0 - 1.0, (pos_y + rotated.y) * 2.0 - 1.0);

    var out: VertexOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.local_uv = corner;
    out.alpha = alpha;
    out.is_snow = is_snow_flag;
    out.depth = depth;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    if (in.is_snow > 0.5) {
        let dist = length(in.local_uv);
        if (dist > 1.0) {
            discard;
        }
        if (u.art_style_id == 1u) {
            return vec4<f32>(0.94, 0.97, 1.0, in.alpha);
        }

        // Foreground bokeh (> 0.78) gets soft gaussian lens defocus; far/mid get crisp airy core
        let bokeh_falloff = exp(-dist * dist * 3.1) * smoothstep(1.0, 0.15, dist);
        let crisp_falloff = smoothstep(1.0, 0.20, dist);
        let bokeh_mix = smoothstep(0.75, 0.85, in.depth);
        let shape = mix(crisp_falloff, bokeh_falloff, bokeh_mix);

        // Far flakes pick up subtle cool atmospheric haze tint
        let snow_col = mix(vec3<f32>(0.82, 0.88, 0.95), vec3<f32>(0.97, 0.98, 1.0), in.depth);
        return vec4<f32>(snow_col, in.alpha * shape);
    }

    // Tapered rain streak: brighter leading head (local_uv.y near -1), gently fading tail
    let edge_x = 1.0 - abs(in.local_uv.x);
    let head_to_tail = clamp((1.0 - in.local_uv.y) * 0.5, 0.0, 1.0);
    let taper_y = smoothstep(0.0, 0.25, head_to_tail) * smoothstep(1.0, 0.15, head_to_tail);
    let streak = smoothstep(0.0, 0.65, edge_x) * taper_y;
    let final_alpha = in.alpha * streak;
    if (final_alpha < 0.008) {
        discard;
    }
    return vec4<f32>(0.80, 0.88, 0.96, final_alpha);
}
