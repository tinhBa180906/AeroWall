# Project Charter — AeroWall

## 1. Project Identity
- **Project Name:** AeroWall
- **Product Type:** Windows x64 Real-Time Weather & Customizable Desktop Wallpaper Engine
- **Technology Stack:** Pure Rust (Edition 2024), Win32 (`windows-rs`), `wgpu` + WGSL, `glyphon`/`cosmic-text`, `egui`/`eframe`, `tokio`, `reqwest` (`rustls`), SQLite (`rusqlite` bundled).
- **Governance Baseline:** SRS v1.1 (`docs/SRS.md`).

## 2. Business Objectives
1. **BO-01:** Deliver an ultra-lightweight 24/7 wallpaper engine (`< 40 MB` RAM at 1080p, `< 65 MB` at 4K, `< 1.5%` CPU, `< 5%` iGPU active; `0%` GPU / `< 0.1%` CPU when Auto-Paused).
2. **BO-02:** Combine real-time Open-Meteo weather synchronization, sub-100ms manual weather override sliders, and drag-and-drop desktop widgets via a Transparent Edit Overlay.
3. **BO-03:** Achieve enterprise-grade Windows 10/11 24H2+ shell resilience across `explorer.exe` restarts, multi-monitor mixed-DPI layouts, and laptop power states.

## 3. Scope Boundaries
### In Scope
- Dual-process Pure Rust engine (`aerowall-engine.exe`) and on-demand Studio UI (`aerowall-studio.exe`).
- Windows 10 (21H2+) and Windows 11 (22H2–24H2+) x64 support.
- Local-first SQLite persistence, `.awpreset` import/export, Open-Meteo Forecast & Geocoding integration.
- Strict zero-UAC, zero-global-hook security posture.

### Out of Scope
- macOS / Linux desktop wallpaper backends.
- Cloud sync, user accounts, telemetry, or paid weather API key management.
- Video file playback (MP4/WebM) or web-browser (CEF/WebView2) wallpaper rendering.

## 4. Roles & Governance
- **Project Owner:** Approves scope, PR merges, releases, and Git identity verification.
- **Senior AI Project Manager:** Coordinates phases, enforces SRS v1.1 alignment, reviews deliverables.
- **Engineering & DevOps Lead:** Executes phased tasks, maintains workspace quality gates (`fmt`, `clippy`, `test`), and enforces security/safety invariants.

## 5. Quality & Security Non-Negotiables
- `unsafe` code strictly isolated to `crates/aerowall-win32` with mandatory `// SAFETY:` comments.
- Zero `.unwrap()` / `.expect()` in production runtime paths.
- Zero `WH_MOUSE_LL` / `WH_KEYBOARD_LL` hooks; zero UAC prompts.
- All commits use verified personal Git identity and Conventional Commits on feature branches.
