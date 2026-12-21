# Project Roadmap — AeroWall

## Phase Overview

| Phase | Name | Primary Deliverables | Exit Gate |
| :--- | :--- | :--- | :--- |
| **Phase 0** | Foundation & Governance | Repo hygiene, `.gitignore`, 4-crate Cargo workspace skeleton, SRS v1.1, PM docs, local Agent Skills | Compilable workspace, `fmt`/`clippy`/`test` green, governance baseline committed |
| **Phase 1** | Core Data, Persistence & IPC | `aerowall-core` domain models, SQLite ERD v1.3 migrations (WAL), `.awpreset` codec, `ipc` contract, Named Pipe Current-User DACL | Unit & integration tests for DB CRUD, preset validation, and Named Pipe round-trip |
| **Phase 2** | Win32 Shell & System Resilience | `Progman`/`WorkerW` Win10 & Win11 24H2+ strategies, `TaskbarCreated` reattach, multi-monitor, Single-Instance Mutex, Auto-Pause watchdog, System Tray | Verified shell attach/detach, `explorer.exe` restart `< 3 s`, `Win+D` survival, static wallpaper restore |
| **Phase 3** | GPU Rendering & Weather Engine | `wgpu` + WGSL FBM clouds & instanced particles (`>= 2,000`), `MINIMAL_ATMOSPHERE` & `PIXEL_ART`, `CUSTOM_BG`, Open-Meteo Forecast/Geocoding, 2–3s interpolation | 60 FPS target within `< 40 MB` RAM (1080p) and `< 5%` iGPU; `< 100 ms` override latency |
| **Phase 4** | Widgets, Studio UI & Edit Overlay | `glyphon`/`cosmic-text` Clock/Date/Weather widgets, `aerowall-studio` (`egui`/`eframe`), Transparent Edit Overlay (snap, guides, safe-area clamp) | Full end-to-end widget editing, live IPC sync, zero Studio RAM after close |
| **Phase 5** | Hardening, Profiling & Packaging | Memory/CPU/GPU soak tests (24h), HDR/Night Light & `WM_TIMECHANGE` validation, HKCU startup, Windows installer/release packaging | All NFRs and EC-01..05 signed off; release artifact published |
