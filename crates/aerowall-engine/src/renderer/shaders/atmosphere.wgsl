// AeroWall v1.1.0 — Pass 1 (Half-Resolution 0.5x): Apple-Weather-Inspired Atmospheric Sky,
// Domain-Warped Upper-Canopy Volumetric Clouds with Directional Self-Shadowing,
// Weather-Aware Cinematic Palettes, Tranquil Lower-Half Haze & Subtle Stars.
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
    // Quintic smooth interpolation for silky cloud gradients (no grid artifacts)
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);

    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));

    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

// 4-octave FBM for organic billowy cloud structure
fn fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);

    val += amp * value_noise(p);
    p = rot * p * 2.02 + vec2<f32>(17.1, 31.7);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.04 + vec2<f32>(11.3, 23.9);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.01 + vec2<f32>(5.7, 41.2);
    amp *= 0.50;

    val += amp * value_noise(p);
    return val;
}

// 2-octave fast warp noise for domain warping & directional light sampling
fn fbm2(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var val = 0.65 * value_noise(p);
    p = rot * p * 2.03 + vec2<f32>(9.2, 14.7);
    val += 0.35 * value_noise(p);
    return val;
}

// Domain-warped volumetric cloud density field
fn sample_cloud_density(p: vec2<f32>, morph: vec2<f32>) -> f32 {
    let warp_x = fbm2(p * 0.62 + morph * 0.55) - 0.5;
    let warp_y = fbm2(p * 0.62 - morph * 0.42 + vec2<f32>(5.2, 1.3)) - 0.5;
    let warped = p + vec2<f32>(warp_x, warp_y) * 0.85;
    let base = fbm4(warped);
    let billow = 1.0 - abs(base * 2.0 - 1.0);
    return mix(base, billow, 0.22);
}

struct SkyPalette {
    horizon: vec3<f32>,
    mid: vec3<f32>,
    zenith: vec3<f32>,
    cloud_light: vec3<f32>,
    cloud_shadow: vec3<f32>,
    haze: vec3<f32>,
};

// Restrained, photographic linear-space palettes inspired by Apple Weather Lock Screen
fn base_solar_palette(day_t: f32) -> SkyPalette {
    // Deep velvet midnight indigo
    let night_zenith  = vec3<f32>(0.008, 0.015, 0.042);
    let night_mid     = vec3<f32>(0.016, 0.029, 0.068);
    let night_horizon = vec3<f32>(0.026, 0.045, 0.095);
    let night_cl_hi   = vec3<f32>(0.115, 0.145, 0.210);
    let night_cl_lo   = vec3<f32>(0.028, 0.038, 0.068);
    let night_haze    = vec3<f32>(0.024, 0.038, 0.075);

    // Restrained dusty rose-amber dawn fading into twilight indigo
    let dawn_zenith   = vec3<f32>(0.068, 0.120, 0.230);
    let dawn_mid      = vec3<f32>(0.195, 0.215, 0.300);
    let dawn_horizon  = vec3<f32>(0.460, 0.285, 0.245);
    let dawn_cl_hi    = vec3<f32>(0.680, 0.480, 0.410);
    let dawn_cl_lo    = vec3<f32>(0.165, 0.165, 0.235);
    let dawn_haze     = vec3<f32>(0.290, 0.235, 0.255);

    // Clear Day: serene cerulean zenith -> airy pale horizon (never neon)
    let day_zenith    = vec3<f32>(0.042, 0.165, 0.395);
    let day_mid       = vec3<f32>(0.115, 0.290, 0.545);
    let day_horizon   = vec3<f32>(0.285, 0.475, 0.685);
    let day_cl_hi     = vec3<f32>(0.820, 0.855, 0.900);
    let day_cl_lo     = vec3<f32>(0.255, 0.335, 0.445);
    let day_haze      = vec3<f32>(0.250, 0.410, 0.590);

    // Restrained warm twilight dusk
    let dusk_zenith   = vec3<f32>(0.048, 0.055, 0.145);
    let dusk_mid      = vec3<f32>(0.165, 0.135, 0.215);
    let dusk_horizon  = vec3<f32>(0.430, 0.200, 0.165);
    let dusk_cl_hi    = vec3<f32>(0.620, 0.355, 0.285);
    let dusk_cl_lo    = vec3<f32>(0.115, 0.105, 0.175);
    let dusk_haze     = vec3<f32>(0.230, 0.155, 0.180);

    var zenith: vec3<f32>;
    var mid: vec3<f32>;
    var horizon: vec3<f32>;
    var cl_hi: vec3<f32>;
    var cl_lo: vec3<f32>;
    var haze: vec3<f32>;

    if (day_t < 0.21) {
        zenith = night_zenith; mid = night_mid; horizon = night_horizon;
        cl_hi = night_cl_hi; cl_lo = night_cl_lo; haze = night_haze;
    } else if (day_t < 0.29) {
        let t = smoothstep(0.21, 0.29, day_t);
        zenith = mix(night_zenith, dawn_zenith, t);
        mid = mix(night_mid, dawn_mid, t);
        horizon = mix(night_horizon, dawn_horizon, t);
        cl_hi = mix(night_cl_hi, dawn_cl_hi, t);
        cl_lo = mix(night_cl_lo, dawn_cl_lo, t);
        haze = mix(night_haze, dawn_haze, t);
    } else if (day_t < 0.37) {
        let t = smoothstep(0.29, 0.37, day_t);
        zenith = mix(dawn_zenith, day_zenith, t);
        mid = mix(dawn_mid, day_mid, t);
        horizon = mix(dawn_horizon, day_horizon, t);
        cl_hi = mix(dawn_cl_hi, day_cl_hi, t);
        cl_lo = mix(dawn_cl_lo, day_cl_lo, t);
        haze = mix(dawn_haze, day_haze, t);
    } else if (day_t < 0.71) {
        zenith = day_zenith; mid = day_mid; horizon = day_horizon;
        cl_hi = day_cl_hi; cl_lo = day_cl_lo; haze = day_haze;
    } else if (day_t < 0.79) {
        let t = smoothstep(0.71, 0.79, day_t);
        zenith = mix(day_zenith, dusk_zenith, t);
        mid = mix(day_mid, dusk_mid, t);
        horizon = mix(day_horizon, dusk_horizon, t);
        cl_hi = mix(day_cl_hi, dusk_cl_hi, t);
        cl_lo = mix(day_cl_lo, dusk_cl_lo, t);
        haze = mix(day_haze, dusk_haze, t);
    } else if (day_t < 0.87) {
        let t = smoothstep(0.79, 0.87, day_t);
        zenith = mix(dusk_zenith, night_zenith, t);
        mid = mix(dusk_mid, night_mid, t);
        horizon = mix(dusk_horizon, night_horizon, t);
        cl_hi = mix(dusk_cl_hi, night_cl_hi, t);
        cl_lo = mix(dusk_cl_lo, night_cl_lo, t);
        haze = mix(dusk_haze, night_haze, t);
    } else {
        zenith = night_zenith; mid = night_mid; horizon = night_horizon;
        cl_hi = night_cl_hi; cl_lo = night_cl_lo; haze = night_haze;
    }

    return SkyPalette(horizon, mid, zenith, cl_hi, cl_lo, haze);
}

