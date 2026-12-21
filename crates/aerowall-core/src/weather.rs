//! Pure, deterministic weather domain logic (`#![forbid(unsafe_code)]`, zero HTTP deps).
//!
//! Covers WMO weather code (`0..=99`) visual mapping, sunrise/sunset solar progress math
//! (`FR-WEATHER-02`), Geocoding query validation (`GAP-07`), and exponential backoff (`UC-01 E1`).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::models::{LocationCache, WeatherOverride};

/// Minimum Unicode scalar characters required before querying Open-Meteo Geocoding (`GAP-07`).
pub const GEOCODING_MIN_QUERY_CHARS: usize = 2;

/// UI debounce delay in milliseconds for Geocoding city search (`GAP-07`).
pub const GEOCODING_DEBOUNCE_MS: u64 = 400;

/// Offline weather cache freshness window in hours (`UC-01 E1`).
pub const WEATHER_CACHE_MAX_AGE_HOURS: i64 = 6;

/// Exponential backoff progression in seconds on consecutive sync failures (`UC-01 E1`):
/// 1 minute -> 5 minutes -> 15 minutes (capped).
pub const WEATHER_BACKOFF_SECONDS: [u64; 3] = [60, 300, 900];

/// Candidate location returned by Open-Meteo Geocoding API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeocodingCandidate {
    /// City or locality display name.
    pub name: String,
    /// Country name (e.g. `"Vietnam"`).
    pub country: Option<String>,
    /// Administrative region / state / province.
    pub admin1: Option<String>,
    /// Decimal latitude (`-90.0..=90.0`).
    pub latitude: f64,
    /// Decimal longitude (`-180.0..=180.0`).
    pub longitude: f64,
    /// IANA timezone identifier (e.g. `"Asia/Bangkok"`).
    pub timezone: Option<String>,
}

/// Normalized real-time meteorological snapshot fetched from Open-Meteo Forecast API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveWeatherReading {
    /// WMO Weather interpretation code (`0..=99`).
    pub wmo_code: u8,
    /// Air temperature in degrees Celsius.
    pub temp_c: f32,
    /// Cloud cover percentage (`0.0..=100.0`).
    pub cloud_cover_pct: f32,
    /// Current rain precipitation in millimeters.
    pub rain_mm: f32,
    /// Current snowfall in centimeters.
    pub snowfall_cm: f32,
    /// Wind speed at 10m in km/h (`>= 0.0`).
    pub wind_kph: f32,
    /// Meteorological wind direction in degrees (`0.0..=360.0`).
    pub wind_direction_deg: f32,
    /// Whether the API reports daytime (`is_day == 1`).
    pub is_day: bool,
    /// Local sunrise timestamp (`HH:MM` or `YYYY-MM-DDTHH:MM`).
    pub sunrise: String,
    /// Local sunset timestamp (`HH:MM` or `YYYY-MM-DDTHH:MM`).
    pub sunset: String,
    /// UTC RFC 3339 fetch timestamp.
    pub fetched_at: String,
}

/// Unified renderer-ready atmospheric parameters shared between `WeatherMode::Realtime`
/// and `WeatherMode::Override`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedWeatherParams {
    /// Cloud density (`0.0..=1.0`).
    pub cloud_density: f32,
    /// Rain particle intensity (`0.0..=1.0`).
    pub rain_intensity: f32,
    /// Snow particle intensity (`0.0..=1.0`).
    pub snow_intensity: f32,
    /// Normalized wind speed (`0.0..=1.0`).
    pub wind_speed: f32,
    /// Particle slant angle in degrees (`-45..=45`).
    pub wind_angle: i32,
    /// Atmospheric fog haze (`0.0..=1.0`).
    pub fog_level: f32,
    /// Atmospheric tint color (`#RRGGBB`).
    pub sky_tint: String,
    /// Whether convective lightning/thunderstorm effects are active.
    pub is_thunderstorm: bool,
    /// Human-readable condition label (e.g. `"Partly Cloudy"`, `"Heavy Rain"`).
    pub condition_label: String,
}

