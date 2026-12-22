# Test Strategy — AeroWall

## 1. Testing Pyramid & Quality Gates

Every PR and phase gate must pass the baseline static & unit suite:
1. `cargo fmt --all -- --check` (0 formatting diffs)
2. `cargo check --workspace --all-targets` (0 compile errors)
3. `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings, `unwrap_used`/`expect_used` denied)
4. `cargo test --workspace` (100% unit/integration tests green)

## 2. Test Layers

### 2.1 Unit Tests (`UT-*`)
- **`aerowall-core`:** Domain validation (normalized coords `[0.0, 1.0]`, font size `16..=240`, opacity `0.1..=1.0`, sync interval `5..=60`), SQLite in-memory ERD v1.3 migration/CRUD tests, `.awpreset` schema validation & Base64 round-trip, Geocoding debounce/length guards, weather state interpolation math.
- **`aerowall-win32`:** Platform guards, window-class exclusion list logic, monitor rect/DPI normalization helpers, DACL/path formatting helpers.

### 2.2 Integration Tests (`IT-*`)
- **IPC (`IT-IPC-*`):** Named Pipe `\\.\pipe\aerowall_ipc_v1` client/server round-trip and Current-User DACL enforcement.
- **Shell (`IT-SHELL-*`):** Live Windows 10/11 24H2+ `Progman`/`WorkerW` attachment, `explorer.exe` restart `< 3 s` reattach, static wallpaper restoration on exit.
- **Renderer (`IT-RENDER-*`):** `wgpu` headless/windowed shader compilation validation (WGSL syntax & pipeline creation), `MINIMAL_ATMOSPHERE` & `PIXEL_ART` modes, `CUSTOM_BG` fit modes.
- **Widgets & Auto-Pause (`IT-WIDGET-*`, `IT-PAUSE-*`):** `glyphon` rendering, borderless fullscreen detection, whitelist bypass, battery pause trigger.

### 2.3 Performance & Soak Tests (`PT-*`)
- **Memory (`PT-MEM-01`):** 1080p `< 40 MB`, 4K `< 65 MB` working set on `aerowall-engine.exe`; `0 MB` for `aerowall-studio.exe` after close.
- **CPU/GPU (`PT-CPU-01`, `PT-GPU-01`):** `< 1.5%` CPU and `< 5%` iGPU active at 60 FPS with `>= 2,000` instanced particles; `0%` GPU and `< 0.1%` CPU when Auto-Paused.
- **Latency (`PT-LAT-01`):** `< 100 ms` Manual Override slider-to-frame update latency.

### 2.4 Security & Edge Case Verification (`ST-*`, `IT-EC-*`)
- Static audit confirming zero `WH_MOUSE_LL`/`WH_KEYBOARD_LL` references, zero UAC manifest elevation, `rustls`-only TLS 1.2/1.3, and `unsafe` strictly confined to `aerowall-win32`.
- Automated & live verification of `EC-01` (`Win+D`/`Win+Tab`), `EC-02` (Borderless Fullscreen), `EC-03` (HDR/Night Light sRGB), `EC-04` (`WM_TIMECHANGE`), and `EC-05` (Single-Instance Mutex dual-launch).
- **Phase 5 QA Sign-Off:** See `docs/project-management/QA_VERIFICATION_REPORT.md` (`65/65` tests passing, `TD-01` resolved, `0` security violations).
