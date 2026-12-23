//! Unit & integration tests for `WeatherTransition`, `ParticleSeed` generation,
//! `CUSTOM_BG` texture loader + UV mapping, and GPU uniform alignment.

use std::error::Error;
use std::fs;
use std::time::{Duration, Instant};

use aerowall_core::models::{
    BgFitMode, TempUnit, TextAlign, TimeFormat, WeatherOverride, WidgetAnchor, WidgetLayout,
    WidgetType,
};
use aerowall_core::weather::ResolvedWeatherParams;
use aerowall_engine::renderer::background::{load_background_image, map_background_uv};
use aerowall_engine::renderer::widget_format::{
    FALLBACK_DATE_FORMAT, WidgetDataContext, format_clock, format_date_safe, format_weather_badge,
    format_widget_text, parse_hex_rgba,
};
use aerowall_engine::renderer::{
    FrameTimeTracker, PARTICLE_COUNT, ParticleSeed, SLIDER_TRANSITION_DURATION_SECS,
    WEATHER_TRANSITION_DURATION_SECS, WeatherTransition, WeatherUniforms,
    active_particle_instance_count, cinematic_particle_instance_count, generate_particle_seeds,
};
use chrono::Local;
use tempfile::tempdir;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn weather_transition_converges_smoothly_and_clamps_large_dt() {
    let clear = ResolvedWeatherParams::from_override(&WeatherOverride {
        cloud_density: 0.0,
        rain_intensity: 0.0,
        ..WeatherOverride::default()
    });
    let storm = ResolvedWeatherParams::from_override(&WeatherOverride {
        cloud_density: 1.0,
        rain_intensity: 1.0,
        ..WeatherOverride::default()
    });

    let mut tr = WeatherTransition::new(&clear);
    tr.set_target(&storm, WEATHER_TRANSITION_DURATION_SECS);
    assert!(tr.is_transitioning());

    // Simulate a huge 10-second pause spike: dt must be clamped to 0.25s (not instant jump)
    assert!(tr.advance(10.0));
    assert!(
        tr.current().cloud_density < 0.1,
        "clamped 0.25s step should stay near start, got {}",
        tr.current().cloud_density
    );

    // Advance smoothly to completion (2.5s total)
    for _ in 0..20 {
        let _ = tr.advance(0.15);
    }
    assert!(!tr.is_transitioning());
    assert!((tr.current().cloud_density - 1.0).abs() < 1e-5);
    assert!((tr.current().rain_intensity - 1.0).abs() < 1e-5);

    // Slider fast transition (0.08s) converges in <= 100ms
    tr.set_target(&clear, SLIDER_TRANSITION_DURATION_SECS);
    assert!(!tr.advance(0.10));
    assert!((tr.current().cloud_density - 0.0).abs() < 1e-5);
}

#[test]
fn particle_seeds_and_active_instance_scaling_meet_budget() {
    assert_eq!(PARTICLE_COUNT, 2_400);
    assert_eq!(std::mem::size_of::<ParticleSeed>(), 16);
    assert_eq!(std::mem::size_of::<WeatherUniforms>(), 80);
    assert_eq!(std::mem::size_of::<WeatherUniforms>() % 16, 0);

    let seeds_a = generate_particle_seeds(PARTICLE_COUNT);
    let seeds_b = generate_particle_seeds(PARTICLE_COUNT);
    assert_eq!(seeds_a.len(), 2_400);
    assert_eq!(seeds_a, seeds_b, "particle seeds must be deterministic");

    for s in &seeds_a {
        assert!((0.0..1.0).contains(&s.seed_x));
        assert!((0.0..1.0).contains(&s.seed_y));
        assert!((0.15..=1.0).contains(&s.depth));
    }

    assert_eq!(active_particle_instance_count(0.0, 0.0), 0);
    assert_eq!(active_particle_instance_count(0.001, 0.001), 0);
    assert_eq!(active_particle_instance_count(1.0, 0.0), 2_400);
    assert_eq!(active_particle_instance_count(0.0, 1.0), 2_400);
    assert_eq!(active_particle_instance_count(0.5, 0.5), 2_400);
    assert_eq!(active_particle_instance_count(0.5, 0.0), 1_200);
}

