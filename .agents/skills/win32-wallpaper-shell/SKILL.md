---
name: win32-wallpaper-shell
description: Guides Win32 Desktop Shell integration (Win10 + Win11 24H2+), multi-monitor DPI, Auto-Pause watchdog, and Windows security invariants in aerowall-win32.
---

# AeroWall Win32 Wallpaper Shell Skill

Use this skill when implementing or debugging Windows shell integration, multi-monitor layouts, power/fullscreen watchdogs, or tray/startup hooks in `crates/aerowall-win32` and `crates/aerowall-engine`.

## 1. Shell Attachment Strategy Pattern (`FR-SHELL-01..04`)
- Support both legacy Windows 10/11 `Progman`/`WorkerW` and Windows 11 24H2+ (Build `26100+`) desktop shell window hierarchies behind a Strategy trait.
- Apply `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` to the wallpaper host window so `Win+D` and `Win+Tab` do not hide or minimize the wallpaper (`EC-01`).
- Listen for the `TaskbarCreated` registered window message and auto-reattach within `< 3 seconds` after `explorer.exe` restarts (`FR-SHELL-02`).
- Snapshot the user's prior static Windows wallpaper before attachment and restore it cleanly on engine shutdown (`FR-SHELL-04`).

## 2. Multi-Monitor & Mixed-DPI (`FR-SHELL-03`)
- Support `INDEPENDENT`, `CLONE`, and `SPAN` modes (GAP-05).
- Handle per-monitor DPI awareness (`PerMonitorV2`) without blurred or clipped surfaces across mixed-DPI displays.

## 3. Auto-Pause Watchdog & Edge Cases (`FR-SYS-03`, `EC-02`, `EC-04`, `EC-05`)
- Support `FULLSCREEN`, `MAXIMIZED`, and `PER_MONITOR` Auto-Pause modes plus battery/power-saver pause.
- Detect borderless fullscreen via `GetWindowRect` compared against monitor bounds while excluding Windows shell windows (`Progman`, `WorkerW`, `Shell_TrayWnd`) and user-configured `AUTOPAUSE_WHITELIST` entries (`EC-02`).
- Handle `WM_TIMECHANGE` to refresh clocks and solar cycle immediately (`EC-04`).
- Enforce single instance via `Global\AeroWall_SingleInstance_Mutex` (`EC-05`).
- Register startup strictly in `HKCU` (standard user, zero UAC).

## 4. Strict Security & Safety Rules
- **NEVER** install global low-level input hooks (`WH_MOUSE_LL`, `WH_KEYBOARD_LL`).
- **NEVER** require UAC elevation or Administrator privileges.
- Confine all `unsafe` Win32 calls to `crates/aerowall-win32` with mandatory `// SAFETY:` comments.