impl Default for ResolvedWeatherParams {
    fn default() -> Self {
        Self::from_override(&WeatherOverride::default())
    }
}

impl ResolvedWeatherParams {
    /// Converts a manual [`WeatherOverride`] directly into [`ResolvedWeatherParams`].
    #[must_use]
    pub fn from_override(override_cfg: &WeatherOverride) -> Self {
        let label = if override_cfg.snow_intensity > 0.2 {
            "Manual Snow"
        } else if override_cfg.rain_intensity > 0.2 {
            "Manual Rain"
        } else if override_cfg.fog_level > 0.3 {
            "Manual Fog"
        } else if override_cfg.cloud_density > 0.6 {
            "Manual Cloudy"
        } else {
            "Manual Clear"
        };

        Self {
            cloud_density: override_cfg.cloud_density.clamp(0.0, 1.0),
            rain_intensity: override_cfg.rain_intensity.clamp(0.0, 1.0),
            snow_intensity: override_cfg.snow_intensity.clamp(0.0, 1.0),
            wind_speed: override_cfg.wind_speed.clamp(0.0, 1.0),
            wind_angle: override_cfg.wind_angle.clamp(-45, 45),
            fog_level: override_cfg.fog_level.clamp(0.0, 1.0),
            sky_tint: override_cfg.sky_tint.clone(),
            is_thunderstorm: false,
            condition_label: label.to_owned(),
        }
    }
}

