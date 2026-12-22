//! Integration tests for `TASK-5.1` engine multi-monitor features:
//! - `ClockShiftDetector` (`EC-04` timezone offset change & wall-clock jump)
//! - `AutoPauseMode::PerMonitor` isolation & scoped `EditPreview` immunity
//! - `sync_monitors_to_db` & per-monitor preset assignment persistence

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::HashSet;
use std::time::{Duration, Instant};

use aerowall_core::db::Storage;
use aerowall_core::models::AutoPauseMode;
use aerowall_engine::state::EngineState;
use aerowall_engine::time_guard::{ClockShiftDetector, ClockShiftEvent};
use aerowall_win32::display::{MonitorInfo, PixelRect};
use tempfile::tempdir;

#[test]
fn clock_shift_detector_catches_timezone_change_and_wall_clock_jump() {
    let t0 = Instant::now();
    let base_utc = 1_760_000_000_i64;
    let mut detector = ClockShiftDetector::with_initial(7 * 3600, base_utc, t0);

    // Normal monotonic progression (+5s mono, +5s UTC, same +7h offset) -> None.
    assert_eq!(
        detector.check_at(7 * 3600, base_utc + 5, t0 + Duration::from_secs(5)),
        None
    );

    // Timezone offset change (+7h -> +9h, e.g. travel / DST / manual TZ change) -> TimezoneOffsetChanged.
    assert_eq!(
        detector.check_at(9 * 3600, base_utc + 10, t0 + Duration::from_secs(10)),
        Some(ClockShiftEvent::TimezoneOffsetChanged {
            old_offset_secs: 7 * 3600,
            new_offset_secs: 9 * 3600,
        })
    );

    // Sudden wall-clock jump (+120s UTC while only +2s monotonic elapsed) -> WallClockJumped.
    assert_eq!(
        detector.check_at(9 * 3600, base_utc + 130, t0 + Duration::from_secs(12)),
        Some(ClockShiftEvent::WallClockJumped { drift_secs: 118 })
    );
}

#[test]
fn per_monitor_autopause_isolates_covered_display_and_honors_scoped_edit_preview() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("per_monitor_pause.db");
    let mut state = EngineState::load_from_db(db_path, None).expect("load_from_db");
    state.settings.autopause_mode = AutoPauseMode::PerMonitor;

    let mon1 = vec![r"\\.\DISPLAY1".to_owned()];
    let mon2 = vec![r"\\.\DISPLAY2".to_owned()];

    // Monitor 2 is covered by a fullscreen app; Monitor 1 is uncovered.
    let mut paused = HashSet::new();
    paused.insert(r"\\.\DISPLAY2".to_owned());
    assert!(state.apply_watchdog_status_multi(false, paused, false));

    assert!(!state.is_surface_paused(&mon1));
    assert!(state.is_surface_paused(&mon2));

    // Scoped EditPreview on Monitor 2 makes Monitor 2 immune to Auto-Pause while editing.
    state.enter_edit_mode_for_monitor(Some(r"\\.\DISPLAY2".to_owned()));
    assert!(!state.is_surface_paused(&mon2));
    assert!(!state.is_surface_paused(&mon1));

    // Exiting EditPreview restores Monitor 2 pause.
    state.exit_edit_mode(false).expect("exit_edit_mode");
    assert!(state.is_surface_paused(&mon2));
    assert!(!state.is_surface_paused(&mon1));
}

#[test]
fn sync_monitors_to_db_persists_profiles_and_preserves_assigned_presets() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("sync_monitors.db");
    let mut state = EngineState::load_from_db(db_path.clone(), None).expect("load_from_db");

    let monitors = vec![
        MonitorInfo {
            monitor_id: r"\\.\DISPLAY1".to_owned(),
            device_name: r"\\.\DISPLAY1".to_owned(),
            bounds: PixelRect::new(0, 0, 1920, 1200),
            work_area: PixelRect::new(0, 0, 1920, 1128),
            dpi_x: 144,
            dpi_y: 144,
            dpi_scale: 1.5,
            is_primary: true,
        },
        MonitorInfo {
            monitor_id: r"\\.\DISPLAY2".to_owned(),
            device_name: r"\\.\DISPLAY2".to_owned(),
            bounds: PixelRect::new(-2560, 0, 0, 1440),
            work_area: PixelRect::new(-2560, 0, 0, 1400),
            dpi_x: 96,
            dpi_y: 96,
            dpi_scale: 1.0,
            is_primary: false,
        },
    ];

    state.sync_monitors_to_db(&monitors);
    assert_eq!(state.monitor_profiles.len(), 2);

    let default_preset_id = state.active_bundle.preset.preset_id.clone();
    state
        .switch_preset_for_target(&default_preset_id, Some(r"\\.\DISPLAY2"))
        .expect("switch_preset_for_target");

    // Re-syncing monitors must preserve the assigned preset ID on DISPLAY2.
    state.sync_monitors_to_db(&monitors);
    let storage = Storage::open(&db_path).expect("reopen storage");
    let profiles = storage
        .list_monitor_profiles()
        .expect("list_monitor_profiles");
    let mon2 = profiles
        .iter()
        .find(|p| p.monitor_id == r"\\.\DISPLAY2")
        .expect("DISPLAY2 profile");
    assert_eq!(
        mon2.active_preset_id.as_deref(),
        Some(default_preset_id.as_str())
    );
}
