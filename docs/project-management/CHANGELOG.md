# Changelog — AeroWall

All notable changes to this project will be documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Conventional Commits.

## [1.2.0] - 2026-12-23

### Organic Cloud Motion, Apple Atmospheric Effects & 1-Click Clock Controls (`FEAT-1.2.0`, `ADR-019`)
- **2-Layer Parallax Clouds & Apple Weather Effects (`atmosphere.wgsl`, `particles.wgsl`):**
  - Added continuous gentle ambient baseline drift (`effective_wind = max(wind_speed, 0.14)`), `0.45x` high wispy parallax layer + `1.0x` time-evolving domain-warped billowing cloud canopy with sharper photographic ridge sculpting.
  - Added weather-specific Apple atmospheric effects inside the `0.5x` pass: Clear-Day breathing sunbeams (god rays), Storm localized double-pulse in-cloud sheet lightning, Snow drifting winter mist veils + mid-layer snowflake crystalline glints, and Night twinkling stars + cool moonlight cloud rims + occasional delicate shooting star (`~22 s` cycle on clear nights).
  - Verified live `T=0s vs T=2.5s` Overcast cloud motion (`mean_L1_delta = 0.85`) while keeping all 4 scenes locked at **`59.97–60.37 FPS`** (`p95 = 18.37–19.25 ms`, `WorkingSet = 9.37–18.79 MB`).
- **Translucent Liquid Glass Clock & Guaranteed Empty-State Clear (`widgets.rs`):**
  - Short-circuited all-disabled widget frames to clear `cache` and set `has_prepared_areas = false` immediately (zero stale glyph buffers when hiding widgets).
  - Refined `WidgetType::Clock` into a 4-layer translucent Liquid Glass pass (`ambient shadow` + `top-left #FFFFFF rim` + `lower-right #C8DCF0 rim` + `0.62x frosted core`) so moving clouds subtly bleed through the digits.
- **1-Click Clock Toggle & Repositioning UX (`aerowall-engine` + `aerowall-studio`):**
  - Added `"Show Clock & Widgets"` `CheckMenuItem` (persisted immediately to SQLite and synced on IPC updates) and renamed `"Move Clock / Edit Layout"` in Process 1 System Tray.
  - Added prominent **"Desktop Clock & Widgets"** quick-action strip at the top of Studio's `Weather & Scene` tab (individual Clock/Date/Weather toggles, `Hide All` / `Show All`, `✥ Move Clock on Desktop`) and 6 validated **Quick Position Presets** (`Top Left`, `Top Center`, `Top Right`, `Center`, `Bottom Left`, `Bottom Right`) in the `Widgets` tab.
- **Release & Testing:** Bumped workspace & packaging to `1.2.0`, added widget toggle persistence, 6-preset coordinate validation, Tray menu parsing, and v1.2 shader feature tests (`71/71` workspace tests passing).

## [1.1.0] - 2026-12-23

### Performance Overhaul & Apple-Weather Visual Polish (`FEAT-1.1.0`, `ADR-018`)
- **Silky 60 FPS Performance (`aerowall-engine`):**
  - Added a **Half-Resolution (`0.5x`) Atmospheric Render Target** (`atmosphere.wgsl` at 75% less iGPU fragment load) composited at native resolution via `composite.wgsl` (1-fetch hardware bilinear upscale + triangular-PDF 8-bit dithering + razor-sharp native `CUSTOM_BG`).
  - Upgraded swapchain `desired_maximum_frame_latency` from `1` to **`2`** and switched `target_fps >= 60` pacing to pure `PresentMode::Fifo` VSync (`request_redraw()` + `ControlFlow::Wait`), eliminating Windows' `15.625 ms` `WaitUntil` timer jitter.
  - Added zero-allocation `FrameTimeTracker` (smoothed/clamped `dt`, rolling `delivered_fps`/`frame_ms_avg`/`p95`/`p99` telemetry) and `FramePrepareFingerprint` zero-waste `glyphon` caching (skips `text_renderer.prepare()` completely on unchanged frames).
  - Live `1920x1200 @ 1.50x` Intel UHD benchmark improved from **`45.66 FPS` (`p95 = 34.22 ms`)** to locked **`60.00–60.10 FPS` (`frame_ms_avg = 16.64–16.67 ms`, `p95 = 18.07–18.82 ms`)**.
