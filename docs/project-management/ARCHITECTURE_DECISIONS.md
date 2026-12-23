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

## ADR-006: Length-Prefixed IPC Framing & Current-User SDDL Named Pipe Security (`TASK-1.2`, GAP-06)
- **Status:** Accepted
- **Context:** Process 1 (`aerowall-engine`) and Process 2 (`aerowall-studio`) exchange live slider/widget updates over `\\.\pipe\aerowall_ipc_v1`. The transport must prevent cross-user or remote SMB access, avoid DoS allocations from malformed frames, and shut down deterministically without hanging `ConnectNamedPipe`.
- **Decision:**
  - Define versioned `IpcRequestEnvelope` / `IpcResponseEnvelope` (`IPC_PROTOCOL_VERSION = 1`) in `aerowall-core::ipc` (`#![forbid(unsafe_code)]`) using `[4-byte LE u32 length][UTF-8 JSON]` framing with a strict `1 MiB` (`MAX_IPC_FRAME_BYTES`) ceiling validated before buffer allocation.
  - Secure `CreateNamedPipeW` in `aerowall-win32::ipc` with `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, and a protected Current-User SDDL DACL (`D:P(A;;GA;;;<USER_SID>)`) built dynamically from the current process token.
  - Use `FILE_FLAG_OVERLAPPED` with RAII `OwnedHandle` / `LocalAllocGuard` wrappers and a manual-reset stop event (`WaitForMultipleObjects`) for instant, leak-free shutdown.
- **Consequences:** Sub-millisecond local loopback latency (`<< 50 ms` NFR budget), zero UAC elevation, strong local security boundary, and clean cancellation on engine exit.

## ADR-007: Unshimmed `RtlGetVersion`, Dynamic `Progman` Inspection & 24H2+ Wallpaper Strategy Pattern (`TASK-1.3`, RISK-01 / TR-01)
- **Status:** Accepted
- **Context:** Windows 11 24H2 (Build `26100+`) introduced the Raised Desktop architecture where `Progman` carries `WS_EX_NOREDIRECTIONBITMAP` and hosts both `SHELLDLL_DefView` and a child `WorkerW`, breaking legacy sibling `WorkerW` parenting. Additionally, Registry `ProductName` strings can report `"Windows 10"` on 24H2 builds (e.g. LTSC 2024 Build `26100`).
- **Decision:**
  - Query unshimmed OS build numbers dynamically via `ntdll.dll!RtlGetVersion` (`build >= 26100`).
  - Inspect live `Progman` (`WS_EX_NOREDIRECTIONBITMAP`), `SHELLDLL_DefView`, raised child `WorkerW`, and legacy sibling `WorkerW` after sending `0x052C` via `SendMessageTimeoutW` (`1000 ms`).
  - Route attachment through `WallpaperAttachStrategy`: `Win11_24H2RaisedDesktopStrategy` (parent to `Progman`, Z-order directly behind `SHELLDLL_DefView`) vs `LegacyWorkerWStrategy` (parent to sibling `WorkerW`).
  - Enforce `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` (`EC-01`), register `"TaskbarCreated"` (`FR-SHELL-02`), and refresh static Windows wallpaper via `SPI_GETDESKWALLPAPER` / `SPI_SETDESKWALLPAPER` (`SPIF_SENDCHANGE`, `RedrawWindow` fallback) on detach (`FR-SHELL-04`).
- **Consequences:** Reliable wallpaper attachment on both Windows 10/11 legacy and Windows 11 24H2+ without UAC elevation or global hooks, and zero residual desktop frame artifacts on exit.

## ADR-008: Per-Monitor V2 DPI Awareness, `wgpu` Low-Power sRGB Pipeline & Frame Pacing (`TASK-1.4`)
- **Status:** Accepted
- **Context:** Without Per-Monitor V2 DPI awareness, Windows virtualizes monitor dimensions and DPI scale (e.g., reporting `1280x800 @ 1.0x` on a HiDPI laptop panel), causing blurry surfaces and misaligned `Progman` coordinates. Furthermore, 24/7 rendering must minimize laptop dGPU wakeups, preserve HDR/Night Light color fidelity (`EC-03`), and drop to `0 FPS` / `0%` GPU when paused.
- **Decision:**
  - Invoke `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)` at the very start of `aerowall-engine::main()` before any display or `winit` call.
  - Initialize `wgpu` with backend priority `DX12 -> Vulkan -> GL/DX11`, `PowerPreference::LowPower`, `MemoryHints::MemoryUsage`, `sRGB` swapchain format (`is_srgb()`), and `PresentMode::Fifo`.
  - Render the Phase 1 time-of-day atmospheric sky gradient via a single vertex-buffer-free full-screen triangle (`sky.wgsl`) with triangular-PDF dithering and automatic `SurfaceError::Lost | Outdated` reconfiguration.
  - Pace active rendering via `winit` `ControlFlow::WaitUntil(next_frame_at)` and halt submissions completely via `ControlFlow::Wait` (`0 FPS`) when paused.
- **Consequences:** Crisp native physical resolution, low CPU/GPU overhead, HDR/Night Light accuracy, and clean `0%` GPU idle behavior when paused.

## ADR-009: Pure Core Weather Mapping, `reqwest::blocking` + `rustls` HTTPS Client & Condvar Sync Worker (`TASK-2.1`)
- **Status:** Accepted
- **Context:** Real-time weather synchronization must fetch Open-Meteo Forecast and Geocoding data securely over TLS 1.2/1.3 without API keys, stay resilient offline (`<= 6h` cache fallback + exponential backoff), and avoid bloating `aerowall-core` or background RAM with heavy multi-threaded async runtimes.
- **Decision:**
  - Isolate pure WMO (`0..=99`) mapping, sunrise/sunset solar progress math (`FR-WEATHER-02`), Geocoding query validation (`>= 2` chars, `400 ms` debounce, `GAP-07`), and backoff schedules (`60s -> 300s -> 900s`) inside `aerowall-core::weather` (`#![forbid(unsafe_code)]`, zero HTTP/async deps).
  - Implement `OpenMeteoClient` inside `aerowall-engine::weather::client` using `reqwest::blocking` + `rustls-tls` (`https_only(true)` in production, `TLS 1.2+`, `10s` timeout).
  - Run `WeatherSyncWorker` on a single dedicated OS thread using `Mutex + Condvar` waits so `ReloadConfig` and `Shutdown` wake instantaneously (`< 500 ms` shutdown) with zero polling overhead.
