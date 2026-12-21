//! Integration tests for domain validation rules, offline cache freshness,
//! and DPI-safe widget coordinate/layout math.

use chrono::{Duration, Utc};

use aerowall_core::error::CoreError;
use aerowall_core::layout::{
    MonitorRect, SafeInsets, clamp_to_safe_area, detect_center_guides, normalized_to_physical,
    physical_to_normalized, snap_to_grid,
};
use aerowall_core::models::{
    DEFAULT_CACHE_MAX_AGE_HOURS, LocationCache, MonitorProfile, TempUnit, TextAlign, TimeFormat,
    UserSettings, WeatherOverride, WidgetAnchor, WidgetLayout, WidgetType,
};

fn sample_widget() -> WidgetLayout {
    WidgetLayout {
        widget_id: "widget-1".to_owned(),
        preset_id: "preset-1".to_owned(),
        widget_type: WidgetType::Clock,
        enabled: true,
        pos_x_pct: 0.5,
        pos_y_pct: 0.25,
        anchor: WidgetAnchor::Center,
        font_family: "Segoe UI".to_owned(),
        font_size: 72,
        font_weight: 400,
        text_align: TextAlign::Center,
        color_hex: "#FFFFFF".to_owned(),
        opacity: 0.9,
        shadow_enabled: true,
        shadow_color: "#000000".to_owned(),
        time_format: TimeFormat::H24,
        show_seconds: false,
        date_format: "%A, %B %d".to_owned(),
        temp_unit: TempUnit::C,
    }
}

#[test]
fn rejects_invalid_user_settings_bounds() {
    for bad_fps in [0, 14, 145, 240] {
        let s = UserSettings {
            fps_limit: bad_fps,
            ..UserSettings::default()
        };
        assert!(matches!(s.validate(), Err(CoreError::Validation(_))));
    }

    for bad_interval in [0, 4, 61, 120] {
        let s = UserSettings {
            weather_sync_interval_min: bad_interval,
            ..UserSettings::default()
        };
        assert!(matches!(s.validate(), Err(CoreError::Validation(_))));
    }

    let bad_singleton = UserSettings {
        setting_id: 2,
        ..UserSettings::default()
    };
    assert!(matches!(
        bad_singleton.validate(),
        Err(CoreError::Validation(_))
    ));
}

#[test]
fn rejects_invalid_weather_override_and_hex_colors() {
    for bad_angle in [-46, 46, -90, 90] {
        let w = WeatherOverride {
            wind_angle: bad_angle,
            ..WeatherOverride::default()
        };
        assert!(matches!(w.validate(), Err(CoreError::Validation(_))));
    }

    for bad_hex in ["FFF", "#FFF", "#GGGGGG", "4A90E2", "#12345678"] {
        let w = WeatherOverride {
            sky_tint: bad_hex.to_owned(),
            ..WeatherOverride::default()
        };
        assert!(matches!(w.validate(), Err(CoreError::Validation(_))));
    }

    let bad_density = WeatherOverride {
        cloud_density: 1.5,
        ..WeatherOverride::default()
    };
    assert!(matches!(
        bad_density.validate(),
        Err(CoreError::Validation(_))
    ));
}

#[test]
fn rejects_invalid_widget_typography_and_opacity() {
    for bad_size in [10, 15, 241, 300] {
        let mut w = sample_widget();
        w.font_size = bad_size;
        assert!(matches!(w.validate(), Err(CoreError::Validation(_))));
    }

    for bad_opacity in [0.05, 0.0, -0.1, 1.2, f32::NAN] {
        let mut w = sample_widget();
        w.opacity = bad_opacity;
        assert!(matches!(w.validate(), Err(CoreError::Validation(_))));
    }

    for bad_hex in ["FFF", "#GGGGGG"] {
        let mut w = sample_widget();
        w.color_hex = bad_hex.to_owned();
        assert!(matches!(w.validate(), Err(CoreError::Validation(_))));
    }

    let mut bad_shadow = sample_widget();
    bad_shadow.shadow_color = "000000".to_owned();
    assert!(matches!(
        bad_shadow.validate(),
        Err(CoreError::Validation(_))
    ));
}

#[test]
fn rejects_invalid_location_and_monitor_bounds() {
    let base_loc = LocationCache {
        location_id: 0,
        city_name: "Hanoi".to_owned(),
        latitude: 21.0285,
        longitude: 105.8542,
        wmo_code: 3,
        temp_c: 26.5,
        wind_kph: 12.0,
        sunrise: "2026-12-21T06:25:00+07:00".to_owned(),
        sunset: "2026-12-21T17:18:00+07:00".to_owned(),
        fetched_at: Utc::now().to_rfc3339(),
    };
    assert!(base_loc.validate().is_ok());

    let mut bad_lat = base_loc.clone();
    bad_lat.latitude = 90.5;
    assert!(matches!(bad_lat.validate(), Err(CoreError::Validation(_))));

    let mut bad_lon = base_loc.clone();
    bad_lon.longitude = -181.0;
    assert!(matches!(bad_lon.validate(), Err(CoreError::Validation(_))));

    let mut bad_wmo = base_loc;
    bad_wmo.wmo_code = 100;
    assert!(matches!(bad_wmo.validate(), Err(CoreError::Validation(_))));

    let bad_monitor = MonitorProfile {
        monitor_id: "mon-1".to_owned(),
        device_name: r"\\.\DISPLAY1".to_owned(),
        resolution: "1920x1080".to_owned(),
        dpi_scale: 0.0,
        active_preset_id: None,
    };
    assert!(matches!(
        bad_monitor.validate(),
        Err(CoreError::Validation(_))
    ));
}

