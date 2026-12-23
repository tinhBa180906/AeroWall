//! Unit & integration tests for Phase 3.2 engine state machine (`EcoMode`, `EditPreview`
//! immunity, `Paused`), procedural 32x32 tray icon, menu ID routing, and `--no-tray` flag.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use aerowall_core::ipc::EngineRuntimeState;
use aerowall_engine::config::EngineConfig;
use aerowall_engine::renderer::{PARTICLE_COUNT, active_particle_instance_count_scaled};
use aerowall_engine::state::EngineState;
use aerowall_engine::tray::{TRAY_ICON_SIZE, TrayAction, generate_tray_icon_rgba, parse_menu_id};
use tempfile::tempdir;

#[test]
fn engine_state_machine_active_eco_paused_and_edit_preview_immunity() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("aerowall_state_test.db");

    let mut state = EngineState::load_from_db(db_path, None).expect("load_from_db");
    state.settings.fps_limit = 60;
    state.settings.battery_eco_mode = true;
    state.recompute_runtime_state();

    // 1. ActiveRender on AC power.
    assert_eq!(state.runtime_state, EngineRuntimeState::ActiveRender);
    assert_eq!(state.effective_target_fps(), 60);
    assert!((state.particle_density_scale() - 1.0).abs() < 1e-6);
    assert_eq!(
        active_particle_instance_count_scaled(1.0, 0.0, state.particle_density_scale()),
        PARTICLE_COUNT
    );

    // 2. EcoMode on battery: caps FPS to min(fps_limit, 30) and reduces particles by 40% (0.60x).
    assert!(state.apply_watchdog_status(false, true));
    assert_eq!(state.runtime_state, EngineRuntimeState::EcoMode);
    assert_eq!(state.effective_target_fps(), 30);
    assert!((state.particle_density_scale() - 0.60).abs() < 1e-6);
    assert_eq!(
        active_particle_instance_count_scaled(1.0, 0.0, state.particle_density_scale()),
        1_440
    );

    // Repeated identical watchdog status reports `false` (no redundant EventLoop wakeups).
    assert!(!state.apply_watchdog_status(false, true));

    // 3. Fullscreen Auto-Pause transitions cleanly to Paused (0 FPS).
    assert!(state.apply_watchdog_status(true, true));
    assert_eq!(state.runtime_state, EngineRuntimeState::Paused);
    assert!(state.is_paused());
    assert_eq!(state.effective_target_fps(), 0);

    // 4. EditPreview immunity: overrides paused_by_fullscreen so overlay previews stay live.
    state.enter_edit_mode();
    assert_eq!(state.runtime_state, EngineRuntimeState::EditPreview);
    assert!(!state.is_paused());
    assert!(!state.apply_watchdog_status(true, true));
    assert_eq!(state.runtime_state, EngineRuntimeState::EditPreview);

    // Explicit user pause still pauses even during EditPreview.
    state.set_user_paused(true);
    assert_eq!(state.runtime_state, EngineRuntimeState::Paused);
    state.set_user_paused(false);
    assert_eq!(state.runtime_state, EngineRuntimeState::EditPreview);

    // Exiting EditPreview restores Paused while fullscreen app is still active.
    state.exit_edit_mode(false).expect("exit_edit_mode");
    assert_eq!(state.runtime_state, EngineRuntimeState::Paused);

    // Clearing fullscreen + returning to AC restores ActiveRender.
    assert!(state.apply_watchdog_status(false, false));
    assert_eq!(state.runtime_state, EngineRuntimeState::ActiveRender);
    assert_eq!(state.effective_target_fps(), 60);
}

#[test]
fn procedural_tray_icon_rgba_and_menu_id_parsing() {
    let rgba = generate_tray_icon_rgba();
    let expected_len = (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize;
    assert_eq!(rgba.len(), expected_len);

    // Corner (0, 0) should be fully transparent outside circular badge.
    assert_eq!(rgba[3], 0);
    // Center pixel (16, 16) should be fully opaque.
    let center_idx = ((16 * TRAY_ICON_SIZE + 16) * 4) as usize;
    assert_eq!(rgba[center_idx + 3], 255);

    assert_eq!(
        parse_menu_id("aerowall.open_studio"),
        Some(TrayAction::OpenStudio)
    );
    assert_eq!(
        parse_menu_id("aerowall.edit_layout"),
        Some(TrayAction::EditLayout)
    );
    assert_eq!(
        parse_menu_id("aerowall.toggle_widgets"),
        Some(TrayAction::ToggleWidgetsVisibility)
    );
    assert_eq!(
        parse_menu_id("aerowall.toggle_pause"),
        Some(TrayAction::TogglePause)
    );
    assert_eq!(
        parse_menu_id("aerowall.toggle_startup"),
        Some(TrayAction::ToggleStartup)
    );
    assert_eq!(parse_menu_id("aerowall.quit"), Some(TrayAction::Quit));
    assert_eq!(
        parse_menu_id("aerowall.preset:abc-123"),
        Some(TrayAction::SwitchPreset("abc-123".to_owned()))
    );
    assert_eq!(parse_menu_id("aerowall.preset:"), None);
    assert_eq!(parse_menu_id("unknown.item"), None);
}

#[test]
fn config_parses_no_tray_flag() {
    let default_cfg = EngineConfig::parse_args(&[]).expect("default args");
    assert!(!default_cfg.no_tray);

    let args = vec!["--no-tray".to_owned()];
    let no_tray_cfg = EngineConfig::parse_args(&args).expect("--no-tray");
    assert!(no_tray_cfg.no_tray);
}

#[test]
fn toggle_all_widgets_visibility_persists_to_sqlite_and_toggles_cleanly() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("tray_toggle.db");
    let mut state = EngineState::load_from_db(db_path.clone(), None).expect("load state");

    assert!(state.any_widget_enabled());
    let rev_before = state.widget_revision;

    // 1. Toggle OFF: all widgets disabled and persisted to SQLite.
    let visible_after_hide = state.toggle_all_widgets_visibility().expect("hide widgets");
    assert!(!visible_after_hide);
    assert!(!state.any_widget_enabled());
    assert!(state.widget_revision > rev_before);

    // Verify persistence across fresh reload from SQLite.
    let reloaded_hidden = EngineState::load_from_db(db_path.clone(), None).expect("reload hidden");
    assert!(!reloaded_hidden.any_widget_enabled());

    // 2. Toggle ON: all widgets re-enabled and persisted.
    let visible_after_show = state.toggle_all_widgets_visibility().expect("show widgets");
    assert!(visible_after_show);
    assert!(state.any_widget_enabled());

    let reloaded_shown = EngineState::load_from_db(db_path, None).expect("reload shown");
    assert!(reloaded_shown.any_widget_enabled());
}