- **Consequences:** Minimal memory footprint, 100% offline-testable via local `127.0.0.1` mock servers, and seamless fallback between live weather, 6-hour SQLite `location_cache`, and manual `WeatherMode::Override` sliders.

## ADR-010: Single-Pass Two-Pipeline Stateless GPU Weather Renderer & Dual-Speed Interpolation (`TASK-2.2`)
- **Status:** Accepted
- **Context:** Rendering animated multi-octave FBM clouds, `>= 2,000` rain/snow particles at 60 FPS, `MINIMAL_ATMOSPHERE`/`PIXEL_ART`/`CUSTOM_BG` art styles, and smooth transitions (`FR-WEATHER-03/04`, `FR-RENDER-01..03`) must stay under `< 1.5%` CPU and avoid DX12 FXC shader translation failures or per-frame allocations.
- **Decision:**
  - Execute two `wgpu` pipelines inside a **single render pass** (zero intermediate render-target copies):
    1. `atmosphere.wgsl`: full-screen triangle rendering 4-phase sky + 4-octave FBM clouds + fog + storm flash + `CUSTOM_BG` (`Fill`/`Fit`/`Center`, always backed by a `1x1` fallback texture so BindGroup layout never mutates) + `PIXEL_ART` grid/palette quantization.
    2. `particles.wgsl`: `2,400` stateless GPU-instanced rain/snow particles driven from a static `ParticleSeed` vertex buffer uploaded once at startup (`0` per-frame CPU simulation, `0` per-frame particle buffer uploads, skipped completely when precipitation `< 0.005`).
  - Use WGSL `struct` returns exclusively (avoiding Naga->DX12 FXC fixed-array return issues).
  - Apply `WeatherTransition` cubic smoothstep over `2.5s` for real-time/preset updates and `0.08s` (`80 ms`) for live sliders with `dt` clamped to `0.25s`.
  - Configure `MemoryHints::MemoryUsage` and `desired_maximum_frame_latency = 1`, instrumented with `PROCESS_MEMORY_COUNTERS_EX` (`WorkingSetSize` + `PrivateUsage`).
