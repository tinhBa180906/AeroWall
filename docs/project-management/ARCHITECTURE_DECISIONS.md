# Architecture Decision Records (ADR) — AeroWall

## ADR-001: Dual-Process Pure Rust Architecture & System Tray Ownership (GAP-01)
- **Status:** Accepted
- **Context:** Keeping a full immediate-mode GUI (`egui`/`eframe`) loaded 24/7 bloats background memory beyond the `< 40 MB` (1080p) RAM budget (BO-01). However, users still require 1-click System Tray controls (Pause/Resume, Switch Preset, Open Studio, Quit) when Studio is closed.
- **Decision:** Split AeroWall into two Pure Rust binaries:
  1. `aerowall-engine.exe` (Process 1): 24/7 daemon hosting Win32 shell attachment, `wgpu` rendering, weather sync, Auto-Pause watchdog, Single-Instance Mutex, and the **System Tray Controller**.
  2. `aerowall-studio.exe` (Process 2): On-demand `egui`/`eframe` Settings Studio & Transparent Edit Overlay spawned by the tray controller and exited completely when closed.
- **Consequences:** Closing Studio frees 100% of Studio UI memory immediately while keeping tray controls responsive. Adds a small IPC surface between Process 1 and Process 2 (addressed in ADR-002).

## ADR-002: Windows Named Pipe IPC with Current-User DACL & Shared Contract (GAP-06)
- **Status:** Accepted
- **Context:** Process 2 (`aerowall-studio`) needs sub-100ms live updates (Manual Override sliders, Edit Overlay drag) to Process 1 (`aerowall-engine`) without opening local TCP ports or requiring administrator privileges.
- **Decision:** Use Windows Named Pipe `\\.\pipe\aerowall_ipc_v1` restricted via a **Current-User Windows DACL** (`SECURITY_DESCRIPTOR`), with a config file watcher fallback. Define all versioned IPC messages in `aerowall-core::ipc`.
- **Consequences:** Zero network port exposure, zero UAC requirement, sub-millisecond local IPC latency, and compile-time protocol parity between Engine and Studio.

## ADR-003: Isolated `unsafe` Win32 Strategy Layer (`aerowall-win32`)
- **Status:** Accepted
- **Context:** Windows 10/11 legacy `Progman`/`WorkerW` and Windows 11 24H2+ (Build 26100+) have differing desktop shell window hierarchies, requiring raw Win32/COM calls. Mixing `unsafe` FFI across business logic increases memory-safety risk.
- **Decision:** Isolate all Win32 FFI and `unsafe` blocks strictly inside `crates/aerowall-win32`, enforce `#![forbid(unsafe_code)]` in `aerowall-core`, `aerowall-engine`, and `aerowall-studio`, and use a Strategy Pattern for shell attachment. Every `unsafe` block must document invariants with a `// SAFETY:` comment. Strictly prohibit `WH_MOUSE_LL` and `WH_KEYBOARD_LL`.
- **Consequences:** Clear audit boundary for safety and security reviews; easy adaptation to future Windows shell updates.

## ADR-004: Embedded SQLite (WAL Mode) & ERD v1.3 Schema (GAP-02..05)
- **Status:** Accepted
- **Context:** AeroWall is 100% local-first and requires concurrent reads/writes between `aerowall-engine` and `aerowall-studio` for presets, widget typography, weather location caches, and Auto-Pause whitelists.
- **Decision:** Use embedded SQLite (`rusqlite` bundled) in WAL mode with `PRAGMA foreign_keys = ON`, `PRAGMA synchronous = NORMAL`, and `PRAGMA busy_timeout = 5000`. Adopt the **7-table ERD v1.3** (`user_settings`, `presets`, `weather_overrides`, `monitor_profiles`, `widget_layouts`, `location_cache`, `autopause_whitelist`) incorporating GAP-02 (widget typography/anchor/units), GAP-03 (`bg_image_path`/`bg_fit_mode`), GAP-04 (`active_location_id`/`weather_sync_interval_min`), and GAP-05 (`autopause_whitelist`, `multi_monitor_mode`, `autopause_mode`). Reconciled in `TASK-1.1` (Option A) to eliminate schema drift with `docs/SRS.md`. Use atomic temp-file-and-rename writes (`sync_all` + rename) for `.awpreset` export.
- **Consequences:** Crash-safe local persistence with zero external database dependencies and clean concurrent reader/writer semantics.

## ADR-005: Pure Rust `wgpu` + WGSL Rendering & Rust Edition 2024 (GAP-07)
- **Status:** Accepted
- **Context:** Achieving 60 FPS with `>= 2,000` particles under `< 5%` iGPU and `< 40 MB` RAM requires modern GPU instancing without heavy browser runtimes (CEF/WebView2) or garbage-collected runtimes.
- **Decision:** Render natively with `wgpu` + WGSL shaders and `glyphon`/`cosmic-text` text rendering, configured with sRGB-compatible swapchains for HDR/Night Light resilience (EC-03). Use Rust Edition `2024` (verified `rustc 1.100.1 >= 1.85.0`) and enforce 400 ms debounce + min 2 chars on Open-Meteo Geocoding queries.
- **Consequences:** Minimal binary footprint, predictable frame pacing, zero GC pauses, and modern Rust 2024 language ergonomics.