#[test]
fn custom_background_loads_valid_png_rejects_corrupt_and_maps_uv_modes() -> TestResult {
    let dir = tempdir()?;

    // 1. Valid PNG loads cleanly
    let png_path = dir.path().join("valid_bg.png");
    let img = image::RgbaImage::from_pixel(16, 8, image::Rgba([10, 20, 30, 255]));
    img.save(&png_path)?;

    let loaded = load_background_image(&png_path)?;
    assert_eq!(loaded.width, 16);
    assert_eq!(loaded.height, 8);
    assert_eq!(loaded.rgba8.len(), 16 * 8 * 4);

    // 2. Missing file returns error cleanly (fallback triggered by renderer)
    let missing = dir.path().join("does_not_exist.png");
    assert!(load_background_image(&missing).is_err());

    // 3. Corrupt file returns error cleanly without panicking
    let corrupt = dir.path().join("corrupt.png");
    fs::write(&corrupt, b"not a valid png image")?;
    assert!(load_background_image(&corrupt).is_err());

    // 4. UV mapping for Fill / Fit / Center on 1920x1080 screen with 1000x1000 square image
    let center_fill = map_background_uv(
        [0.5, 0.5],
        [1920.0, 1080.0],
        [1000.0, 1000.0],
        BgFitMode::Fill,
    );
    assert!((center_fill[0] - 0.5).abs() < 1e-5);
    assert!((center_fill[1] - 0.5).abs() < 1e-5);

    // In Fit mode, left edge (0.0) of a 16:9 screen falls outside [0, 1] of a 1:1 image (pillarboxed)
    let left_fit = map_background_uv(
        [0.0, 0.5],
        [1920.0, 1080.0],
        [1000.0, 1000.0],
        BgFitMode::Fit,
    );
    assert!(left_fit[0] < 0.0);

    // In Center mode, a 1920x1080 screen with 960x540 image maps screen x=0.25 to image x=0.0
    let left_center = map_background_uv(
        [0.25, 0.5],
        [1920.0, 1080.0],
        [960.0, 540.0],
        BgFitMode::Center,
    );
    assert!((left_center[0] - 0.0).abs() < 1e-5);

    Ok(())
}

#[test]
fn widget_format_handles_clock_safe_date_vietnamese_unicode_and_hex_rgba() {
    let now = Local::now();

    // 1. Clock 12H / 24H with and without seconds
    let c24 = format_clock(now, TimeFormat::H24, false);
    let c24s = format_clock(now, TimeFormat::H24, true);
    let c12 = format_clock(now, TimeFormat::H12, false);
    let c12s = format_clock(now, TimeFormat::H12, true);
    assert_eq!(c24.len(), 5);
    assert_eq!(c24s.len(), 8);
    assert!(c12.ends_with("AM") || c12.ends_with("PM"));
    assert!(c12s.ends_with("AM") || c12s.ends_with("PM"));

    // 2. Date formatting: valid pattern works, invalid strftime falls back cleanly (zero panic)
    let valid_date = format_date_safe(now, "%Y-%m-%d");
    assert_eq!(valid_date.len(), 10);
    let fallback_date = format_date_safe(now, "%Q %invalid %99Z");
    assert_eq!(fallback_date, now.format(FALLBACK_DATE_FORMAT).to_string());

    // 3. Weather badge: C vs F, None temperature, Vietnamese Unicode
    let vn = format_weather_badge(Some(24.4), TempUnit::C, "Mưa nhẹ", Some("Hà Nội"));
    assert_eq!(vn, "Hà Nội · 24°C · Mưa nhẹ");

    let f_str = format_weather_badge(Some(0.0), TempUnit::F, "Clear Sky", None);
    assert_eq!(f_str, "32°F · Clear Sky");

    let missing_temp = format_weather_badge(None, TempUnit::C, "Atmosphere", None);
    assert_eq!(missing_temp, "Atmosphere");

    let missing_temp_with_city = format_weather_badge(None, TempUnit::C, "Snow", Some("Hà Nội"));
    assert_eq!(missing_temp_with_city, "Hà Nội · Snow");

    // 4. Full format_widget_text dispatch
    let ctx = WidgetDataContext {
        now_local: now,
        temp_c: Some(24.0),
        condition_label: "Mưa nhẹ".to_owned(),
        city_name: Some("Hà Nội".to_owned()),
    };
    let widget = WidgetLayout {
        widget_id: "w-weather".to_owned(),
        preset_id: "p1".to_owned(),
        widget_type: WidgetType::WeatherBadge,
        enabled: true,
        pos_x_pct: 0.9,
        pos_y_pct: 0.1,
        anchor: WidgetAnchor::TopRight,
        font_family: "Segoe UI".to_owned(),
        font_size: 24,
        font_weight: 500,
        text_align: TextAlign::Right,
        color_hex: "#FFFFFF".to_owned(),
        opacity: 0.9,
        shadow_enabled: true,
        shadow_color: "#000000".to_owned(),
        time_format: TimeFormat::H24,
        show_seconds: false,
        date_format: "%A, %B %d".to_owned(),
        temp_unit: TempUnit::C,
    };
    assert_eq!(format_widget_text(&widget, &ctx), "Hà Nội · 24°C · Mưa nhẹ");

    // 5. parse_hex_rgba bounds & fallback
    assert_eq!(parse_hex_rgba("#FF8000", 1.0), [255, 128, 0, 255]);
    assert_eq!(parse_hex_rgba("#000000", 0.5), [0, 0, 0, 128]);
    assert_eq!(parse_hex_rgba("bad-hex", 0.5), [255, 255, 255, 128]);
}

