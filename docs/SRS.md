# Software Requirements Specification (SRS) — AeroWall

- **Document Version:** 1.1 (Approved Baseline)
- **Status:** Approved Source of Truth
- **Target Platform:** Windows 10 (21H2+) and Windows 11 (22H2, 23H2, 24H2+) x64
- **Architecture:** Dual-Process Pure Rust (`aerowall-engine.exe` + `aerowall-studio.exe`)

---

## 1. Purpose & Business Objectives

AeroWall is a real-time weather and customizable desktop wallpaper engine built in Pure Rust for Windows x64.

- **BO-01 (Ultra-Lightweight 24/7 Footprint):**
  - RAM: `< 40 MB` at 1080p, `< 65 MB` at 4K (engine process).
  - CPU: `< 1.5%` active; `< 0.1%` when Auto-Paused.
  - GPU: `< 5%` iGPU active; `0%` GPU when Auto-Paused.
- **BO-02 (Dynamic Weather & Customizable Desktop):**
  - Real-time weather synchronization via Open-Meteo API (no API key required).
  - Manual Weather Override sliders (clouds, rain, snow, wind speed/angle, fog) with `< 100 ms` responsiveness and smooth 2–3s state interpolation.
  - Free drag-and-drop clock, date, and weather widgets via a Transparent Edit Overlay.
- **BO-03 (System-Level Resilience):**
  - Resilient across Windows 10/11 24H2+ desktop shell changes, `explorer.exe` restarts, multi-monitor mixed-DPI setups, and laptop battery/power states.

---

## 2. System Architecture Overview

### 2.1 Dual-Process Model
1. **Process 1 — `aerowall-engine.exe` (24/7 Background Daemon):**
   - Win32 Desktop Shell integration (`windows-rs`).
   - GPU render pipeline (`wgpu` + WGSL + `glyphon`/`cosmic-text`).
   - Weather synchronization worker (`tokio` + `reqwest` + `rustls`).
   - Power & Fullscreen Watchdog.
   - Single-Instance Mutex (`Global\AeroWall_SingleInstance_Mutex`).
   - **System Tray Controller (GAP-01):** Hosted inside Process 1 so closing Studio UI frees 100% of Studio UI RAM while keeping 1-click tray controls alive and able to spawn `aerowall-studio.exe` on demand.
2. **Process 2 — `aerowall-studio.exe` (On-Demand UI):**
   - Built with `egui`/`eframe`.
   - Hosts Settings Studio and Transparent Edit Overlay.
   - Exits completely when closed (zero lingering background RAM).

### 2.2 Inter-Process Communication (IPC) & Persistence
- **IPC Bridge (GAP-06):** Windows Named Pipe (`\\.\pipe\aerowall_ipc_v1`) secured with a **Current-User Windows DACL** + config file watcher fallback. Shared IPC message contract resides in `aerowall-core::ipc`.
- **Local Persistence:** Embedded SQLite (`rusqlite` bundled, WAL mode) + atomic JSON/TOML Preset import/export (`.awpreset`).

### 2.3 Security & Privacy Policy
- **100% Local-First:** No telemetry, no cloud account, no API keys required.
- **Zero UAC / Admin Requirement:** Operates strictly in standard user context (HKCU startup, per-user AppData, current-user Named Pipe DACL).
- **No Global Low-Level Hooks:** Strictly NO `WH_MOUSE_LL` or `WH_KEYBOARD_LL` hooks.
- **Transport Security:** TLS 1.2/1.3 only (`rustls`) for Open-Meteo HTTPS requests.

---

## 3. Functional Requirements

