//! Deterministic unit & integration tests for `aerowall-core::weather`:
//! WMO mapping, sunrise/sunset solar math, geocoding validation, and exponential backoff.

use std::time::Duration;

use aerowall_core::error::CoreError;
use aerowall_core::models::{WeatherOverride, is_valid_hex_rgb};
use aerowall_core::weather::{
    GEOCODING_DEBOUNCE_MS, GEOCODING_MIN_QUERY_CHARS, LiveWeatherReading, ResolvedWeatherParams,
    WEATHER_BACKOFF_SECONDS, WEATHER_CACHE_MAX_AGE_HOURS, backoff_delay_for_failure,
    compute_solar_day_progress, map_wmo_to_params, parse_sun_time_minutes,
    validate_geocoding_query,
};

fn reading_with_wmo(wmo_code: u8) -> LiveWeatherReading {
    LiveWeatherReading {
        wmo_code,
        temp_c: 22.0,
        cloud_cover_pct: 50.0,
        rain_mm: 0.0,
        snowfall_cm: 0.0,
        wind_kph: 20.0,
        wind_direction_deg: 90.0,
        is_day: true,
        sunrise: "2026-12-22T06:00".to_owned(),
        sunset: "2026-12-22T18:00".to_owned(),
        fetched_at: "2026-12-22T05:00:00Z".to_owned(),
    }
}

#[test]
fn wmo_groups_map_to_bounded_params_without_panicking() {
    let codes = [0_u8, 1, 2, 3, 45, 48, 53, 63, 73, 81, 86, 95, 99, 77, 12];
    for code in codes {
        let p = map_wmo_to_params(&reading_with_wmo(code));
        assert!((0.0..=1.0).contains(&p.cloud_density));
        assert!((0.0..=1.0).contains(&p.rain_intensity));
        assert!((0.0..=1.0).contains(&p.snow_intensity));
        assert!((0.0..=1.0).contains(&p.wind_speed));
        assert!((-45..=45).contains(&p.wind_angle));
        assert!((0.0..=1.0).contains(&p.fog_level));
        assert!(is_valid_hex_rgb(&p.sky_tint));
        assert_ne!(p.condition_label, "");
    }

    let fog = map_wmo_to_params(&reading_with_wmo(45));
    assert!(fog.fog_level >= 0.75);

    let rain = map_wmo_to_params(&reading_with_wmo(63));
    assert!(rain.rain_intensity >= 0.6);
    assert!((rain.snow_intensity - 0.0).abs() < f32::EPSILON);

    let snow = map_wmo_to_params(&reading_with_wmo(73));
    assert!(snow.snow_intensity >= 0.55);

    let storm = map_wmo_to_params(&reading_with_wmo(95));
    assert!(storm.is_thunderstorm);
    assert!(storm.rain_intensity >= 0.8);
}

#[test]
fn solar_day_progress_maps_sunrise_noon_sunset_midnight_and_fallback() {
    assert_eq!(parse_sun_time_minutes("06:30"), Some(390.0));
    assert_eq!(parse_sun_time_minutes("2026-12-22T17:45"), Some(1065.0));
    assert_eq!(parse_sun_time_minutes("bad"), None);

    let sr = Some(360.0_f32); // 06:00
    let ss = Some(1080.0_f32); // 18:00

    let at_sunrise = compute_solar_day_progress(360.0, sr, ss);
    let at_noon = compute_solar_day_progress(720.0, sr, ss);
    let at_sunset = compute_solar_day_progress(1080.0, sr, ss);
    let at_midnight = compute_solar_day_progress(0.0, sr, ss);

    assert!((at_sunrise - 0.25).abs() < 1e-4);
    assert!((at_noon - 0.50).abs() < 1e-4);
    assert!((at_sunset - 0.75).abs() < 1e-4);
    assert!(at_midnight < 0.01 || at_midnight > 0.99);

    // Fallback when sunrise/sunset are missing
    let fallback = compute_solar_day_progress(720.0, None, None);
    assert!((fallback - 0.50).abs() < 1e-4);
}

#[test]
fn geocoding_query_validation_and_backoff_schedule() {
    assert_eq!(GEOCODING_MIN_QUERY_CHARS, 2);
    assert_eq!(GEOCODING_DEBOUNCE_MS, 400);
    assert_eq!(WEATHER_CACHE_MAX_AGE_HOURS, 6);
    assert_eq!(WEATHER_BACKOFF_SECONDS, [60, 300, 900]);

    assert_eq!(
        validate_geocoding_query("  Hà Nội  ").ok().as_deref(),
        Some("Hà Nội")
    );
    assert_eq!(validate_geocoding_query("NY").ok().as_deref(), Some("NY"));

    assert!(matches!(
        validate_geocoding_query(""),
        Err(CoreError::Validation(_))
    ));
    assert!(matches!(
        validate_geocoding_query("a"),
        Err(CoreError::Validation(_))
    ));
    assert!(validate_geocoding_query("Hanoi\n").is_ok()); // trailing newline is trimmed
    assert!(matches!(
        validate_geocoding_query("Ha\0noi"),
        Err(CoreError::Validation(_))
    ));

    assert_eq!(backoff_delay_for_failure(1), Duration::from_secs(60));
    assert_eq!(backoff_delay_for_failure(2), Duration::from_secs(300));
    assert_eq!(backoff_delay_for_failure(3), Duration::from_secs(900));
    assert_eq!(backoff_delay_for_failure(10), Duration::from_secs(900));

    let from_ov = ResolvedWeatherParams::from_override(&WeatherOverride {
        rain_intensity: 0.7,
        wind_angle: -20,
        ..WeatherOverride::default()
    });
    assert!((from_ov.rain_intensity - 0.7).abs() < f32::EPSILON);
    assert_eq!(from_ov.wind_angle, -20);
}
