//! GPU rendering subsystem for `aerowall-engine`.

pub mod sky;

pub use sky::{SkyRenderer, SkyUniforms, compute_day_progress};