### 3.1 Desktop Shell Integration (`FR-SHELL`)
- **FR-SHELL-01:** Implement a Strategy Pattern supporting both legacy Windows 10/11 `Progman`/`WorkerW` hierarchy and Windows 11 24H2+ shell changes (build 26100+).
- **FR-SHELL-02:** Listen for `TaskbarCreated` broadcast and automatically reattach wallpaper surface within `< 3 seconds` after `explorer.exe` restart.
- **FR-SHELL-03:** Support Multi-Monitor display modes: `INDEPENDENT`, `CLONE`, and `SPAN`, handling mixed-DPI monitors cleanly.
- **FR-SHELL-04:** Capture the user's prior static Windows wallpaper before attachment and restore it cleanly upon engine exit.

### 3.2 Weather Engine (`FR-WEATHER`)
- **FR-WEATHER-01:** Fetch real-time weather forecasts from Open-Meteo Forecast API and resolve cities via Open-Meteo Geocoding API with **400 ms debounce** and **minimum 2 characters** (GAP-07).
- **FR-WEATHER-02:** Drive a dynamic Sunrise/Sunset sky color cycle based on local solar position, plus a Studio "Preview Time of Day" scrubber.
- **FR-WEATHER-03:** Provide Manual Weather Override sliders (cloud coverage, rain intensity, snow intensity, wind speed, wind angle, fog density) with `< 100 ms` visual response.
- **FR-WEATHER-04:** Smoothly interpolate weather visual state transitions over 2–3 seconds to avoid abrupt frame pops.

### 3.3 GPU Rendering Pipeline (`FR-RENDER`)
- **FR-RENDER-01:** Render wallpaper scenes via `wgpu` + WGSL shaders supporting procedural FBM clouds and `>= 2,000` instanced rain/snow particles at 60 FPS within NFR GPU/CPU budgets.
- **FR-RENDER-02:** Support selectable Art Styles: `MINIMAL_ATMOSPHERE` and `PIXEL_ART`.
- **FR-RENDER-03:** Support a Custom Static Background Layer (`CUSTOM_BG`) with fit modes `FILL`, `FIT`, and `CENTER` (GAP-03).

### 3.4 Desktop Widgets & Edit Overlay (`FR-WIDGET`)
- **FR-WIDGET-01:** Render Clock (12h/24h, optional seconds), Date (configurable format), and Weather summary badge (`°C`/`°F`).
- **FR-WIDGET-02:** Provide a Transparent Edit Overlay in Studio supporting drag-and-drop positioning, Snap-to-Grid, Alignment Guides, Safe-Area Clamping, and resolution-independent normalized coordinates (`pos_x_pct`, `pos_y_pct` in `[0.0, 1.0]`).
- **FR-WIDGET-03:** Provide deep typography customization: system/bundled fonts, size `16–240 pt`, font weight, text alignment, HEX color, opacity `0.1–1.0`, drop shadow toggle + shadow color, and anchor point (GAP-02).

### 3.5 System Controls, Presets & Auto-Pause (`FR-SYS`)
- **FR-SYS-01:** Full Preset CRUD + `.awpreset` file and Base64 import/export with strict `schema_version` validation and atomic writes.
- **FR-SYS-02:** System Tray 1-click controls hosted in `aerowall-engine.exe` (Pause/Resume, Switch Preset, Open Studio, Edit Widgets, Quit) + HKCU `Launch at Startup` toggle (GAP-01).
- **FR-SYS-03:** Configurable Auto-Pause modes (`FULLSCREEN`, `MAXIMIZED`, `PER_MONITOR`) + process Whitelist (`AUTOPAUSE_WHITELIST`) and battery/power-saver throttling (GAP-05).

---

## 4. Non-Functional Requirements (NFR)

