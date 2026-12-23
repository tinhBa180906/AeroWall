//! Integration tests for SQLite WAL storage, ERD v1.3 migrations, repository CRUD,
//! `.awpreset` JSON/TOML/Base64 codec, and crash-safe atomic file writing.

use std::error::Error;
use std::fs;

use chrono::Utc;
use tempfile::tempdir;

use aerowall_core::db::Storage;
use aerowall_core::db::migrations::DEFAULT_PRESET_ID;
use aerowall_core::error::CoreError;
use aerowall_core::models::{
    ArtStyle, AutoPauseMode, BgFitMode, LocationCache, MonitorProfile, MultiMonitorMode, TempUnit,
    TextAlign, ThemeMode, TimeFormat, WeatherMode, WeatherOverride, WhitelistMatchRule,
    WidgetAnchor, WidgetLayout, WidgetType,
};
use aerowall_core::preset_codec::{CURRENT_PRESET_SCHEMA_VERSION, PresetDocument, write_atomic};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn file_backed_storage_enforces_wal_foreign_keys_and_idempotent_migrations() -> TestResult {
    let dir = tempdir()?;
    let db_path = dir.path().join("aerowall.db");

    let mut storage = Storage::open(&db_path)?;
    assert_eq!(storage.pragma_journal_mode()?.to_lowercase(), "wal");
    assert!(storage.pragma_foreign_keys()?);

    // Seed data exists
    let presets_before = storage.list_presets()?;
    assert_eq!(presets_before.len(), 1);
    assert_eq!(presets_before[0].name, "Minimal Sky");
    assert!(presets_before[0].is_default);

    // Re-running migrations must be idempotent with zero duplicate seed rows
    storage.run_migrations()?;
    let presets_after = storage.list_presets()?;
    assert_eq!(presets_after.len(), 1);

    let bundle = storage.get_preset_bundle(DEFAULT_PRESET_ID)?;
    assert_eq!(bundle.widgets.len(), 3);

    // Verify Apple Lock-Screen default seed positions (Date above bold Clock, Weather centered below)
    let date_w = bundle
        .widgets
        .iter()
        .find(|w| w.widget_type == WidgetType::Date)
        .ok_or("missing seeded Date widget")?;
    let clock_w = bundle
        .widgets
        .iter()
        .find(|w| w.widget_type == WidgetType::Clock)
        .ok_or("missing seeded Clock widget")?;
    let weather_w = bundle
        .widgets
        .iter()
        .find(|w| w.widget_type == WidgetType::WeatherBadge)
        .ok_or("missing seeded WeatherBadge widget")?;

    assert!(
        date_w.pos_y_pct < clock_w.pos_y_pct,
        "Date must sit above Clock in default lock-screen layout"
    );
    assert!(
        clock_w.pos_y_pct < weather_w.pos_y_pct,
        "WeatherBadge must sit below Clock in default lock-screen layout"
    );
    assert_eq!(clock_w.font_size, 112);
    assert_eq!(clock_w.font_weight, 700);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn full_repository_crud_and_cascade_delete_invariants() -> TestResult {
    let mut storage = Storage::open_in_memory()?;

    // 1. Deleting the last remaining preset must be blocked
    let delete_last = storage.delete_preset(DEFAULT_PRESET_ID);
    assert!(matches!(delete_last, Err(CoreError::Conflict(_))));

    // 2. Duplicate, rename, update, set_default
    let duplicated = storage.duplicate_preset(DEFAULT_PRESET_ID, "Rainy Neon")?;
    assert_eq!(storage.list_presets()?.len(), 2);
    assert_eq!(duplicated.widgets.len(), 3);

    storage.rename_preset(&duplicated.preset.preset_id, "Cyber Rain")?;
    let mut updated_preset = storage
        .get_preset_bundle(&duplicated.preset.preset_id)?
        .preset;
    assert_eq!(updated_preset.name, "Cyber Rain");

    updated_preset.art_style = ArtStyle::CustomBg;
    updated_preset.weather_mode = WeatherMode::Override;
    updated_preset.bg_image_path = Some(r"C:\Wallpapers\skyline.png".to_owned());
    updated_preset.bg_fit_mode = BgFitMode::Fit;
    storage.update_preset(&updated_preset)?;

    // 3. WeatherOverride upsert
    let custom_override = WeatherOverride {
        preset_id: duplicated.preset.preset_id.clone(),
        cloud_density: 0.85,
        rain_intensity: 0.70,
        snow_intensity: 0.0,
        wind_speed: 0.45,
        wind_angle: -18,
        fog_level: 0.30,
        sky_tint: "#1B263B".to_owned(),
    };
    storage.upsert_weather_override(&custom_override)?;
    let reloaded = storage.get_preset_bundle(&duplicated.preset.preset_id)?;
    assert_eq!(reloaded.weather_override, custom_override);
    assert_eq!(reloaded.preset.art_style, ArtStyle::CustomBg);
    assert_eq!(reloaded.preset.bg_fit_mode, BgFitMode::Fit);

    // 4. WidgetLayout upsert & delete
    let extra_widget = WidgetLayout {
        widget_id: "widget-custom-clock".to_owned(),
        preset_id: duplicated.preset.preset_id.clone(),
        widget_type: WidgetType::Clock,
        enabled: true,
        pos_x_pct: 0.15,
        pos_y_pct: 0.85,
        anchor: WidgetAnchor::BottomLeft,
        font_family: "JetBrains Mono".to_owned(),
        font_size: 48,
        font_weight: 700,
        text_align: TextAlign::Left,
        color_hex: "#00F5D4".to_owned(),
        opacity: 0.85,
        shadow_enabled: true,
        shadow_color: "#000000".to_owned(),
        time_format: TimeFormat::H12,
        show_seconds: true,
        date_format: "%Y-%m-%d".to_owned(),
        temp_unit: TempUnit::F,
    };
    storage.upsert_widget_layout(&extra_widget)?;
    assert_eq!(
        storage
            .list_widgets_for_preset(&duplicated.preset.preset_id)?
            .len(),
        4
    );
    storage.delete_widget_layout("widget-custom-clock")?;
    assert_eq!(
        storage
            .list_widgets_for_preset(&duplicated.preset.preset_id)?
            .len(),
        3
    );

    // 5. LocationCache + UserSettings
    let loc = LocationCache {
        location_id: 0,
        city_name: "Hanoi".to_owned(),
        latitude: 21.0285,
        longitude: 105.8542,
        wmo_code: 61,
        temp_c: 24.0,
        wind_kph: 14.5,
        sunrise: "2026-12-21T06:25:00+07:00".to_owned(),
        sunset: "2026-12-21T17:18:00+07:00".to_owned(),
        fetched_at: Utc::now().to_rfc3339(),
    };
    let loc_id = storage.upsert_location_cache(&loc)?;
    assert_eq!(storage.list_locations()?.len(), 1);
    assert_eq!(storage.get_location(loc_id)?.city_name, "Hanoi");

    let mut settings = storage.get_settings()?;
    settings.theme_mode = ThemeMode::Dark;
    settings.fps_limit = 75;
    settings.autopause_mode = AutoPauseMode::PerMonitor;
    settings.multi_monitor_mode = MultiMonitorMode::Span;
    settings.weather_sync_interval_min = 30;
    settings.active_preset_id = Some(duplicated.preset.preset_id.clone());
    settings.active_location_id = Some(loc_id);
    storage.update_settings(&settings)?;

    let reloaded_settings = storage.get_settings()?;
    assert_eq!(reloaded_settings, settings);
    assert_eq!(
        storage.get_active_location()?.map(|l| l.city_name),
        Some("Hanoi".to_owned())
    );

    // 6. MonitorProfiles
    let monitor = MonitorProfile {
        monitor_id: "DISPLAY_1".to_owned(),
        device_name: r"\\.\DISPLAY1".to_owned(),
        resolution: "2560x1440".to_owned(),
        dpi_scale: 1.25,
        active_preset_id: Some(duplicated.preset.preset_id.clone()),
    };
    storage.upsert_monitor_profile(&monitor)?;
    assert_eq!(storage.list_monitor_profiles()?.len(), 1);
    storage.set_monitor_preset("DISPLAY_1", Some(DEFAULT_PRESET_ID))?;
    assert_eq!(
        storage.list_monitor_profiles()?[0]
            .active_preset_id
            .as_deref(),
        Some(DEFAULT_PRESET_ID)
    );

    // 7. AutoPauseWhitelist
    let wl_id = storage.add_whitelist_entry("spotify.exe", WhitelistMatchRule::Exact)?;
    assert_eq!(storage.list_whitelist()?.len(), 1);
    let dup_wl = storage.add_whitelist_entry("spotify.exe", WhitelistMatchRule::Contains);
    assert!(matches!(dup_wl, Err(CoreError::Conflict(_))));
    storage.remove_whitelist_entry(wl_id)?;
    assert_eq!(storage.list_whitelist()?.len(), 0);

    // 8. Set default to duplicated, then delete it: must cascade widgets & reassign default + active_preset_id
    storage.set_default_preset(&duplicated.preset.preset_id)?;
    storage.delete_preset(&duplicated.preset.preset_id)?;

    assert_eq!(storage.list_presets()?.len(), 1);
    assert!(storage.list_presets()?[0].is_default);
    assert_eq!(
        storage
            .list_widgets_for_preset(&duplicated.preset.preset_id)?
            .len(),
        0
    );
    let final_settings = storage.get_settings()?;
    assert_eq!(
        final_settings.active_preset_id.as_deref(),
        Some(DEFAULT_PRESET_ID)
    );

    Ok(())
}

#[test]
fn preset_codec_round_trip_defaults_and_error_handling() -> TestResult {
    let storage = Storage::open_in_memory()?;
    let bundle = storage.get_preset_bundle(DEFAULT_PRESET_ID)?;
    let doc = PresetDocument::from_bundle(bundle);

    // JSON round-trip
    let json = doc.to_json_pretty()?;
    let from_json = PresetDocument::from_json(&json)?;
    assert_eq!(from_json, doc);

    // TOML round-trip
    let toml_str = doc.to_toml_string()?;
    let from_toml = PresetDocument::from_toml(&toml_str)?;
    assert_eq!(from_toml, doc);

    // Base64 round-trip
    let b64 = doc.to_base64_share()?;
    assert!(b64.starts_with("AWP1:"));
    let from_b64 = PresetDocument::from_base64_share(&b64)?;
    assert_eq!(from_b64, doc);

    // Omitted optional fields populate safe defaults (FR-SYS-01)
    let minimal_json = r#"{
        "schema_version": 1,
        "preset": {
            "preset_id": "11111111-1111-4111-8111-111111111111",
            "name": "Minimal Imported"
        }
    }"#;
    let imported = PresetDocument::from_json(minimal_json)?;
    assert_eq!(imported.preset.art_style, ArtStyle::MinimalAtmosphere);
    assert_eq!(imported.preset.weather_mode, WeatherMode::Realtime);
    assert_eq!(imported.preset.bg_fit_mode, BgFitMode::Fill);
    assert_eq!(
        imported.weather_override.preset_id,
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(imported.widgets.len(), 0);

    // Future unsupported schema_version
    let future_json = r#"{
        "schema_version": 999,
        "preset": {
            "preset_id": "22222222-2222-4222-8222-222222222222",
            "name": "Future Preset"
        }
    }"#;
    let future_err = PresetDocument::from_json(future_json);
    assert!(matches!(
        future_err,
        Err(CoreError::UnsupportedSchemaVersion {
            found: 999,
            max_supported: CURRENT_PRESET_SCHEMA_VERSION
        })
    ));

    // Malformed Base64 & JSON fail cleanly without panicking
    assert!(matches!(
        PresetDocument::from_base64_share("BAD_PREFIX:abc"),
        Err(CoreError::Serialization(_))
    ));
    assert!(matches!(
        PresetDocument::from_base64_share("AWP1:!!!not_base64!!!"),
        Err(CoreError::Serialization(_))
    ));
    assert!(matches!(
        PresetDocument::from_json("{ invalid json"),
        Err(CoreError::Serialization(_))
    ));

    Ok(())
}

#[test]
fn write_atomic_creates_overwrites_and_leaves_no_temp_files() -> TestResult {
    let dir = tempdir()?;
    let file_path = dir.path().join("export.awpreset");

    write_atomic(&file_path, b"first version")?;
    assert_eq!(fs::read_to_string(&file_path)?, "first version");

    write_atomic(&file_path, b"second version")?;
    assert_eq!(fs::read_to_string(&file_path)?, "second version");

    let entries: Vec<_> = fs::read_dir(dir.path())?.collect::<Result<Vec<_>, _>>()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].file_name(), "export.awpreset");

    Ok(())
}