- **Apple Weather Atmospheric Shaders (`atmosphere.wgsl` & `particles.wgsl`):**
  - Redesigned `atmosphere.wgsl` with domain-warped upper-canopy volumetric clouds, directional self-shadowing, tranquil lower-half haze for icon legibility, and restrained weather-aware cinematic palettes (Clear, Overcast Slate, Winter Snow Mist, Storm Indigo, Dawn/Dusk, Starry Night).
  - Redesigned `particles.wgsl` with 3-layer Depth-of-Field stratification (`~60%` far, `~33%` mid with dual-frequency sway, `~7%` sparse defocused foreground bokeh), perceptual `cinematic_particle_instance_count` scaling (eliminating polka-dot clutter while retaining `2,400` GPU buffer capacity), and slender velocity-aligned rain streaks.
- **Liquid Glass Clock, Clean Weather Badge & Migration v2 (`widgets.rs`, `widget_format.rs`, `migrations.rs`, `widgets_tab.rs`):**
  - Added 3-layer Apple Liquid Glass optical clock styling (ambient diffusion halo + top-left specular rim + frosted translucent core) with `"Segoe UI Variable Display"` fallback.
  - Removed ugly `"--°C"` placeholder when `temp_c` is `None` (Manual Override mode displays crisp condition label).
  - Added idempotent SQLite **Migration v2** upgrading untouched v1 default widgets to the centered Lock-Screen cluster (Date above bold Clock + Weather Badge below) and added **"↺ Reset Lock-Screen Layout"** in AeroWall Studio's Widgets tab.
- **Release & Testing:** Bumped workspace & packaging to `1.1.0`, added `FrameTimeTracker`, `cinematic_particle_instance_count`, `COMPOSITE_WGSL_SOURCE`, and Migration v2 regression tests (`68/68` workspace tests passing).

## [1.0.1] - 2026-12-23

### Fixed — Production Hotfix (`HOTFIX-1.0.1`, `ADR-017`)
- **BUG-01 (Windows 11 24H2 Invisible Wallpaper):**
  - Restored `aerowall-engine` `Auto` GPU backend priority to **`DX12 → Vulkan → GL`** because `DX12` (`DXGI` flip-model) is required to composite live wallpaper frames inside Windows 11 24H2 `Progman` (`WS_EX_NOREDIRECTIONBITMAP`), whereas `WGL`/`Vulkan` returned `Ok` without compositing (`L1_DELTA = 0.0` vs `DX12` `L1_DELTA = 308.2`).
  - Added pure `aerowall_win32::shell::compute_wallpaper_styles` enforcing `WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN`, `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, and `WS_EX_LAYERED` (`SetLayeredWindowAttributes` alpha `255`) on 24H2 raised desktops while stripping `WS_POPUP`/`WS_CAPTION`/`WS_EX_APPWINDOW`.
  - Removed post-attach `window.set_visible(true)` in `aerowall-engine::app` so `winit` no longer clobbers Win32 child/toolwindow styles after `SetParent`.
- **BUG-02 (`AeroWall Studio` Broken Light/White Theme & Narrow Cards):**
  - Locked `egui 0.31` to `ThemePreference::Dark` + `set_theme(Dark)` and installed `build_dark_visuals()` into both `Theme::Dark` and `Theme::Light` slots so Windows OS Light Mode can no longer reset `CentralPanel` to `#F9F9F9` or labels to black.
  - Applied explicit `PANEL_BG` (`rgb(15, 21, 34)`) frame fill to `CentralPanel` and migrated all 4 Studio tabs to `full_width_card`.
- **Release Packaging:** Bumped workspace & packaging metadata to `1.0.1`, added `$ProgressPreference = 'SilentlyContinue'` to `scripts/build-release.ps1` for headless packaging, and verified live pixel rendering for both `aerowall-engine.exe` and `aerowall-studio.exe` (`66/66` workspace tests passing).

## [1.0.0] - 2026-12-22

