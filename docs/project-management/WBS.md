# Work Breakdown Structure (WBS) — AeroWall

## 0. Phase 0 — Foundation & Governance
- **0.1** Environment, Toolchain, Git & Skills Audit (`TASK-0.1`)
- **0.2** Repository Hygiene (`.gitignore`, `rustfmt.toml`) (`TASK-0.1`)
- **0.3** 4-Crate Cargo Workspace Skeleton (`TASK-0.1`)
- **0.4** SRS v1.1 & Project Management Governance Suite (`TASK-0.1`)
- **0.5** Local Workspace Agent Skills & `SKILLS_REGISTRY.md` (`TASK-0.1`)

## 1. Phase 1 — Core Domain, SQLite & IPC
- **1.1** Shared Domain Models & Validation Rules (`aerowall-core`)
- **1.2** SQLite ERD v1.3 Schema & WAL Migrations (`rusqlite`)
- **1.3** `.awpreset` JSON/TOML & Base64 Codec with `schema_version` Validation
- **1.4** `aerowall-core::ipc` Protocol Contract & Versioning
- **1.5** Windows Named Pipe (`\\.\pipe\aerowall_ipc_v1`) + Current-User DACL + Watcher Fallback (`aerowall-win32`)

## 2. Phase 2 — Win32 Desktop Shell & Watchdog
- **2.1** Single-Instance Named Mutex (`Global\AeroWall_SingleInstance_Mutex`)
- **2.2** `Progman`/`WorkerW` Strategy Pattern (Win10/11 Legacy + Win11 24H2+)
- **2.3** `TaskbarCreated` Auto-Reattach (`< 3 s`) & Clean Wallpaper Restore
- **2.4** Multi-Monitor Enumeration (`INDEPENDENT`, `CLONE`, `SPAN`) & Mixed-DPI Handling
- **2.5** Auto-Pause Watchdog (Borderless Fullscreen, Maximized, Per-Monitor, Battery, Whitelist)
- **2.6** System Tray Controller in `aerowall-engine` + HKCU Startup Toggle

## 3. Phase 3 — GPU Renderer & Weather Sync
- **3.1** `wgpu` Device/Surface Setup (sRGB / HDR / Night Light resilience)
- **3.2** WGSL Sky Cycle (Sunrise/Sunset) & Procedural FBM Clouds
- **3.3** Instanced Particle System (`>= 2,000` rain/snow particles at 60 FPS)
- **3.4** Art Styles (`MINIMAL_ATMOSPHERE`, `PIXEL_ART`) & `CUSTOM_BG` (`FILL`/`FIT`/`CENTER`)
- **3.5** Open-Meteo Forecast & Geocoding Client (400 ms debounce, min 2 chars, `rustls`)
- **3.6** Weather State Interpolator (2–3s smooth transitions) & Manual Override (`< 100 ms`)

## 4. Phase 4 — Widgets & AeroWall Studio UI
- **4.1** `glyphon`/`cosmic-text` Widget Renderer (Clock, Date, Weather, Typography, Drop Shadow)
- **4.2** `WM_TIMECHANGE` Timezone Refresh Handler
- **4.3** `aerowall-studio` Settings UI (`egui`/`eframe`): Weather, Presets, Monitors, Auto-Pause, Whitelist
- **4.4** Transparent Edit Overlay: Drag-and-Drop, Snap-to-Grid, Alignment Guides, Safe-Area Clamping

## 5. Phase 5 — Verification, Profiling & Release
- **5.1** NFR Performance Profiling (RAM `< 40 MB` 1080p / `< 65 MB` 4K, CPU, GPU, Auto-Pause 0% GPU)
- **5.2** Edge Case Verification Suite (`EC-01` .. `EC-05`)
- **5.3** Packaging, Release Signing Checklist & Documentation Finalization