| ID | Category | Target Metric |
| :--- | :--- | :--- |
| **NFR-PERF-01** | Memory (1080p) | `< 40 MB` working set for `aerowall-engine.exe` |
| **NFR-PERF-02** | Memory (4K) | `< 65 MB` working set for `aerowall-engine.exe` |
| **NFR-PERF-03** | CPU Usage | `< 1.5%` active; `< 0.1%` Auto-Paused |
| **NFR-PERF-04** | GPU Usage | `< 5%` iGPU active; `0%` Auto-Paused |
| **NFR-PERF-05** | Override Latency | `< 100 ms` from Studio slider change to rendered frame |
| **NFR-REL-01** | Shell Recovery | `< 3 s` auto-reattach after `explorer.exe` crash/restart |
| **NFR-REL-02** | Single Instance | Guaranteed via `Global\AeroWall_SingleInstance_Mutex` |
| **NFR-SEC-01** | Privilege Level | Standard User (zero UAC elevation) |
| **NFR-SEC-02** | IPC Access | Named Pipe Current-User DACL only |
| **NFR-SEC-03** | Network Security | HTTPS TLS 1.2/1.3 only (`rustls`), no API keys stored |
| **NFR-SEC-04** | Hook Prohibition | Zero `WH_MOUSE_LL` / `WH_KEYBOARD_LL` hooks |
| **NFR-MAINT-01** | Code Safety | `unsafe` isolated to `aerowall-win32`; zero `.unwrap()`/`.expect()` in production paths |

---

## 5. Data Model Specification (ERD v1.3 — 7 Tables)

SQLite database stored in `%LOCALAPPDATA%\AeroWall\aerowall.db` with `PRAGMA journal_mode = WAL;`, `PRAGMA foreign_keys = ON;`, `PRAGMA synchronous = NORMAL;`, and `PRAGMA busy_timeout = 5000;`.

### 5.1 `LOCATION_CACHE`
- `location_id` (INTEGER PK AUTOINCREMENT)
- `city_name` (TEXT NOT NULL)
- `latitude` (REAL NOT NULL, `-90.0..=90.0`)
- `longitude` (REAL NOT NULL, `-180.0..=180.0`)
- `wmo_code` (INTEGER NOT NULL, `0..=99`)
- `temp_c` (REAL NOT NULL)
- `wind_kph` (REAL NOT NULL, `>= 0.0`)
- `sunrise` (TEXT NOT NULL)
- `sunset` (TEXT NOT NULL)
- `fetched_at` (TEXT NOT NULL, ISO-8601 UTC; 6-hour offline cache freshness window per `UC-01 E1`)

### 5.2 `PRESETS` (includes GAP-03)
- `preset_id` (TEXT PK, UUID v4)
- `name` (TEXT NOT NULL)
- `art_style` (TEXT NOT NULL: `MINIMAL_ATMOSPHERE` | `PIXEL_ART` | `CUSTOM_BG`)
- `weather_mode` (TEXT NOT NULL: `REALTIME` | `OVERRIDE`)
- `bg_image_path` (TEXT NULLABLE) — **GAP-03**
- `bg_fit_mode` (TEXT NOT NULL DEFAULT `'FILL'`: `FILL` | `FIT` | `CENTER`) — **GAP-03**
- `is_default` (INTEGER NOT NULL DEFAULT 0 CHECK (`0` or `1`))
- `created_at` (TEXT NOT NULL)
- `updated_at` (TEXT NOT NULL)

### 5.3 `WEATHER_OVERRIDES` (1:1 with `PRESETS`)
- `preset_id` (TEXT PK, FK -> `PRESETS.preset_id` ON DELETE CASCADE)
- `cloud_density` (REAL NOT NULL, `0.0..=1.0`)
- `rain_intensity` (REAL NOT NULL, `0.0..=1.0`)
- `snow_intensity` (REAL NOT NULL, `0.0..=1.0`)
- `wind_speed` (REAL NOT NULL, `0.0..=1.0`)
- `wind_angle` (INTEGER NOT NULL, `-45..=45`)
- `fog_level` (REAL NOT NULL, `0.0..=1.0`)
- `sky_tint` (TEXT NOT NULL, `#RRGGBB`)