### Release Packaging & Project Closure (`TASK-5.3`)
- Bumped workspace version cleanly to `1.0.0` across all 4 crates and excluded `dist/` & `.zip` artifacts in `.gitignore`.
- Added UAC-free Per-User Inno Setup 6 installer script (`packaging/aerowall.iss`) and reproducible Windows release builder (`scripts/build-release.ps1` generating `AeroWall-v1.0.0-win64-portable.zip` + `SHA256SUMS.txt`).
- Authored production release & closure docs: `README.md`, `docs/USER_GUIDE.md`, `docs/RELEASE_NOTES_v1.0.0.md`, `docs/project-management/DEPLOYMENT_PLAN.md`, and `docs/project-management/PROJECT_COMPLETION_REPORT.md`.

### Added & Optimized — Phase 5 QA & `TD-01` Resolution (`TASK-5.2`)
- Added `aerowall-win32::memory::{query_current_process_handle_count, trim_current_process_working_set}` (`GetProcessHandleCount` + `K32EmptyWorkingSet`).
- Added `--graphics-backend <auto|dx12|vulkan|gl>` to `aerowall-engine`, benchmarked `DX12` vs `Vulkan` vs `GL` in `--release`, adopted `GL → Vulkan → DX12` `Auto` priority (`-57.2%` Private RAM: `133.30 MB → 57.11 MB` with `Rgba8UnormSrgb` intact), and wired startup + pause working-set trimming (`8.28–11.43 MB` resident Working Set).
- Hardened `spawn_studio_app` with `Stdio::null()` and headless `--no-tray` spawn guard.
- Added `qa_nfr_and_edge_cases` (`EC-05` dual-launch `75.14 ms` exit + 50-cycle live IPC soak `0.15 ms` avg / `0.32 ms` p95 / `274.02 ms` cold start, 65/65 workspace tests passing).
- Authored `docs/project-management/QA_VERIFICATION_REPORT.md`, added `ADR-016`, resolved `TD-01` in `RISK_REGISTER.md`, and completed 100% RTM audit.

### Added — Phase 5 (`TASK-5.1`)
- Implemented `aerowall-core::multimonitor` (`plan_surfaces` for `Independent`/`Clone`/`Span` including negative monitor origins, order-independent `topology_fingerprint`, and `select_widgets_for_monitor`).
- Refactored `aerowall-engine` to a single `SharedGpuContext` (`wgpu::Device`/`Queue` + shared `SharedTextResources` `glyphon::FontSystem`) driving `Vec<MonitorSurface>` with strict `Surface`-before-`Window` drop order, automatic `monitor_profiles` SQLite sync, `2 s` hot-plug/DPI topology rebuild, true `AutoPauseMode::PerMonitor` isolation, and `ClockShiftDetector` (`EC-04`).
- Added per-monitor preset targeting (`SetActivePreset { preset_id, monitor_id }`) and `--monitor-id` Edit Overlay positioning (supporting negative-origin displays) in `aerowall-studio`.
- Added `ADR-015`, synthetic mixed-DPI / `Span` / `PerMonitor` / `EC-04` test suites (63/63 workspace tests passing), and live `--release` regression verification (`STRAY_PROCESSES=0`).

### Added — Phase 4 Milestone (`TASK-4.2`)
- Implemented `aerowall-studio::overlay_state` (`OverlayState`): headless-testable HiDPI drag math reusing `aerowall_core::layout` (`normalized_to_physical`, `physical_to_normalized`, `clamp_to_safe_area`, `snap_to_grid`, `detect_center_guides`) with Safe-Area taskbar clamping (`UC-03 A2`) and Save/Cancel SQLite fidelity (`UC-03 A1`).
- Implemented `aerowall-studio::overlay_app` (`OverlayApp`): borderless, transparent, always-on-top `--edit-layout` overlay with subtle grid lines, Safe-Area boundary frame, Center Alignment Guides (`X=0.5`, `Y=0.5`), interactive drag bounding boxes, movable floating typography inspector with WCAG contrast warning, `Enter`/`Esc`/arrow shortcuts, and guaranteed `on_exit` `ExitEditMode { commit_reload: true }` cleanup.
- Wired separate overlay mutex (`Local\AeroWall_Overlay_SingleInstance_Mutex`), `"Launch Desktop Edit Overlay"` process spawner in `ui/widgets_tab.rs`, and focus-regain SQLite refresh in `app.rs`.
- Added `ADR-014`, `edit_overlay` integration tests (57/57 workspace tests passing), and live `--release` Engine ↔ Transparent Overlay smoke verification (`1280x800` logical on `1920x1200 @ 1.50x`, `0` stray processes).

