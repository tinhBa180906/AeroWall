// AeroWall v1.2.0 — Pass 1 (Half-Resolution 0.5x): Apple-Weather-Inspired Atmospheric Sky,
// 2-Layer Parallax Volumetric Clouds with Continuous Ambient Drift & Organic Billowing Morph,
// Clear-Day Sunbeams (God Rays), Storm In-Cloud Sheet Lightning, Snow Frost Mist,
// and Night Stars + Moonlight Cloud Rims + Occasional Shooting Star.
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

// 4-octave FBM for photographic billowy cloud ridges
fn fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);

    val += amp * value_noise(p);
    p = rot * p * 2.04 + vec2<f32>(17.1, 31.7);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.06 + vec2<f32>(11.3, 23.9);
    amp *= 0.50;

    val += amp * value_noise(p);
    p = rot * p * 2.02 + vec2<f32>(5.7, 41.2);
    amp *= 0.50;

    val += amp * value_noise(p);
    return val;
}

// 2-octave fast noise for domain warping & wispy high-altitude streaks
fn fbm2(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var val = 0.65 * value_noise(p);
    p = rot * p * 2.03 + vec2<f32>(9.2, 14.7);
    val += 0.35 * value_noise(p);
    return val;
}

// Time-evolving 2-step Domain-Warped FBM for organic billowing cloud lobes
fn sample_cloud_density(p: vec2<f32>, morph: vec2<f32>) -> f32 {
    let w1 = vec2<f32>(
        fbm2(p * 0.65 + morph) - 0.5,
        fbm2(p * 0.65 - morph * 0.8 + vec2<f32>(5.2, 1.3)) - 0.5,
    );
    let warped = p + w1 * 0.92;
    let base = fbm4(warped + morph * 0.35);
    // Sculpt sharper photographic billowy cloud ridges
    let ridge = 1.0 - abs(base * 2.0 - 1.0);
    let sculpted = mix(base, ridge * ridge * 0.6 + ridge * 0.4, 0.30);
    return clamp(sculpted, 0.0, 1.0);
}

struct SkyPalette {
    horizon: vec3<f32>,
    mid: vec3<f32>,
    zenith: vec3<f32>,
    cloud_light: vec3<f32>,
    cloud_shadow: vec3<f32>,
    haze: vec3<f32>,
};

