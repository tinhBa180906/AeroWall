# Risk Register — AeroWall

## Business & Product Risks (`RISK-01` .. `RISK-04`)

| Risk ID | Title | Likelihood | Impact | Mitigation Strategy | Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `RISK-01` | Windows 11 24H2+ Shell Breakage (`Progman`/`WorkerW` changes) | High | High | Implement Strategy Pattern in `aerowall-win32` with OS build detection (26100+), `TaskbarCreated` auto-reattach (`< 3 s`), and fallback clean wallpaper restore. | Open |
| `RISK-02` | RAM/GPU Budget Overrun on 4K or Multi-Monitor Setups | Medium | High | Strict dual-process split (GAP-01), zero-allocation render loop, instanced particle buffers, Auto-Pause dropping GPU to `0%`, and Phase 5 soak profiling. | Open |
| `RISK-03` | False-Positive Antivirus / SmartScreen Flags | Medium | High | Strictly prohibit `WH_MOUSE_LL`/`WH_KEYBOARD_LL` hooks, zero UAC elevation, no process injection, transparent local-first architecture, and clean release signing checklist. | Open |
| `RISK-04` | Open-Meteo Rate Limiting or Offline Connectivity | Low | Medium | Enforce 400 ms Geocoding debounce + min 2 chars (GAP-07), configurable 5–60 min sync interval (default 15 min), and SQLite `LOCATION_CACHE` offline fallback. | Open |

## Technical Risks (`TR-01` .. `TR-04`)

| Risk ID | Title | Likelihood | Impact | Mitigation Strategy | Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `TR-01` | `Win+D` / `Win+Tab` Minimizing Wallpaper Host Window (`EC-01`) | Medium | High | Apply `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` and verify Z-order parent/owner attachment on both Win10 21H2+ and Win11 24H2 (Build 26100+). | Open |
| `TR-02` | Borderless Fullscreen False Positives in Auto-Pause (`EC-02`) | Medium | Medium | Compare `GetWindowRect` against monitor bounds while excluding Windows shell classes (`Progman`, `WorkerW`, `Shell_TrayWnd`) and consulting `AUTOPAUSE_WHITELIST`. | Open |
| `TR-03` | HDR / Windows Night Light Color Washout (`EC-03`) | Medium | Medium | Select sRGB-compatible `wgpu` surface format, avoid bypassing DWM color management, and test with Windows HDR + Night Light enabled. | Open |
| `TR-04` | SQLite Contention Between Engine and Studio | Low | Medium | Enable SQLite WAL mode (`PRAGMA journal_mode = WAL`), configure `busy_timeout`, serialize writes through clean transactions, and use Named Pipe IPC for live state updates. | Open |

## Technical Debt Register (`TD-*`)

| ID | Title | Observed Evidence | Planned Resolution | Status |
| :--- | :--- | :--- | :--- | :--- |
| `TD-01` | DX12 Total `WorkingSetSize` vs `PrivateUsage` & `wgpu` Memory Tuning | Release PoC (`TASK-1.4`) measured `133.77–136.64 MB` total `WorkingSetSize` on `Intel(R) UHD Graphics` DX12 due to mapped Intel/DX12 user-mode driver DLLs and `gpu-allocator` pools. | Instrument `PrivateUsage` (`PROCESS_MEMORY_COUNTERS_EX`), verify `MemoryHints::MemoryUsage`, and evaluate backend/trimming tuning in `TASK-2.2` / Phase 5 (`NFR-PERF-01`). | Open |