### Added — Phase 4 (`TASK-4.1`)
- Implemented `aerowall-studio` (`#![forbid(unsafe_code)]`, `eframe 0.31` / `egui 0.31` `glow` + native Win32 `rfd 0.15`):
  - `config.rs`: CLI parser (`--db-path`, `--pipe-name`, `--mutex-name`, `--edit-layout`, `--smoke-exit-after-ms`) and Studio Single-Instance Mutex.
  - `ipc_client.rs`: Non-blocking Condvar Named Pipe IPC client with latest-value slider coalescing (`2.55 ms` for 20-drag burst) and `2 s` engine status polling.
  - `geocoding.rs`: `400 ms` `GeocodingDebouncer` (`>= 2` chars, `GAP-07`) and background `reqwest::blocking` + `rustls` TLS 1.2+ Open-Meteo Geocoding worker.
  - `controller.rs`: Headless-testable `StudioController` with `300 ms` debounced SQLite WAL persistence, full Preset CRUD + last-preset guard, `.awpreset`/TOML/Base64 (`AWP1:`) import/export, Whitelist CRUD, HKCU startup sync, and WCAG 2.1 contrast ratio checker (`NFR-USE-01`).
  - `ui/` & `app.rs`: Dark-glass 4-tab Studio UI (**Weather & Scene** with Basic/Advanced layering, **Widgets**, **Presets**, **System & Power**) with Windows `segoeui.ttf` Vietnamese Unicode font support and complete RAM release on close (`GAP-01`).
- Added `ADR-013`, `studio_controller` integration tests (52/52 workspace tests passing), and `--release` live Studio window smoke verification (`11.17 MB` binary, `EXIT_CODE=0`).

### Added — Phase 3 Milestone (`TASK-3.2`)
- Implemented `aerowall-win32::watchdog` (`ForegroundWindowSample`, `PowerStatus`, `is_ignored_system_window`, `matches_whitelist` for `Exact`/`Prefix`/`Contains`, `rect_coverage_ratio`, `should_autopause` for `Fullscreen`/`Maximized`/`PerMonitor` + `>= 95%` Borderless Fullscreen, and live `query_foreground_window` / `query_power_status` probes).
- Implemented `aerowall-win32::startup` (`OwnedRegKey` RAII, UAC-free `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` management via `is_startup_enabled`/`set_startup_enabled`, plus isolated subkey test helpers).
- Implemented `aerowall-engine::watchdog_worker` (Condvar-driven `500 ms` poll waking `winit` only on state changes), `EcoMode` (`min(fps_limit, 30)` + `0.60x` particle density scale), and `EditPreview` immunity against fullscreen Auto-Pause.
- Implemented `aerowall-engine::tray` (Process 1 `tray-icon` controller per `GAP-01` with procedural 32×32 RGBA icon, `Switch Preset` submenu, HKCU Startup checkbox, `--no-tray` flag, sibling `aerowall-studio.exe` spawner, and clean icon removal on shutdown).
- Added `ADR-012`, `watchdog_and_startup` + `watchdog_and_tray` integration tests (47/47 workspace tests passing), and `--release` live Tray + Watchdog smoke verification.

### Added — Phase 3 (`TASK-3.1`)
- Implemented `aerowall-engine::renderer::widget_format` (`WidgetDataContext`, panic-safe `format_clock`, `format_date_safe` with fallback, `format_weather_badge` supporting `°C`/`°F` and Vietnamese Unicode, `parse_hex_rgba`).
- Integrated `glyphon 0.8` (`cosmic-text 0.12`) as Layer 3 inside `SkyRenderer`'s single `wgpu::RenderPass` (`WidgetRenderer` with Windows system font discovery, HiDPI scaling, `aerowall_core::layout` positioning + Safe-Area clamping, Drop Shadows, dirty-check shaping cache, and `TextAtlas::trim()`).
- Wired `IpcRequest::ApplyLiveWidgetLayout` hot-reload and live `MonitorRect` / DPI updates into `EngineState` and `app.rs`.
- Added `ADR-011`, widget formatting unit tests, live `ApplyLiveWidgetLayout` IPC smoke verification, and `--release` memory benchmark.

