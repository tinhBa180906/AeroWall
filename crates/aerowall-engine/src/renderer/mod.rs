//! GPU rendering subsystem for `aerowall-engine`.

pub mod background;
pub mod sky;
pub mod transition;

pub use sky::{
    ATMOSPHERE_WGSL_SOURCE, PARTICLE_COUNT, PARTICLES_WGSL_SOURCE, ParticleSeed, SkyRenderer,
    WeatherUniforms, active_particle_instance_count, compute_day_progress, generate_particle_seeds,
};
pub use transition::{
    InterpolatedWeather, SLIDER_TRANSITION_DURATION_SECS, WEATHER_TRANSITION_DURATION_SECS,
    WeatherTransition,
};
