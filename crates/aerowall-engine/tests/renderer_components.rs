//! Unit & integration tests for `WeatherTransition`, `ParticleSeed` generation,
//! `CUSTOM_BG` texture loader + UV mapping, and GPU uniform alignment.

use std::error::Error;
use std::fs;

use aerowall_core::models::{BgFitMode, WeatherOverride};
use aerowall_core::weather::ResolvedWeatherParams;
use aerowall_engine::renderer::background::{load_background_image, map_background_uv};
use aerowall_engine::renderer::{
    PARTICLE_COUNT, ParticleSeed, SLIDER_TRANSITION_DURATION_SECS,
    WEATHER_TRANSITION_DURATION_SECS, WeatherTransition, WeatherUniforms,
    active_particle_instance_count, generate_particle_seeds,
};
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
