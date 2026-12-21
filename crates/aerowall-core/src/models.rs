//! Validated ERD v1.3 domain models for `AeroWall`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// Default offline weather cache freshness window in hours (`UC-01 E1`).
pub const DEFAULT_CACHE_MAX_AGE_HOURS: i64 = 6;

/// Returns the current UTC timestamp formatted as RFC 3339 / ISO-8601.
#[must_use]
pub fn now_utc_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

/// Validates that `hex` is a strict 7-character `#RRGGBB` color string.
#[must_use]
pub fn is_valid_hex_rgb(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

fn validate_unit_f32(name: &str, value: f32) -> CoreResult<()> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(CoreError::Validation(format!(
            "{name} must be finite and within 0.0..=1.0 (got {value})"
        )));
    }
    Ok(())
}

fn validate_non_empty(name: &str, value: &str) -> CoreResult<()> {
    if value.trim().is_empty() {
        return Err(CoreError::Validation(format!("{name} must not be empty")));
    }
    Ok(())
}

/// Studio UI theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ThemeMode {
    /// Follow Windows system light/dark setting.
    #[default]
    System,
    /// Force dark theme.
    Dark,
    /// Force light theme.
    Light,
}

impl ThemeMode {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "SYSTEM",
            Self::Dark => "DARK",
            Self::Light => "LIGHT",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized mode.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "SYSTEM" => Ok(Self::System),
            "DARK" => Ok(Self::Dark),
            "LIGHT" => Ok(Self::Light),
            other => Err(CoreError::Validation(format!(
                "invalid theme_mode: {other}"
            ))),
        }
    }
}

/// Auto-Pause detection scope (`FR-SYS-03`, GAP-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AutoPauseMode {
    /// Pause when any fullscreen or borderless fullscreen window is active.
    #[default]
    Fullscreen,
    /// Pause when any maximized window covers a monitor.
    Maximized,
    /// Pause rendering only on the specific monitor covered by a fullscreen/maximized window.
    PerMonitor,
}

impl AutoPauseMode {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fullscreen => "FULLSCREEN",
            Self::Maximized => "MAXIMIZED",
            Self::PerMonitor => "PER_MONITOR",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized mode.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "FULLSCREEN" => Ok(Self::Fullscreen),
            "MAXIMIZED" => Ok(Self::Maximized),
            "PER_MONITOR" => Ok(Self::PerMonitor),
            other => Err(CoreError::Validation(format!(
                "invalid autopause_mode: {other}"
            ))),
        }
    }
}

/// Multi-monitor layout strategy (`FR-SHELL-03`, GAP-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MultiMonitorMode {
    /// Each monitor renders its own preset profile independently.
    #[default]
    Independent,
    /// All monitors mirror the active preset.
    Clone,
    /// Single continuous scene spanned across the virtual desktop.
    Span,
}

impl MultiMonitorMode {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Independent => "INDEPENDENT",
            Self::Clone => "CLONE",
            Self::Span => "SPAN",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized mode.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "INDEPENDENT" => Ok(Self::Independent),
            "CLONE" => Ok(Self::Clone),
            "SPAN" => Ok(Self::Span),
            other => Err(CoreError::Validation(format!(
                "invalid multi_monitor_mode: {other}"
            ))),
        }
    }
}

/// Visual rendering art style (`FR-RENDER-02`, `FR-RENDER-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ArtStyle {
    /// Clean procedural atmospheric sky and particle shaders.
    #[default]
    MinimalAtmosphere,
    /// Stylized retro pixel-art weather shaders.
    PixelArt,
    /// Custom static image background layer with live weather overlays.
    CustomBg,
}

impl ArtStyle {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MinimalAtmosphere => "MINIMAL_ATMOSPHERE",
            Self::PixelArt => "PIXEL_ART",
            Self::CustomBg => "CUSTOM_BG",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized art style.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "MINIMAL_ATMOSPHERE" => Ok(Self::MinimalAtmosphere),
            "PIXEL_ART" => Ok(Self::PixelArt),
            "CUSTOM_BG" => Ok(Self::CustomBg),
            other => Err(CoreError::Validation(format!("invalid art_style: {other}"))),
        }
    }
}

