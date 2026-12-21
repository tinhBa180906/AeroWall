---
name: rust-workspace-standards
description: Enforces AeroWall Pure Rust Cargo workspace architecture, Rust Edition 2024 lints, unsafe isolation, error-handling conventions, and verification gates.
---

# AeroWall Rust Workspace Standards

Use this skill whenever creating, modifying, or reviewing Rust crates, dependencies, or workspace configuration in AeroWall.

## 1. Crate Boundaries (4-Crate Workspace)
- `crates/aerowall-core`: Shared domain models, `ipc` contract, SQLite persistence, Open-Meteo client, `.awpreset` codec. Must keep `#![forbid(unsafe_code)]`.
- `crates/aerowall-win32`: Sole crate permitted to contain `unsafe` Win32/COM/FFI calls. Every `unsafe` block MUST have a `// SAFETY:` comment stating the exact invariants upheld.
- `crates/aerowall-engine`: Process 1 24/7 daemon (renderer, weather sync, watchdog, System Tray Controller per GAP-01). Must keep `#![forbid(unsafe_code)]`.
- `crates/aerowall-studio`: Process 2 on-demand `egui`/`eframe` UI (Settings Studio + Transparent Edit Overlay). Must exit cleanly on close and keep `#![forbid(unsafe_code)]`.

## 2. Lints, Errors & Safety
- Rust Edition `2024` (MSRV `1.85+`).
- Inherit `[lints] workspace = true` in every member `Cargo.toml`.
- Zero `.unwrap()` or `.expect()` in production runtime code (`clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`).
- `unsafe_op_in_unsafe_fn = "deny"` across the workspace.
- Use `thiserror` for structured error enums in library crates (`aerowall-core`, `aerowall-win32`); `anyhow` is allowed only in binary entrypoints (`aerowall-engine`, `aerowall-studio`).

## 3. Mandatory Pre-Commit Verification Gates
Run all four before committing any Rust change:
1. `cargo fmt --all -- --check`
2. `cargo check --workspace --all-targets`
3. `cargo clippy --workspace --all-targets -- -D warnings`
4. `cargo test --workspace`

## 4. Governance & Git Hygiene
- Keep `Cargo.lock` tracked in Git (binary application workspace).
- Follow `docs/SRS.md` (v1.1) as the single source of truth.
- Never commit with unverified or AI/bot Git identities, and never add `Co-authored-by` trailers.
