# Changelog — AeroWall

All notable changes to this project will be documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Conventional Commits.

## [Unreleased]

### Added — Phase 0 (`TASK-0.1`)
- Configured tailored `.gitignore` for Rust, Windows, SQLite WAL, logs, and local-first secrets (keeping `Cargo.lock` tracked).
- Configured `rustfmt.toml` for Rust Edition 2024.
- Scaffolded 4-crate Pure Rust Cargo workspace (`aerowall-core`, `aerowall-win32`, `aerowall-engine`, `aerowall-studio`) with strict workspace lints (`unsafe_op_in_unsafe_fn = "deny"`, `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`).
- Authored approved Source-of-Truth `docs/SRS.md` (v1.1) including ERD v1.3 and GAP-01..07 resolutions.
- Created complete `docs/project-management/` governance suite (Charter, Overview, Roadmap, WBS, Task Tracker, RTM, ADRs, Risk Register, Test Strategy, Skills Registry).
- Created 4 focused local workspace Agent Skills under `.agents/skills/` for Rust workspace standards, Win32 wallpaper shell, wgpu/WGSL rendering, and SQLite/IPC integrity.
