//! Unit & integration tests for `aerowall_core::multimonitor` (`TASK-5.1`):
//! - Dual mixed-DPI setup (`1920x1200 @ 1.50x` primary + `-2560,0 2560x1440 @ 1.00x` left secondary)
//! - `Independent`, `Clone`, and `Span` surface planning (including negative monitor origins)
//! - Deterministic order-independent `topology_fingerprint` on hot-plug/DPI changes
//! - `select_widgets_for_monitor` deterministic widget ordering

use aerowall_core::layout::SafeInsets;
use aerowall_core::models::{
    MonitorProfile, MultiMonitorMode, TempUnit, TextAlign, TimeFormat, WidgetAnchor, WidgetLayout,
    WidgetType,
};
use aerowall_core::multimonitor::{
    MonitorDescriptor, SPAN_SURFACE_KEY, plan_surfaces, select_widgets_for_monitor,
    topology_fingerprint,
};

fn dual_mixed_dpi_monitors() -> Vec<MonitorDescriptor> {
    vec![
        MonitorDescriptor {
            monitor_id: r"\\.\DISPLAY1".to_owned(),
            device_name: r"\\.\DISPLAY1".to_owned(),
            left: 0,
            top: 0,
            width: 1920,
            height: 1200,
            dpi_scale: 1.5,
            is_primary: true,
            work_area_insets: SafeInsets::new(0.0, 0.0, 0.0, 72.0),
        },
        MonitorDescriptor {
            monitor_id: r"\\.\DISPLAY2".to_owned(),
            device_name: r"\\.\DISPLAY2".to_owned(),
            left: -2560,
            top: 0,
            width: 2560,
            height: 1440,
            dpi_scale: 1.0,
            is_primary: false,
            work_area_insets: SafeInsets::new(0.0, 0.0, 0.0, 40.0),
        },
    ]
}

#[test]
fn plan_surfaces_handles_independent_clone_and_negative_origin_span() {
    let monitors = dual_mixed_dpi_monitors();
    let profiles = vec![
        MonitorProfile {
            monitor_id: r"\\.\DISPLAY1".to_owned(),
            device_name: r"\\.\DISPLAY1".to_owned(),
            resolution: "1920x1200".to_owned(),
            dpi_scale: 1.5,
            active_preset_id: Some("preset-primary".to_owned()),
        },
        MonitorProfile {
            monitor_id: r"\\.\DISPLAY2".to_owned(),
            device_name: r"\\.\DISPLAY2".to_owned(),
            resolution: "2560x1440".to_owned(),
            dpi_scale: 1.0,
            active_preset_id: Some("preset-secondary".to_owned()),
        },
    ];

    // 1. Independent: 2 surfaces with distinct per-monitor presets.
    let ind = plan_surfaces(
        MultiMonitorMode::Independent,
        &monitors,
        &profiles,
        "preset-global",
    );
    assert_eq!(ind.len(), 2);
    assert_eq!(ind[0].surface_key, r"\\.\DISPLAY1");
    assert_eq!(ind[0].preset_id, "preset-primary");
    assert!((ind[0].monitor_rect.dpi_scale - 1.5).abs() < 1e-5);
    assert_eq!(ind[1].surface_key, r"\\.\DISPLAY2");
    assert_eq!(ind[1].preset_id, "preset-secondary");
    assert_eq!(ind[1].target_left, -2560);
    assert!((ind[1].monitor_rect.dpi_scale - 1.0).abs() < 1e-5);

    // Independent fallback when a monitor profile has active_preset_id = None.
    let ind_fallback = plan_surfaces(
        MultiMonitorMode::Independent,
        &monitors,
        &[],
        "preset-global",
    );
    assert_eq!(ind_fallback[0].preset_id, "preset-global");
    assert_eq!(ind_fallback[1].preset_id, "preset-global");

    // 2. Clone: 2 surfaces, both synchronized to global preset.
    let cloned = plan_surfaces(
        MultiMonitorMode::Clone,
        &monitors,
        &profiles,
        "preset-global",
    );
    assert_eq!(cloned.len(), 2);
    assert_eq!(cloned[0].preset_id, "preset-global");
    assert_eq!(cloned[1].preset_id, "preset-global");

    // 3. Span: 1 continuous surface spanning [-2560..1920) x [0..1440) -> width 4480, height 1440.
    let spanned = plan_surfaces(
        MultiMonitorMode::Span,
        &monitors,
        &profiles,
        "preset-global",
    );
    assert_eq!(spanned.len(), 1);
    assert_eq!(spanned[0].surface_key, SPAN_SURFACE_KEY);
    assert_eq!(spanned[0].target_left, -2560);
    assert_eq!(spanned[0].target_top, 0);
    assert_eq!(spanned[0].target_width, 4480);
    assert_eq!(spanned[0].target_height, 1440);
    assert_eq!(spanned[0].monitor_ids.len(), 2);
    assert_eq!(spanned[0].preset_id, "preset-global");

    // 4. Empty monitor slice returns empty Vec without panicking.
    assert_eq!(
        plan_surfaces(MultiMonitorMode::Span, &[], &profiles, "preset-global").len(),
        0
    );
}

#[test]
fn topology_fingerprint_is_order_independent_and_detects_hotplug_or_dpi_change() {
    let monitors = dual_mixed_dpi_monitors();
    let mut reversed = monitors.clone();
    reversed.reverse();

    let fp1 = topology_fingerprint(&monitors);
    let fp2 = topology_fingerprint(&reversed);
    assert_eq!(fp1, fp2);

    // Hot-unplug secondary monitor changes fingerprint.
    let fp_single = topology_fingerprint(&monitors[..1]);
    assert_ne!(fp1, fp_single);

    // DPI scale change on primary monitor changes fingerprint.
    let mut dpi_changed = monitors;
    dpi_changed[0].dpi_scale = 1.25;
    assert_ne!(fp1, topology_fingerprint(&dpi_changed));
}

#[test]
fn select_widgets_for_monitor_returns_sorted_widgets() {
    let w_weather = WidgetLayout {
        widget_id: "w3".to_owned(),
        preset_id: "p1".to_owned(),
        widget_type: WidgetType::WeatherBadge,
        enabled: true,
        pos_x_pct: 0.5,
        pos_y_pct: 0.5,
        anchor: WidgetAnchor::Center,
        font_family: "Segoe UI".to_owned(),
        font_size: 24,
        font_weight: 400,
        text_align: TextAlign::Center,
        color_hex: "#FFFFFF".to_owned(),
        opacity: 1.0,
        shadow_enabled: true,
        shadow_color: "#000000".to_owned(),
        time_format: TimeFormat::H24,
        show_seconds: false,
        date_format: "%Y-%m-%d".to_owned(),
        temp_unit: TempUnit::C,
    };
    let mut w_clock = w_weather.clone();
    w_clock.widget_id = "w1".to_owned();
    w_clock.widget_type = WidgetType::Clock;

    let selected = select_widgets_for_monitor(&[w_weather, w_clock], Some(r"\\.\DISPLAY2"));
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].widget_type, WidgetType::Clock);
    assert_eq!(selected[1].widget_type, WidgetType::WeatherBadge);
}
