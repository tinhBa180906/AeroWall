//! Core shared library for `AeroWall`.
//!
//! Phase 0 foundation stub — contains no business logic yet.
//! Future phases will host domain models, IPC contracts (`ipc`),
//! SQLite persistence, Open-Meteo weather client, and preset serialization.

#![forbid(unsafe_code)]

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
