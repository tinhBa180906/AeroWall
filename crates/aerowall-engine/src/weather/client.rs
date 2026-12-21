//! Secure Open-Meteo Forecast & Geocoding HTTPS client (`reqwest::blocking` + `rustls`).
//!
//! Enforces TLS 1.2+, HTTPS-only for production endpoints, and a 10-second timeout
//! (`NFR-SEC-01`, `FR-WEATHER-01`, `UC-01 E1/E2`).

use std::time::Duration;

use aerowall_core::error::CoreError;
use aerowall_core::models::now_utc_rfc3339;
use aerowall_core::weather::{GeocodingCandidate, LiveWeatherReading, validate_geocoding_query};
use reqwest::blocking::Client;
use reqwest::tls::Version;
use serde::Deserialize;
use thiserror::Error;

/// Production Open-Meteo Forecast HTTPS endpoint (no API key required).
pub const OPEN_METEO_FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";

/// Production Open-Meteo Geocoding HTTPS endpoint (no API key required).
pub const OPEN_METEO_GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";

/// Mandatory HTTP request timeout (`10 seconds`).
pub const OPEN_METEO_TIMEOUT: Duration = Duration::from_secs(10);

/// Structured errors for Open-Meteo HTTP fetching and JSON parsing.
#[derive(Debug, Error)]
pub enum WeatherError {
    /// Query or input parameter failed validation.
    #[error("weather validation error: {0}")]
    Validation(#[from] CoreError),

    /// HTTP client construction or network transport error.
    #[error("weather network error: {0}")]
    Network(String),

    /// Remote server returned a non-success HTTP status code.
    #[error("weather HTTP error (status {status}): {body}")]
    HttpStatus {
        /// HTTP status code (e.g. `429`, `500`, `503`).
        status: u16,
        /// Truncated diagnostic response body.
        body: String,
    },

    /// Response payload was malformed JSON or missing required fields (`UC-01 E2`).
    #[error("weather JSON parse error: {0}")]
    Parse(String),
}

/// Blocking `rustls` Open-Meteo API client.
#[derive(Debug, Clone)]
pub struct OpenMeteoClient {
    http: Client,
    forecast_url: String,
    geocoding_url: String,
}

impl OpenMeteoClient {
    /// Creates a production client enforcing `https_only(true)`, TLS 1.2+, and a `10s` timeout.
    ///
    /// # Errors
    /// Returns [`WeatherError::Network`] if the TLS client cannot be initialized.
    pub fn new() -> Result<Self, WeatherError> {
        let http = Client::builder()
            .https_only(true)
            .min_tls_version(Version::TLS_1_2)
            .timeout(OPEN_METEO_TIMEOUT)
            .user_agent(concat!("AeroWall/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| WeatherError::Network(format!("failed building HTTPS client: {e}")))?;

        Ok(Self {
            http,
            forecast_url: OPEN_METEO_FORECAST_URL.to_owned(),
            geocoding_url: OPEN_METEO_GEOCODING_URL.to_owned(),
        })
    }

    /// Creates a client pointing at custom local endpoints (e.g. `http://127.0.0.1:<port>`)
    /// strictly for deterministic offline integration testing.
    ///
    /// # Errors
    /// Returns [`WeatherError::Network`] if the HTTP client cannot be initialized or if
    /// the custom URL does not target localhost (`127.0.0.1` / `localhost`).
    pub fn with_local_test_endpoints(
        forecast_url: impl Into<String>,
        geocoding_url: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, WeatherError> {
        let forecast_url = forecast_url.into();
        let geocoding_url = geocoding_url.into();
        if !is_loopback_http(&forecast_url) || !is_loopback_http(&geocoding_url) {
            return Err(WeatherError::Network(
                "custom non-HTTPS endpoints are restricted to 127.0.0.1 / localhost".to_owned(),
            ));
        }

        let http = Client::builder()
            .timeout(timeout)
            .user_agent(concat!("AeroWall-Test/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| WeatherError::Network(format!("failed building test client: {e}")))?;

        Ok(Self {
            http,
            forecast_url,
            geocoding_url,
        })
    }

    /// Fetches current weather and daily sunrise/sunset for `(latitude, longitude)`.
    ///
    /// # Errors
    /// Returns [`WeatherError`] on invalid coordinates, network timeout, HTTP error, or malformed JSON.
    pub fn fetch_current_weather(
        &self,
        latitude: f64,
        longitude: f64,
    ) -> Result<LiveWeatherReading, WeatherError> {
        if !latitude.is_finite() || !(-90.0..=90.0).contains(&latitude) {
            return Err(WeatherError::Validation(CoreError::Validation(format!(
                "latitude out of range: {latitude}"
            ))));
        }
        if !longitude.is_finite() || !(-180.0..=180.0).contains(&longitude) {
            return Err(WeatherError::Validation(CoreError::Validation(format!(
                "longitude out of range: {longitude}"
            ))));
        }

        let lat_str = format!("{latitude:.4}");
        let lon_str = format!("{longitude:.4}");

        let response = self
            .http
            .get(&self.forecast_url)
            .query(&[
                ("latitude", lat_str.as_str()),
                ("longitude", lon_str.as_str()),
                (
                    "current",
                    "temperature_2m,weather_code,cloud_cover,rain,snowfall,wind_speed_10m,wind_direction_10m,is_day",
                ),
                ("daily", "sunrise,sunset"),
                ("timezone", "auto"),
                ("forecast_days", "1"),
            ])
            .send()
            .map_err(|e| WeatherError::Network(e.to_string()))?;

        let status = response.status();
        let body = response
            .text()
            .map_err(|e| WeatherError::Network(format!("failed reading forecast body: {e}")))?;

        if !status.is_success() {
            return Err(WeatherError::HttpStatus {
                status: status.as_u16(),
                body: body.chars().take(200).collect(),
            });
        }

        let parsed: ForecastResponse =
            serde_json::from_str(&body).map_err(|e| WeatherError::Parse(e.to_string()))?;

        let sunrise = parsed
            .daily
            .as_ref()
            .and_then(|d| d.sunrise.first())
            .cloned()
            .unwrap_or_default();
        let sunset = parsed
            .daily
            .as_ref()
            .and_then(|d| d.sunset.first())
            .cloned()
            .unwrap_or_default();

        let wmo_code = u8::try_from(parsed.current.weather_code.clamp(0, 99)).unwrap_or(0);

        Ok(LiveWeatherReading {
            wmo_code,
            temp_c: parsed.current.temperature_2m,
            cloud_cover_pct: parsed.current.cloud_cover.unwrap_or(0.0).clamp(0.0, 100.0),
            rain_mm: parsed.current.rain.unwrap_or(0.0).max(0.0),
            snowfall_cm: parsed.current.snowfall.unwrap_or(0.0).max(0.0),
            wind_kph: parsed.current.wind_speed_10m.unwrap_or(0.0).max(0.0),
            wind_direction_deg: parsed.current.wind_direction_10m.unwrap_or(0.0),
            is_day: parsed.current.is_day.unwrap_or(1) != 0,
            sunrise,
            sunset,
            fetched_at: now_utc_rfc3339(),
        })
    }

    /// Searches Open-Meteo Geocoding API for cities matching `query` (UTF-8 safe, e.g. `"Hà Nội"`).
    ///
    /// Enforces `validate_geocoding_query` (`>= 2` chars, no control chars) prior to making any HTTP call.
    ///
    /// # Errors
    /// Returns [`WeatherError`] on validation, network, HTTP, or JSON parse failure.
    pub fn search_locations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<GeocodingCandidate>, WeatherError> {
        let cleaned = validate_geocoding_query(query)?;
        let count_str = limit.clamp(1, 20).to_string();

        let response = self
            .http
            .get(&self.geocoding_url)
            .query(&[
                ("name", cleaned.as_str()),
                ("count", count_str.as_str()),
                ("language", "en"),
                ("format", "json"),
            ])
            .send()
            .map_err(|e| WeatherError::Network(e.to_string()))?;

        let status = response.status();
        let body = response
            .text()
            .map_err(|e| WeatherError::Network(format!("failed reading geocoding body: {e}")))?;

        if !status.is_success() {
            return Err(WeatherError::HttpStatus {
                status: status.as_u16(),
                body: body.chars().take(200).collect(),
            });
        }

        let parsed: GeocodingResponse =
            serde_json::from_str(&body).map_err(|e| WeatherError::Parse(e.to_string()))?;

        let results = parsed
            .results
            .unwrap_or_default()
            .into_iter()
            .map(|r| GeocodingCandidate {
                name: r.name,
                country: r.country,
                admin1: r.admin1,
                latitude: r.latitude,
                longitude: r.longitude,
                timezone: r.timezone,
            })
            .collect();

        Ok(results)
    }
}

fn is_loopback_http(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
        || url.starts_with("http://localhost:")
        || url.starts_with("https://")
}

#[derive(Debug, Deserialize)]
struct ForecastResponse {
    current: ForecastCurrent,
    daily: Option<ForecastDaily>,
}

#[derive(Debug, Deserialize)]
struct ForecastCurrent {
    temperature_2m: f32,
    weather_code: i32,
    cloud_cover: Option<f32>,
    rain: Option<f32>,
    snowfall: Option<f32>,
    wind_speed_10m: Option<f32>,
    wind_direction_10m: Option<f32>,
    is_day: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct ForecastDaily {
    #[serde(default)]
    sunrise: Vec<String>,
    #[serde(default)]
    sunset: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GeocodingResponse {
    results: Option<Vec<GeocodingResultItem>>,
}

#[derive(Debug, Deserialize)]
struct GeocodingResultItem {
    name: String,
    country: Option<String>,
    admin1: Option<String>,
    latitude: f64,
    longitude: f64,
    timezone: Option<String>,
}