#[test]
fn frame_time_tracker_computes_fps_percentiles_and_ignores_pause_gaps() -> TestResult {
    let mut tracker = FrameTimeTracker::new();
    assert!(tracker.summary().is_none());

    let t0 = Instant::now();
    let _ = tracker.record_frame(t0);
    for i in 1..=60_u64 {
        let dt = tracker.record_frame(t0 + Duration::from_micros(i * 16_667));
        assert!((0.001..=0.05).contains(&dt));
    }

    // Simulate a 2-second pause resume gap: must be ignored in rolling FPS stats
    tracker.reset_gap();
    let t_resume = t0 + Duration::from_secs(3);
    let _ = tracker.record_frame(t_resume);
    let _ = tracker.record_frame(t_resume + Duration::from_micros(16_667));

    let summary = tracker
        .summary()
        .ok_or("summary should exist after recording frames")?;
    assert_eq!(summary.sample_count, 61);
    assert!(
        (summary.delivered_fps - 60.0).abs() < 0.5,
        "expected ~60 FPS, got {:.2}",
        summary.delivered_fps
    );
    assert!(summary.frame_ms_p95 <= 17.0);
    assert!(summary.frame_ms_p99 <= 17.0);
    Ok(())
}

#[test]
fn cinematic_particle_scaling_and_stratified_dof_depths() {
    assert_eq!(cinematic_particle_instance_count(0.0, 0.0, 1.0), 0);

    let light_snow = cinematic_particle_instance_count(0.0, 0.25, 1.0);
    let heavy_snow = cinematic_particle_instance_count(0.0, 1.0, 1.0);
    assert!((110..=250).contains(&light_snow));
    assert!((500..=600).contains(&heavy_snow));

    let heavy_rain = cinematic_particle_instance_count(1.0, 0.0, 1.0);
    assert!((900..=1000).contains(&heavy_rain));

    let eco_snow = cinematic_particle_instance_count(0.0, 1.0, 0.6);
    assert!(eco_snow < heavy_snow);

    // Verify 3-layer Depth-of-Field stratification (~60% far, ~33% mid, ~7% foreground bokeh)
    let seeds = generate_particle_seeds(PARTICLE_COUNT);
    let far = seeds.iter().filter(|s| s.depth < 0.42).count();
    let bokeh = seeds.iter().filter(|s| s.depth >= 0.78).count();
    assert!(
        far > 1_200,
        "expected majority far-layer particles, got {far}"
    );
    assert!(
        (100..=260).contains(&bokeh),
        "expected sparse ~7% foreground bokeh layer, got {bokeh}"
    );
}

#[test]
fn v1_2_atmosphere_shader_contains_parallax_and_apple_effects() {
    use aerowall_engine::renderer::ATMOSPHERE_WGSL_SOURCE;

    assert!(ATMOSPHERE_WGSL_SOURCE.contains("effective_wind"));
    assert!(ATMOSPHERE_WGSL_SOURCE.contains("beam_pattern"));
    assert!(ATMOSPHERE_WGSL_SOURCE.contains("moon_rim"));
    assert!(ATMOSPHERE_WGSL_SOURCE.contains("storm_energy"));
    assert!(ATMOSPHERE_WGSL_SOURCE.contains("trail_len"));
}