/// Weather data source mode (`FR-WEATHER-01`, `FR-WEATHER-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WeatherMode {
    /// Synchronized with Open-Meteo real-time forecast.
    #[default]
    Realtime,
    /// Driven manually by `WeatherOverride` slider values.
    Override,
}

impl WeatherMode {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Realtime => "REALTIME",
            Self::Override => "OVERRIDE",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized weather mode.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "REALTIME" => Ok(Self::Realtime),
            "OVERRIDE" => Ok(Self::Override),
            other => Err(CoreError::Validation(format!(
                "invalid weather_mode: {other}"
            ))),
        }
    }
}

/// Background image scaling mode (`FR-RENDER-03`, GAP-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BgFitMode {
    /// Scale uniformly to fill monitor, cropping overflow.
    #[default]
    Fill,
    /// Scale uniformly so the entire image fits inside the monitor.
    Fit,
    /// Render at native resolution centered on the monitor.
    Center,
}

impl BgFitMode {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "FILL",
            Self::Fit => "FIT",
            Self::Center => "CENTER",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized fit mode.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "FILL" => Ok(Self::Fill),
            "FIT" => Ok(Self::Fit),
            "CENTER" => Ok(Self::Center),
            other => Err(CoreError::Validation(format!(
                "invalid bg_fit_mode: {other}"
            ))),
        }
    }
}

/// Desktop widget category (`FR-WIDGET-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WidgetType {
    /// Digital clock widget.
    Clock,
    /// Formatted calendar date widget.
    Date,
    /// Weather temperature & condition summary badge.
    WeatherBadge,
}

impl WidgetType {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clock => "CLOCK",
            Self::Date => "DATE",
            Self::WeatherBadge => "WEATHER_BADGE",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized widget type.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "CLOCK" => Ok(Self::Clock),
            "DATE" => Ok(Self::Date),
            "WEATHER_BADGE" => Ok(Self::WeatherBadge),
            other => Err(CoreError::Validation(format!(
                "invalid widget_type: {other}"
            ))),
        }
    }
}

/// Anchor point used when converting normalized widget coordinates (`GAP-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WidgetAnchor {
    /// Top-left corner `(0.0, 0.0)`.
    #[default]
    TopLeft,
    /// Top-center edge `(0.5, 0.0)`.
    TopCenter,
    /// Top-right corner `(1.0, 0.0)`.
    TopRight,
    /// Middle-left edge `(0.0, 0.5)`.
    CenterLeft,
    /// Exact center `(0.5, 0.5)`.
    Center,
    /// Middle-right edge `(1.0, 0.5)`.
    CenterRight,
    /// Bottom-left corner `(0.0, 1.0)`.
    BottomLeft,
    /// Bottom-center edge `(0.5, 1.0)`.
    BottomCenter,
    /// Bottom-right corner `(1.0, 1.0)`.
    BottomRight,
}

impl WidgetAnchor {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "TOP_LEFT",
            Self::TopCenter => "TOP_CENTER",
            Self::TopRight => "TOP_RIGHT",
            Self::CenterLeft => "CENTER_LEFT",
            Self::Center => "CENTER",
            Self::CenterRight => "CENTER_RIGHT",
            Self::BottomLeft => "BOTTOM_LEFT",
            Self::BottomCenter => "BOTTOM_CENTER",
            Self::BottomRight => "BOTTOM_RIGHT",
        }
    }

    /// Normalized `(ax, ay)` offset within the widget's bounding box.
    #[must_use]
    pub const fn factors(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::TopCenter => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::CenterLeft => (0.0, 0.5),
            Self::Center => (0.5, 0.5),
            Self::CenterRight => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::BottomCenter => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized anchor.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "TOP_LEFT" => Ok(Self::TopLeft),
            "TOP_CENTER" => Ok(Self::TopCenter),
            "TOP_RIGHT" => Ok(Self::TopRight),
            "CENTER_LEFT" => Ok(Self::CenterLeft),
            "CENTER" => Ok(Self::Center),
            "CENTER_RIGHT" => Ok(Self::CenterRight),
            "BOTTOM_LEFT" => Ok(Self::BottomLeft),
            "BOTTOM_CENTER" => Ok(Self::BottomCenter),
            "BOTTOM_RIGHT" => Ok(Self::BottomRight),
            other => Err(CoreError::Validation(format!("invalid anchor: {other}"))),
        }
    }
}

