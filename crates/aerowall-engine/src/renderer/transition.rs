//! Smooth weather state cross-fade interpolator (`FR-WEATHER-03`, `FR-WEATHER-04`).
//!
//! Uses cubic smoothstep over `2.5s` for automatic real-time sync / preset switches
//! and `0.08s` (`80 ms`) for live `ApplyLiveWeatherOverride` slider drags.

use aerowall_core::weather::ResolvedWeatherParams;

use crate::renderer::sky::parse_hex_rgb_linear;

/// Smooth cross-fade duration (seconds) for weather updates and preset switches (`FR-WEATHER-04`).
pub const WEATHER_TRANSITION_DURATION_SECS: f32 = 2.5;

/// Fast responsive transition duration (seconds) for live manual sliders (`FR-WEATHER-03`, `< 100 ms`).
pub const SLIDER_TRANSITION_DURATION_SECS: f32 = 0.08;

/// Maximum per-frame delta-time step (`250 ms`) to prevent visual jumps after resume from sleep/pause.
const MAX_DT_SECS: f32 = 0.25;

/// Continuous numeric weather state fed directly into GPU uniforms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InterpolatedWeather {
    /// Cloud coverage density (`0.0..=1.0`).
    pub cloud_density: f32,
    /// Rain particle intensity (`0.0..=1.0`).
    pub rain_intensity: f32,
    /// Snow particle intensity (`0.0..=1.0`).
    pub snow_intensity: f32,
    /// Normalized wind speed (`0.0..=1.0`).
    pub wind_speed: f32,
    /// Wind slant angle in degrees (`-45.0..=45.0`).
    pub wind_angle_deg: f32,
    /// Atmospheric fog haze (`0.0..=1.0`).
    pub fog_level: f32,
    /// Linearized sky tint RGB (`0.0..=1.0`).
    pub sky_tint_rgb: [f32; 3],
    /// Thunderstorm flash intensity (`0.0..=1.0`).
    pub thunder_strength: f32,
}

impl InterpolatedWeather {
    /// Converts [`ResolvedWeatherParams`] into continuous GPU-ready values.
    #[must_use]
    pub fn from_resolved(params: &ResolvedWeatherParams) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let wind_angle_deg = params.wind_angle.clamp(-45, 45) as f32;
        Self {
            cloud_density: params.cloud_density.clamp(0.0, 1.0),
            rain_intensity: params.rain_intensity.clamp(0.0, 1.0),
            snow_intensity: params.snow_intensity.clamp(0.0, 1.0),
            wind_speed: params.wind_speed.clamp(0.0, 1.0),
            wind_angle_deg,
            fog_level: params.fog_level.clamp(0.0, 1.0),
            sky_tint_rgb: parse_hex_rgb_linear(&params.sky_tint),
            thunder_strength: if params.is_thunderstorm { 1.0 } else { 0.0 },
        }
    }

    fn lerp(a: Self, b: Self, t: f32) -> Self {
        let mix = |x: f32, y: f32| x + (y - x) * t;
        Self {
            cloud_density: mix(a.cloud_density, b.cloud_density),
            rain_intensity: mix(a.rain_intensity, b.rain_intensity),
            snow_intensity: mix(a.snow_intensity, b.snow_intensity),
            wind_speed: mix(a.wind_speed, b.wind_speed),
            wind_angle_deg: mix(a.wind_angle_deg, b.wind_angle_deg),
            fog_level: mix(a.fog_level, b.fog_level),
            sky_tint_rgb: [
                mix(a.sky_tint_rgb[0], b.sky_tint_rgb[0]),
                mix(a.sky_tint_rgb[1], b.sky_tint_rgb[1]),
                mix(a.sky_tint_rgb[2], b.sky_tint_rgb[2]),
            ],
            thunder_strength: mix(a.thunder_strength, b.thunder_strength),
        }
    }
}

/// Manages smooth cubic-smoothstep interpolation between weather states.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherTransition {
    start: InterpolatedWeather,
    current: InterpolatedWeather,
    target: InterpolatedWeather,
    elapsed_secs: f32,
    duration_secs: f32,
}

impl WeatherTransition {
    /// Initializes a settled transition at `initial`.
    #[must_use]
    pub fn new(initial: &ResolvedWeatherParams) -> Self {
        let snap = InterpolatedWeather::from_resolved(initial);
        Self {
            start: snap,
            current: snap,
            target: snap,
            elapsed_secs: 0.0,
            duration_secs: 0.0,
        }
    }

    /// Sets a new weather target to cross-fade toward over `duration_secs`.
    ///
    /// If `target` is already equal to the new values, leaves any ongoing state untouched.
    pub fn set_target(&mut self, params: &ResolvedWeatherParams, duration_secs: f32) {
        let next = InterpolatedWeather::from_resolved(params);
        if next == self.target {
            return;
        }
        if duration_secs <= f32::EPSILON {
            self.start = next;
            self.current = next;
            self.target = next;
            self.elapsed_secs = 0.0;
            self.duration_secs = 0.0;
            return;
        }
        self.start = self.current;
        self.target = next;
        self.elapsed_secs = 0.0;
        self.duration_secs = duration_secs;
    }

    /// Advances interpolation by `dt_secs` (clamped to `0.0..=0.25`).
    ///
    /// Returns `true` if the transition is still actively changing.
    pub fn advance(&mut self, dt_secs: f32) -> bool {
        if self.duration_secs <= f32::EPSILON {
            self.current = self.target;
            return false;
        }

        let dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, MAX_DT_SECS)
        } else {
            0.0
        };

        self.elapsed_secs += dt;
        if self.elapsed_secs >= self.duration_secs {
            self.current = self.target;
            self.start = self.target;
            self.elapsed_secs = self.duration_secs;
            self.duration_secs = 0.0;
            return false;
        }

        let linear_t = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        // Cubic smoothstep: 3t^2 - 2t^3
        let smooth_t = linear_t * linear_t * (3.0 - 2.0 * linear_t);
        self.current = InterpolatedWeather::lerp(self.start, self.target, smooth_t);
        true
    }

    /// Returns the current interpolated weather state.
    #[must_use]
    pub const fn current(&self) -> &InterpolatedWeather {
        &self.current
    }

    /// Returns `true` while actively transitioning toward `target`.
    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        self.duration_secs > f32::EPSILON
    }
}
