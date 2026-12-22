# AeroWall v1.0.0 — Release Notes

**Release Date:** 2026-12-22  
**Target Platform:** Windows 10 (21H2+) & Windows 11 (22H2, 23H2, 24H2+) x64

---

## Highlights

**AeroWall v1.0.0** is the first production release of our 100% local-first, Dual-Process **Pure Rust** live weather and widget desktop wallpaper engine.

### What's Included
- **Dual-Process Architecture (`aerowall-engine.exe` + `aerowall-studio.exe`):** 24/7 background engine + System Tray paired with an on-demand `egui`/`eframe` Settings Studio that releases 100% of UI RAM on close.
- **Windows 10 & Windows 11 24H2+ Shell Resilience:** Unshimmed `RtlGetVersion` build detection, `Win11_24H2RaisedDesktop` + `LegacyWorkerW` Strategy Pattern, `Win+D` safety, `TaskbarCreated` auto-reattach, and clean static wallpaper restoration on exit.
- **Real-Time Weather & GPU Atmosphere:** Open-Meteo Forecast & Geocoding (`rustls` TLS 1.2+, `400 ms` debounce, 6h SQLite WAL offline cache + exponential backoff), 4-phase sunrise/sunset sky cycle, 4-octave FBM procedural clouds, `2,400` stateless GPU-instanced rain/snow particles, `MINIMAL_ATMOSPHERE`, `PIXEL_ART`, and `CUSTOM_BG` (`FILL`/`FIT`/`CENTER`).
- **HiDPI Widgets & Transparent Edit Overlay:** Single-pass `glyphon 0.8` Clock, Date, and Weather Badge with Drop Shadows, Vietnamese Unicode font support, WCAG low-contrast warning, and borderless transparent drag-and-drop overlay (`Snap-to-Grid`, `Center Guides`, `Safe-Area` clamping, `Enter` Save, `Esc` Cancel).
- **Multi-Monitor, Auto-Pause & Power Intelligence:** Shared `wgpu::Device` across `Independent`/`Clone`/`Span`, `2 s` hot-plug topology rebuild, `PerMonitor` Auto-Pause + Whitelist, Battery `EcoMode`, `EC-04` timezone/clock-jump recovery, and UAC-free `HKCU` Launch at Startup.
- **Memory & Latency Tuning (`ADR-016`):** `GL → Vulkan → DX12` default backend cuts Private RAM by `57.2%` vs DX12 (`57.11 MB` Private, `8.28–11.43 MB` trimmed Working Set), `274.02 ms` cold start, and `0.15 ms` avg live IPC latency.

---

## Integrity Verification (SHA-256)

Verify downloaded artifacts against `SHA256SUMS.txt` in PowerShell:

```powershell
Get-FileHash .\AeroWall-v1.0.0-win64-portable.zip -Algorithm SHA256
```

---

## Known Issues & Limitations

1. **Unsigned Binaries / Windows SmartScreen:** `v1.0.0` binaries are currently unsigned. Windows SmartScreen may display an "Unknown publisher" prompt on first launch until an EV/OV code-signing certificate is integrated into CI.
2. **Multi-Monitor Verification Scope:** Multi-monitor topologies (`Independent`, `Clone`, `Span`, negative left origins, mixed DPI, `PerMonitor` pause) are thoroughly verified via automated synthetic test suites alongside live verification on a single physical Windows 24H2 display (`1920x1200 @ 1.50x`). Physical 2–3 monitor field testing is recommended in post-v1.0 updates.
3. **Unified-Memory iGPU Driver Commit Floor:** While resident `WorkingSetSize` is trimmed to `8.28–11.43 MB` (`< 40 MB` target), total `PrivateUsage` commit on Intel UHD Graphics sits around `~57 MB` under OpenGL due to the Windows GPU ICD driver and `glyphon` system font tables (documented in `ADR-016`).
4. **Out-of-Scope Features for v1.0:** Cloud preset workshop, audio/media visualizers, and video/WebView2 wallpaper playback are intentionally excluded to preserve AeroWall's ultra-lightweight, zero-telemetry Pure Rust design.