fn base_solar_palette(day_t: f32) -> SkyPalette {
    let night_zenith  = vec3<f32>(0.008, 0.015, 0.042);
    let night_mid     = vec3<f32>(0.016, 0.029, 0.068);
    let night_horizon = vec3<f32>(0.026, 0.045, 0.095);
    let night_cl_hi   = vec3<f32>(0.145, 0.180, 0.255);
    let night_cl_lo   = vec3<f32>(0.024, 0.034, 0.064);
    let night_haze    = vec3<f32>(0.024, 0.038, 0.075);

    let dawn_zenith   = vec3<f32>(0.068, 0.120, 0.230);
    let dawn_mid      = vec3<f32>(0.195, 0.215, 0.300);
    let dawn_horizon  = vec3<f32>(0.460, 0.285, 0.245);
    let dawn_cl_hi    = vec3<f32>(0.720, 0.510, 0.435);
    let dawn_cl_lo    = vec3<f32>(0.150, 0.155, 0.225);
    let dawn_haze     = vec3<f32>(0.290, 0.235, 0.255);

    let day_zenith    = vec3<f32>(0.042, 0.165, 0.395);
    let day_mid       = vec3<f32>(0.115, 0.290, 0.545);
    let day_horizon   = vec3<f32>(0.285, 0.475, 0.685);
    let day_cl_hi     = vec3<f32>(0.860, 0.890, 0.935);
    let day_cl_lo     = vec3<f32>(0.220, 0.300, 0.410);
    let day_haze      = vec3<f32>(0.250, 0.410, 0.590);

    let dusk_zenith   = vec3<f32>(0.048, 0.055, 0.145);
    let dusk_mid      = vec3<f32>(0.165, 0.135, 0.215);
    let dusk_horizon  = vec3<f32>(0.430, 0.200, 0.165);
    let dusk_cl_hi    = vec3<f32>(0.660, 0.380, 0.305);
    let dusk_cl_lo    = vec3<f32>(0.105, 0.098, 0.165);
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
    let day_light = smoothstep(0.20, 0.34, day_t) * (1.0 - smoothstep(0.72, 0.86, day_t));
    let lum_scale = mix(0.22, 1.0, day_light);

    // 1. Overcast / Heavy Cloud: photographic cool slate with crisp silver-lined ridges
    let overcast_w = clamp(
        (u.cloud_density - 0.35) * 1.25 + u.fog_level * 0.45,
        0.0,
        1.0,
    ) * 0.88;
    if (overcast_w > 0.01) {
        let oc_zenith  = vec3<f32>(0.105, 0.130, 0.165) * lum_scale;
        let oc_mid     = vec3<f32>(0.150, 0.180, 0.218) * lum_scale;
        let oc_horizon = vec3<f32>(0.122, 0.148, 0.180) * lum_scale;
        let oc_cl_hi   = vec3<f32>(0.620, 0.655, 0.700) * lum_scale;
        let oc_cl_lo   = vec3<f32>(0.118, 0.145, 0.182) * lum_scale;
        let oc_haze    = vec3<f32>(0.132, 0.158, 0.192) * lum_scale;

        p.zenith = mix(p.zenith, oc_zenith, overcast_w);
        p.mid = mix(p.mid, oc_mid, overcast_w);
        p.horizon = mix(p.horizon, oc_horizon, overcast_w);
        p.cloud_light = mix(p.cloud_light, oc_cl_hi, overcast_w);
        p.cloud_shadow = mix(p.cloud_shadow, oc_cl_lo, overcast_w);
        p.haze = mix(p.haze, oc_haze, overcast_w);
    }

    // 2. Snow: serene frosted winter slate-mist blue
    let snow_w = clamp(u.snow_intensity * 1.15, 0.0, 1.0);
    if (snow_w > 0.01) {
        let sn_zenith  = vec3<f32>(0.100, 0.148, 0.215) * lum_scale;
        let sn_mid     = vec3<f32>(0.180, 0.245, 0.325) * lum_scale;
        let sn_horizon = vec3<f32>(0.118, 0.168, 0.228) * lum_scale;
        let sn_cl_hi   = vec3<f32>(0.610, 0.675, 0.750) * lum_scale;
        let sn_cl_lo   = vec3<f32>(0.145, 0.198, 0.272) * lum_scale;
        let sn_haze    = vec3<f32>(0.145, 0.200, 0.268) * lum_scale;

        p.zenith = mix(p.zenith, sn_zenith, snow_w * 0.85);
        p.mid = mix(p.mid, sn_mid, snow_w * 0.85);
        p.horizon = mix(p.horizon, sn_horizon, snow_w * 0.85);
        p.cloud_light = mix(p.cloud_light, sn_cl_hi, snow_w * 0.85);
        p.cloud_shadow = mix(p.cloud_shadow, sn_cl_lo, snow_w * 0.85);
        p.haze = mix(p.haze, sn_haze, snow_w * 0.85);
    }

    // 3. Rain / Storm: deep moody storm slate-indigo
    let rain_w = clamp(u.rain_intensity * 1.15 + u.thunder_strength * 0.35, 0.0, 1.0);
    if (rain_w > 0.01) {
        let rn_zenith  = vec3<f32>(0.038, 0.058, 0.088) * lum_scale;
        let rn_mid     = vec3<f32>(0.070, 0.098, 0.136) * lum_scale;
        let rn_horizon = vec3<f32>(0.052, 0.074, 0.104) * lum_scale;
        let rn_cl_hi   = vec3<f32>(0.340, 0.385, 0.445) * lum_scale;
        let rn_cl_lo   = vec3<f32>(0.050, 0.068, 0.096) * lum_scale;
        let rn_haze    = vec3<f32>(0.062, 0.084, 0.116) * lum_scale;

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

    // 1. 3-stop smooth atmospheric sky gradient
    let lower_t = smoothstep(0.0, 0.52, uv.y);
    let upper_t = smoothstep(0.45, 1.0, uv.y);
    var color = mix(palette.horizon, palette.mid, lower_t);
    color = mix(color, palette.zenith, upper_t);

    // 2. Clear / Partly Cloudy Day: Solar Mie Halo + Breathing Crepuscular Sunbeams (God Rays)
    let sun_phase = clamp((day_t - 0.24) / 0.52, 0.0, 1.0);
    let sun_vis = sin(sun_phase * 3.14159265);
    let sun_pos = vec2<f32>(0.18 + 0.64 * sun_phase, 0.30 + 0.48 * sun_vis);
    let precip_mask = 1.0 - clamp(max(u.rain_intensity, u.snow_intensity) * 0.85, 0.0, 0.92);
    if (sun_vis > 0.01) {
        var delta = uv - sun_pos;
        delta.x *= aspect;
        let dist = length(delta);
        let wide_halo = exp(-dist * 2.4) * 0.14 * sun_vis * (1.0 - u.cloud_density * 0.65) * precip_mask;
        let core_glow = exp(-dist * 9.5) * 0.18 * sun_vis * (1.0 - u.cloud_density * 0.85) * precip_mask;
        let sun_col = mix(vec3<f32>(0.95, 0.58, 0.36), vec3<f32>(1.0, 0.96, 0.90), sun_vis);
        color += sun_col * (wide_halo + core_glow);

        // Subtle breathing sunbeams (god rays) when sky is clear/partly cloudy
        let ray_vis = (1.0 - smoothstep(0.45, 0.72, u.cloud_density)) * precip_mask * sun_vis;
        if (ray_vis > 0.02 && dist > 0.02) {
            let ang = atan2(delta.y, delta.x);
            let beam_a = 0.5 + 0.5 * sin(ang * 7.0 + u.time_seconds * 0.22);
            let beam_b = 0.5 + 0.5 * cos(ang * 4.0 - u.time_seconds * 0.15 + 1.1);
            let beam_pattern = pow(beam_a * beam_b, 1.7);
            let radial_fade = exp(-dist * 1.45) * smoothstep(0.02, 0.18, dist);
            let breath = 0.82 + 0.18 * sin(u.time_seconds * 0.45);
            color += sun_col * beam_pattern * radial_fade * ray_vis * breath * 0.11;
        }
    }

    // 3. Night Sky: Multi-Phase Twinkling Stars + Occasional Delicate Shooting Star
    let night_factor = clamp(
        (1.0 - smoothstep(0.18, 0.30, day_t)) + smoothstep(0.78, 0.88, day_t),
        0.0,
        1.0,
    );
    if (night_factor > 0.02 && uv.y > 0.28) {
        let star_grid = vec2<f32>(165.0 * aspect, 165.0);
        let cell = floor(uv * star_grid);
        let local = fract(uv * star_grid) - vec2<f32>(0.5, 0.5);
        let rnd = hash21(cell);
        if (rnd > 0.9935) {
            let star_dot = smoothstep(0.32, 0.04, length(local));
            let twinkle = 0.48 + 0.52 * sin(u.time_seconds * (1.1 + rnd * 2.8) + rnd * 60.0);
            let fade = smoothstep(0.28, 0.66, uv.y) * night_factor * (1.0 - u.cloud_density * 0.92);
            color += vec3<f32>(0.85, 0.91, 1.0) * star_dot * twinkle * fade * 0.52;
        }

        // Occasional delicate shooting star every ~22 seconds (clear nights only)
        let clear_night = night_factor * (1.0 - smoothstep(0.25, 0.45, u.cloud_density))
            * (1.0 - smoothstep(0.02, 0.10, u.rain_intensity + u.snow_intensity));
        if (clear_night > 0.05) {
            let cycle_len = 22.0;
            let cycle_idx = floor(u.time_seconds / cycle_len);
            let cycle_t = fract(u.time_seconds / cycle_len) * cycle_len;
            if (cycle_t < 0.65) {
                let prog = cycle_t / 0.65;
                let seed_a = hash21(vec2<f32>(cycle_idx, 13.7));
                let seed_b = hash21(vec2<f32>(cycle_idx, 29.3));
                let start_p = vec2<f32>(0.20 + seed_a * 0.55, 0.72 + seed_b * 0.20);
                let dir = normalize(vec2<f32>(0.82, -0.45));
                let head = start_p + dir * (prog * 0.34);
                var rel = uv - head;
                rel.x *= aspect;
                let dir_asp = normalize(vec2<f32>(dir.x * aspect, dir.y));
                let along = dot(rel, -dir_asp);
                let perp = abs(dot(rel, vec2<f32>(-dir_asp.y, dir_asp.x)));
                let trail_len = 0.11;
                if (along >= 0.0 && along <= trail_len) {
                    let core = smoothstep(0.0024, 0.0, perp);
                    let tail = (1.0 - along / trail_len) * (1.0 - along / trail_len);
                    let life_env = sin(prog * 3.14159265);
                    color += vec3<f32>(0.90, 0.95, 1.0) * core * tail * life_env * clear_night * 0.85;
                }
            }
        }
    }

    // 4. Apple-Style 2-Layer Parallax Volumetric Clouds with Continuous Ambient Drift
    var custom_overlay_alpha = 0.0;
    var main_cloud_mask = 0.0;
    if (u.cloud_density > 0.02) {
        // Non-zero baseline ambient wind so clouds ALWAYS glide gently even in calm air
        let effective_wind = max(u.wind_speed, 0.14);
        let wind_dir = vec2<f32>(sin(u.wind_angle_rad) * 0.72 + 0.34, 0.03);
        let canopy_mask = smoothstep(0.32, 0.70, uv.y);

        if (canopy_mask > 0.002) {
            let persp_y = pow(clamp((uv.y - 0.26) / 0.74, 0.02, 1.0), 0.76);

            // Layer A: High wispy parallax canopy (0.45x drift speed)
            let drift_a = wind_dir * u.time_seconds * (0.012 + effective_wind * 0.024) * 0.45;
            let p_a = vec2<f32>(uv.x * aspect * 1.15, persp_y * 2.65) + drift_a;
            let wisp = fbm2(p_a + vec2<f32>(u.time_seconds * 0.006, 0.0));
            let wisp_cov = smoothstep(mix(0.72, 0.32, u.cloud_density), 0.92, wisp);
            let wisp_alpha = wisp_cov * smoothstep(0.42, 0.82, uv.y) * clamp(u.cloud_density * 0.42, 0.0, 0.34);
            let wisp_col = mix(palette.cloud_shadow, palette.cloud_light, 0.72);
            color = mix(color, wisp_col, wisp_alpha);

            // Layer B: Main volumetric billowing canopy (1.0x drift + organic internal morph)
            let drift_b = wind_dir * u.time_seconds * (0.018 + effective_wind * 0.042);
            let morph_b = vec2<f32>(u.time_seconds * 0.018, -u.time_seconds * 0.012);
            let p_b = vec2<f32>(uv.x * aspect * 1.55, persp_y * 2.25) + drift_b;
            let density_b = sample_cloud_density(p_b, morph_b);

            let thresh = mix(0.66, 0.23, clamp(u.cloud_density, 0.0, 1.0));
            let coverage_b = smoothstep(thresh, thresh + 0.30, density_b);

            // Directional self-shadowing (sunlit silver ridges + velvety undersides)
            let light_dir = normalize(vec2<f32>((sun_pos.x - 0.5) * 0.65, 0.88));
            let density_light = sample_cloud_density(p_b + light_dir * 0.13, morph_b);
            let shadow_occ = clamp((density_light - density_b) * 2.85 + 0.46, 0.0, 1.0);
            let ridge_pop = smoothstep(0.42, 0.86, density_b) * 0.24;
            let height_lit = smoothstep(0.36, 0.96, uv.y) * 0.26;
            let lit_factor = clamp((1.0 - shadow_occ) * 0.88 + height_lit + ridge_pop, 0.0, 1.0);

            var cloud_col = mix(palette.cloud_shadow, palette.cloud_light, lit_factor);

            // Night moonlight silver rim highlight on cloud ridges
            if (night_factor > 0.05) {
                let moon_rim = pow(clamp(lit_factor, 0.0, 1.0), 2.4) * night_factor * 0.22;
                cloud_col += vec3<f32>(0.55, 0.68, 0.88) * moon_rim;
            }

            let cloud_alpha = coverage_b * canopy_mask * clamp(u.cloud_density * 1.10, 0.0, 0.90);
            color = mix(color, cloud_col, cloud_alpha);
            main_cloud_mask = cloud_alpha;
            custom_overlay_alpha = max(custom_overlay_alpha, max(wisp_alpha, cloud_alpha) * 0.48);
        }
    }

    // 5. Storm In-Cloud Diffuse Sheet Lightning (illuminates cloud ridges from within)
    let storm_energy = max(u.thunder_strength, smoothstep(0.75, 1.0, u.rain_intensity) * 0.65);
    if (storm_energy > 0.05) {
        let cycle = fract(u.time_seconds * 0.16);
        let cycle_id = floor(u.time_seconds * 0.16);
        // Naturalistic double-pulse sheet flash
        let pulse_1 = exp(-pow((cycle - 0.78) * 42.0, 2.0));
        let pulse_2 = exp(-pow((cycle - 0.83) * 30.0, 2.0)) * 0.65;
        let flash = (pulse_1 + pulse_2) * storm_energy;
        if (flash > 0.005) {
            let cell_x = 0.22 + hash21(vec2<f32>(cycle_id, 4.1)) * 0.56;
            let cell_y = 0.66 + hash21(vec2<f32>(cycle_id, 9.7)) * 0.24;
            var d = uv - vec2<f32>(cell_x, cell_y);
            d.x *= aspect;
            let local_glow = exp(-length(d) * 2.6) * (0.35 + 0.65 * main_cloud_mask);
            color += vec3<f32>(0.72, 0.82, 1.0) * flash * local_glow * 0.52;
        }
    }

    // 6. Tranquil Lower-Half Atmospheric Haze + Drifting Winter Frost / Rain Mist Veils
    let lower_haze_band = 1.0 - smoothstep(0.0, 0.60, uv.y);
    let mist_drift = fbm2(vec2<f32>(uv.x * aspect * 1.8 + u.time_seconds * 0.015, uv.y * 2.5));
    let snow_mist = u.snow_intensity * 0.14 * (0.65 + 0.35 * mist_drift);
    let rain_mist = u.rain_intensity * 0.12 * (0.65 + 0.35 * mist_drift);
    let haze_strength = clamp(
        0.16 + u.fog_level * 0.50 + u.cloud_density * 0.13 + snow_mist + rain_mist,
        0.0,
        0.78,
    );
    let haze_alpha = lower_haze_band * haze_strength;
    color = mix(color, palette.haze, haze_alpha);
    custom_overlay_alpha = max(custom_overlay_alpha, haze_alpha * 0.32);

    // 7. Restrained blend with preset sky_tint
    let tint_w = clamp(u.sky_tint.a, 0.0, 0.16) * (1.0 - max(u.snow_intensity, u.rain_intensity) * 0.45);
    color = mix(color, color * 0.65 + u.sky_tint.rgb * 0.35, tint_w);

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), custom_overlay_alpha);
}
