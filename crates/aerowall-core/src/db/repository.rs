//! Transactional CRUD repository methods across all 7 ERD v1.3 tables.

use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::db::Storage;
use crate::error::{CoreError, CoreResult};
use crate::models::{
    ArtStyle, AutoPauseMode, AutoPauseWhitelistEntry, BgFitMode, LocationCache, MonitorProfile,
    MultiMonitorMode, Preset, PresetBundle, TempUnit, TextAlign, ThemeMode, TimeFormat,
    UserSettings, WeatherMode, WeatherOverride, WhitelistMatchRule, WidgetAnchor, WidgetLayout,
    WidgetType, now_utc_rfc3339,
};

fn bool_to_sql(v: bool) -> i64 {
    i64::from(v)
}

fn sql_to_bool(v: i64) -> bool {
    v != 0
}

fn map_preset_row(row: &Row<'_>) -> rusqlite::Result<Preset> {
    let art_style_str: String = row.get("art_style")?;
    let weather_mode_str: String = row.get("weather_mode")?;
    let bg_fit_str: String = row.get("bg_fit_mode")?;
    let is_default_int: i64 = row.get("is_default")?;

    let art_style = ArtStyle::parse_db(&art_style_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let weather_mode = WeatherMode::parse_db(&weather_mode_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let bg_fit_mode = BgFitMode::parse_db(&bg_fit_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(Preset {
        preset_id: row.get("preset_id")?,
        name: row.get("name")?,
        art_style,
        weather_mode,
        bg_image_path: row.get("bg_image_path")?,
        bg_fit_mode,
        is_default: sql_to_bool(is_default_int),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_weather_override_row(row: &Row<'_>) -> rusqlite::Result<WeatherOverride> {
    Ok(WeatherOverride {
        preset_id: row.get("preset_id")?,
        cloud_density: row.get("cloud_density")?,
        rain_intensity: row.get("rain_intensity")?,
        snow_intensity: row.get("snow_intensity")?,
        wind_speed: row.get("wind_speed")?,
        wind_angle: row.get("wind_angle")?,
        fog_level: row.get("fog_level")?,
        sky_tint: row.get("sky_tint")?,
    })
}

fn map_widget_row(row: &Row<'_>) -> rusqlite::Result<WidgetLayout> {
    let widget_type_str: String = row.get("widget_type")?;
    let anchor_str: String = row.get("anchor")?;
    let align_str: String = row.get("text_align")?;
    let time_fmt_str: String = row.get("time_format")?;
    let temp_unit_str: String = row.get("temp_unit")?;

    let widget_type = WidgetType::parse_db(&widget_type_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let anchor = WidgetAnchor::parse_db(&anchor_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let text_align = TextAlign::parse_db(&align_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let time_format = TimeFormat::parse_db(&time_fmt_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(15, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let temp_unit = TempUnit::parse_db(&temp_unit_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(18, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(WidgetLayout {
        widget_id: row.get("widget_id")?,
        preset_id: row.get("preset_id")?,
        widget_type,
        enabled: sql_to_bool(row.get("enabled")?),
        pos_x_pct: row.get("pos_x_pct")?,
        pos_y_pct: row.get("pos_y_pct")?,
        anchor,
        font_family: row.get("font_family")?,
        font_size: row.get("font_size")?,
        font_weight: row.get("font_weight")?,
        text_align,
        color_hex: row.get("color_hex")?,
        opacity: row.get("opacity")?,
        shadow_enabled: sql_to_bool(row.get("shadow_enabled")?),
        shadow_color: row.get("shadow_color")?,
        time_format,
        show_seconds: sql_to_bool(row.get("show_seconds")?),
        date_format: row.get("date_format")?,
        temp_unit,
    })
}

fn map_location_row(row: &Row<'_>) -> rusqlite::Result<LocationCache> {
    Ok(LocationCache {
        location_id: row.get("location_id")?,
        city_name: row.get("city_name")?,
        latitude: row.get("latitude")?,
        longitude: row.get("longitude")?,
        wmo_code: row.get("wmo_code")?,
        temp_c: row.get("temp_c")?,
        wind_kph: row.get("wind_kph")?,
        sunrise: row.get("sunrise")?,
        sunset: row.get("sunset")?,
        fetched_at: row.get("fetched_at")?,
    })
}

fn list_widgets_conn(conn: &Connection, preset_id: &str) -> CoreResult<Vec<WidgetLayout>> {
    let mut stmt = conn.prepare(
        "SELECT widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
                font_family, font_size, font_weight, text_align, color_hex, opacity,
                shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
         FROM widget_layouts
         WHERE preset_id = ?1
         ORDER BY widget_type ASC, widget_id ASC",
    )?;
    let rows = stmt.query_map(params![preset_id], map_widget_row)?;
    let mut widgets = Vec::new();
    for item in rows {
        widgets.push(item?);
    }
    Ok(widgets)
}

impl Storage {
    // -------------------------------------------------------------------------
    // UserSettings (Singleton)
    // -------------------------------------------------------------------------

    /// Fetches the singleton `user_settings` row (`setting_id = 1`).
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if the singleton row is missing or [`CoreError::Database`] on failure.
    pub fn get_settings(&self) -> CoreResult<UserSettings> {
        let mut stmt = self.conn.prepare(
            "SELECT setting_id, theme_mode, auto_start, fps_limit, auto_pause_fullscreen,
                    autopause_mode, battery_eco_mode, multi_monitor_mode,
                    weather_sync_interval_min, active_preset_id, active_location_id
             FROM user_settings
             WHERE setting_id = 1",
        )?;

        let settings = stmt
            .query_row([], |row| {
                let theme_str: String = row.get("theme_mode")?;
                let pause_str: String = row.get("autopause_mode")?;
                let mm_str: String = row.get("multi_monitor_mode")?;

                let theme_mode = ThemeMode::parse_db(&theme_str).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        1,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
                let autopause_mode = AutoPauseMode::parse_db(&pause_str).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
                let multi_monitor_mode = MultiMonitorMode::parse_db(&mm_str).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;

                Ok(UserSettings {
                    setting_id: row.get("setting_id")?,
                    theme_mode,
                    auto_start: sql_to_bool(row.get("auto_start")?),
                    fps_limit: row.get("fps_limit")?,
                    auto_pause_fullscreen: sql_to_bool(row.get("auto_pause_fullscreen")?),
                    autopause_mode,
                    battery_eco_mode: sql_to_bool(row.get("battery_eco_mode")?),
                    multi_monitor_mode,
                    weather_sync_interval_min: row.get("weather_sync_interval_min")?,
                    active_preset_id: row.get("active_preset_id")?,
                    active_location_id: row.get("active_location_id")?,
                })
            })
            .optional()?
            .ok_or_else(|| CoreError::NotFound("user_settings singleton row missing".to_owned()))?;

        Ok(settings)
    }

    /// Validates and updates the singleton `user_settings` row.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`] on failure.
    pub fn update_settings(&self, settings: &UserSettings) -> CoreResult<()> {
        settings.validate()?;
        self.conn.execute(
            "UPDATE user_settings
             SET theme_mode = ?1,
                 auto_start = ?2,
                 fps_limit = ?3,
                 auto_pause_fullscreen = ?4,
                 autopause_mode = ?5,
                 battery_eco_mode = ?6,
                 multi_monitor_mode = ?7,
                 weather_sync_interval_min = ?8,
                 active_preset_id = ?9,
                 active_location_id = ?10
             WHERE setting_id = 1",
            params![
                settings.theme_mode.as_str(),
                bool_to_sql(settings.auto_start),
                settings.fps_limit,
                bool_to_sql(settings.auto_pause_fullscreen),
                settings.autopause_mode.as_str(),
                bool_to_sql(settings.battery_eco_mode),
                settings.multi_monitor_mode.as_str(),
                settings.weather_sync_interval_min,
                &settings.active_preset_id,
                settings.active_location_id,
            ],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Presets & PresetBundle
    // -------------------------------------------------------------------------

    /// Lists all presets ordered by default first, then creation timestamp.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on query failure.
    pub fn list_presets(&self) -> CoreResult<Vec<Preset>> {
        let mut stmt = self.conn.prepare(
            "SELECT preset_id, name, art_style, weather_mode, bg_image_path,
                    bg_fit_mode, is_default, created_at, updated_at
             FROM presets
             ORDER BY is_default DESC, created_at ASC, name ASC",
        )?;
        let rows = stmt.query_map([], map_preset_row)?;
        let mut presets = Vec::new();
        for item in rows {
            presets.push(item?);
        }
        Ok(presets)
    }

    /// Loads a full [`PresetBundle`] (preset + weather override + widgets).
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if the preset does not exist.
    pub fn get_preset_bundle(&self, preset_id: &str) -> CoreResult<PresetBundle> {
        let preset = self
            .conn
            .query_row(
                "SELECT preset_id, name, art_style, weather_mode, bg_image_path,
                        bg_fit_mode, is_default, created_at, updated_at
                 FROM presets
                 WHERE preset_id = ?1",
                params![preset_id],
                map_preset_row,
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("preset '{preset_id}' not found")))?;

        let weather_override = self
            .conn
            .query_row(
                "SELECT preset_id, cloud_density, rain_intensity, snow_intensity,
                        wind_speed, wind_angle, fog_level, sky_tint
                 FROM weather_overrides
                 WHERE preset_id = ?1",
                params![preset_id],
                map_weather_override_row,
            )
            .optional()?
            .unwrap_or_else(|| WeatherOverride {
                preset_id: preset_id.to_owned(),
                ..WeatherOverride::default()
            });

        let widgets = list_widgets_conn(&self.conn, preset_id)?;

        Ok(PresetBundle {
            preset,
            weather_override,
            widgets,
        })
    }

    /// Transactionally creates a new preset along with its weather override and widgets.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`] on failure.
    pub fn create_preset(&mut self, bundle: &PresetBundle) -> CoreResult<()> {
        bundle.validate()?;
        let tx = self.conn.transaction()?;

        if bundle.preset.is_default {
            tx.execute("UPDATE presets SET is_default = 0", [])?;
        }

        tx.execute(
            "INSERT INTO presets (
                preset_id, name, art_style, weather_mode, bg_image_path,
                bg_fit_mode, is_default, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                &bundle.preset.preset_id,
                &bundle.preset.name,
                bundle.preset.art_style.as_str(),
                bundle.preset.weather_mode.as_str(),
                &bundle.preset.bg_image_path,
                bundle.preset.bg_fit_mode.as_str(),
                bool_to_sql(bundle.preset.is_default),
                &bundle.preset.created_at,
                &bundle.preset.updated_at,
            ],
        )?;

        tx.execute(
            "INSERT INTO weather_overrides (
                preset_id, cloud_density, rain_intensity, snow_intensity,
                wind_speed, wind_angle, fog_level, sky_tint
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &bundle.preset.preset_id,
                bundle.weather_override.cloud_density,
                bundle.weather_override.rain_intensity,
                bundle.weather_override.snow_intensity,
                bundle.weather_override.wind_speed,
                bundle.weather_override.wind_angle,
                bundle.weather_override.fog_level,
                &bundle.weather_override.sky_tint,
            ],
        )?;

        for w in &bundle.widgets {
            tx.execute(
                "INSERT INTO widget_layouts (
                    widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
                    font_family, font_size, font_weight, text_align, color_hex, opacity,
                    shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                params![
                    &w.widget_id,
                    &bundle.preset.preset_id,
                    w.widget_type.as_str(),
                    bool_to_sql(w.enabled),
                    w.pos_x_pct,
                    w.pos_y_pct,
                    w.anchor.as_str(),
                    &w.font_family,
                    w.font_size,
                    w.font_weight,
                    w.text_align.as_str(),
                    &w.color_hex,
                    w.opacity,
                    bool_to_sql(w.shadow_enabled),
                    &w.shadow_color,
                    w.time_format.as_str(),
                    bool_to_sql(w.show_seconds),
                    &w.date_format,
                    w.temp_unit.as_str(),
                ],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Duplicates an existing preset (with new UUIDs for the preset and all cloned widgets).
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if `source_preset_id` does not exist or [`CoreError::Validation`] if `new_name` is invalid.
    pub fn duplicate_preset(
        &mut self,
        source_preset_id: &str,
        new_name: &str,
    ) -> CoreResult<PresetBundle> {
        let mut bundle = self.get_preset_bundle(source_preset_id)?;
        let now = now_utc_rfc3339();
        let new_id = Uuid::new_v4().to_string();

        bundle.preset.preset_id.clone_from(&new_id);
        new_name.clone_into(&mut bundle.preset.name);
        bundle.preset.is_default = false;
        bundle.preset.created_at.clone_from(&now);
        bundle.preset.updated_at = now;
        bundle.weather_override.preset_id.clone_from(&new_id);
        for w in &mut bundle.widgets {
            w.widget_id = Uuid::new_v4().to_string();
            w.preset_id.clone_from(&new_id);
        }

        self.create_preset(&bundle)?;
        Ok(bundle)
    }

    /// Renames an existing preset and updates `updated_at`.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if `new_name` is empty/too long, or [`CoreError::NotFound`] if missing.
    pub fn rename_preset(&self, preset_id: &str, new_name: &str) -> CoreResult<()> {
        if new_name.trim().is_empty() || new_name.chars().count() > 100 {
            return Err(CoreError::Validation(
                "preset.name must be 1..=100 non-whitespace characters".to_owned(),
            ));
        }
        let affected = self.conn.execute(
            "UPDATE presets SET name = ?1, updated_at = ?2 WHERE preset_id = ?3",
            params![new_name, now_utc_rfc3339(), preset_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!(
                "preset '{preset_id}' not found"
            )));
        }
        Ok(())
    }

    /// Updates mutable metadata fields of an existing preset.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::NotFound`].
    pub fn update_preset(&mut self, preset: &Preset) -> CoreResult<()> {
        preset.validate()?;
        let tx = self.conn.transaction()?;
        if preset.is_default {
            tx.execute("UPDATE presets SET is_default = 0", [])?;
        }
        let affected = tx.execute(
            "UPDATE presets
             SET name = ?1,
                 art_style = ?2,
                 weather_mode = ?3,
                 bg_image_path = ?4,
                 bg_fit_mode = ?5,
                 is_default = ?6,
                 updated_at = ?7
             WHERE preset_id = ?8",
            params![
                &preset.name,
                preset.art_style.as_str(),
                preset.weather_mode.as_str(),
                &preset.bg_image_path,
                preset.bg_fit_mode.as_str(),
                bool_to_sql(preset.is_default),
                now_utc_rfc3339(),
                &preset.preset_id,
            ],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!(
                "preset '{}' not found",
                preset.preset_id
            )));
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a preset by ID (cascading to `weather_overrides` and `widget_layouts`).
    ///
    /// Refuses to delete the last remaining preset ([`CoreError::Conflict`]). If the
    /// deleted preset was marked default or active in `user_settings`, cleanly reassigns
    /// default/active to another remaining preset within the same transaction.
    ///
    /// # Errors
    /// Returns [`CoreError::Conflict`] if only 1 preset exists, or [`CoreError::NotFound`] if missing.
    pub fn delete_preset(&mut self, preset_id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction()?;

        let total: i64 = tx.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT is_default FROM presets WHERE preset_id = ?1",
                params![preset_id],
                |row| row.get(0),
            )
            .optional()?;

        let Some(was_default_int) = exists else {
            return Err(CoreError::NotFound(format!(
                "preset '{preset_id}' not found"
            )));
        };

        if total <= 1 {
            return Err(CoreError::Conflict(
                "cannot delete the last remaining preset".to_owned(),
            ));
        }

        tx.execute(
            "DELETE FROM presets WHERE preset_id = ?1",
            params![preset_id],
        )?;

        let replacement_id: String = tx.query_row(
            "SELECT preset_id FROM presets ORDER BY is_default DESC, created_at ASC LIMIT 1",
            [],
            |row| row.get(0),
        )?;

        if sql_to_bool(was_default_int) {
            tx.execute(
                "UPDATE presets SET is_default = 1 WHERE preset_id = ?1",
                params![&replacement_id],
            )?;
        }

        tx.execute(
            "UPDATE user_settings
             SET active_preset_id = ?1
             WHERE setting_id = 1 AND active_preset_id IS NULL",
            params![&replacement_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    /// Marks `preset_id` as the sole default preset.
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if `preset_id` does not exist.
    pub fn set_default_preset(&mut self, preset_id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction()?;
        let exists: Option<String> = tx
            .query_row(
                "SELECT preset_id FROM presets WHERE preset_id = ?1",
                params![preset_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(CoreError::NotFound(format!(
                "preset '{preset_id}' not found"
            )));
        }
        tx.execute("UPDATE presets SET is_default = 0", [])?;
        tx.execute(
            "UPDATE presets SET is_default = 1, updated_at = ?1 WHERE preset_id = ?2",
            params![now_utc_rfc3339(), preset_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // WeatherOverride
    // -------------------------------------------------------------------------

    /// Inserts or updates a preset's 1:1 `WeatherOverride`.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`].
    pub fn upsert_weather_override(&self, weather: &WeatherOverride) -> CoreResult<()> {
        weather.validate()?;
        if weather.preset_id.trim().is_empty() {
            return Err(CoreError::Validation(
                "weather_override.preset_id must not be empty".to_owned(),
            ));
        }
        self.conn.execute(
            "INSERT INTO weather_overrides (
                preset_id, cloud_density, rain_intensity, snow_intensity,
                wind_speed, wind_angle, fog_level, sky_tint
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(preset_id) DO UPDATE SET
                cloud_density = excluded.cloud_density,
                rain_intensity = excluded.rain_intensity,
                snow_intensity = excluded.snow_intensity,
                wind_speed = excluded.wind_speed,
                wind_angle = excluded.wind_angle,
                fog_level = excluded.fog_level,
                sky_tint = excluded.sky_tint",
            params![
                &weather.preset_id,
                weather.cloud_density,
                weather.rain_intensity,
                weather.snow_intensity,
                weather.wind_speed,
                weather.wind_angle,
                weather.fog_level,
                &weather.sky_tint,
            ],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // MonitorProfiles
    // -------------------------------------------------------------------------

    /// Inserts or updates a `MonitorProfile`.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`].
    pub fn upsert_monitor_profile(&self, profile: &MonitorProfile) -> CoreResult<()> {
        profile.validate()?;
        self.conn.execute(
            "INSERT INTO monitor_profiles (
                monitor_id, device_name, resolution, dpi_scale, active_preset_id
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(monitor_id) DO UPDATE SET
                device_name = excluded.device_name,
                resolution = excluded.resolution,
                dpi_scale = excluded.dpi_scale,
                active_preset_id = excluded.active_preset_id",
            params![
                &profile.monitor_id,
                &profile.device_name,
                &profile.resolution,
                profile.dpi_scale,
                &profile.active_preset_id,
            ],
        )?;
        Ok(())
    }

    /// Lists all persisted monitor profiles ordered by `device_name`.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on failure.
    pub fn list_monitor_profiles(&self) -> CoreResult<Vec<MonitorProfile>> {
        let mut stmt = self.conn.prepare(
            "SELECT monitor_id, device_name, resolution, dpi_scale, active_preset_id
             FROM monitor_profiles
             ORDER BY device_name ASC, monitor_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(MonitorProfile {
                monitor_id: row.get("monitor_id")?,
                device_name: row.get("device_name")?,
                resolution: row.get("resolution")?,
                dpi_scale: row.get("dpi_scale")?,
                active_preset_id: row.get("active_preset_id")?,
            })
        })?;
        let mut monitors = Vec::new();
        for item in rows {
            monitors.push(item?);
        }
        Ok(monitors)
    }

    /// Assigns (or clears) a monitor's active preset.
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if the monitor does not exist.
    pub fn set_monitor_preset(&self, monitor_id: &str, preset_id: Option<&str>) -> CoreResult<()> {
        let affected = self.conn.execute(
            "UPDATE monitor_profiles SET active_preset_id = ?1 WHERE monitor_id = ?2",
            params![preset_id, monitor_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!(
                "monitor_profile '{monitor_id}' not found"
            )));
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // WidgetLayouts
    // -------------------------------------------------------------------------

    /// Lists all widget layouts belonging to `preset_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on failure.
    pub fn list_widgets_for_preset(&self, preset_id: &str) -> CoreResult<Vec<WidgetLayout>> {
        list_widgets_conn(&self.conn, preset_id)
    }

    /// Inserts or updates a widget layout row.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`].
    pub fn upsert_widget_layout(&self, widget: &WidgetLayout) -> CoreResult<()> {
        widget.validate()?;
        if widget.preset_id.trim().is_empty() {
            return Err(CoreError::Validation(
                "widget.preset_id must not be empty".to_owned(),
            ));
        }
        self.conn.execute(
            "INSERT INTO widget_layouts (
                widget_id, preset_id, widget_type, enabled, pos_x_pct, pos_y_pct, anchor,
                font_family, font_size, font_weight, text_align, color_hex, opacity,
                shadow_enabled, shadow_color, time_format, show_seconds, date_format, temp_unit
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
             ON CONFLICT(widget_id) DO UPDATE SET
                preset_id = excluded.preset_id,
                widget_type = excluded.widget_type,
                enabled = excluded.enabled,
                pos_x_pct = excluded.pos_x_pct,
                pos_y_pct = excluded.pos_y_pct,
                anchor = excluded.anchor,
                font_family = excluded.font_family,
                font_size = excluded.font_size,
                font_weight = excluded.font_weight,
                text_align = excluded.text_align,
                color_hex = excluded.color_hex,
                opacity = excluded.opacity,
                shadow_enabled = excluded.shadow_enabled,
                shadow_color = excluded.shadow_color,
                time_format = excluded.time_format,
                show_seconds = excluded.show_seconds,
                date_format = excluded.date_format,
                temp_unit = excluded.temp_unit",
            params![
                &widget.widget_id,
                &widget.preset_id,
                widget.widget_type.as_str(),
                bool_to_sql(widget.enabled),
                widget.pos_x_pct,
                widget.pos_y_pct,
                widget.anchor.as_str(),
                &widget.font_family,
                widget.font_size,
                widget.font_weight,
                widget.text_align.as_str(),
                &widget.color_hex,
                widget.opacity,
                bool_to_sql(widget.shadow_enabled),
                &widget.shadow_color,
                widget.time_format.as_str(),
                bool_to_sql(widget.show_seconds),
                &widget.date_format,
                widget.temp_unit.as_str(),
            ],
        )?;
        Ok(())
    }

    /// Deletes a widget layout by `widget_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if the widget does not exist.
    pub fn delete_widget_layout(&self, widget_id: &str) -> CoreResult<()> {
        let affected = self.conn.execute(
            "DELETE FROM widget_layouts WHERE widget_id = ?1",
            params![widget_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!(
                "widget '{widget_id}' not found"
            )));
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // LocationCache
    // -------------------------------------------------------------------------

    /// Inserts a new `LocationCache` (when `location_id == 0`) or updates an existing row,
    /// returning the persisted `location_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Database`].
    pub fn upsert_location_cache(&self, location: &LocationCache) -> CoreResult<i64> {
        location.validate()?;
        if location.location_id <= 0 {
            self.conn.execute(
                "INSERT INTO location_cache (
                    city_name, latitude, longitude, wmo_code, temp_c, wind_kph, sunrise, sunset, fetched_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    &location.city_name,
                    location.latitude,
                    location.longitude,
                    location.wmo_code,
                    location.temp_c,
                    location.wind_kph,
                    &location.sunrise,
                    &location.sunset,
                    &location.fetched_at,
                ],
            )?;
            Ok(self.conn.last_insert_rowid())
        } else {
            self.conn.execute(
                "INSERT INTO location_cache (
                    location_id, city_name, latitude, longitude, wmo_code, temp_c, wind_kph, sunrise, sunset, fetched_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(location_id) DO UPDATE SET
                    city_name = excluded.city_name,
                    latitude = excluded.latitude,
                    longitude = excluded.longitude,
                    wmo_code = excluded.wmo_code,
                    temp_c = excluded.temp_c,
                    wind_kph = excluded.wind_kph,
                    sunrise = excluded.sunrise,
                    sunset = excluded.sunset,
                    fetched_at = excluded.fetched_at",
                params![
                    location.location_id,
                    &location.city_name,
                    location.latitude,
                    location.longitude,
                    location.wmo_code,
                    location.temp_c,
                    location.wind_kph,
                    &location.sunrise,
                    &location.sunset,
                    &location.fetched_at,
                ],
            )?;
            Ok(location.location_id)
        }
    }

    /// Fetches a single cached location by `location_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if missing.
    pub fn get_location(&self, location_id: i64) -> CoreResult<LocationCache> {
        self.conn
            .query_row(
                "SELECT location_id, city_name, latitude, longitude, wmo_code,
                        temp_c, wind_kph, sunrise, sunset, fetched_at
                 FROM location_cache
                 WHERE location_id = ?1",
                params![location_id],
                map_location_row,
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("location_id {location_id} not found")))
    }

    /// Lists all cached locations ordered by `city_name`.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on failure.
    pub fn list_locations(&self) -> CoreResult<Vec<LocationCache>> {
        let mut stmt = self.conn.prepare(
            "SELECT location_id, city_name, latitude, longitude, wmo_code,
                    temp_c, wind_kph, sunrise, sunset, fetched_at
             FROM location_cache
             ORDER BY city_name ASC, location_id ASC",
        )?;
        let rows = stmt.query_map([], map_location_row)?;
        let mut locations = Vec::new();
        for item in rows {
            locations.push(item?);
        }
        Ok(locations)
    }

    /// Fetches the currently active location referenced by `user_settings.active_location_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on query failure.
    pub fn get_active_location(&self) -> CoreResult<Option<LocationCache>> {
        let settings = self.get_settings()?;
        match settings.active_location_id {
            Some(id) => Ok(Some(self.get_location(id)?)),
            None => Ok(None),
        }
    }

    // -------------------------------------------------------------------------
    // AutoPauseWhitelist
    // -------------------------------------------------------------------------

    /// Lists all Auto-Pause whitelist entries ordered by `process_name`.
    ///
    /// # Errors
    /// Returns [`CoreError::Database`] on failure.
    pub fn list_whitelist(&self) -> CoreResult<Vec<AutoPauseWhitelistEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT whitelist_id, process_name, match_rule, created_at
             FROM autopause_whitelist
             ORDER BY process_name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let rule_str: String = row.get("match_rule")?;
            let match_rule = WhitelistMatchRule::parse_db(&rule_str).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(AutoPauseWhitelistEntry {
                whitelist_id: row.get("whitelist_id")?,
                process_name: row.get("process_name")?,
                match_rule,
                created_at: row.get("created_at")?,
            })
        })?;
        let mut entries = Vec::new();
        for item in rows {
            entries.push(item?);
        }
        Ok(entries)
    }

    /// Adds a process entry to `autopause_whitelist`, returning the new `whitelist_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if `process_name` is empty or [`CoreError::Conflict`] on duplicate.
    pub fn add_whitelist_entry(
        &self,
        process_name: &str,
        match_rule: WhitelistMatchRule,
    ) -> CoreResult<i64> {
        let trimmed = process_name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Validation(
                "process_name must not be empty".to_owned(),
            ));
        }
        let result = self.conn.execute(
            "INSERT INTO autopause_whitelist (process_name, match_rule, created_at)
             VALUES (?1, ?2, ?3)",
            params![trimmed, match_rule.as_str(), now_utc_rfc3339()],
        );
        match result {
            Ok(_) => Ok(self.conn.last_insert_rowid()),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(CoreError::Conflict(format!(
                    "whitelist entry '{trimmed}' already exists"
                )))
            }
            Err(other) => Err(CoreError::Database(other)),
        }
    }

    /// Removes a whitelist entry by `whitelist_id`.
    ///
    /// # Errors
    /// Returns [`CoreError::NotFound`] if the entry does not exist.
    pub fn remove_whitelist_entry(&self, whitelist_id: i64) -> CoreResult<()> {
        let affected = self.conn.execute(
            "DELETE FROM autopause_whitelist WHERE whitelist_id = ?1",
            params![whitelist_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!(
                "whitelist_id {whitelist_id} not found"
            )));
        }
        Ok(())
    }
}