### Added — Phase 2 Milestone (`TASK-2.2`)
- Upgraded `aerowall-win32::memory` (`ProcessMemoryMetrics`, `query_current_process_memory`) to report both `WorkingSetSize` and `PrivateUsage` via `PROCESS_MEMORY_COUNTERS_EX`.
- Implemented `aerowall-engine::renderer::transition` (`WeatherTransition` cubic smoothstep: `2.5s` for weather/preset updates, `0.08s` for live override sliders, `dt` clamped to `0.25s`).
- Implemented `aerowall-engine::renderer::background` (`CUSTOM_BG` PNG/JPEG/WebP decoder with `8192x8192` guard, safe fallback, and `Fill`/`Fit`/`Center` UV math).
- Upgraded `wgpu` renderer to single-pass two-pipeline architecture (`atmosphere.wgsl` with 4-octave FBM clouds, fog, storm flash, `MINIMAL_ATMOSPHERE`/`PIXEL_ART`/`CUSTOM_BG` + `particles.wgsl` with `2,400` stateless GPU-instanced rain/snow particles), `MemoryHints::MemoryUsage`, and `desired_maximum_frame_latency = 1`.
- Added `--weather-preview` / `--art-style-preview` CLI flags, renderer component tests, `ADR-010`, and updated `TD-01` release memory benchmarks.

### Added — Phase 2 (`TASK-2.1`)
- Implemented `aerowall-core::weather` (`#![forbid(unsafe_code)]`, zero HTTP deps): full WMO (`0..=99`) -> `ResolvedWeatherParams` mapping, real sunrise/sunset `compute_solar_day_progress`, Geocoding query validation (`>= 2` chars, `400 ms` debounce), and exponential backoff (`60s -> 300s -> 900s`).
- Implemented `aerowall-engine::weather::client` (`OpenMeteoClient` using `reqwest::blocking` + `rustls-tls`, HTTPS-only production enforcement, TLS 1.2+, `10s` timeout).
- Implemented `aerowall-engine::weather::worker` (`WeatherSyncWorker` Condvar-driven background thread with 6-hour SQLite `location_cache` offline fallback, `ReloadConfig` wake, and `< 500 ms` shutdown).
- Wired `effective_weather_params()` and real sunrise/sunset solar progress into `EngineState` and `SkyRenderer`.
- Added `ADR-009`, recorded `TD-01` in `RISK_REGISTER.md`, and added deterministic offline WMO + local mock HTTP server integration tests.

### Added — Phase 1 Milestone (`TASK-1.4`)
- Added `aerowall-win32::display::enable_per_monitor_dpi_awareness` (Per-Monitor V2 DPI) and `aerowall-win32::memory::query_current_process_working_set_bytes`.
- Implemented `aerowall-engine` Phase 1 Milestone PoC runtime: CLI config, rolling `tracing` logs, Single-Instance Mutex enforcement (`EC-05`), SQLite WAL state loading, hidden-until-attached `winit` desktop window with 24H2+ attachment & shell recovery, `wgpu` (`DX12 -> Vulkan -> GL`, `LowPower`, `sRGB`, `Fifo`) atmospheric sky gradient WGSL shader, frame pacing (`WaitUntil` / `Wait` on pause), and background Named Pipe IPC bridge.
- Added `ADR-008`, unit tests for CLI/uniforms/WGSL shader, and guarded live desktop end-to-end IPC smoke test.

