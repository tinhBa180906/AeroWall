//! Core shared library for `AeroWall`.
//!
//! Owns validated ERD v1.3 domain models, embedded SQLite WAL persistence,
//! `.awpreset` JSON/TOML/Base64 codec with atomic writes, and shared
//! resolution-independent widget coordinate/DPI math.

#![forbid(unsafe_code)]

pub mod db;
pub mod error;
pub mod ipc;
pub mod layout;
pub mod models;
pub mod multimonitor;
pub mod preset_codec;
pub mod weather;

/// Semantic version of the `aerowall-core` crate.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Returns the current semantic version of `aerowall-core`.
#[must_use]
pub const fn version() -> &'static str {
    CRATE_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_non_empty_and_matches_package() {
        let ver = version();
        assert_ne!(ver, "");
        assert_eq!(ver, env!("CARGO_PKG_VERSION"));
    }
}
