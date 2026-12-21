//! `AeroWall` Studio (`aerowall-studio.exe`) — Process 2 on-demand UI.
//!
//! Phase 0 foundation stub — verifies workspace linkage to `aerowall-core`
//! without launching any `egui`/`eframe` windows.

#![forbid(unsafe_code)]

fn main() {
    println!(
        "aerowall-studio v{} — Phase 0 stub",
        aerowall_core::version(),
    );
}
