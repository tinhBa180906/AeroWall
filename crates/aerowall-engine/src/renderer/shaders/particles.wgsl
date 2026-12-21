// AeroWall Phase 2 — Pass 2: Stateless GPU-Instanced Rain & Snow Particle System
// Supports up to 2,400 simultaneous particles with zero per-frame CPU updates,
// parallax depth layers, wind-slanted rain streaks, gently swaying snowflakes,
// and pixel-grid snapping in PIXEL_ART mode.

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

    // Proportional rain vs snow split across all 2,400 GPU instances (zero CPU work)
    let total_precip = max(u.rain_intensity + u.snow_intensity, 0.0001);
    let rain_frac = clamp(u.rain_intensity / total_precip, 0.0, 1.0);
    let slot_hash = ((inst_id * 2654435761u) >> 22u) & 1023u;
    let is_rain_slot = f32(slot_hash) < (rain_frac * 1024.0);

    let depth = clamp(seed.depth, 0.15, 1.0);
    let slant = sin(u.wind_angle_rad);
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);

    var pos_x = seed.seed_x;
    var pos_y = seed.seed_y;
    var half_w = 0.0012;
    var half_h = 0.020;
    var alpha = 0.35;
    var rot_angle = 0.0;
    var is_snow_flag = 0.0;

    if (is_rain_slot) {
        // Fast downward rain streak with depth parallax & wind drift
        let fall_speed = (0.75 + 1.15 * depth) * (1.0 + u.wind_speed * 0.35);
        let drift_x = slant * fall_speed * 0.55;
        pos_y = fract(seed.seed_y - u.time_seconds * fall_speed);
        pos_x = fract(seed.seed_x + u.time_seconds * drift_x);

        half_w = (0.0007 + 0.0009 * depth) / max(aspect, 0.5);
        half_h = 0.016 + 0.026 * depth;
        alpha = (0.18 + 0.42 * depth) * clamp(u.rain_intensity * 1.15, 0.0, 1.0);
        rot_angle = u.wind_angle_rad * 0.85;
        is_snow_flag = 0.0;
    } else {
        // Soft swaying snowflake with gentle wind drift
        let fall_speed = (0.06 + 0.14 * depth) * (1.0 + u.wind_speed * 0.25);
        let sway = sin(u.time_seconds * (1.1 + depth * 1.4) + seed.phase) * 0.018 * depth;
        let drift_x = slant * (0.04 + 0.12 * u.wind_speed) * depth;
        pos_y = fract(seed.seed_y - u.time_seconds * fall_speed);
        pos_x = fract(seed.seed_x + u.time_seconds * drift_x + sway);

        let radius = 0.0022 + 0.0048 * depth;
        half_w = radius / max(aspect, 0.5);
        half_h = radius;
        alpha = (0.30 + 0.60 * depth) * clamp(u.snow_intensity * 1.15, 0.0, 1.0);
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
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    if (in.is_snow > 0.5) {
        // Soft circular snowflake falloff
        let dist = length(in.local_uv);
        if (dist > 1.0) {
            discard;
        }
        let shape = select(smoothstep(1.0, 0.25, dist), 1.0, u.art_style_id == 1u);
        return vec4<f32>(0.95, 0.97, 1.0, in.alpha * shape);
    }

    // Tapered rain streak with soft anti-aliased edge
    let edge_x = 1.0 - abs(in.local_uv.x);
    let edge_y = 1.0 - abs(in.local_uv.y);
    let streak = smoothstep(0.0, 0.55, edge_x) * smoothstep(0.0, 0.45, edge_y);
    let final_alpha = in.alpha * streak;
    if (final_alpha < 0.01) {
        discard;
    }
    return vec4<f32>(0.78, 0.87, 0.96, final_alpha);
}