### 5.4 `MONITOR_PROFILES`
- `monitor_id` (TEXT PK)
- `device_name` (TEXT NOT NULL)
- `resolution` (TEXT NOT NULL)
- `dpi_scale` (REAL NOT NULL, `> 0.0`)
- `active_preset_id` (TEXT NULLABLE, FK -> `PRESETS.preset_id` ON DELETE SET NULL)

### 5.5 `WIDGET_LAYOUTS` (includes GAP-02)
- `widget_id` (TEXT PK, UUID v4)
- `preset_id` (TEXT NOT NULL, FK -> `PRESETS.preset_id` ON DELETE CASCADE)
- `widget_type` (TEXT NOT NULL: `CLOCK` | `DATE` | `WEATHER_BADGE`)
- `enabled` (INTEGER NOT NULL DEFAULT 1)
- `pos_x_pct` (REAL NOT NULL, `0.0..=1.0`)
- `pos_y_pct` (REAL NOT NULL, `0.0..=1.0`)
- `anchor` (TEXT NOT NULL DEFAULT `'TOP_LEFT'`: `TOP_LEFT` | `TOP_CENTER` | `TOP_RIGHT` | `CENTER_LEFT` | `CENTER` | `CENTER_RIGHT` | `BOTTOM_LEFT` | `BOTTOM_CENTER` | `BOTTOM_RIGHT`) — **GAP-02**
- `font_family` (TEXT NOT NULL)
- `font_size` (INTEGER NOT NULL, `16..=240`)
- `font_weight` (INTEGER NOT NULL DEFAULT 400, `100..=900`) — **GAP-02**
- `text_align` (TEXT NOT NULL DEFAULT `'LEFT'`: `LEFT` | `CENTER` | `RIGHT`) — **GAP-02**
- `color_hex` (TEXT NOT NULL, `#RRGGBB`)
- `opacity` (REAL NOT NULL, `0.1..=1.0`)
- `shadow_enabled` (INTEGER NOT NULL DEFAULT 1) — **GAP-02**
- `shadow_color` (TEXT NOT NULL DEFAULT `'#000000'`, `#RRGGBB`) — **GAP-02**
- `time_format` (TEXT NOT NULL DEFAULT `'24H'`: `12H` | `24H`)
- `show_seconds` (INTEGER NOT NULL DEFAULT 0) — **GAP-02**
- `date_format` (TEXT NOT NULL DEFAULT `'%A, %B %d'`) — **GAP-02**
- `temp_unit` (TEXT NOT NULL DEFAULT `'C'`: `C` | `F`) — **GAP-02**

### 5.6 `USER_SETTINGS` (includes GAP-04 & GAP-05)
- `setting_id` (INTEGER PK CHECK (`setting_id = 1`), singleton row)
- `theme_mode` (TEXT NOT NULL DEFAULT `'SYSTEM'`: `SYSTEM` | `DARK` | `LIGHT`)
- `auto_start` (INTEGER NOT NULL DEFAULT 0)
- `fps_limit` (INTEGER NOT NULL DEFAULT 60 CHECK (`15..=144`))
- `auto_pause_fullscreen` (INTEGER NOT NULL DEFAULT 1)
- `autopause_mode` (TEXT NOT NULL DEFAULT `'FULLSCREEN'`: `FULLSCREEN` | `MAXIMIZED` | `PER_MONITOR`) — **GAP-05**
- `battery_eco_mode` (INTEGER NOT NULL DEFAULT 1)
- `multi_monitor_mode` (TEXT NOT NULL DEFAULT `'INDEPENDENT'`: `INDEPENDENT` | `CLONE` | `SPAN`) — **GAP-05**
- `weather_sync_interval_min` (INTEGER NOT NULL DEFAULT 15 CHECK (`5..=60`)) — **GAP-04**
- `active_preset_id` (TEXT NULLABLE, FK -> `PRESETS.preset_id` ON DELETE SET NULL)
- `active_location_id` (INTEGER NULLABLE, FK -> `LOCATION_CACHE.location_id` ON DELETE SET NULL) — **GAP-04**

