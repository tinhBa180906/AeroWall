# Requirement Traceability Matrix (RTM) — AeroWall

Baseline: `docs/SRS.md` (SRS v1.1).

| Req ID | Description | Use Case (UC) | Target Crate(s) | Planned Test ID(s) |
| :--- | :--- | :--- | :--- | :--- |
| `FR-SHELL-01` | `Progman`/`WorkerW` Strategy Pattern (Win10 + Win11 24H2+) | `UC-SHELL-01` | `aerowall-win32` | `shell_and_display::select_strategy_*`, `live_desktop_inspection_taskbar_msg_and_guarded_attach_detach` (Implemented) |
| `FR-SHELL-02` | `TaskbarCreated` auto-reattach (`< 3 s`) | `UC-SHELL-02` | `aerowall-win32`, `aerowall-engine` | `shell_and_display::live_desktop_inspection_taskbar_msg_and_guarded_attach_detach` (Registered), `IT-SHELL-02` |
| `FR-SHELL-03` | Multi-Monitor (`INDEPENDENT`, `CLONE`, `SPAN`) + mixed DPI | `UC-SHELL-03` | `aerowall-win32`, `aerowall-engine` | `shell_and_display::enumerate_monitors_returns_valid_geometry_dpi_and_core_conversions` (Implemented), `IT-SHELL-03` |
| `FR-SHELL-04` | Restore prior static Windows wallpaper on clean exit | `UC-SHELL-04` | `aerowall-win32` | `shell_and_display::live_desktop_inspection_taskbar_msg_and_guarded_attach_detach` (Implemented) |
| `FR-WEATHER-01` | Open-Meteo Forecast + Geocoding (400 ms debounce, min 2 chars) | `UC-WEATHER-01` | `aerowall-core`, `aerowall-engine` | `weather_mapping::*`, `weather_worker::geocoding_handles_vietnamese_utf8_*`, `worker_syncs_live_forecast_*`, `worker_falls_back_to_fresh_sqlite_cache_*` (Implemented) |
| `FR-WEATHER-02` | Dynamic Sunrise/Sunset sky cycle + Preview Time of Day | `UC-WEATHER-02` | `aerowall-core`, `aerowall-engine`, `aerowall-studio` | `aerowall_engine::tests::sky_uniforms_and_day_progress_*`, `engine_smoke::live_engine_attaches_serves_ipc_and_shuts_down_cleanly` (Implemented) |
| `FR-WEATHER-03` | Manual Weather Override sliders (`< 100 ms` response) | `UC-WEATHER-03` | `aerowall-studio`, `aerowall-engine`, `aerowall-win32` | `named_pipe_ipc::*`, `studio_controller::ipc_client_coalesces_slider_burst_under_50ms_*` (Implemented, `2.55 ms`) |
| `FR-WEATHER-04` | Smooth 2–3s weather state interpolation | `UC-WEATHER-04` | `aerowall-engine` | `renderer_components::weather_transition_converges_smoothly_and_clamps_large_dt` (Implemented) |
| `FR-RENDER-01` | `wgpu` + WGSL FBM clouds + `>= 2,000` instanced particles @ 60 FPS | `UC-RENDER-01` | `aerowall-engine` | `renderer_components::particle_seeds_and_active_instance_scaling_meet_budget`, `engine_smoke` (Implemented, `2,400` particles) |
| `FR-RENDER-02` | Art Styles (`MINIMAL_ATMOSPHERE`, `PIXEL_ART`) | `UC-RENDER-02` | `aerowall-engine` | `aerowall_engine::tests::wgsl_shaders_contain_required_entry_points_and_uniforms`, release Smoke A/B (Implemented) |
| `FR-RENDER-03` | Custom Static Background Layer (`CUSTOM_BG`: `FILL`/`FIT`/`CENTER`) | `UC-RENDER-03` | `aerowall-core`, `aerowall-engine` | `storage_and_codec::full_repository_crud_*`, `renderer_components::custom_background_loads_valid_png_rejects_corrupt_and_maps_uv_modes` (Implemented) |
| `FR-WIDGET-01` | Clock (12h/24h, optional seconds), Date, Weather summary badge | `UC-WIDGET-01` | `aerowall-core`, `aerowall-engine` | `renderer_components::widget_format_*`, `engine_smoke::live_engine_*` (Implemented) |
| `FR-WIDGET-02` | Transparent Edit Overlay (Drag, Snap, Guides, Safe-Area, normalized coords) | `UC-WIDGET-02` | `aerowall-studio`, `aerowall-core`, `aerowall-engine` | `validation_and_layout::*`, `edit_overlay::hidpi_drag_math_*`, `snap_to_grid_*`, `save_persists_*`, `live_overlay_process_*` (Implemented) |
| `FR-WIDGET-03` | Deep typography (fonts, 16–240pt, weight, align, HEX, opacity, shadow, anchor) | `UC-WIDGET-03` | `aerowall-core`, `aerowall-engine`, `aerowall-studio` | `storage_and_codec::*`, `renderer_components::widget_format_*`, `engine_smoke::live_engine_*` (Implemented) |
| `FR-SYS-01` | Preset CRUD + `.awpreset`/Base64 import/export (`schema_version`) | `UC-SYS-01` | `aerowall-core`, `aerowall-studio` | `storage_and_codec::preset_codec_round_trip_defaults_and_error_handling`, `write_atomic_*` (Implemented) |
| `FR-SYS-02` | System Tray 1-click controls (Process 1) + HKCU Launch at Startup | `UC-SYS-02` | `aerowall-engine`, `aerowall-win32` | `watchdog_and_startup::hkcu_startup_isolated_subkey_*`, `watchdog_and_tray::procedural_tray_icon_*`, `engine_smoke::live_engine_*` (Implemented) |
| `FR-SYS-03` | Auto-Pause modes (`FULLSCREEN`, `MAXIMIZED`, `PER_MONITOR`) + Whitelist | `UC-SYS-03` | `aerowall-win32`, `aerowall-core`, `aerowall-engine` | `watchdog_and_startup::*`, `watchdog_and_tray::engine_state_machine_*`, `storage_and_codec::*` (Implemented) |
| `NFR-PERF-01..04` | RAM `< 40 MB` (1080p) / `< 65 MB` (4K), CPU `< 1.5%`, GPU `< 5%`, Paused `0%` GPU | `UC-NFR-01` | `aerowall-engine` | `PT-MEM-01`, `PT-CPU-01`, `PT-GPU-01` |
| `NFR-SEC-01..04` | Zero UAC, Current-User DACL Pipe, TLS 1.2/1.3 `rustls`, Zero LL Hooks | `UC-NFR-02` | All Crates | `named_pipe_ipc::current_user_sid_and_protected_sddl_dacl_succeed`, `ipc_protocol::*` (Implemented), `ST-AUDIT-01` |
| `EC-01..05` | `Win+D`, Borderless Fullscreen, HDR/Night Light, `WM_TIMECHANGE`, Single-Instance Mutex | `UC-EC-01..05` | `aerowall-win32`, `aerowall-engine` | `IT-EC-01` .. `IT-EC-05` |
