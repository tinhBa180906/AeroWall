//! Panic-safe desktop widget text formatting (`FR-WIDGET-01`, `FR-WIDGET-03`, `GAP-02`).

use std::fmt::Write as _;

use aerowall_core::models::{TempUnit, TimeFormat, WidgetLayout, WidgetType};
use chrono::{DateTime, Local};

/// Fallback `strftime` format used if a user-provided `date_format` contains invalid specifiers.
pub const FALLBACK_DATE_FORMAT: &str = "%A, %d %B %Y";

/// Live runtime data context passed into widget text formatting.
#[derive(Debug, Clone)]
pub struct WidgetDataContext {
    /// Current local date/time (respects Windows timezone changes `EC-04`).
    pub now_local: DateTime<Local>,
    /// Current temperature in Celsius, if available from Open-Meteo or cache.
    pub temp_c: Option<f32>,
    /// Human-readable weather condition label (e.g. `"Moderate Rain"`).
    pub condition_label: String,
    /// Active location city name, if configured (supports full UTF-8 / Vietnamese).
    pub city_name: Option<String>,
}

/// Formats display text for a single [`WidgetLayout`] without ever panicking on malformed
/// `date_format` strings or missing weather telemetry.
#[must_use]
pub fn format_widget_text(layout: &WidgetLayout, ctx: &WidgetDataContext) -> String {
    match layout.widget_type {
        WidgetType::Clock => format_clock(ctx.now_local, layout.time_format, layout.show_seconds),
        WidgetType::Date => format_date_safe(ctx.now_local, &layout.date_format),
        WidgetType::WeatherBadge => format_weather_badge(
            ctx.temp_c,
            layout.temp_unit,
            &ctx.condition_label,
            ctx.city_name.as_deref(),
        ),
    }
}

/// Formats local time as `12H` or `24H` with optional seconds.
#[must_use]
pub fn format_clock(
    now_local: DateTime<Local>,
    time_format: TimeFormat,
    show_seconds: bool,
) -> String {
    let fmt = match (time_format, show_seconds) {
        (TimeFormat::H24, false) => "%H:%M",
        (TimeFormat::H24, true) => "%H:%M:%S",
        (TimeFormat::H12, false) => "%I:%M %p",
        (TimeFormat::H12, true) => "%I:%M:%S %p",
    };
    now_local.format(fmt).to_string()
}

/// Safely formats `now_local` with `pattern` using `std::fmt::Write::write_fmt` so invalid
/// `strftime` specifiers return `fmt::Error` and fall back cleanly to [`FALLBACK_DATE_FORMAT`]
/// instead of panicking.
#[must_use]
pub fn format_date_safe(now_local: DateTime<Local>, pattern: &str) -> String {
    let trimmed = pattern.trim();
    if !trimmed.is_empty() {
        let mut out = String::new();
        if write!(out, "{}", now_local.format(trimmed)).is_ok() && !out.trim().is_empty() {
            return out;
        }
    }
    now_local.format(FALLBACK_DATE_FORMAT).to_string()
}

/// Formats temperature (`°C` / `°F`), condition summary, and optional city name cleanly.
///
/// Omits placeholder `"--°C"` when `temp_c` is `None` (e.g. Manual Override mode without
/// a selected city) so the desktop badge displays a crisp condition label instead.
#[must_use]
pub fn format_weather_badge(
    temp_c: Option<f32>,
    unit: TempUnit,
    condition_label: &str,
    city_name: Option<&str>,
) -> String {
    let temp_str = match (temp_c, unit) {
        (Some(c), TempUnit::C) if c.is_finite() => {
            #[allow(clippy::cast_possible_truncation)]
            let rounded = c.round() as i32;
            Some(format!("{rounded}°C"))
        }
        (Some(c), TempUnit::F) if c.is_finite() => {
            #[allow(clippy::cast_possible_truncation)]
            let rounded = (c * 9.0 / 5.0 + 32.0).round() as i32;
            Some(format!("{rounded}°F"))
        }
        _ => None,
    };

    let cond = condition_label.trim();
    let city = city_name.map(str::trim).filter(|s| !s.is_empty());

    let mut parts: Vec<&str> = Vec::with_capacity(3);
    if let Some(c) = city {
        parts.push(c);
    }
    if let Some(ref t) = temp_str {
        parts.push(t.as_str());
    }
    if !cond.is_empty() {
        parts.push(cond);
    }

    if parts.is_empty() {
        return "Clear".to_owned();
    }
    parts.join(" · ")
}

/// Parses a `#RRGGBB` color string and `opacity` (`0.1..=1.0`) into `[r, g, b, a]` bytes,
/// falling back safely to opaque/semi-transparent white `[255, 255, 255, a]` if malformed.
#[must_use]
pub fn parse_hex_rgba(hex: &str, opacity: f32) -> [u8; 4] {
    let clamped_op = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let alpha = (clamped_op * 255.0).round().clamp(0.0, 255.0) as u8;

    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return [255, 255, 255, alpha];
    }

    let Ok(r) = u8::from_str_radix(&hex[1..3], 16) else {
        return [255, 255, 255, alpha];
    };
    let Ok(g) = u8::from_str_radix(&hex[3..5], 16) else {
        return [255, 255, 255, alpha];
    };
    let Ok(b) = u8::from_str_radix(&hex[5..7], 16) else {
        return [255, 255, 255, alpha];
    };

    [r, g, b, alpha]
}
