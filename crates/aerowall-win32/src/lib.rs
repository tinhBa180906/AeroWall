//! Isolated Windows platform integration crate for `AeroWall`.
//!
//! All `unsafe` Win32/COM/FFI operations are strictly encapsulated inside this
//! crate with explicit `// SAFETY:` invariant comments and RAII wrappers.

pub mod display;
pub mod error;
pub mod handle;
pub mod ipc;
pub mod memory;
pub mod os_version;
pub mod shell;
pub mod single_instance;
pub mod startup;
pub mod watchdog;

/// Returns `true` when compiled for a Windows target.
#[must_use]
pub const fn is_windows_target() -> bool {
    cfg!(target_os = "windows")
}

/// Returns a static platform identifier string for diagnostics.
#[must_use]
pub const fn platform_label() -> &'static str {
    if is_windows_target() {
        "windows-x64"
    } else {
        "unsupported-platform"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_guard_matches_compile_target() {
        assert_eq!(is_windows_target(), cfg!(target_os = "windows"));
        if cfg!(target_os = "windows") {
            assert_eq!(platform_label(), "windows-x64");
        } else {
            assert_eq!(platform_label(), "unsupported-platform");
        }
    }
}