- **Consequences:** Smooth 60 FPS weather effects with zero CPU particle overhead, safe fallback for missing/corrupt `CUSTOM_BG` files, and clear visibility into DX12 private vs working-set memory (`TD-01`).

## ADR-011: Single-Pass `glyphon` / `cosmic-text` Layer 3 Typography & Shared Layout Math (`TASK-3.1`)
- **Status:** Accepted
- **Context:** Desktop Clock, Date, and Weather widgets (`FR-WIDGET-01..03`, `GAP-02`) must render crisply at native Windows HiDPI scales (`1.5x`+), support full Unicode (e.g. Vietnamese city/weather labels) and Drop Shadows, hot-reload live via Named Pipe IPC (`< 50 ms`), and match Phase 4's Transparent Edit Overlay with zero DPI drift (`TR-03`).
- **Decision:**
  - Integrate `glyphon 0.8` (re-exporting `cosmic-text 0.12`, matching `wgpu 24`) as **Layer 3** inside `SkyRenderer`'s existing single `wgpu::RenderPass` (zero extra offscreen textures).
  - Position every widget strictly via `aerowall_core::layout::{normalized_to_physical, clamp_to_safe_area}` against the active monitor's `MonitorRect` (including real `dpi_scale` and taskbar `SafeInsets`).
  - Cache shaped `glyphon::Buffer` instances keyed by formatted text + typography signature + `dpi_scale` (zero re-shaping on unchanged frames) and periodically call `TextAtlas::trim()` (`NFR-REL-01`).
  - Format custom `date_format` strings via `std::fmt::Write` with fallback to `"%A, %d %B %Y"` so invalid strftime specifiers never panic.
- **Consequences:** Crisp HiDPI typography with Drop Shadows, ~`+8.8–11.9 MB` release `PrivateUsage` delta for full Windows system font discovery + glyph atlas, and guaranteed coordinate parity with Studio's Edit Overlay.

## ADR-012: Process 1 System Tray Controller, Condvar Auto-Pause Watchdog & UAC-Free HKCU Startup (`TASK-3.2`)
- **Status:** Accepted
- **Context:** `GAP-01` requires the System Tray icon to remain alive 24/7 inside `aerowall-engine` (Process 1) so closing `aerowall-studio` frees 100% UI RAM. `UC-05` / `FR-SYS-03` / `EC-02` require reliable Fullscreen, Borderless Fullscreen (`>= 95%` monitor bounds), Maximized, and Per-Monitor Auto-Pause with Whitelist matching, Battery `EcoMode` (`<= 30 FPS`, `40%` particle reduction), `EditPreview` immunity, and UAC-free Launch at Startup without global hooks (`NFR-SEC-01`).
- **Decision:**
  - Isolate read-only Win32 probes (`GetForegroundWindow`, `GetWindowRect`, `PROCESS_QUERY_LIMITED_INFORMATION`, `SHQueryUserNotificationState`, `GetSystemPowerStatus`) and `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run` RAII registry management (`OwnedRegKey`) inside `aerowall-win32::{watchdog, startup}`.
  - Run a Condvar-driven `WatchdogWorker` (`500 ms` cadence) in `aerowall-engine` that wakes `winit` ONLY on `(paused_by_fullscreen, on_battery, runtime_state)` transitions so `ControlFlow::Wait` stays idle (`0 FPS` / `0% GPU`) while paused.
  - Host `TrayController` (`tray-icon 0.19` / `muda 0.15`) directly on the `aerowall-engine` UI thread with a procedurally generated 32×32 RGBA8 icon, dynamic `Switch Preset` submenu, HKCU startup checkbox, sibling `aerowall-studio.exe` spawner, and explicit `TrayIcon` drop on shutdown.
