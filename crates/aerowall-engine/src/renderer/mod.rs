//! GPU rendering subsystem for `aerowall-engine`.

pub mod background;
pub mod sky;
pub mod transition;
pub mod widget_format;
pub mod widgets;

pub use sky::{
    ATMOSPHERE_WGSL_SOURCE, PARTICLE_COUNT, PARTICLES_WGSL_SOURCE, ParticleSeed, SharedGpuContext,
    WallpaperSurfaceRenderer, WeatherUniforms, active_particle_instance_count,
    active_particle_instance_count_scaled, compute_day_progress, generate_particle_seeds,
};
pub use transition::{
    InterpolatedWeather, SLIDER_TRANSITION_DURATION_SECS, WEATHER_TRANSITION_DURATION_SECS,
    WeatherTransition,
};
pub use widget_format::{WidgetDataContext, format_widget_text, parse_hex_rgba};
pub use widgets::WidgetRenderer;
