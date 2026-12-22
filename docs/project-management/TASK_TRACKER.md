# Task Tracker — AeroWall

| Task ID | Phase | Title | Target Crate(s) / Area | Status | Branch | Notes |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `TASK-0.1` | Phase 0 | Environment Inspection, Foundation Scaffold, Skills Audit & Governance | Workspace, `docs/`, `.agents/` | `DONE` | `chore/phase-0-foundation` | Merged to `main` (`ad4e7b4`) |
| `TASK-1.1` | Phase 1 | Core Domain Models, SQLite ERD v1.3 WAL Repository, `.awpreset` Codec & Layout Math | `aerowall-core` | `DONE` | `feature/task-1-1-core-data-schema` | Merged to `main` (`ddaa0ad`) |
| `TASK-1.2` | Phase 1 | Shared IPC Protocol Contract & Windows Named Pipe Transport (Current-User DACL) | `aerowall-core`, `aerowall-win32` | `DONE` | `feature/task-1-2-ipc-named-pipe` | Merged to `main` (`601ee4b`) |
| `TASK-1.3` | Phase 1 | Win32 Desktop Shell Strategy (Win10 & Win11 24H2+), Multi-Monitor/DPI & Single-Instance Mutex | `aerowall-win32` | `DONE` | `feature/task-1-3-win32-wallpaper-shell` | Merged to `main` (`73610c5`) |
| `TASK-1.4` | Phase 1 | Phase 1 Milestone PoC: `aerowall-engine` Runtime, `wgpu` Sky Shader, Desktop Attach & IPC Wiring | `aerowall-engine`, `aerowall-win32` | `DONE` | `feature/task-1-4-engine-wgpu-poc` | Merged to `main` (`0f25377`) |
| `TASK-2.1` | Phase 2 | Open-Meteo Weather & Geocoding Client, WMO/Solar Mapping, Offline Cache & Sync Worker | `aerowall-core`, `aerowall-engine` | `DONE` | `feature/task-2-1-open-meteo-weather-pipeline` | Merged to `main` (`8e3e5ff`) |
| `TASK-2.2` | Phase 2 | Phase 2 Milestone: FBM Clouds, `2,400` GPU Particles, Art Styles, Smooth Transitions & `TD-01` Memory | `aerowall-engine`, `aerowall-win32` | `DONE` | `feature/task-2-2-weather-shaders-and-memory` | Merged to `main` (`f39074b`) |
| `TASK-3.1` | Phase 3 | `glyphon` / `cosmic-text` HiDPI Widget Typography Renderer & Live IPC Layout Hot-Reload | `aerowall-engine` | `DONE` | `feature/task-3-1-glyphon-widget-typography` | Merged to `main` (`c4fefb9`) |
| `TASK-3.2` | Phase 3 | Phase 3 Milestone: Auto-Pause Watchdog, Battery `EcoMode`, HKCU Startup & Process 1 System Tray | `aerowall-win32`, `aerowall-engine` | `DONE` | `feature/task-3-2-watchdog-startup-tray` | Merged to `main` (`ada62a4`) |
| `TASK-4.1` | Phase 4 | `aerowall-studio` `egui`/`eframe` Settings Studio, 400ms Geocoding, Live IPC & Preset CRUD | `aerowall-studio` | `DONE` | `feature/task-4-1-studio-egui-settings` | Merged to `main` (`8d6b3c2`) |
| `TASK-4.2` | Phase 4 | Phase 4 Milestone: Transparent Desktop Edit Overlay (Drag, Snap, Guides, Safe-Area & Live IPC) | `aerowall-studio` | `DONE` | `feature/task-4-2-transparent-edit-overlay` | Merged to `main` (`f5371d6`) — Phase 4 COMPLETE |
| `TASK-5.1` | Phase 5 | Multi-Monitor Rendering (`Independent`/`Clone`/`Span`), Hot-Plug, `EC-04` & Monitor-Targeted Overlay | `aerowall-core`, `aerowall-engine`, `aerowall-studio` | `DONE` | `feature/task-5-1-multimonitor-and-timechange` | Merged to `main` (`c59ef45`) |
| `TASK-5.2` | Phase 5 | NFR Profiling, `TD-01` Backend & Memory Tuning, Soak/Leak QA & 100% RTM Audit | `aerowall-win32`, `aerowall-engine`, `docs/` | `DONE` | `feature/task-5-2-qa-profiling-and-td01` | Merged to `main` (`cce06b0`) — `TD-01` Resolved |
| `TASK-5.3` | Phase 5 | Phase 5 Final Milestone: Release `v1.0.0` Packaging, Staging Smoke & Project Closure | Workspace, `packaging/`, `scripts/`, `docs/` | `DONE` | `release/task-5-3-v1-0-0-packaging` | `v1.0.0` release ready — ALL PHASES COMPLETE |
| `TASK-2.1` | Phase 2 | Single-Instance Mutex & Win32 Shell Attachment Strategies | `aerowall-win32` | `TODO` | — | Win10 + Win11 24H2+ (Build 26100+) |
| `TASK-2.2` | Phase 2 | Multi-Monitor, `TaskbarCreated` & Clean Wallpaper Restore | `aerowall-win32` | `TODO` | — | `< 3 s` reattach |
| `TASK-2.3` | Phase 2 | Auto-Pause Watchdog & System Tray Controller | `aerowall-win32`, `aerowall-engine` | `TODO` | — | GAP-01, GAP-05, EC-02 |
| `TASK-3.1` | Phase 3 | `wgpu` + WGSL Sky, Clouds, Particles & Art Styles | `aerowall-engine` | `TODO` | — | `>= 2,000` particles @ 60 FPS |
| `TASK-3.2` | Phase 3 | Open-Meteo Client, Interpolation & Manual Override | `aerowall-core`, `aerowall-engine` | `TODO` | — | GAP-07 (400 ms debounce), `< 100 ms` override |
| `TASK-4.1` | Phase 4 | `glyphon` Widgets & `WM_TIMECHANGE` Handling | `aerowall-engine`, `aerowall-win32` | `TODO` | — | GAP-02, EC-04 |
| `TASK-4.2` | Phase 4 | `aerowall-studio` Settings UI & Transparent Edit Overlay | `aerowall-studio` | `TODO` | — | Exits cleanly on close |
| `TASK-5.1` | Phase 5 | NFR Profiling, Edge Case Sign-Off & Release Packaging | All Crates | `TODO` | — | BO-01..03 final sign-off |
