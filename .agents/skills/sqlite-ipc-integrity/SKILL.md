---
name: sqlite-ipc-integrity
description: Enforces AeroWall SQLite ERD v1.3 WAL persistence, .awpreset atomic serialization, Open-Meteo TLS/debounce rules, and Named Pipe Current-User DACL IPC.
---

# AeroWall SQLite & IPC Integrity Skill

Use this skill when implementing database schemas, migrations, preset import/export, Open-Meteo API calls, or Process 1 <-> Process 2 IPC in `crates/aerowall-core` and `crates/aerowall-win32`.

## 1. SQLite Persistence (ERD v1.3)
- Use bundled `rusqlite` with `PRAGMA journal_mode = WAL;` and `PRAGMA foreign_keys = ON;`.
- Maintain strict alignment with `docs/SRS.md` Section 5 tables:
  - `LOCATION_CACHE`
  - `PRESETS` (including `bg_image_path`, `bg_fit_mode` — GAP-03)
  - `WIDGET_LAYOUTS` (including `font_weight`, `text_align`, `shadow_enabled`, `shadow_color`, `show_seconds`, `date_format`, `temp_unit`, `anchor` — GAP-02)
  - `USER_SETTINGS` (singleton row including `active_location_id`, `weather_sync_interval_min` `5..=60`, `multi_monitor_mode`, `autopause_mode` — GAP-04, GAP-05)
  - `AUTOPAUSE_WHITELIST` (`whitelist_id`, `process_name`, `match_rule`, `created_at` — GAP-05)
- Use parameterized queries exclusively; never interpolate user input into SQL strings.

## 2. Preset Import/Export (`.awpreset`)
- Validate `schema_version` and all numeric bounds (`[0.0, 1.0]`, `16..=240 pt`, `0.1..=1.0` opacity) before accepting imported JSON/TOML or Base64 presets.
- Perform file writes atomically (write to temporary file in target directory, flush, then atomic rename).

## 3. Named Pipe IPC (`GAP-06`)
- Shared versioned message types MUST live in `aerowall-core::ipc`.
- Pipe name: `\\.\pipe\aerowall_ipc_v1`.
- Enforce a **Current-User Windows DACL** on pipe creation so other local accounts cannot connect or inject commands.
- Maintain config file watcher fallback when pipe connection is transiently unavailable.

## 4. Open-Meteo Network Policy (`FR-WEATHER-01`, `GAP-07`)
- Use `reqwest` with `rustls` (TLS 1.2/1.3 only); no API keys, no telemetry.
- Enforce **400 ms debounce** and **minimum 2 characters** on Geocoding search queries.