#[test]
fn location_cache_is_fresh_respects_six_hour_boundary() {
    let now = Utc::now();
    let make_loc = |fetched: String| LocationCache {
        location_id: 1,
        city_name: "Tokyo".to_owned(),
        latitude: 35.6762,
        longitude: 139.6503,
        wmo_code: 1,
        temp_c: 14.2,
        wind_kph: 8.5,
        sunrise: "2026-12-21T06:47:00+09:00".to_owned(),
        sunset: "2026-12-21T16:32:00+09:00".to_owned(),
        fetched_at: fetched,
    };

    let fresh = make_loc((now - Duration::hours(5) - Duration::minutes(59)).to_rfc3339());
    assert!(fresh.is_fresh(now, DEFAULT_CACHE_MAX_AGE_HOURS));

    let exact_boundary = make_loc((now - Duration::hours(6)).to_rfc3339());
    assert!(exact_boundary.is_fresh(now, DEFAULT_CACHE_MAX_AGE_HOURS));

    let stale = make_loc((now - Duration::hours(6) - Duration::seconds(1)).to_rfc3339());
    assert!(!stale.is_fresh(now, DEFAULT_CACHE_MAX_AGE_HOURS));

    let malformed = make_loc("not-a-timestamp".to_owned());
    assert!(!malformed.is_fresh(now, DEFAULT_CACHE_MAX_AGE_HOURS));
}

#[test]
fn layout_round_trip_across_resolutions_dpi_and_anchors() {
    let monitors = [
        MonitorRect::new(1920.0, 1080.0, 1.0, SafeInsets::new(0.0, 0.0, 0.0, 48.0)),
        MonitorRect::new(
            2560.0,
            1440.0,
            1.25,
            SafeInsets::from_logical(0.0, 0.0, 0.0, 48.0, 1.25),
        ),
        MonitorRect::new(
            3840.0,
            2160.0,
            1.5,
            SafeInsets::from_logical(0.0, 0.0, 0.0, 48.0, 1.5),
        ),
    ];

    let anchors = [
        WidgetAnchor::TopLeft,
        WidgetAnchor::TopCenter,
        WidgetAnchor::TopRight,
        WidgetAnchor::CenterLeft,
        WidgetAnchor::Center,
        WidgetAnchor::CenterRight,
        WidgetAnchor::BottomLeft,
        WidgetAnchor::BottomCenter,
        WidgetAnchor::BottomRight,
    ];

    let logical_widget_size = (320.0_f32, 96.0_f32);
    let sample_coords = [(0.12_f32, 0.18_f32), (0.5, 0.5), (0.87, 0.79)];

    for monitor in &monitors {
        let physical_size = monitor.logical_to_physical_size(logical_widget_size);
        let back_logical = monitor.physical_to_logical_size(physical_size);
        assert!((back_logical.0 - logical_widget_size.0).abs() < 1e-4);
        assert!((back_logical.1 - logical_widget_size.1).abs() < 1e-4);

        for anchor in anchors {
            for &(nx, ny) in &sample_coords {
                let (px, py) = normalized_to_physical(nx, ny, physical_size, anchor, monitor);
                let (rx, ry) = physical_to_normalized(px, py, physical_size, anchor, monitor);
                assert!(
                    (rx - nx).abs() < 1e-4,
                    "X drift exceeded 1e-4 for {anchor:?} on {}x{}@{}: {rx} vs {nx}",
                    monitor.width_px,
                    monitor.height_px,
                    monitor.dpi_scale
                );
                assert!(
                    (ry - ny).abs() < 1e-4,
                    "Y drift exceeded 1e-4 for {anchor:?} on {}x{}@{}: {ry} vs {ny}",
                    monitor.width_px,
                    monitor.height_px,
                    monitor.dpi_scale
                );
            }
        }
    }
}

#[test]
fn clamp_to_safe_area_prevents_negative_and_taskbar_overlap() {
    let monitor = MonitorRect::new(1920.0, 1080.0, 1.0, SafeInsets::new(12.0, 10.0, 12.0, 48.0));
    let widget_size = (300.0, 100.0);

    let (clamped_tl_x, clamped_tl_y) = clamp_to_safe_area(-50.0, -20.0, widget_size, &monitor);
    assert!((clamped_tl_x - 12.0).abs() < f32::EPSILON);
    assert!((clamped_tl_y - 10.0).abs() < f32::EPSILON);

    let (clamped_br_x, clamped_br_y) = clamp_to_safe_area(1900.0, 1050.0, widget_size, &monitor);
    assert!((clamped_br_x - (1920.0 - 12.0 - 300.0)).abs() < f32::EPSILON);
    assert!((clamped_br_y - (1080.0 - 48.0 - 100.0)).abs() < f32::EPSILON);
}

#[test]
fn snap_to_grid_and_center_guides_work_accurately() {
    let snapped = snap_to_grid(0.246, 0.05, 0.01);
    assert!((snapped - 0.25).abs() < 1e-5);

    let unsnapped = snap_to_grid(0.23, 0.05, 0.01);
    assert!((unsnapped - 0.23).abs() < 1e-5);

    let guides = detect_center_guides(0.504, 0.30, 0.01);
    assert!(guides.vertical_center_active);
    assert!(!guides.horizontal_center_active);
    assert!((guides.snapped_x_pct - 0.5).abs() < f32::EPSILON);
    assert!((guides.snapped_y_pct - 0.30).abs() < f32::EPSILON);
}