/// Horizontal text alignment (`GAP-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TextAlign {
    /// Left-aligned text.
    #[default]
    Left,
    /// Center-aligned text.
    Center,
    /// Right-aligned text.
    Right,
}

impl TextAlign {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Center => "CENTER",
            Self::Right => "RIGHT",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized alignment.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "LEFT" => Ok(Self::Left),
            "CENTER" => Ok(Self::Center),
            "RIGHT" => Ok(Self::Right),
            other => Err(CoreError::Validation(format!(
                "invalid text_align: {other}"
            ))),
        }
    }
}

/// Clock display format (`FR-WIDGET-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TimeFormat {
    /// 12-hour clock with AM/PM.
    #[serde(rename = "12H")]
    H12,
    /// 24-hour clock.
    #[default]
    #[serde(rename = "24H")]
    H24,
}

impl TimeFormat {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::H12 => "12H",
            Self::H24 => "24H",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not `12H` or `24H`.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "12H" => Ok(Self::H12),
            "24H" => Ok(Self::H24),
            other => Err(CoreError::Validation(format!(
                "invalid time_format: {other}"
            ))),
        }
    }
}

/// Temperature display unit (`GAP-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TempUnit {
    /// Celsius (`°C`).
    #[default]
    #[serde(rename = "C")]
    C,
    /// Fahrenheit (`°F`).
    #[serde(rename = "F")]
    F,
}

impl TempUnit {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::F => "F",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not `C` or `F`.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "C" => Ok(Self::C),
            "F" => Ok(Self::F),
            other => Err(CoreError::Validation(format!("invalid temp_unit: {other}"))),
        }
    }
}

/// Process matching rule for `autopause_whitelist` (`GAP-05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WhitelistMatchRule {
    /// Case-insensitive exact process executable name match.
    #[default]
    Exact,
    /// Case-insensitive prefix match.
    Prefix,
    /// Case-insensitive substring match.
    Contains,
}

impl WhitelistMatchRule {
    /// Database text representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "EXACT",
            Self::Prefix => "PREFIX",
            Self::Contains => "CONTAINS",
        }
    }

    /// Parses from database text representation.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if the string is not a recognized rule.
    pub fn parse_db(s: &str) -> CoreResult<Self> {
        match s {
            "EXACT" => Ok(Self::Exact),
            "PREFIX" => Ok(Self::Prefix),
            "CONTAINS" => Ok(Self::Contains),
            other => Err(CoreError::Validation(format!(
                "invalid match_rule: {other}"
            ))),
        }
    }
}

/// Singleton global application settings (`user_settings`, `setting_id = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    /// Singleton primary key (always `1`).
    pub setting_id: i64,
    /// Studio UI theme mode.
    pub theme_mode: ThemeMode,
    /// Whether `aerowall-engine` registers HKCU launch at Windows startup.
    pub auto_start: bool,
    /// Target frame rate cap (`15..=144`).
    pub fps_limit: u32,
    /// Whether fullscreen/maximized Auto-Pause watchdog is enabled.
    pub auto_pause_fullscreen: bool,
    /// Auto-Pause detection scope (`GAP-05`).
    pub autopause_mode: AutoPauseMode,
    /// Pause or throttle when running on laptop battery.
    pub battery_eco_mode: bool,
    /// Multi-monitor rendering strategy (`GAP-05`).
    pub multi_monitor_mode: MultiMonitorMode,
    /// Open-Meteo weather polling interval in minutes (`5..=60`, `GAP-04`).
    pub weather_sync_interval_min: u32,
    /// Currently active global preset ID.
    pub active_preset_id: Option<String>,
    /// Currently selected location cache ID (`GAP-04`).
    pub active_location_id: Option<i64>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            setting_id: 1,
            theme_mode: ThemeMode::System,
            auto_start: false,
            fps_limit: 60,
            auto_pause_fullscreen: true,
            autopause_mode: AutoPauseMode::Fullscreen,
            battery_eco_mode: true,
            multi_monitor_mode: MultiMonitorMode::Independent,
            weather_sync_interval_min: 15,
            active_preset_id: None,
            active_location_id: None,
        }
    }
}