### 5.7 `AUTOPAUSE_WHITELIST` (GAP-05)
- `whitelist_id` (INTEGER PK AUTOINCREMENT)
- `process_name` (TEXT NOT NULL UNIQUE)
- `match_rule` (TEXT NOT NULL DEFAULT `'EXACT'`: `EXACT` | `PREFIX` | `CONTAINS`)
- `created_at` (TEXT NOT NULL)

---

## 6. Engine Lifecycle State Machine

```text
[STARTING] -> (acquire mutex, load DB, attach shell) -> [RUNNING]
[RUNNING]  -> (fullscreen/maximized/battery trigger) -> [AUTO_PAUSED] (0% GPU, <0.1% CPU)
[AUTO_PAUSED] -> (trigger cleared)                   -> [RUNNING]
[RUNNING]  -> (user tray Pause)                      -> [USER_PAUSED]
[USER_PAUSED] -> (user tray Resume)                  -> [RUNNING]
[RUNNING | *_PAUSED] -> (TaskbarCreated / shell lost) -> [REATTACHING] -> [RUNNING]
[ANY]      -> (Quit / WM_CLOSE / SIGTERM)            -> [SHUTTING_DOWN] (restore static wallpaper) -> [EXITED]
```

---

## 7. Critical Edge Cases (`EC-01` .. `EC-05`)

- **EC-01 (`Win+D` / `Win+Tab` Survival):** Wallpaper host window uses `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` and proper Z-order attachment so `Win+D` and Task View do not minimize or hide the wallpaper.
- **EC-02 (Borderless Fullscreen Detection):** Detect borderless fullscreen windows via `GetWindowRect` compared against monitor bounds, filtering out system shell windows (`Progman`, `WorkerW`, `Shell_TrayWnd`, etc.) and user-whitelisted processes.
- **EC-03 (HDR / Night Light Color Accuracy):** Configure `wgpu` swapchain surface with sRGB-compatible format and color management handling so HDR and Windows Night Light do not cause washed-out or over-saturated frames.
- **EC-04 (System Timezone / Clock Change):** Handle `WM_TIMECHANGE` to immediately refresh clock/date widgets and solar sunrise/sunset calculations without restarting.
- **EC-05 (Single-Instance Enforcement):** Acquire `Global\AeroWall_SingleInstance_Mutex` on startup; if already held, exit gracefully (or signal existing instance via IPC).

---

## 8. Approved GAP Resolutions Log (v1.1)

| GAP ID | Resolution Summary |
| :--- | :--- |
| **GAP-01** | System Tray Controller moved to Process 1 (`aerowall-engine.exe`); spawns Process 2 (`aerowall-studio.exe`) on demand. |
| **GAP-02** | Expanded `WIDGET_LAYOUTS` with `font_weight`, `text_align`, `shadow_enabled`, `shadow_color`, `show_seconds`, `date_format`, `temp_unit`, and `anchor`. |
| **GAP-03** | Added `bg_image_path` (nullable) and `bg_fit_mode` (`FILL`, `FIT`, `CENTER`) to `PRESETS`. |
| **GAP-04** | Added `active_location_id` (FK) and `weather_sync_interval_min` (default `15`, `5..=60`) to `USER_SETTINGS`. |
| **GAP-05** | Added `AUTOPAUSE_WHITELIST` table and `multi_monitor_mode` / `autopause_mode` columns to `USER_SETTINGS`. |
| **GAP-06** | Defined shared IPC message contract inside `aerowall-core::ipc` with Current-User Windows DACL enforcement on `\\.\pipe\aerowall_ipc_v1`. |
| **GAP-07** | Verified `rustc` version (`1.100.1 >= 1.85.0`) -> Rust Edition `2024` selected. Enforced 400 ms debounce and min 2 chars on Open-Meteo Geocoding search. |
