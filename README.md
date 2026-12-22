# AeroWall

**AeroWall** is an ultra-lightweight, 100% local-first **Pure Rust** real-time weather and customizable desktop wallpaper engine for **Windows 10 (21H2+)** and **Windows 11 (22H2, 23H2, 24H2+)** x64.

---

## Key Features

- **Dual-Process Pure Rust Architecture (`GAP-01`):**
  - **`aerowall-engine.exe` (Process 1):** 24/7 background wallpaper daemon hosting Win32 desktop shell attachment, shared `wgpu` rendering, Open-Meteo sync worker, Auto-Pause watchdog, and the Windows System Tray controller.
  - **`aerowall-studio.exe` (Process 2):** On-demand `egui`/`eframe` Settings Studio and borderless **Transparent Desktop Edit Overlay** (`--edit-layout`) — exits completely when closed, releasing 100% of UI RAM.
- **Live Atmospheric Weather & Custom Styles:**
  - Real-time **Open-Meteo** Forecast & Geocoding (`rustls` TLS 1.2+, no API key required, `400 ms` search debounce, 6-hour SQLite offline cache + exponential backoff).
  - 4-phase sunrise/sunset sky cycle, animated 4-octave FBM procedural clouds, **`2,400` stateless GPU-instanced rain & snow particles**, **Minimal Atmosphere**, **Pixel Art**, and **Custom Static Background** (`FILL`/`FIT`/`CENTER`) modes.
  - Manual Weather Override sliders with `< 50 ms` coalesced Named Pipe IPC updates and smooth `2.5 s` state transitions.
- **HiDPI Desktop Widgets & Transparent Edit Overlay:**
  - Native `glyphon` / `cosmic-text` Clock (`12H`/`24H`, optional seconds), Date, and Weather Badge (`°C`/`°F`) with full Windows system font & Vietnamese Unicode support, Drop Shadows, and WCAG low-contrast warnings.
  - Direct drag-and-drop **Transparent Edit Overlay** with Snap-to-Grid, Center Alignment Guides, Safe-Area taskbar clamping, arrow-key nudging, `Enter` Save, and `Esc` Cancel.
- **Windows 11 24H2+ & Multi-Monitor Resilience:**
  - Unshimmed `RtlGetVersion` + live `Progman`/`WorkerW` Strategy Pattern (`Win11_24H2RaisedDesktop` + `LegacyWorkerW`), `TaskbarCreated` auto-reattach, clean wallpaper restore on exit, and `Independent` / `Clone` / `Span` multi-monitor rendering sharing a single `wgpu::Device`.
  - **Auto-Pause Watchdog** (`Fullscreen`/Borderless `>= 95%`, `Maximized`, `PerMonitor`) with process Whitelist (`Exact`/`Prefix`/`Contains`), **Battery Eco Mode** (`<= 30 FPS` + 40% particle reduction), `EC-04` timezone/clock-jump recovery, and UAC-free `HKCU` Launch at Startup.
- **Security & Privacy First (`NFR-SEC-01`):** Zero Administrator/UAC elevation, zero global mouse/keyboard hooks (`WH_MOUSE_LL`/`WH_KEYBOARD_LL`), Current-User SDDL DACL Named Pipe (`D:P(A;;GA;;;<USER_SID>)`), and `#![forbid(unsafe_code)]` across `core`, `engine`, and `studio`.

---

## Verified v1.0.0 Benchmarks (`--release`)

Measured on Windows Build `26100.10248` (`24H2`), `Intel(R) UHD Graphics`, `1920x1200 @ 1.50x` Per-Monitor V2 DPI, `2,400` storm particles + 4-octave FBM clouds + 3 `glyphon` widgets:

| Metric | Measured v1.0.0 (`--release`) | Target |
| :--- | :--- | :--- |
| **Cold Start to IPC Ready** | **`274.02 ms`** | `< 1,500 ms` |
| **50-Cycle Live IPC Latency** | **`0.15 ms` avg / `0.32 ms` p95** | `< 50 ms` |
| **Engine Resident Working Set (Trimmed)** | **`8.28 – 11.43 MB`** | `< 40 MB` |
| **Engine Private Commit (`GL` default)** | **`57.11 MB`** (`-57.2%` vs DX12 `133.30 MB`) | Optimized (`ADR-016`) |
| **Studio UI RAM After Close** | **`0 MB`** (`52.18 MB` while open) | `0 MB` (`GAP-01`) |
| **`EC-05` Dual-Launch Secondary Exit** | **`75.14 ms`** (exit `0`) | `< 2,000 ms` |
| **Workspace Automated Test Suite** | **65 / 65 passing** (`0` Clippy warnings) | 100% green |

---

## Quick Start

### Portable Release
1. Extract `AeroWall-v1.0.0-win64-portable.zip` to any user folder (e.g. `%LOCALAPPDATA%\Programs\AeroWall`).
2. Run `aerowall-engine.exe`.
3. Right-click the **AeroWall** icon in the Windows System Tray to open **AeroWall Settings Studio**, launch **Edit Layout (Overlay)**, switch presets, pause/resume, or enable **Launch at Windows Startup**.

### Useful CLI Flags
- `aerowall-engine.exe`:
  - `--graphics-backend <auto|gl|vulkan|dx12>` (default `auto`: `GL → Vulkan → DX12`)
  - `--weather-preview <clear|cloudy|rain|snow|storm>` / `--art-style-preview <minimal|pixel>`
  - `--time-override-hours <0.0..24.0>` / `--no-tray`
- `aerowall-studio.exe`:
  - `--edit-layout` (launch Transparent Desktop Edit Overlay directly)
  - `--monitor-id <\\.\DISPLAY1>` (target a specific monitor in multi-monitor setups)

---

## Build from Source

Prerequisites: Rust `1.85+` (Edition `2024`) and Visual Studio 2022 Build Tools (`x64` MSVC).

```powershell
# Run full quality gates
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build reproducible v1.0.0 portable release bundle (+ SHA256SUMS.txt)
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

---

## Documentation

- [User Guide](docs/USER_GUIDE.md)
- [Release Notes (v1.0.0)](docs/RELEASE_NOTES_v1.0.0.md)
- [Software Requirements Specification (SRS v1.1)](docs/SRS.md)
- [QA Verification Report](docs/project-management/QA_VERIFICATION_REPORT.md)
- [Deployment Plan](docs/project-management/DEPLOYMENT_PLAN.md)
- [Project Completion Report](docs/project-management/PROJECT_COMPLETION_REPORT.md)
- [Architecture Decision Records (ADR-001..016)](docs/project-management/ARCHITECTURE_DECISIONS.md)