impl UserSettings {
    /// Validates all `UserSettings` invariants.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] when any field is out of allowed bounds.
    pub fn validate(&self) -> CoreResult<()> {
        if self.setting_id != 1 {
            return Err(CoreError::Validation(format!(
                "setting_id must be 1 (got {})",
                self.setting_id
            )));
        }
        if !(15..=144).contains(&self.fps_limit) {
            return Err(CoreError::Validation(format!(
                "fps_limit must be in 15..=144 (got {})",
                self.fps_limit
            )));
        }
        if !(5..=60).contains(&self.weather_sync_interval_min) {
            return Err(CoreError::Validation(format!(
                "weather_sync_interval_min must be in 5..=60 (got {})",
                self.weather_sync_interval_min
            )));
        }
        Ok(())
    }
}

/// Saved wallpaper preset metadata (`presets`, includes `GAP-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    /// Unique preset identifier (UUID v4 string).
    pub preset_id: String,
    /// User-visible preset name.
    pub name: String,
    /// Selected visual art style.
    #[serde(default)]
    pub art_style: ArtStyle,
    /// Weather source mode (`REALTIME` or `OVERRIDE`).
    #[serde(default)]
    pub weather_mode: WeatherMode,
    /// Optional custom static background image path (`GAP-03`).
    #[serde(default)]
    pub bg_image_path: Option<String>,
    /// Scaling fit mode for `bg_image_path` (`GAP-03`).
    #[serde(default)]
    pub bg_fit_mode: BgFitMode,
    /// Whether this preset is the default fallback preset.
    #[serde(default)]
    pub is_default: bool,
    /// Creation timestamp (ISO-8601 UTC).
    #[serde(default = "now_utc_rfc3339")]
    pub created_at: String,
    /// Last modification timestamp (ISO-8601 UTC).
    #[serde(default = "now_utc_rfc3339")]
    pub updated_at: String,
}

