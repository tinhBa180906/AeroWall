//! `AeroWall` Engine (`aerowall-engine.exe`) — Process 1 background daemon.
//!
//! Phase 0 foundation stub — verifies workspace linkage to `aerowall-core`
//! and `aerowall-win32` without starting any runtime loops or Win32 hooks.

#![forbid(unsafe_code)]

fn main() {
    println!(
        "aerowall-engine v{} (platform: {}, windows_target: {}) — Phase 0 stub",
        aerowall_core::version(),
        aerowall_win32::platform_label(),
        aerowall_win32::is_windows_target(),
    );
}
