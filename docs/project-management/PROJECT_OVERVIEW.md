# Project Overview — AeroWall

## 1. Repository & Workspace Layout

```text
AeroWall/
├── Cargo.toml                         # Root Cargo workspace (Edition 2024, shared lints)
├── Cargo.lock                         # Tracked lockfile for reproducible binary builds
├── rustfmt.toml                       # Formatting standard
├── .gitignore                         # Rust + Windows + SQLite + local-first exclusions
├── .agents/
│   └── skills/                        # Local workspace Agent Skills
│       ├── rust-workspace-standards/
│       ├── win32-wallpaper-shell/
│       ├── wgpu-wgsl-rendering/
│       └── sqlite-ipc-integrity/
├── crates/
│   ├── aerowall-core/                 # Shared domain models, IPC contract, SQLite, weather, presets
│   ├── aerowall-win32/                # Isolated Win32 shell, multi-monitor, watchdog, Named Pipe FFI
│   ├── aerowall-engine/               # Process 1: 24/7 render daemon + weather worker + system tray
│   └── aerowall-studio/               # Process 2: On-demand egui/eframe Studio + Edit Overlay
└── docs/
    ├── SRS.md                         # Approved Source-of-Truth SRS v1.1
    └── project-management/            # Governance, roadmap, WBS, RTM, ADRs, risks, skills, tests
```

## 2. Crate Responsibility Matrix

| Crate | Type | `unsafe` Allowed? | Primary Responsibilities |
| :--- | :--- | :--- | :--- |
| `aerowall-core` | `lib` | Forbidden (`#![forbid(unsafe_code)]`) | Domain types, ERD v1.3 SQLite persistence, Open-Meteo client, `.awpreset` codec, `ipc` contract |
| `aerowall-win32` | `lib` | Isolated (`// SAFETY:` required) | `Progman`/`WorkerW` strategies, `TaskbarCreated`, multi-monitor DPI, Auto-Pause watchdog, Named Pipe DACL, Single-Instance Mutex, HKCU startup |
| `aerowall-engine` | `bin` | Forbidden (`#![forbid(unsafe_code)]`) | 24/7 daemon, `wgpu`/WGSL renderer, `glyphon` widgets, weather sync scheduler, System Tray Controller (GAP-01) |
| `aerowall-studio` | `bin` | Forbidden (`#![forbid(unsafe_code)]`) | On-demand `egui`/`eframe` Settings Studio, Weather sliders, Preset manager, Transparent Edit Overlay |

## 3. Coding & Engineering Standards
- **Rust Edition:** `2024` (MSRV `1.85`, verified on `rustc 1.100.1`).
- **Error Handling:** `thiserror` in library crates; `anyhow` permitted only at binary entrypoints.
- **Linting:** `cargo clippy --workspace --all-targets -- -D warnings`, with `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`, and `unsafe_op_in_unsafe_fn = "deny"`.
- **Formatting:** `cargo fmt --all -- --check` enforced prior to every commit.