### Added — Phase 1 (`TASK-1.3`)
- Implemented `aerowall-win32::os_version` (`WindowsVersion`, `query_windows_version` via `ntdll!RtlGetVersion`, `is_24h2_or_newer`).
- Implemented `aerowall-win32::single_instance` (`SingleInstanceGuard`, `Global\AeroWall_SingleInstance_Mutex` with `Local\` fallback only on `ERROR_ACCESS_DENIED`).
- Implemented `aerowall-win32::display` (`PixelRect`, `MonitorInfo`, `enumerate_monitors` with `MDT_EFFECTIVE_DPI`, `virtual_desktop_bounds`, `MonitorRect`/`MonitorProfile` conversions).
- Implemented `aerowall-win32::shell` (`DesktopHierarchy`, `inspect_desktop_hierarchy`, `spawn_workerw_via_progman`, `LegacyWorkerWStrategy`, `Win11_24H2RaisedDesktopStrategy`, `select_strategy`, `refresh_windows_desktop_wallpaper`, `register_taskbar_created_message`, `is_window_valid`).
- Added `ADR-007` and guarded live Windows 24H2+ shell/display integration tests.

### Added — Phase 1 (`TASK-1.2`)
- Implemented `aerowall-core::ipc` versioned IPC contract (`IPC_PROTOCOL_VERSION = 1`, `DEFAULT_PIPE_NAME`, `MAX_IPC_FRAME_BYTES = 1 MiB`), `EngineRuntimeState`, `EngineStatusSnapshot`, `IpcRequest`/`IpcResponse` envelopes, and length-prefixed framing (`encode_frame`, `decode_frame_from_reader`, `validate_request_envelope`).
- Implemented `aerowall-win32::error` (`Win32Error`) and RAII handle/memory wrappers (`OwnedHandle`, `LocalAllocGuard`).
- Implemented `aerowall-win32::ipc::security` (`current_user_sid_string`, `CurrentUserSecurityDescriptor` with protected SDDL `D:P(A;;GA;;;<USER_SID>)`).
- Implemented `aerowall-win32::ipc::pipe` (`NamedPipeServer`, `NamedPipeClient`) using `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, and overlapped I/O with deterministic shutdown and bounded timeouts.
- Added `ADR-006` and IPC protocol + Windows Named Pipe loopback integration tests.

### Added — Phase 1 (`TASK-1.1`)
- Implemented `aerowall-core::error` (`CoreError` via `thiserror`) with zero `.unwrap()` / `.expect()` in production paths.
- Implemented `aerowall-core::models` covering all 7 ERD v1.3 entities (`UserSettings`, `Preset`, `WeatherOverride`, `MonitorProfile`, `WidgetLayout`, `LocationCache` with `is_fresh`, `AutoPauseWhitelistEntry`) and strict `validate()` invariants.
- Implemented `aerowall-core::db` embedded SQLite (`rusqlite` bundled) WAL storage with foreign keys, idempotent `v1` schema migrations, deterministic `"Minimal Sky"` bootstrap seed, and transactional parameterized CRUD repository.
- Implemented `aerowall-core::preset_codec` (`.awpreset` JSON, TOML, and `AWP1:` Base64 share strings with `schema_version` checks, backward-compatible defaults, and `write_atomic`).
- Implemented `aerowall-core::layout` shared DPI-safe normalized coordinate math, anchor conversions, Safe-Area clamping, Snap-to-Grid, and center guide detection.
- Reconciled `docs/SRS.md` Section 5 and `ADR-004` to the approved 7-table ERD v1.3 specification.

### Added — Phase 0 (`TASK-0.1`)
- Configured tailored `.gitignore` for Rust, Windows, SQLite WAL, logs, and local-first secrets (keeping `Cargo.lock` tracked).
- Configured `rustfmt.toml` for Rust Edition 2024.
- Scaffolded 4-crate Pure Rust Cargo workspace (`aerowall-core`, `aerowall-win32`, `aerowall-engine`, `aerowall-studio`) with strict workspace lints (`unsafe_op_in_unsafe_fn = "deny"`, `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`).
- Authored approved Source-of-Truth `docs/SRS.md` (v1.1) including ERD v1.3 and GAP-01..07 resolutions.
- Created complete `docs/project-management/` governance suite (Charter, Overview, Roadmap, WBS, Task Tracker, RTM, ADRs, Risk Register, Test Strategy, Skills Registry).
- Created 4 focused local workspace Agent Skills under `.agents/skills/` for Rust workspace standards, Win32 wallpaper shell, wgpu/WGSL rendering, and SQLite/IPC integrity.
