# Task Tracker — AeroWall

| Task ID | Phase | Title | Target Crate(s) / Area | Status | Branch | Notes |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `TASK-0.1` | Phase 0 | Environment Inspection, Foundation Scaffold, Skills Audit & Governance | Workspace, `docs/`, `.agents/` | `IN_PROGRESS` | `chore/phase-0-foundation` | Rust Edition 2024 (`rustc 1.100.1`), 4-crate skeleton |
| `TASK-1.1` | Phase 1 | Core Domain Models & Error Types | `aerowall-core` | `TODO` | — | Depends on `TASK-0.1` |
| `TASK-1.2` | Phase 1 | SQLite ERD v1.3 Schema & WAL Migrations | `aerowall-core` | `TODO` | — | Includes GAP-02..05 columns/tables |
| `TASK-1.3` | Phase 1 | `.awpreset` Serialization & Validation | `aerowall-core` | `TODO` | — | Atomic write + `schema_version` |
| `TASK-1.4` | Phase 1 | Shared IPC Contract & Named Pipe Current-User DACL | `aerowall-core`, `aerowall-win32` | `TODO` | — | GAP-06 (`\\.\pipe\aerowall_ipc_v1`) |
| `TASK-2.1` | Phase 2 | Single-Instance Mutex & Win32 Shell Attachment Strategies | `aerowall-win32` | `TODO` | — | Win10 + Win11 24H2+ (Build 26100+) |
| `TASK-2.2` | Phase 2 | Multi-Monitor, `TaskbarCreated` & Clean Wallpaper Restore | `aerowall-win32` | `TODO` | — | `< 3 s` reattach |
| `TASK-2.3` | Phase 2 | Auto-Pause Watchdog & System Tray Controller | `aerowall-win32`, `aerowall-engine` | `TODO` | — | GAP-01, GAP-05, EC-02 |
| `TASK-3.1` | Phase 3 | `wgpu` + WGSL Sky, Clouds, Particles & Art Styles | `aerowall-engine` | `TODO` | — | `>= 2,000` particles @ 60 FPS |
| `TASK-3.2` | Phase 3 | Open-Meteo Client, Interpolation & Manual Override | `aerowall-core`, `aerowall-engine` | `TODO` | — | GAP-07 (400 ms debounce), `< 100 ms` override |
| `TASK-4.1` | Phase 4 | `glyphon` Widgets & `WM_TIMECHANGE` Handling | `aerowall-engine`, `aerowall-win32` | `TODO` | — | GAP-02, EC-04 |
| `TASK-4.2` | Phase 4 | `aerowall-studio` Settings UI & Transparent Edit Overlay | `aerowall-studio` | `TODO` | — | Exits cleanly on close |
| `TASK-5.1` | Phase 5 | NFR Profiling, Edge Case Sign-Off & Release Packaging | All Crates | `TODO` | — | BO-01..03 final sign-off |
