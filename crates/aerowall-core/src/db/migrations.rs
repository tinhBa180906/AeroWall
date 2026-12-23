//! Versioned, idempotent SQLite ERD v1.3 schema migrations and bootstrap seeding.

use rusqlite::{Connection, params};

use crate::error::{CoreError, CoreResult};
use crate::models::{
    ArtStyle, AutoPauseMode, BgFitMode, MultiMonitorMode, TextAlign, ThemeMode, TimeFormat,
    WeatherMode, WeatherOverride, WidgetAnchor, WidgetType, now_utc_rfc3339,
};

/// Current database schema version.
pub const CURRENT_DB_SCHEMA_VERSION: i64 = 2;

/// Deterministic UUID for the initial seeded `"Minimal Sky"` preset.
pub const DEFAULT_PRESET_ID: &str = "00000000-0000-4000-8000-000000000001";
const DEFAULT_CLOCK_WIDGET_ID: &str = "00000000-0000-4000-8000-000000000011";
const DEFAULT_DATE_WIDGET_ID: &str = "00000000-0000-4000-8000-000000000012";
const DEFAULT_WEATHER_WIDGET_ID: &str = "00000000-0000-4000-8000-000000000013";

const MIGRATION_V1_SQL: &str = r"
CREATE TABLE IF NOT EXISTS location_cache (
    location_id INTEGER PRIMARY KEY AUTOINCREMENT,
    city_name   TEXT NOT NULL,
    latitude    REAL NOT NULL CHECK (latitude >= -90.0 AND latitude <= 90.0),
    longitude   REAL NOT NULL CHECK (longitude >= -180.0 AND longitude <= 180.0),
    wmo_code    INTEGER NOT NULL CHECK (wmo_code >= 0 AND wmo_code <= 99),
    temp_c      REAL NOT NULL,
    wind_kph    REAL NOT NULL CHECK (wind_kph >= 0.0),
    sunrise     TEXT NOT NULL,
    sunset      TEXT NOT NULL,
    fetched_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS presets (
    preset_id     TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    art_style     TEXT NOT NULL CHECK (art_style IN ('MINIMAL_ATMOSPHERE', 'PIXEL_ART', 'CUSTOM_BG')),
    weather_mode  TEXT NOT NULL CHECK (weather_mode IN ('REALTIME', 'OVERRIDE')),
    bg_image_path TEXT,
    bg_fit_mode   TEXT NOT NULL DEFAULT 'FILL' CHECK (bg_fit_mode IN ('FILL', 'FIT', 'CENTER')),
    is_default    INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS weather_overrides (
    preset_id      TEXT PRIMARY KEY REFERENCES presets(preset_id) ON DELETE CASCADE,
    cloud_density  REAL NOT NULL CHECK (cloud_density >= 0.0 AND cloud_density <= 1.0),
    rain_intensity REAL NOT NULL CHECK (rain_intensity >= 0.0 AND rain_intensity <= 1.0),
    snow_intensity REAL NOT NULL CHECK (snow_intensity >= 0.0 AND snow_intensity <= 1.0),
    wind_speed     REAL NOT NULL CHECK (wind_speed >= 0.0 AND wind_speed <= 1.0),
    wind_angle     INTEGER NOT NULL CHECK (wind_angle >= -45 AND wind_angle <= 45),
    fog_level      REAL NOT NULL CHECK (fog_level >= 0.0 AND fog_level <= 1.0),
    sky_tint       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS monitor_profiles (
    monitor_id       TEXT PRIMARY KEY,
    device_name      TEXT NOT NULL,
    resolution       TEXT NOT NULL,
    dpi_scale        REAL NOT NULL CHECK (dpi_scale > 0.0),
    active_preset_id TEXT REFERENCES presets(preset_id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS widget_layouts (
    widget_id      TEXT PRIMARY KEY,
    preset_id      TEXT NOT NULL REFERENCES presets(preset_id) ON DELETE CASCADE,
    widget_type    TEXT NOT NULL CHECK (widget_type IN ('CLOCK', 'DATE', 'WEATHER_BADGE')),
    enabled        INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    pos_x_pct      REAL NOT NULL CHECK (pos_x_pct >= 0.0 AND pos_x_pct <= 1.0),
    pos_y_pct      REAL NOT NULL CHECK (pos_y_pct >= 0.0 AND pos_y_pct <= 1.0),
    anchor         TEXT NOT NULL DEFAULT 'TOP_LEFT' CHECK (anchor IN (
                       'TOP_LEFT', 'TOP_CENTER', 'TOP_RIGHT',
                       'CENTER_LEFT', 'CENTER', 'CENTER_RIGHT',
                       'BOTTOM_LEFT', 'BOTTOM_CENTER', 'BOTTOM_RIGHT'
                   )),
    font_family    TEXT NOT NULL,
    font_size      INTEGER NOT NULL CHECK (font_size >= 16 AND font_size <= 240),
    font_weight    INTEGER NOT NULL DEFAULT 400 CHECK (font_weight >= 100 AND font_weight <= 900),
    text_align     TEXT NOT NULL DEFAULT 'LEFT' CHECK (text_align IN ('LEFT', 'CENTER', 'RIGHT')),
    color_hex      TEXT NOT NULL,
    opacity        REAL NOT NULL CHECK (opacity >= 0.1 AND opacity <= 1.0),
    shadow_enabled INTEGER NOT NULL DEFAULT 1 CHECK (shadow_enabled IN (0, 1)),
    shadow_color   TEXT NOT NULL DEFAULT '#000000',
    time_format    TEXT NOT NULL DEFAULT '24H' CHECK (time_format IN ('12H', '24H')),
    show_seconds   INTEGER NOT NULL DEFAULT 0 CHECK (show_seconds IN (0, 1)),
    date_format    TEXT NOT NULL DEFAULT '%A, %B %d',
    temp_unit      TEXT NOT NULL DEFAULT 'C' CHECK (temp_unit IN ('C', 'F'))
);

CREATE TABLE IF NOT EXISTS user_settings (
    setting_id                INTEGER PRIMARY KEY CHECK (setting_id = 1),
    theme_mode                TEXT NOT NULL DEFAULT 'SYSTEM' CHECK (theme_mode IN ('SYSTEM', 'DARK', 'LIGHT')),
    auto_start                INTEGER NOT NULL DEFAULT 0 CHECK (auto_start IN (0, 1)),
    fps_limit                 INTEGER NOT NULL DEFAULT 60 CHECK (fps_limit >= 15 AND fps_limit <= 144),
    auto_pause_fullscreen     INTEGER NOT NULL DEFAULT 1 CHECK (auto_pause_fullscreen IN (0, 1)),
    autopause_mode            TEXT NOT NULL DEFAULT 'FULLSCREEN' CHECK (autopause_mode IN ('FULLSCREEN', 'MAXIMIZED', 'PER_MONITOR')),
    battery_eco_mode          INTEGER NOT NULL DEFAULT 1 CHECK (battery_eco_mode IN (0, 1)),
    multi_monitor_mode        TEXT NOT NULL DEFAULT 'INDEPENDENT' CHECK (multi_monitor_mode IN ('INDEPENDENT', 'CLONE', 'SPAN')),
    weather_sync_interval_min INTEGER NOT NULL DEFAULT 15 CHECK (weather_sync_interval_min >= 5 AND weather_sync_interval_min <= 60),
    active_preset_id          TEXT REFERENCES presets(preset_id) ON DELETE SET NULL,
    active_location_id        INTEGER REFERENCES location_cache(location_id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS autopause_whitelist (
    whitelist_id INTEGER PRIMARY KEY AUTOINCREMENT,
    process_name TEXT NOT NULL UNIQUE,
    match_rule   TEXT NOT NULL DEFAULT 'EXACT' CHECK (match_rule IN ('EXACT', 'PREFIX', 'CONTAINS')),
    created_at   TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_widget_layouts_preset_id ON widget_layouts(preset_id);
CREATE INDEX IF NOT EXISTS idx_monitor_profiles_active_preset ON monitor_profiles(active_preset_id);
CREATE INDEX IF NOT EXISTS idx_location_cache_city_name ON location_cache(city_name);
";

/// Applies all pending schema migrations and ensures initial bootstrap seed data exists.
///
/// Safe to invoke repeatedly (idempotent).
///
/// # Errors
/// Returns [`CoreError::Migration`] or [`CoreError::Database`] on failure.
pub fn run_migrations(conn: &mut Connection) -> CoreResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TEXT NOT NULL
         );",
    )?;

    let current_version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    if current_version > CURRENT_DB_SCHEMA_VERSION {
        return Err(CoreError::Migration(format!(
            "database schema version {current_version} is newer than supported version {CURRENT_DB_SCHEMA_VERSION}"
        )));
    }

    if current_version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V1_SQL)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![1_i64, now_utc_rfc3339()],
        )?;
        tx.commit()?;
    }

    if current_version < 2 {
        // Migration v2 (FEAT-1.1.0): upgrade ONLY untouched v1 default seed widgets to the
        // Apple Lock-Screen centered cluster (Date above bold Liquid Glass Clock + Weather Badge).
        // Never overwrites user-customized widget coordinates or styles.
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE widget_layouts
             SET pos_x_pct = 0.50, pos_y_pct = 0.31, anchor = 'CENTER',
                 font_family = 'Segoe UI Variable Display', font_size = 112, font_weight = 700,
                 text_align = 'CENTER', color_hex = '#FFFFFF', opacity = 0.88
             WHERE widget_id = ?1
               AND ABS(pos_x_pct - 0.50) < 0.001
               AND ABS(pos_y_pct - 0.22) < 0.001
               AND font_size = 84
               AND font_weight = 300",
            params![DEFAULT_CLOCK_WIDGET_ID],
        )?;
        tx.execute(
            "UPDATE widget_layouts
             SET pos_x_pct = 0.50, pos_y_pct = 0.21, anchor = 'CENTER',
                 font_family = 'Segoe UI Variable Display', font_size = 20, font_weight = 600,
                 text_align = 'CENTER', color_hex = '#F4F7FB', opacity = 0.88
             WHERE widget_id = ?1
               AND ABS(pos_x_pct - 0.50) < 0.001
               AND ABS(pos_y_pct - 0.32) < 0.001
               AND font_size = 24
               AND font_weight = 400",
            params![DEFAULT_DATE_WIDGET_ID],
        )?;
        tx.execute(
            "UPDATE widget_layouts
             SET pos_x_pct = 0.50, pos_y_pct = 0.43, anchor = 'CENTER',
                 font_family = 'Segoe UI Variable Display', font_size = 18, font_weight = 500,
                 text_align = 'CENTER', color_hex = '#F0F4F8', opacity = 0.82
             WHERE widget_id = ?1
               AND ABS(pos_x_pct - 0.94) < 0.001
               AND ABS(pos_y_pct - 0.08) < 0.001
               AND font_size = 22",
            params![DEFAULT_WEATHER_WIDGET_ID],
        )?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![2_i64, now_utc_rfc3339()],
        )?;
        tx.commit()?;
    }

    seed_initial_data(conn)?;
    Ok(())
}