- **Consequences:** Zero UAC elevation, zero low-level input hooks, ~`0–1 MB` RAM overhead (`141.31–143.07 MB` WS / `132.29–133.22 MB` Private in `--release`), and deterministic clean shutdown with zero ghost tray icons.

## ADR-013: Process 2 `aerowall-studio` (`eframe`/`egui` `glow`), Headless Controller, Coalescing IPC & 400ms Geocoding (`TASK-4.1`)
- **Status:** Accepted
- **Context:** `GAP-01` requires Process 2 (`aerowall-studio.exe`) to run strictly on demand and release 100% of UI RAM when closed. `RISK-03` requires Basic vs Advanced control layering, `GAP-07` mandates a `400 ms` Geocoding debounce with `>= 2` Unicode chars, `NFR-USE-01` requires low-contrast warnings, and `NFR-PERF-03` requires `< 50 ms` live slider updates without stalling the UI thread or duplicating `wgpu` major versions in `Cargo.lock`.
- **Decision:**
  - Use `eframe 0.31` / `egui 0.31` with the lightweight `glow` (OpenGL) backend (`default-features = false`, `features = ["default_fonts", "glow"]`) + native Win32 `rfd 0.15` file dialogs, avoiding duplicate `wgpu` crates and WebView2/Chromium bloat.
  - Decouple all persistence, Preset CRUD, `.awpreset`/TOML/Base64 codec, Whitelist CRUD, HKCU startup, and WCAG 2.1 contrast math into a headless-testable `StudioController` with `300 ms` debounced SQLite WAL saves (flushed immediately on `eframe::App::on_exit`).
  - Run `StudioIpcClient` (`NamedPipeClient`, `500 ms` timeout, coalesced latest-value slider outbox) and `GeocodingWorker` (`reqwest::blocking` + `rustls` TLS 1.2+, `400 ms` `GeocodingDebouncer`) on dedicated Condvar threads, and load Windows `segoeui.ttf` into `egui::FontDefinitions` for crisp Vietnamese Unicode rendering.
- **Consequences:** `11.17 MB` pure-Rust release binary (`52.18 MB` Private RAM while open, `0 MB` after close), `2.55 ms` coalesced 20-drag IPC burst latency, single `wgpu` version in `Cargo.lock`, and 100% `#![forbid(unsafe_code)]` UI safety.

## ADR-014: Dedicated Transparent Desktop Edit Overlay Process (`--edit-layout`), Shared HiDPI Layout Math & Guaranteed `ExitEditMode` Cleanup (`TASK-4.2`)
- **Status:** Accepted
- **Context:** `UC-03` / `FR-WIDGET-02` require a borderless, transparent, always-on-top desktop overlay for direct widget drag-and-drop with Snap-to-Grid, Center Alignment Guides, and Safe-Area clamping (`UC-03 A2`) that matches `aerowall-engine`'s `glyphon` rendering with zero DPI drift (`TR-03`). On Windows OpenGL (`eframe`/`glow`), framebuffer transparency must be configured at viewport creation time, and Process 2 must never leave `aerowall-engine` stuck in `EditPreview` if closed via `Alt+F4`.
- **Decision:**
  - Route `aerowall-studio.exe --edit-layout` to a dedicated transparent `OverlayApp` (`with_decorations(false)`, `with_transparent(true)`, `with_always_on_top()`, `clear_color = [0.0; 4]`) protected by its own mutex (`Local\AeroWall_Overlay_SingleInstance_Mutex`), spawned cleanly from either Process 1 System Tray or Settings Studio's Widgets tab.
  - Decouple drag math into `OverlayState`, delegating all conversions strictly to `aerowall_core::layout::{normalized_to_physical, physical_to_normalized, clamp_to_safe_area, snap_to_grid, detect_center_guides}` against `MonitorInfo::to_monitor_rect()`.
  - Send `EnterEditMode` on startup, stream coalesced `ApplyLiveWidgetLayout` updates during drag/toolbar edits, and guarantee a synchronous `ExitEditMode { commit_reload: true }` inside `eframe::App::on_exit` so Cancel or `Alt+F4` always reverts unsaved preview drags from SQLite and exits `EditPreview`.