impl Preset {
    /// Validates all `Preset` invariants.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if ID or name is invalid.
    pub fn validate(&self) -> CoreResult<()> {
        validate_non_empty("preset_id", &self.preset_id)?;
        validate_non_empty("preset.name", &self.name)?;
        if self.name.chars().count() > 100 {
            return Err(CoreError::Validation(
                "preset.name must not exceed 100 characters".to_owned(),
            ));
        }
        if let Some(ref path) = self.bg_image_path
            && path.trim().is_empty()
        {
            return Err(CoreError::Validation(
                "bg_image_path must be None rather than an empty string".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Manual weather slider override parameters (`weather_overrides`, 1:1 with `presets`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherOverride {
    /// Owning preset ID.
    #[serde(default)]
    pub preset_id: String,
    /// Cloud coverage density (`0.0..=1.0`).
    #[serde(default = "default_cloud_density")]
    pub cloud_density: f32,
    /// Rain intensity (`0.0..=1.0`).
    #[serde(default)]
    pub rain_intensity: f32,
    /// Snow intensity (`0.0..=1.0`).
    #[serde(default)]
    pub snow_intensity: f32,
    /// Normalized wind speed (`0.0..=1.0`).
    #[serde(default = "default_wind_speed")]
    pub wind_speed: f32,
    /// Wind slant angle in degrees (`-45..=45`).
    #[serde(default)]
    pub wind_angle: i32,
    /// Atmospheric fog level (`0.0..=1.0`).
    #[serde(default)]
    pub fog_level: f32,
    /// Sky tint hex color (`#RRGGBB`).
    #[serde(default = "default_sky_tint")]
    pub sky_tint: String,
}

const fn default_cloud_density() -> f32 {
    0.25
}

const fn default_wind_speed() -> f32 {
    0.15
}

fn default_sky_tint() -> String {
    "#4A90E2".to_owned()
}

impl Default for WeatherOverride {
    fn default() -> Self {
        Self {
            preset_id: String::new(),
            cloud_density: default_cloud_density(),
            rain_intensity: 0.0,
            snow_intensity: 0.0,
            wind_speed: default_wind_speed(),
            wind_angle: 0,
            fog_level: 0.0,
            sky_tint: default_sky_tint(),
        }
    }
}

impl WeatherOverride {
    /// Validates all `WeatherOverride` numeric ranges and hex color format.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if any field is out of range.
    pub fn validate(&self) -> CoreResult<()> {
        validate_unit_f32("cloud_density", self.cloud_density)?;
        validate_unit_f32("rain_intensity", self.rain_intensity)?;
        validate_unit_f32("snow_intensity", self.snow_intensity)?;
        validate_unit_f32("wind_speed", self.wind_speed)?;
        validate_unit_f32("fog_level", self.fog_level)?;
        if !(-45..=45).contains(&self.wind_angle) {
            return Err(CoreError::Validation(format!(
                "wind_angle must be in -45..=45 (got {})",
                self.wind_angle
            )));
        }
        if !is_valid_hex_rgb(&self.sky_tint) {
            return Err(CoreError::Validation(format!(
                "sky_tint must be #RRGGBB (got '{}')",
                self.sky_tint
            )));
        }
        Ok(())
    }
}

/// Per-monitor hardware profile and preset binding (`monitor_profiles`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorProfile {
    /// Stable monitor identifier.
    pub monitor_id: String,
    /// Windows device name (e.g. `\\.\DISPLAY1`).
    pub device_name: String,
    /// Physical resolution label (e.g. `1920x1080`).
    pub resolution: String,
    /// DPI scaling factor (`> 0.0`, e.g. `1.0`, `1.25`, `1.5`).
    pub dpi_scale: f32,
    /// Optional preset assigned specifically to this monitor.
    pub active_preset_id: Option<String>,
}

impl MonitorProfile {
    /// Validates all `MonitorProfile` fields.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if identifiers are empty or `dpi_scale <= 0.0`.
    pub fn validate(&self) -> CoreResult<()> {
        validate_non_empty("monitor_id", &self.monitor_id)?;
        validate_non_empty("device_name", &self.device_name)?;
        validate_non_empty("resolution", &self.resolution)?;
        if !self.dpi_scale.is_finite() || self.dpi_scale <= 0.0 {
            return Err(CoreError::Validation(format!(
                "dpi_scale must be finite and > 0.0 (got {})",
                self.dpi_scale
            )));
        }
        Ok(())
    }
}

/// Desktop widget layout and typography configuration (`widget_layouts`, includes `GAP-02`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetLayout {
    /// Unique widget identifier (UUID v4 string).
    #[serde(default = "new_uuid_string")]
    pub widget_id: String,
    /// Owning preset ID.
    #[serde(default)]
    pub preset_id: String,
    /// Widget type (`CLOCK`, `DATE`, `WEATHER_BADGE`).
    pub widget_type: WidgetType,
    /// Whether this widget is rendered on the wallpaper.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Normalized horizontal position in `0.0..=1.0`.
    #[serde(default = "default_half")]
    pub pos_x_pct: f32,
    /// Normalized vertical position in `0.0..=1.0`.
    #[serde(default = "default_half")]
    pub pos_y_pct: f32,
    /// Anchor point for coordinate conversion (`GAP-02`).
    #[serde(default)]
    pub anchor: WidgetAnchor,
    /// System or bundled font family name.
    #[serde(default = "default_font_family")]
    pub font_family: String,
    /// Font size in points (`16..=240`).
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    /// CSS-style font weight (`100..=900`, `GAP-02`).
    #[serde(default = "default_font_weight")]
    pub font_weight: u16,
    /// Text alignment (`LEFT`, `CENTER`, `RIGHT`, `GAP-02`).
    #[serde(default)]
    pub text_align: TextAlign,
    /// Foreground text color (`#RRGGBB`).
    #[serde(default = "default_color_hex")]
    pub color_hex: String,
    /// Opacity (`0.1..=1.0`).
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    /// Whether text drop shadow is enabled (`GAP-02`).
    #[serde(default = "default_true")]
    pub shadow_enabled: bool,
    /// Drop shadow color (`#RRGGBB`, `GAP-02`).
    #[serde(default = "default_shadow_color")]
    pub shadow_color: String,
    /// Clock 12h/24h format (`FR-WIDGET-01`).
    #[serde(default)]
    pub time_format: TimeFormat,
    /// Show seconds on clock (`GAP-02`).
    #[serde(default)]
    pub show_seconds: bool,
    /// Date strftime-style format string (`GAP-02`).
    #[serde(default = "default_date_format")]
    pub date_format: String,
    /// Temperature unit (`C` or `F`, `GAP-02`).
    #[serde(default)]
    pub temp_unit: TempUnit,
}

fn new_uuid_string() -> String {
    uuid::Uuid::new_v4().to_string()
}

const fn default_true() -> bool {
    true
}

const fn default_half() -> f32 {
    0.5
}

fn default_font_family() -> String {
    "Segoe UI".to_owned()
}

const fn default_font_size() -> u16 {
    64
}

const fn default_font_weight() -> u16 {
    400
}

fn default_color_hex() -> String {
    "#FFFFFF".to_owned()
}

const fn default_opacity() -> f32 {
    0.95
}

fn default_shadow_color() -> String {
    "#000000".to_owned()
}

fn default_date_format() -> String {
    "%A, %B %d".to_owned()
}

impl WidgetLayout {
    /// Validates all `WidgetLayout` coordinate, typography, and color bounds.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if any field is invalid.
    pub fn validate(&self) -> CoreResult<()> {
        validate_non_empty("widget_id", &self.widget_id)?;
        validate_unit_f32("pos_x_pct", self.pos_x_pct)?;
        validate_unit_f32("pos_y_pct", self.pos_y_pct)?;
        validate_non_empty("font_family", &self.font_family)?;
        if !(16..=240).contains(&self.font_size) {
            return Err(CoreError::Validation(format!(
                "font_size must be in 16..=240 (got {})",
                self.font_size
            )));
        }
        if !(100..=900).contains(&self.font_weight) {
            return Err(CoreError::Validation(format!(
                "font_weight must be in 100..=900 (got {})",
                self.font_weight
            )));
        }
        if !is_valid_hex_rgb(&self.color_hex) {
            return Err(CoreError::Validation(format!(
                "color_hex must be #RRGGBB (got '{}')",
                self.color_hex
            )));
        }
        if !self.opacity.is_finite() || !(0.1..=1.0).contains(&self.opacity) {
            return Err(CoreError::Validation(format!(
                "opacity must be finite and within 0.1..=1.0 (got {})",
                self.opacity
            )));
        }
        if !is_valid_hex_rgb(&self.shadow_color) {
            return Err(CoreError::Validation(format!(
                "shadow_color must be #RRGGBB (got '{}')",
                self.shadow_color
            )));
        }
        validate_non_empty("date_format", &self.date_format)?;
        Ok(())
    }
}

/// Cached location & latest Open-Meteo weather snapshot (`location_cache`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocationCache {
    /// SQLite primary key (`0` when inserting a new location).
    pub location_id: i64,
    /// Resolved city/location display name.
    pub city_name: String,
    /// Latitude in decimal degrees (`-90.0..=90.0`).
    pub latitude: f64,
    /// Longitude in decimal degrees (`-180.0..=180.0`).
    pub longitude: f64,
    /// WMO weather interpretation code (`0..=99`).
    pub wmo_code: u8,
    /// Temperature in degrees Celsius.
    pub temp_c: f32,
    /// Wind speed in kilometers per hour (`>= 0.0`).
    pub wind_kph: f32,
    /// Sunrise ISO-8601 timestamp string.
    pub sunrise: String,
    /// Sunset ISO-8601 timestamp string.
    pub sunset: String,
    /// UTC ISO-8601 timestamp when weather was fetched.
    pub fetched_at: String,
}

impl LocationCache {
    /// Validates geographic coordinates, WMO code, and numeric finiteness.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if any field is out of range.
    pub fn validate(&self) -> CoreResult<()> {
        validate_non_empty("city_name", &self.city_name)?;
        if !self.latitude.is_finite() || !(-90.0..=90.0).contains(&self.latitude) {
            return Err(CoreError::Validation(format!(
                "latitude must be in -90.0..=90.0 (got {})",
                self.latitude
            )));
        }
        if !self.longitude.is_finite() || !(-180.0..=180.0).contains(&self.longitude) {
            return Err(CoreError::Validation(format!(
                "longitude must be in -180.0..=180.0 (got {})",
                self.longitude
            )));
        }
        if self.wmo_code > 99 {
            return Err(CoreError::Validation(format!(
                "wmo_code must be in 0..=99 (got {})",
                self.wmo_code
            )));
        }
        if !self.temp_c.is_finite() {
            return Err(CoreError::Validation("temp_c must be finite".to_owned()));
        }
        if !self.wind_kph.is_finite() || self.wind_kph < 0.0 {
            return Err(CoreError::Validation(format!(
                "wind_kph must be finite and >= 0.0 (got {})",
                self.wind_kph
            )));
        }
        validate_non_empty("fetched_at", &self.fetched_at)?;
        Ok(())
    }

    /// Returns `true` if `fetched_at` parses as RFC 3339 and is no older than
    /// `max_age_hours` relative to `now` (and not unreasonably in the future).
    #[must_use]
    pub fn is_fresh(&self, now: DateTime<Utc>, max_age_hours: i64) -> bool {
        if max_age_hours < 0 {
            return false;
        }
        let Ok(parsed) = DateTime::parse_from_rfc3339(&self.fetched_at) else {
            return false;
        };
        let fetched_utc = parsed.with_timezone(&Utc);
        let elapsed = now.signed_duration_since(fetched_utc);
        elapsed >= Duration::zero() && elapsed <= Duration::hours(max_age_hours)
    }
}

/// Auto-Pause process whitelist entry (`autopause_whitelist`, `GAP-05`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoPauseWhitelistEntry {
    /// SQLite primary key (`0` when inserting).
    pub whitelist_id: i64,
    /// Process executable name or pattern (e.g. `spotify.exe`).
    pub process_name: String,
    /// Matching rule (`EXACT`, `PREFIX`, `CONTAINS`).
    pub match_rule: WhitelistMatchRule,
    /// Creation timestamp (ISO-8601 UTC).
    pub created_at: String,
}

impl AutoPauseWhitelistEntry {
    /// Validates whitelist entry fields.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] if `process_name` is empty.
    pub fn validate(&self) -> CoreResult<()> {
        validate_non_empty("process_name", &self.process_name)?;
        Ok(())
    }
}

/// Complete preset aggregate combining metadata, manual weather override, and widgets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetBundle {
    /// Preset metadata row.
    pub preset: Preset,
    /// 1:1 manual weather override parameters.
    pub weather_override: WeatherOverride,
    /// Associated widget layouts.
    pub widgets: Vec<WidgetLayout>,
}

impl PresetBundle {
    /// Validates the preset, its weather override, and every widget layout.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] on the first invalid component.
    pub fn validate(&self) -> CoreResult<()> {
        self.preset.validate()?;
        self.weather_override.validate()?;
        for widget in &self.widgets {
            widget.validate()?;
        }
        Ok(())
    }
}