fn weather_aware_palette(day_t: f32) -> SkyPalette {
    var p = base_solar_palette(day_t);

    // Daylight brightness scale so weather palettes darken naturally at night
    let day_light = smoothstep(0.20, 0.34, day_t) * (1.0 - smoothstep(0.72, 0.86, day_t));
    let lum_scale = mix(0.22, 1.0, day_light);

    // 1. Overcast / Heavy Cloud Day: Apple-style velvety cool slate-gray-blue
    let overcast_w = clamp(
        (u.cloud_density - 0.35) * 1.25 + u.fog_level * 0.45,
        0.0,
        1.0,
    ) * 0.88;
    if (overcast_w > 0.01) {
        let oc_zenith  = vec3<f32>(0.115, 0.140, 0.172) * lum_scale;
        let oc_mid     = vec3<f32>(0.155, 0.185, 0.220) * lum_scale;
        let oc_horizon = vec3<f32>(0.125, 0.150, 0.182) * lum_scale;
        let oc_cl_hi   = vec3<f32>(0.540, 0.575, 0.620) * lum_scale;
        let oc_cl_lo   = vec3<f32>(0.145, 0.172, 0.210) * lum_scale;
        let oc_haze    = vec3<f32>(0.135, 0.160, 0.195) * lum_scale;

        p.zenith = mix(p.zenith, oc_zenith, overcast_w);
        p.mid = mix(p.mid, oc_mid, overcast_w);
        p.horizon = mix(p.horizon, oc_horizon, overcast_w);
        p.cloud_light = mix(p.cloud_light, oc_cl_hi, overcast_w);
        p.cloud_shadow = mix(p.cloud_shadow, oc_cl_lo, overcast_w);
        p.haze = mix(p.haze, oc_haze, overcast_w);
    }

    // 2. Snow Day: serene frosted winter slate-mist blue (restrained so white flakes read crisply)
    let snow_w = clamp(u.snow_intensity * 1.15, 0.0, 1.0);
    if (snow_w > 0.01) {
        let sn_zenith  = vec3<f32>(0.105, 0.155, 0.220) * lum_scale;
        let sn_mid     = vec3<f32>(0.185, 0.250, 0.330) * lum_scale;
        let sn_horizon = vec3<f32>(0.120, 0.170, 0.230) * lum_scale;
        let sn_cl_hi   = vec3<f32>(0.560, 0.625, 0.700) * lum_scale;
        let sn_cl_lo   = vec3<f32>(0.165, 0.220, 0.295) * lum_scale;
        let sn_haze    = vec3<f32>(0.145, 0.200, 0.268) * lum_scale;

        p.zenith = mix(p.zenith, sn_zenith, snow_w * 0.85);
        p.mid = mix(p.mid, sn_mid, snow_w * 0.85);
        p.horizon = mix(p.horizon, sn_horizon, snow_w * 0.85);
        p.cloud_light = mix(p.cloud_light, sn_cl_hi, snow_w * 0.85);
        p.cloud_shadow = mix(p.cloud_shadow, sn_cl_lo, snow_w * 0.85);
        p.haze = mix(p.haze, sn_haze, snow_w * 0.85);
    }

    // 3. Rain / Storm Day: deep moody storm slate-indigo
    let rain_w = clamp(u.rain_intensity * 1.15 + u.thunder_strength * 0.35, 0.0, 1.0);
    if (rain_w > 0.01) {
        let rn_zenith  = vec3<f32>(0.042, 0.062, 0.092) * lum_scale;
        let rn_mid     = vec3<f32>(0.075, 0.102, 0.140) * lum_scale;
        let rn_horizon = vec3<f32>(0.055, 0.078, 0.108) * lum_scale;
        let rn_cl_hi   = vec3<f32>(0.300, 0.345, 0.405) * lum_scale;
        let rn_cl_lo   = vec3<f32>(0.062, 0.082, 0.112) * lum_scale;
        let rn_haze    = vec3<f32>(0.065, 0.088, 0.120) * lum_scale;

        p.zenith = mix(p.zenith, rn_zenith, rain_w * 0.88);
        p.mid = mix(p.mid, rn_mid, rain_w * 0.88);
        p.horizon = mix(p.horizon, rn_horizon, rain_w * 0.88);
        p.cloud_light = mix(p.cloud_light, rn_cl_hi, rain_w * 0.88);
        p.cloud_shadow = mix(p.cloud_shadow, rn_cl_lo, rain_w * 0.88);
        p.haze = mix(p.haze, rn_haze, rain_w * 0.88);
    }

    return p;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let uv = in.uv;
    let day_t = fract(u.day_progress);
    let palette = weather_aware_palette(day_t);

    // 1. 3-stop smooth atmospheric sky gradient (serene lower half -> mid -> zenith)
    let lower_t = smoothstep(0.0, 0.52, uv.y);
    let upper_t = smoothstep(0.45, 1.0, uv.y);
    var color = mix(palette.horizon, palette.mid, lower_t);
    color = mix(color, palette.zenith, upper_t);

    // 2. Soft Mie solar scattering halo during clear/partly-cloudy daytime
    let sun_phase = clamp((day_t - 0.24) / 0.52, 0.0, 1.0);
    let sun_vis = sin(sun_phase * 3.14159265);
    let sun_pos = vec2<f32>(0.18 + 0.64 * sun_phase, 0.26 + 0.50 * sun_vis);
    let precip_mask = 1.0 - clamp(max(u.rain_intensity, u.snow_intensity) * 0.75, 0.0, 0.85);
    if (sun_vis > 0.01) {
        var delta = uv - sun_pos;
        delta.x *= aspect;
        let dist = length(delta);
        let wide_halo = exp(-dist * 2.4) * 0.14 * sun_vis * (1.0 - u.cloud_density * 0.65) * precip_mask;
        let core_glow = exp(-dist * 9.5) * 0.18 * sun_vis * (1.0 - u.cloud_density * 0.85) * precip_mask;
        let sun_col = mix(vec3<f32>(0.95, 0.58, 0.36), vec3<f32>(1.0, 0.96, 0.90), sun_vis);
        color += sun_col * (wide_halo + core_glow);
    }

    // 3. Delicate twinkling night starfield (masked out cleanly by clouds)
    let night_factor = clamp(
        (1.0 - smoothstep(0.18, 0.30, day_t)) + smoothstep(0.78, 0.88, day_t),
        0.0,
        1.0,
    );
    if (night_factor > 0.02 && uv.y > 0.30) {
        let star_grid = vec2<f32>(160.0 * aspect, 160.0);
        let cell = floor(uv * star_grid);
        let local = fract(uv * star_grid) - vec2<f32>(0.5, 0.5);
        let rnd = hash21(cell);
        if (rnd > 0.994) {
            let star_dot = smoothstep(0.32, 0.04, length(local));
            let twinkle = 0.55 + 0.45 * sin(u.time_seconds * (1.2 + rnd * 2.5) + rnd * 50.0);
            let fade = smoothstep(0.30, 0.68, uv.y) * night_factor * (1.0 - u.cloud_density * 0.90);
            color += vec3<f32>(0.85, 0.91, 1.0) * star_dot * twinkle * fade * 0.48;
        }
    }

    // 4. Apple-Style Upper-Canopy Volumetric Clouds with Directional Self-Shadowing
    var custom_overlay_alpha = 0.0;
    if (u.cloud_density > 0.02) {
        // Vertical canopy mask: concentrate billowing clouds in upper 55-62% of the screen,
        // tapering smoothly into tranquil atmospheric haze over the lower half for icon clarity.
        let canopy_mask = smoothstep(0.34, 0.72, uv.y);

        if (canopy_mask > 0.002) {
            // Subtle perspective compression near mid-horizon so clouds recede in depth
            let persp_y = pow(clamp((uv.y - 0.28) / 0.72, 0.02, 1.0), 0.78);
            let wind_dir = vec2<f32>(sin(u.wind_angle_rad) * 0.7 + 0.32, 0.04);
            // Slow, meditative drift & subtle internal morph
            let drift = wind_dir * u.time_seconds * (0.007 + u.wind_speed * 0.022);
            let morph = vec2<f32>(u.time_seconds * 0.0045, -u.time_seconds * 0.0030);

            let cloud_p = vec2<f32>(uv.x * aspect * 1.45, persp_y * 2.15) + drift;
            let density_raw = sample_cloud_density(cloud_p, morph);

            // Coverage threshold adapts smoothly to cloud_density slider
            let thresh = mix(0.68, 0.24, clamp(u.cloud_density, 0.0, 1.0));
            let coverage = smoothstep(thresh, thresh + 0.34, density_raw);

            // Directional self-shadowing: sample a tiny offset toward the sun/zenith
            let light_dir = normalize(vec2<f32>((sun_pos.x - 0.5) * 0.65, 0.85));
            let density_toward_light = sample_cloud_density(cloud_p + light_dir * 0.14, morph);
            let shadow_occlusion = clamp((density_toward_light - density_raw) * 2.3 + 0.48, 0.0, 1.0);
            // Brighter sunlit silver/warm tops, softer velvety undersides
            let height_lit = smoothstep(0.38, 0.96, uv.y) * 0.28;
            let lit_factor = clamp((1.0 - shadow_occlusion) * 0.85 + height_lit, 0.0, 1.0);

            let cloud_col = mix(palette.cloud_shadow, palette.cloud_light, lit_factor);
            let cloud_alpha = coverage * canopy_mask * clamp(u.cloud_density * 1.08, 0.0, 0.88);
            color = mix(color, cloud_col, cloud_alpha);
            custom_overlay_alpha = max(custom_overlay_alpha, cloud_alpha * 0.48);
        }
    }

    // 5. Tranquil Lower-Half Atmospheric Haze (ensures effortless desktop icon legibility)
    let lower_haze_band = 1.0 - smoothstep(0.0, 0.62, uv.y);
    let haze_strength = clamp(
        0.16 + u.fog_level * 0.52 + u.cloud_density * 0.14 + max(u.snow_intensity, u.rain_intensity) * 0.12,
        0.0,
        0.78,
    );
    let haze_alpha = lower_haze_band * haze_strength;
    color = mix(color, palette.haze, haze_alpha);
    custom_overlay_alpha = max(custom_overlay_alpha, haze_alpha * 0.32);

    // 6. Subtle diffuse thunderstorm cloud-sheet lightning accent
    if (u.thunder_strength > 0.05) {
        let cycle = fract(u.time_seconds * 0.17);
        let pulse = exp(-pow((cycle - 0.82) * 34.0, 2.0)) * 0.24 * u.thunder_strength;
        let upper_sky = smoothstep(0.35, 0.95, uv.y);
        color += vec3<f32>(0.76, 0.84, 1.0) * pulse * upper_sky;
    }

    // 7. Gentle blend with preset sky_tint (restrained so palettes stay cinematic)
    let tint_w = clamp(u.sky_tint.a, 0.0, 0.18) * (1.0 - max(u.snow_intensity, u.rain_intensity) * 0.45);
    color = mix(color, color * 0.65 + u.sky_tint.rgb * 0.35, tint_w);

    // Alpha carries subtle overlay weight for native-resolution CUSTOM_BG compositing
    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), custom_overlay_alpha);
}