- **Consequences:** Exact `1920x1200 @ 1.50x` -> `1280x800` logical viewport parity, zero DPI drift, zero stuck `EditPreview` states, `51.89 MB` Private RAM while open (`0 MB` after close), and `#![forbid(unsafe_code)]` maintained across `aerowall-studio`.

## ADR-015: Shared GPU Context Multi-Surface Renderer, Topology Hot-Plug Rebuild, Per-Monitor Auto-Pause & `EC-04` Clock Shift Detection (`TASK-5.1`)
- **Status:** Accepted
- **Context:** `FR-SHELL-03` requires `Independent`, `Clone`, and `Span` multi-monitor wallpaper rendering across mixed-DPI and negative-origin virtual desktop layouts with hot-plug/disconnect resilience, while `TD-01` forbids multiplying `wgpu::Device` or `glyphon::FontSystem` memory per display. `FR-SYS-03` requires true `AutoPauseMode::PerMonitor` isolation, and `EC-04` requires immediate recovery on Windows timezone or wall-clock shifts.
- **Decision:**
  - Add pure OS-agnostic `aerowall_core::multimonitor::{plan_surfaces, topology_fingerprint, select_widgets_for_monitor}` supporting `Independent`, `Clone`, and `Span` (handling negative virtual-desktop origins) and order-independent topology fingerprinting.
  - Refactor `aerowall-engine` into a single `SharedGpuContext` (`wgpu::Instance`/`Device`/`Queue`, shared pipelines, `ParticleSeed` buffer, and shared `SharedTextResources` `FontSystem`/`SwashCache`/`Cache`) driving `Vec<MonitorSurface>` with strict struct drop order (`wgpu::Surface` dropped before `winit::Window`).
  - Run `2 s` topology fingerprint diffing, per-monitor `AutoPauseMode::PerMonitor` evaluation (`paused_monitors: HashSet<String>`), and `ClockShiftDetector` (`EC-04`: timezone offset delta or `> 60 s` wall-clock jump) inside `WatchdogWorker`.
  - Add per-monitor preset targeting (`SetActivePreset { preset_id, monitor_id }`) and `--monitor-id` Edit Overlay positioning in `aerowall-studio`.
- **Consequences:** Adding displays reuses the single `wgpu::Device` and `FontSystem`, zero single-monitor memory regression (`131.84–134.97 MB` Private in `--release`), true per-monitor Auto-Pause isolation, and automatic `monitor_profiles` synchronization to SQLite.

## ADR-016: `TD-01` Resolution — `GL → Vulkan → DX12` Auto Priority & Safe Working Set Trimming (`TASK-5.2`)
- **Status:** Accepted
- **Context:** `TD-01` tracked `~132–135 MB` `PrivateUsage` on `Intel(R) UHD Graphics` under `wgpu 24` `DX12`. Empirical `--release` benchmarking across all 3 backends (`1920x1200 @ 1.50x`, `2,400` storm particles + `glyphon` widgets) measured: `DX12` (`133.30 MB` Private, `Bgra8UnormSrgb`), `Vulkan` (`90.68 MB` Private, `Bgra8UnormSrgb`), and `GL` (`57.11 MB` Private, `Rgba8UnormSrgb`).
- **Decision:**
  - Set `GraphicsBackendPreference::Auto` fallback order to **`GL → Vulkan → DX12`** while exposing `--graphics-backend <auto|dx12|vulkan|gl>` for diagnostics and driver overrides.
  - Add `query_current_process_handle_count()` (`GetProcessHandleCount`) and `trim_current_process_working_set()` (`K32EmptyWorkingSet`) in `aerowall-win32::memory`, invoking trimming once after initial pipeline compilation and once upon entering global `Paused` state.