/// Validates and trims a city search query before querying Open-Meteo Geocoding (`GAP-07`).
///
/// Enforces at least [`GEOCODING_MIN_QUERY_CHARS`] Unicode scalar characters and rejects
/// ASCII/Unicode control characters.
///
/// # Errors
/// Returns [`CoreError::Validation`] if the query is too short or contains control characters.
pub fn validate_geocoding_query(raw: &str) -> CoreResult<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() < GEOCODING_MIN_QUERY_CHARS {
        return Err(CoreError::Validation(format!(
            "geocoding query must contain at least {GEOCODING_MIN_QUERY_CHARS} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CoreError::Validation(
            "geocoding query must not contain control characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Computes normalized wind speed (`0.0..=1.0`, saturating at `80 km/h`) and
/// particle slant angle (`-45..=45` degrees) from wind speed and direction.
fn compute_wind_metrics(wind_kph: f32, wind_direction_deg: f32) -> (f32, i32) {
    let speed = if wind_kph.is_finite() {
        (wind_kph.max(0.0) / 80.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dir_rad = if wind_direction_deg.is_finite() {
        wind_direction_deg.to_radians()
    } else {
        0.0
    };
    // Project wind direction horizontally onto [-1, 1], scale by speed and max 45 deg slant.
    #[allow(clippy::cast_possible_truncation)]
    let angle = (dir_rad.sin() * speed * 45.0).round() as i32;
    (speed, angle.clamp(-45, 45))
}

/// Maps a full [`LiveWeatherReading`] (WMO code `0..=99` + live meteorological metrics)
/// into bounded [`ResolvedWeatherParams`].
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn map_wmo_to_params(reading: &LiveWeatherReading) -> ResolvedWeatherParams {
    let (wind_speed, wind_angle) =
        compute_wind_metrics(reading.wind_kph, reading.wind_direction_deg);

    let live_cloud = if reading.cloud_cover_pct.is_finite() {
        (reading.cloud_cover_pct / 100.0).clamp(0.0, 1.0)
    } else {
        0.25
    };
    let live_rain_boost = if reading.rain_mm.is_finite() {
        (reading.rain_mm.max(0.0) / 10.0).clamp(0.0, 0.35)
    } else {
        0.0
    };
    let live_snow_boost = if reading.snowfall_cm.is_finite() {
        (reading.snowfall_cm.max(0.0) / 5.0).clamp(0.0, 0.35)
    } else {
        0.0
    };

    let (base_cloud, base_rain, base_snow, fog, tint, thunder, label) = match reading.wmo_code {
        0 => (
            0.05_f32,
            0.0_f32,
            0.0_f32,
            0.0_f32,
            "#4A90E2",
            false,
            "Clear Sky",
        ),
        1 => (0.20, 0.0, 0.0, 0.02, "#5B9EE6", false, "Mainly Clear"),
        2 => (0.48, 0.0, 0.0, 0.05, "#6E9BC9", false, "Partly Cloudy"),
        3 => (0.82, 0.0, 0.0, 0.12, "#7C8EA3", false, "Overcast"),
        45 => (0.65, 0.0, 0.0, 0.78, "#9AA7B2", false, "Fog"),
        48 => (
            0.72,
            0.0,
            0.0,
            0.90,
            "#A9B7C2",
            false,
            "Depositing Rime Fog",
        ),
        51 => (0.70, 0.20, 0.0, 0.25, "#697E94", false, "Light Drizzle"),
        53 => (0.76, 0.30, 0.0, 0.30, "#60758B", false, "Moderate Drizzle"),
        55..=57 => (0.84, 0.40, 0.0, 0.38, "#566B80", false, "Dense Drizzle"),
        61 => (0.80, 0.45, 0.0, 0.25, "#50667D", false, "Slight Rain"),
        63 => (0.88, 0.65, 0.0, 0.32, "#43586E", false, "Moderate Rain"),
        65..=67 => (0.95, 0.88, 0.0, 0.42, "#35495E", false, "Heavy Rain"),
        71 => (0.75, 0.0, 0.35, 0.25, "#9DB2C7", false, "Slight Snow"),
        73 => (0.85, 0.0, 0.60, 0.35, "#8EA5BC", false, "Moderate Snow"),
        75..=77 => (0.94, 0.0, 0.88, 0.45, "#7E97B0", false, "Heavy Snow"),
        80 => (
            0.72,
            0.42,
            0.0,
            0.20,
            "#546D87",
            false,
            "Slight Rain Showers",
        ),
        81 => (
            0.82,
            0.65,
            0.0,
            0.28,
            "#455D75",
            false,
            "Moderate Rain Showers",
        ),
        82 => (
            0.94,
            0.90,
            0.0,
            0.38,
            "#364B61",
            false,
            "Violent Rain Showers",
        ),
        85 => (
            0.80,
            0.0,
            0.45,
            0.28,
            "#94ABC2",
            false,
            "Slight Snow Showers",
        ),
        86 => (
            0.92,
            0.0,
            0.85,
            0.40,
            "#7E96AE",
            false,
            "Heavy Snow Showers",
        ),
        95 => (0.96, 0.85, 0.0, 0.40, "#2B364A", true, "Thunderstorm"),
        96 | 99 => (
            1.00,
            0.95,
            0.0,
            0.48,
            "#222B3B",
            true,
            "Thunderstorm with Hail",
        ),
        _ => (0.35, 0.0, 0.0, 0.08, "#5F8EC2", false, "Atmosphere"),
    };

    let cloud_density = (base_cloud * 0.6 + live_cloud * 0.4).clamp(0.0, 1.0);
    let rain_intensity = if base_rain > 0.0 || live_rain_boost > 0.0 {
        (base_rain + live_rain_boost).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let snow_intensity = if base_snow > 0.0 || live_snow_boost > 0.0 {
        (base_snow + live_snow_boost).clamp(0.0, 1.0)
    } else {
        0.0
    };

    ResolvedWeatherParams {
        cloud_density,
        rain_intensity,
        snow_intensity,
        wind_speed,
        wind_angle,
        fog_level: fog.clamp(0.0, 1.0),
        sky_tint: tint.to_owned(),
        is_thunderstorm: thunder,
        condition_label: label.to_owned(),
    }
}

/// Maps an offline cached [`LocationCache`] row into [`ResolvedWeatherParams`].
#[must_use]
pub fn map_location_cache_to_params(cache: &LocationCache) -> ResolvedWeatherParams {
    let synthetic = LiveWeatherReading {
        wmo_code: cache.wmo_code,
        temp_c: cache.temp_c,
        cloud_cover_pct: if cache.wmo_code == 0 { 10.0 } else { 55.0 },
        rain_mm: 0.0,
        snowfall_cm: 0.0,
        wind_kph: cache.wind_kph,
        wind_direction_deg: 90.0,
        is_day: true,
        sunrise: cache.sunrise.clone(),
        sunset: cache.sunset.clone(),
        fetched_at: cache.fetched_at.clone(),
    };
    map_wmo_to_params(&synthetic)
}

/// Parses a sunrise/sunset string in `"HH:MM"` or Open-Meteo ISO-8601 `"YYYY-MM-DDTHH:MM"`
/// format into minutes from local midnight (`0.0..1440.0`).
#[must_use]
pub fn parse_sun_time_minutes(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let time_part = trimmed.rsplit('T').next()?;
    let mut parts = time_part.split(':');
    let hours: u32 = parts.next()?.parse().ok()?;
    let mins_str = parts.next()?;
    let mins_clean: String = mins_str.chars().take_while(char::is_ascii_digit).collect();
    let minutes: u32 = mins_clean.parse().ok()?;

    if hours >= 24 || minutes >= 60 {
        return None;
    }

    #[allow(clippy::cast_precision_loss)]
    Some((hours * 60 + minutes) as f32)
}

/// Maps local minutes from midnight (`0.0..1440.0`) onto the sky shader's `[0.0, 1.0)`
/// solar cycle timeline using real `sunrise` and `sunset` times (`FR-WEATHER-02`).
///
/// Mapping invariants when valid `sunrise < sunset` are provided:
/// - `sunrise` -> `0.25` (Dawn peak)
/// - midpoint `(sunrise + sunset) / 2` -> `0.50` (Solar noon)
/// - `sunset` -> `0.75` (Dusk peak)
/// - nighttime wraps continuously across `[0.75, 1.0) U [0.0, 0.25)` with midnight at `~0.0`.
///
/// Falls back to `local_minutes / 1440.0` when sunrise/sunset are missing or invalid.
#[must_use]
pub fn compute_solar_day_progress(
    local_minutes_from_midnight: f32,
    sunrise_minutes: Option<f32>,
    sunset_minutes: Option<f32>,
) -> f32 {
    let local = local_minutes_from_midnight.rem_euclid(1440.0);

    let (Some(sr), Some(ss)) = (sunrise_minutes, sunset_minutes) else {
        return (local / 1440.0).rem_euclid(1.0);
    };

    if !sr.is_finite()
        || !ss.is_finite()
        || !(0.0..1440.0).contains(&sr)
        || !(0.0..1440.0).contains(&ss)
    {
        return (local / 1440.0).rem_euclid(1.0);
    }

    let day_len = ss - sr;
    let night_len = 1440.0 - day_len;
    if day_len < 60.0 || night_len < 60.0 {
        return (local / 1440.0).rem_euclid(1.0);
    }

    if local >= sr && local <= ss {
        let day_frac = (local - sr) / day_len;
        (0.25 + 0.50 * day_frac).clamp(0.25, 0.75)
    } else {
        let night_elapsed = (local - ss).rem_euclid(1440.0);
        let night_frac = (night_elapsed / night_len).clamp(0.0, 1.0);
        (0.75 + 0.50 * night_frac).rem_euclid(1.0)
    }
}

/// Returns the exponential backoff delay for `consecutive_failures` (`UC-01 E1`):
/// `1 -> 60s`, `2 -> 300s`, `3+ -> 900s` (capped at 15 minutes).
#[must_use]
pub const fn backoff_delay_for_failure(consecutive_failures: u32) -> Duration {
    let idx = match consecutive_failures {
        0 | 1 => 0,
        2 => 1,
        _ => 2,
    };
    Duration::from_secs(WEATHER_BACKOFF_SECONDS[idx])
}
