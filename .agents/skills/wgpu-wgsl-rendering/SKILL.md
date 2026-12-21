---
name: wgpu-wgsl-rendering
description: Guides wgpu + WGSL shader development, instanced particle budgets, glyphon text widgets, HDR/Night Light sRGB surfaces, and performance budgets in aerowall-engine.
---

# AeroWall wgpu & WGSL Rendering Skill

Use this skill when building or optimizing the GPU rendering pipeline, WGSL shaders, widget typography, or frame pacing in `crates/aerowall-engine`.

## 1. Performance & Resource Budgets (`BO-01`, `NFR-PERF-01..05`)
- Working set RAM: `< 40 MB` at 1080p, `< 65 MB` at 4K.
- Active CPU: `< 1.5%`; Active iGPU: `< 5%` at 60 FPS.
- Auto-Paused state: **0% GPU** (halt render pass submissions completely) and `< 0.1%` CPU.
- Manual Override slider response: `< 100 ms` from IPC receipt to rendered frame.
- Avoid per-frame heap allocations; reuse uniform/instance buffers.

## 2. Scene & Shader Requirements (`FR-RENDER-01..03`, `FR-WEATHER-02..04`)
- Procedural FBM clouds and `>= 2,000` instanced rain/snow particles rendered via GPU instancing in WGSL.
- Art Styles: `MINIMAL_ATMOSPHERE` and `PIXEL_ART`.
- Custom Static Background Layer (`CUSTOM_BG`): support `FILL`, `FIT`, and `CENTER` modes (`GAP-03`).
- Dynamic Sunrise/Sunset sky cycle with smooth 2–3s state interpolation between weather states.

## 3. Color Management & Widgets (`EC-03`, `FR-WIDGET-01..03`)
- Configure `wgpu` swapchain surface with sRGB-compatible formats so Windows HDR and Night Light do not wash out or invert colors (`EC-03`).
- Render Clock, Date, and Weather widgets via `glyphon`/`cosmic-text` using normalized coordinates (`pos_x_pct`, `pos_y_pct` in `[0.0, 1.0]`), anchor points, font size `16..=240 pt`, weight, alignment, HEX color, opacity `0.1..=1.0`, and optional drop shadow (`GAP-02`).
