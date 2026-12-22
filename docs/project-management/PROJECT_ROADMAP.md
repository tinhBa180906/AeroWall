# Project Roadmap — AeroWall

## Phase Overview

| Phase | Name | Primary Deliverables | Exit Gate | Status |
| :--- | :--- | :--- | :--- | :--- |
| **Phase 0** | Foundation & Governance | Repo hygiene, `.gitignore`, 4-crate Cargo workspace skeleton, SRS v1.1, PM docs, local Agent Skills | Compilable workspace, `fmt`/`clippy`/`test` green, governance baseline committed | **COMPLETE** |
| **Phase 1** | Core Data, Persistence & IPC | `aerowall-core` domain models, SQLite ERD v1.3 migrations (WAL), `.awpreset` codec, `ipc` contract, Named Pipe Current-User DACL, Win32 Shell PoC | Unit & integration tests for DB CRUD, preset validation, Named Pipe round-trip, and live `wgpu` desktop PoC | **COMPLETE** |
| **Phase 2** | Weather Engine & GPU Shaders | Open-Meteo Forecast/Geocoding + offline cache, 4-octave FBM clouds, `2,400` GPU-instanced particles, `PIXEL_ART`, `CUSTOM_BG`, smooth transitions | Deterministic WMO/solar tests + live 2,400-particle storm smoke verification | **COMPLETE** |
| **Phase 3** | Widgets, Auto-Pause & System Tray | `glyphon 0.8` HiDPI Clock/Date/Weather widgets, Auto-Pause Watchdog + Whitelist, Battery `EcoMode`, HKCU Startup, Process 1 System Tray (`GAP-01`) | Live IPC widget hot-reload, isolated HKCU startup test, tray init/cleanup | **COMPLETE** |
| **Phase 4** | Studio UI & Transparent Edit Overlay | `aerowall-studio` 4-tab `eframe`/`egui` Settings Studio + borderless Transparent Desktop Edit Overlay (`--edit-layout`) | Full end-to-end widget editing, live IPC sync, zero Studio RAM after close | **COMPLETE** |
| **Phase 5** | Multi-Monitor, QA Profiling & `v1.0.0` Release | `SharedGpuContext` multi-monitor (`Independent`/`Clone`/`Span`), `EC-04`, `TD-01` `GL` optimization, 50-cycle soak, `v1.0.0` packaging & sign-off | All NFRs & `EC-01..05` signed off (`65/65` tests); `v1.0.0` portable release & installer script staged | **COMPLETE** |