fn seed_initial_data(conn: &mut Connection) -> CoreResult<()> {
    let preset_count: i64 = conn.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))?;
    if preset_count > 0 {
        ensure_user_settings_row(conn)?;
        return Ok(());
    }

    let now = now_utc_rfc3339();
    let default_override = WeatherOverride::default();

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO presets (
            preset_id, name, art_style, weather_mode, bg_image_path, bg_fit_mode, is_default, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, NULL, ?5, 1, ?6, ?7)",
        params![
            DEFAULT_PRESET_ID,
            "Minimal Sky",
            ArtStyle::MinimalAtmosphere.as_str(),
            WeatherMode::Realtime.as_str(),
            BgFitMode::Fill.as_str(),
            &now,
            &now,
        ],
    )?;

    tx.execute(
        "INSERT INTO weather_overrides (
            preset_id, cloud_density, rain_intensity, snow_intensity, wind_speed, wind_angle, fog_level, sky_tint
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            DEFAULT_PRESET_ID,
            default_override.cloud_density,
            default_override.rain_intensity,
            default_override.snow_intensity,
            default_override.wind_speed,
            default_override.wind_angle,
            default_override.fog_level,
            &default_override.sky_tint,
        ],
    )?;

    // Default CLOCK widget (Apple Lock-Screen Liquid Glass centerpiece)
    tx.execute(
        "INSERT INTO widget_layouts (
            widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
            font_family, font_size, font_weight, text_align, color_hex, opacity,
            shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
         ) VALUES (?1, ?2, ?3, 1, 0.50, 0.31, ?4, 'Segoe UI Variable Display', 112, 700, ?5, '#FFFFFF', 0.88, 1, '#000000', ?6, 0, '%A, %B %d', 'C')",
        params![
            DEFAULT_CLOCK_WIDGET_ID,
            DEFAULT_PRESET_ID,
            WidgetType::Clock.as_str(),
            WidgetAnchor::Center.as_str(),
            TextAlign::Center.as_str(),
            TimeFormat::H24.as_str(),
        ],
    )?;

    // Default DATE widget (crisp date cleanly above the clock)
    tx.execute(
        "INSERT INTO widget_layouts (
            widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
            font_family, font_size, font_weight, text_align, color_hex, opacity,
            shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
         ) VALUES (?1, ?2, ?3, 1, 0.50, 0.21, ?4, 'Segoe UI Variable Display', 20, 600, ?5, '#F4F7FB', 0.88, 1, '#000000', ?6, 0, '%A, %B %d', 'C')",
        params![
            DEFAULT_DATE_WIDGET_ID,
            DEFAULT_PRESET_ID,
            WidgetType::Date.as_str(),
            WidgetAnchor::Center.as_str(),
            TextAlign::Center.as_str(),
            TimeFormat::H24.as_str(),
        ],
    )?;

    // Default WEATHER_BADGE widget (centered below the clock, clear of desktop icons)
    tx.execute(
        "INSERT INTO widget_layouts (
            widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
            font_family, font_size, font_weight, text_align, color_hex, opacity,
            shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
         ) VALUES (?1, ?2, ?3, 1, 0.50, 0.43, ?4, 'Segoe UI Variable Display', 18, 500, ?5, '#F0F4F8', 0.82, 1, '#000000', ?6, 0, '%A, %B %d', 'C')",
        params![
            DEFAULT_WEATHER_WIDGET_ID,
            DEFAULT_PRESET_ID,
            WidgetType::WeatherBadge.as_str(),
            WidgetAnchor::Center.as_str(),
            TextAlign::Center.as_str(),
            TimeFormat::H24.as_str(),
        ],
    )?;

    tx.execute(
        "INSERT OR IGNORE INTO user_settings (
            setting_id, theme_mode, auto_start, fps_limit, auto_pause_fullscreen,
            autopause_mode, battery_eco_mode, multi_monitor_mode,
            weather_sync_interval_min, active_preset_id, active_location_id
         ) VALUES (1, ?1, 0, 60, 1, ?2, 1, ?3, 15, ?4, NULL)",
        params![
            ThemeMode::System.as_str(),
            AutoPauseMode::Fullscreen.as_str(),
            MultiMonitorMode::Independent.as_str(),
            DEFAULT_PRESET_ID,
        ],
    )?;

    tx.commit()?;
    Ok(())
}

fn ensure_user_settings_row(conn: &Connection) -> CoreResult<()> {
    let settings_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM user_settings WHERE setting_id = 1",
        [],
        |row| row.get(0),
    )?;
    if settings_count == 0 {
        let fallback_preset: Option<String> = conn
            .query_row(
                "SELECT preset_id FROM presets ORDER BY is_default DESC, created_at ASC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .ok();
        conn.execute(
            "INSERT INTO user_settings (
                setting_id, theme_mode, auto_start, fps_limit, auto_pause_fullscreen,
                autopause_mode, battery_eco_mode, multi_monitor_mode,
                weather_sync_interval_min, active_preset_id, active_location_id
             ) VALUES (1, ?1, 0, 60, 1, ?2, 1, ?3, 15, ?4, NULL)",
            params![
                ThemeMode::System.as_str(),
                AutoPauseMode::Fullscreen.as_str(),
                MultiMonitorMode::Independent.as_str(),
                fallback_preset,
            ],
        )?;
    }
    Ok(())
}