- **Consequences:** Cuts true `PrivateUsage` by **`-57.2%`** (`133.30 MB → 57.11 MB`), brings resident `WorkingSetSize` down to **`8.28–11.43 MB`** (`< 40 MB` `NFR-PERF-01`), preserves `Rgba8UnormSrgb` (`EC-03`), achieves `274.02 ms` cold start (`< 1.5 s`), and closes `TD-01` with verified `--release` soak data (`0.15 ms` avg / `0.32 ms` p95 IPC across 50 cycles). *(Superseded for default `Auto` backend priority by `ADR-017` on Windows 11 24H2+ due to `WS_EX_NOREDIRECTIONBITMAP` DWM compositor compatibility.)*

## ADR-017: Windows 11 24H2 DX12 Flip-Model Compositor Default, Win32 Child Style Preservation & `egui 0.31` Dark Theme Lock (`HOTFIX-1.0.1`)
- **Status:** Accepted (Supersedes `ADR-016` default backend order)
- **Context:** Live production testing on Windows 11 24H2 (`Build 26100.10248`, `Progman` with `WS_EX_NOREDIRECTIONBITMAP`, `Intel(R) UHD Graphics`) revealed two critical production regressions:
  1. **BUG-01 (Invisible Wallpaper):** Under Windows 11 24H2's DirectComposition-hosted `Progman`, `wgpu`'s `GL` (`WGL`) and `Vulkan` (`WSI`) backends return `Ok` on swapchain present yet fail to composite live pixels behind `SHELLDLL_DefView` (`L1_DELTA = 0.0` / dark blank). Only `DX12` (`DXGI` flip-model) composites live atmospheric sky, clouds, particles, and widgets (`L1_DELTA = 308.2–363.9`). Additionally, calling `winit::Window::set_visible(true)` *after* `strategy.attach()` clobbered Win32 `GWL_STYLE` (`WS_CHILD` stripped, `WS_CAPTION` restored) and `GWL_EXSTYLE` (`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` stripped, `WS_EX_APPWINDOW` restored).
  2. **BUG-02 (Broken Studio Theme):** `egui 0.31` defaults to `ThemePreference::System`. On Windows Light Mode hosts, calling `ctx.set_visuals()` alone allowed `CentralPanel` to reset to light white (`#F9F9F9`) and text to black while custom dark cards rendered unreadable dark-on-dark labels.
- **Decision:**
  1. Restore `GraphicsBackendPreference::Auto` priority to **`DX12 → Vulkan → GL`** in `crates/aerowall-engine/src/renderer/sky.rs` (keeping `--graphics-backend` override available for diagnostics) while retaining `K32EmptyWorkingSet` trimming (`0.11 MB` post-trim, `16.63 MB` active steady-state Working Set — still `< 40 MB` `NFR-PERF-01`, with `~131.8–135.0 MB` DX12 driver `PrivateUsage` transparently documented).
  2. Export pure `compute_wallpaper_styles(style, ex_style, is_24h2_raised)` in `crates/aerowall-win32/src/shell/strategy.rs` enforcing `WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN`, stripping popup/caption chrome, enforcing `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, stripping `WS_EX_APPWINDOW`, and setting `WS_EX_LAYERED` + `SetLayeredWindowAttributes(..., 255, LWA_ALPHA)` on 24H2 raised desktops. Remove post-attach `window.set_visible(true)` in `crates/aerowall-engine/src/app.rs`.
  3. Lock `aerowall-studio` to `ThemePreference::Dark` + `set_theme(Dark)` + install `build_dark_visuals()` into BOTH `Theme::Dark` and `Theme::Light` slots, apply explicit `Frame::new().fill(PANEL_BG)` on `CentralPanel`, and switch tab cards to `full_width_card`.
- **Consequences:** Live pixel-delta verification confirms full wallpaper visibility behind interactive desktop icons on Windows 11 24H2 (`L1_DELTA = 308.2`, exact `style=0x56000000`, `ex=0x8080090`) and `PrintWindow` verification confirms `AeroWall Studio` renders `96.6%` dark slate (`PANEL_BG = rgb(15,21,34)`, `CARD_BG = rgb(22,30,46)`, `white_bg = 0.3%`, `948` light text pixels).

## ADR-018: Half-Res (`0.5x`) Atmospheric Pass, Double-Buffered VSync Pacing, Apple Volumetric Clouds & Liquid Glass Clock (`FEAT-1.1.0`)
- **Status:** Accepted
- **Context:** Live `v1.0.1` testing on `1920x1200 @ 1.50x` (`Intel(R) UHD Graphics`, `DX12`) measured `45.66 FPS` (`frame_ms_avg = 21.90 ms`, `p95 = 34.22 ms`, `p99 = 37.23 ms`) due to: (1) full-resolution `2.304M`-pixel multi-octave FBM noise every frame, (2) `desired_maximum_frame_latency = 1` causing DXGI CPU/GPU lockstep stalls, (3) `ControlFlow::WaitUntil` quantized by Windows' `15.625 ms` clock fighting `PresentMode::Fifo` VSync, and (4) per-frame `glyphon::TextRenderer::prepare()` calls on unchanged text. Visually, uniform noise clouds, dense polka-dot snow (`2,040` large dots), and thin harsh-shadowed typography fell short of Apple Weather Lock Screen polish.
- **Decision:**
  1. **Half-Resolution (`0.5x`) Atmospheric Render Target + Native Composite (`composite.wgsl`):** Render `atmosphere.wgsl` at `(width/2) x (height/2)` (`576K` pixels = **75% less iGPU fragment load**), then composite in Pass 2 at native resolution with 1-fetch hardware bilinear filtering, triangular-PDF 8-bit dithering, crisp native `CUSTOM_BG`, native Depth-of-Field particles, and native `glyphon` text.
  2. **Double-Buffered VSync Frame Pacing & Zero-Waste `glyphon` Caching:** Set `desired_maximum_frame_latency = 2`, drive `target_fps >= 60` via pure `PresentMode::Fifo` (`request_redraw()` + `ControlFlow::Wait`) instead of Windows' `15.625 ms` `WaitUntil` timer, add `FrameTimeTracker` with smoothed/clamped `dt`, and short-circuit `WidgetRenderer::prepare()` via `FramePrepareFingerprint` on unchanged frames.
  3. **Apple Weather Shaders & Liquid Glass Clock:** Redesign `atmosphere.wgsl` with domain-warped upper-canopy volumetric clouds + directional self-shadowing over a tranquil lower-half haze and weather-aware cinematic palettes; stratify `particles.wgsl` into 3 Depth-of-Field layers (`~60%` far, `~33%` mid, `~7%` sparse bokeh) with perceptual `cinematic_particle_instance_count` scaling while preserving `PARTICLE_COUNT = 2,400` GPU capacity; render `WidgetType::Clock` with 3-layer optical Liquid Glass styling (`ambient halo` + `top-left specular rim` + `frosted luminous core`), omit `--°C` in manual mode, and ship idempotent SQLite **Migration v2** (Date above Clock + centered Weather Badge for untouched v1 defaults) plus a `"↺ Reset Lock-Screen Layout"` button in Studio.
- **Consequences:** Live `--release` benchmarking on `1920x1200 @ 1.50x` Intel UHD Graphics improved Snow from **`45.66 FPS` (`p95 = 34.22 ms`, `p99 = 37.23 ms`)** to **`60.00 FPS` (`frame_ms_avg = 16.67 ms`, `p95 = 18.82 ms`, `p99 = 20.39 ms`)**, Cloudy **`60.01 FPS`** (`p95 = 18.51 ms`), and Rain **`60.10 FPS`** (`p95 = 18.07 ms`) with `18.27 MB` active Working Set (`< 40 MB`) and `68/68` workspace tests passing.

## ADR-019: 2-Layer Parallax Cloud Motion, Apple Atmospheric Effects, Translucent Liquid Glass Clock & 1-Click Clock Controls (`FEAT-1.2.0`)
- **Status:** Accepted
- **Context:** Live `v1.1.0` review on Windows 11 24H2 (`1920x1200 @ 1.50x`, `Intel(R) UHD Graphics`) confirmed silky 60 FPS VSync rendering, while identifying two UX/visual gaps: (1) calm-air overcast clouds appeared too soft/nearly stationary and lacked weather-specific Apple Weather atmosphere effects (Clear sunbeams, Storm in-cloud sheet lightning, Night moonlight cloud rims & shooting stars), and (2) toggling the desktop clock on/off or repositioning it required navigating deep into the Widgets tab, while disabling all widgets risked leaving stale cached `glyphon` buffers if `has_prepared_areas` was not cleared immediately.
- **Decision:**
  1. **2-Layer Parallax Clouds & Apple Weather Effects (Inside `0.5x` `atmosphere.wgsl`):** Enforce non-zero baseline ambient wind (`effective_wind = max(wind_speed, 0.14)`), split clouds into a `0.45x` high wispy layer + `1.0x` time-evolving domain-warped billowing canopy with sharper ridge sculpting, and add Clear-Day breathing sunbeams (god rays), Storm double-pulse in-cloud sheet lightning, Snow drifting winter mist + mid-layer crystal glint (`particles.wgsl`), and Night twinkling stars + moonlight cloud rims + occasional delicate shooting star (`~22 s` cycle on clear nights).
  2. **Translucent Liquid Glass Clock & Empty-State Clear (`widgets.rs`):** Short-circuit `frame_fp.widgets.is_empty()` by clearing `cache` and setting `has_prepared_areas = false` immediately so hiding all widgets clears the desktop on the very next frame; refine `WidgetType::Clock` to a 4-layer optical pass (soft ambient shadow, crisp top-left `#FFFFFF` rim, cool lower-right `#C8DCF0` rim, and `0.62x` translucent frosted core so moving clouds softly bleed through the digits).
  3. **1-Click Clock Controls (`tray.rs`, `state.rs`, `weather_tab.rs`, `widgets_tab.rs`, `overlay_app.rs`):** Add `"Show Clock & Widgets"` `CheckMenuItem` + `"Move Clock / Edit Layout"` in Process 1 System Tray (with immediate SQLite persistence + Tray sync on Studio IPC updates), add a prominent **"Desktop Clock & Widgets"** quick-action bar at the top of Studio's `Weather & Scene` tab (Clock/Date/Weather chips, Show/Hide All, `✥ Move Clock on Desktop`), and add 6 validated `WidgetPositionPreset` buttons (`Top Left`, `Top Center`, `Top Right`, `Center`, `Bottom Left`, `Bottom Right`) in the Widgets tab.
- **Consequences:** All 4 benchmarked `--release` scenes remain locked at **`59.97–60.37 FPS`** (`frame_ms_avg 16.57–16.67 ms`, `p95 18.37–19.25 ms`, `WorkingSet 9.37–18.79 MB < 40 MB`), live `T=0s vs T=2.5s` Overcast cloud motion is verified (`mean_L1_delta = 0.85`), and `71/71` workspace tests pass cleanly.
