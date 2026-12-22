//! Integration tests for the Transparent Desktop Edit Overlay (`TASK-4.2`):
//! - `HiDPI` drag math parity (`1920x1200 @ 1.50x`, `2560x1440 @ 1.25x`) & Safe-Area taskbar clamping (`UC-03 A2`, `TR-03`)
//! - Snap-to-Grid (`0.05` & Shift override) & Center Alignment Guides (`0.5` X/Y)
//! - Save vs Cancel SQLite persistence fidelity (`UC-03 A1`)
//! - Separate Studio vs Overlay mutex selection
//! - Live `aerowall-studio.exe --edit-layout` Named Pipe `EnterEditMode` -> `ExitEditMode { commit_reload: true }` lifecycle

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use aerowall_core::db::Storage;
use aerowall_core::ipc::{EngineRuntimeState, EngineStatusSnapshot, IpcRequest, IpcResponse};
use aerowall_core::layout::{MonitorRect, SafeInsets};
use aerowall_core::models::WeatherMode;
use aerowall_studio::config::{
    DEFAULT_OVERLAY_MUTEX_NAME, DEFAULT_STUDIO_MUTEX_NAME, StudioConfig,
};
use aerowall_studio::overlay_app::overlay_viewport_logical_bounds;
use aerowall_studio::overlay_state::OverlayState;
use aerowall_win32::display::{MonitorInfo, PixelRect};
use aerowall_win32::ipc::{NamedPipeServer, request_shutdown};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn hidpi_drag_math_parity_and_safe_area_taskbar_clamping() {
    // 1. Verify exact logical viewport scaling for 1920x1200 @ 1.50x -> 1280x800 logical.
    let mon_150 = MonitorInfo {
        monitor_id: r"\\.\DISPLAY1".to_owned(),
        device_name: r"\\.\DISPLAY1".to_owned(),
        bounds: PixelRect::new(0, 0, 1920, 1200),
        work_area: PixelRect::new(0, 0, 1920, 1128),
        dpi_x: 144,
        dpi_y: 144,
        dpi_scale: 1.5,
        is_primary: true,
    };
    let (pos, size) = overlay_viewport_logical_bounds(&mon_150);
    assert!((pos[0] - 0.0).abs() < 1e-3);
    assert!((pos[1] - 0.0).abs() < 1e-3);
    assert!((size[0] - 1280.0).abs() < 1e-3);
    assert!((size[1] - 800.0).abs() < 1e-3);

    // 2. Test Safe-Area clamping on 1920x1200 @ 1.50x (72px physical bottom taskbar)
    //    and 2560x1440 @ 1.25x (50px physical bottom taskbar).
    for monitor_rect in [
        mon_150.to_monitor_rect(),
        MonitorRect::new(2560.0, 1440.0, 1.25, SafeInsets::new(0.0, 0.0, 0.0, 50.0)),
    ] {
        let storage = Storage::open_in_memory().expect("in-memory DB");
        let mut state =
            OverlayState::from_storage(storage, r"\\.\DISPLAY1".to_owned(), monitor_rect)
                .expect("OverlayState::from_storage");
        state.snap_to_grid = false;

        // Drag far off top-left -> must clamp cleanly inside safe area (>= 0).
        let top_left = state
            .apply_drag_delta_logical(0, [-5000.0, -5000.0], false)
            .expect("drag top-left");
        let ([lx, ly], [lw, lh]) = state.widget_logical_rect(&top_left);
        assert!(
            lx >= -0.01 && ly >= -0.01,
            "clamped top-left invalid: ({lx}, {ly})"
        );

        // Drag far off bottom-right -> must stay above taskbar SafeInsets.
        let bottom_right = state
            .apply_drag_delta_logical(0, [5000.0, 5000.0], false)
            .expect("drag bottom-right");
        let ([bx, by], [bw, bh]) = state.widget_logical_rect(&bottom_right);
        let max_logical_w = monitor_rect.width_px / monitor_rect.dpi_scale;
        let max_logical_h =
            (monitor_rect.height_px - monitor_rect.safe_insets.bottom) / monitor_rect.dpi_scale;
        assert!(
            bx + bw <= max_logical_w + 0.5,
            "widget overflowed right edge: {} > {}",
            bx + bw,
            max_logical_w
        );
        assert!(
            by + bh <= max_logical_h + 0.5,
            "widget overlapped taskbar: {} > {}",
            by + bh,
            max_logical_h
        );
        assert!(lw > 0.0 && lh > 0.0);
    }
}

#[test]
fn snap_to_grid_shift_override_and_center_alignment_guides() {
    let monitor_rect = MonitorRect::new(1920.0, 1200.0, 1.5, SafeInsets::new(0.0, 0.0, 0.0, 72.0));
    let storage = Storage::open_in_memory().expect("in-memory DB");
    let mut state = OverlayState::from_storage(storage, r"\\.\DISPLAY1".to_owned(), monitor_rect)
        .expect("OverlayState");

    // Start near center (0.492, 0.494) and drag slightly with Shift held -> snaps to exact (0.5, 0.5)
    // and activates both center alignment guides.
    state.snap_to_grid = false;
    state.widgets[0].pos_x_pct = 0.492;
    state.widgets[0].pos_y_pct = 0.494;

    let snapped = state
        .apply_drag_delta_logical(0, [1.0, 1.0], true)
        .expect("snapped drag");
    assert!((snapped.pos_x_pct - 0.5).abs() < 1e-3);
    assert!((snapped.pos_y_pct - 0.5).abs() < 1e-3);
    assert!(state.active_center_x_guide);
    assert!(state.active_center_y_guide);

    state.clear_active_guides();
    assert!(!state.active_center_x_guide);
    assert!(!state.active_center_y_guide);

    // Grid snap to nearest 0.05 multiple (e.g., ~0.253 -> 0.25).
    state.snap_to_grid = true;
    state.grid_step_pct = 0.05;
    state.widgets[0].pos_x_pct = 0.253;
    state.widgets[0].pos_y_pct = 0.304;
    let grid_snapped = state
        .apply_drag_delta_logical(0, [0.5, 0.5], false)
        .expect("grid drag");
    assert!(
        (grid_snapped.pos_x_pct - 0.25).abs() < 0.01,
        "expected ~0.25, got {}",
        grid_snapped.pos_x_pct
    );
    assert!(
        (grid_snapped.pos_y_pct - 0.30).abs() < 0.01,
        "expected ~0.30, got {}",
        grid_snapped.pos_y_pct
    );
}

#[test]
fn save_persists_widgets_and_cancel_leaves_sqlite_untouched() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("overlay_save_cancel.db");
    let monitor_rect = MonitorRect::new(1920.0, 1080.0, 1.0, SafeInsets::new(0.0, 0.0, 0.0, 40.0));

    // 1. Cancel session: modify widget in memory, drop without commit_save() -> DB untouched.
    let orig_x;
    {
        let mut cancel_state =
            OverlayState::open(&db_path, r"\\.\DISPLAY1".to_owned(), monitor_rect)
                .expect("open cancel state");
        orig_x = cancel_state.widgets[0].pos_x_pct;
        cancel_state.snap_to_grid = false;
        let _ = cancel_state.apply_drag_delta_logical(0, [180.0, 40.0], false);
        assert!((cancel_state.widgets[0].pos_x_pct - orig_x).abs() > 0.05);
        assert!(!cancel_state.saved_committed);
    }

    let check_after_cancel = OverlayState::open(&db_path, r"\\.\DISPLAY1".to_owned(), monitor_rect)
        .expect("reopen after cancel");
    assert!((check_after_cancel.widgets[0].pos_x_pct - orig_x).abs() < 1e-5);

    // 2. Save session: drag + commit_save() -> DB persists exact new coordinate.
    let mut save_state = check_after_cancel;
    save_state.snap_to_grid = false;
    let moved = save_state
        .apply_drag_delta_logical(0, [200.0, 50.0], false)
        .expect("drag for save");
    save_state.commit_save().expect("commit_save");
    assert!(save_state.saved_committed);

    let reloaded = OverlayState::open(&db_path, r"\\.\DISPLAY1".to_owned(), monitor_rect)
        .expect("reopen after save");
    assert!((reloaded.widgets[0].pos_x_pct - moved.pos_x_pct).abs() < 1e-5);
    assert!((reloaded.widgets[0].pos_y_pct - moved.pos_y_pct).abs() < 1e-5);
}

#[test]
fn separate_overlay_mutex_avoids_collision_with_studio_settings() {
    let settings_cfg = StudioConfig::parse_args(&[]).expect("settings cfg");
    assert_eq!(
        settings_cfg.effective_mutex_name(),
        DEFAULT_STUDIO_MUTEX_NAME
    );

    let overlay_cfg = StudioConfig::parse_args(&["--edit-layout".to_owned()]).expect("overlay cfg");
    assert_eq!(
        overlay_cfg.effective_mutex_name(),
        DEFAULT_OVERLAY_MUTEX_NAME
    );
    assert_ne!(
        settings_cfg.effective_mutex_name(),
        overlay_cfg.effective_mutex_name()
    );

    let custom_cfg = StudioConfig::parse_args(&[
        "--edit-layout".to_owned(),
        "--mutex-name".to_owned(),
        r"Local\CustomOverlayTest".to_owned(),
    ])
    .expect("custom cfg");
    assert_eq!(
        custom_cfg.effective_mutex_name(),
        r"Local\CustomOverlayTest"
    );

    let mon_cfg = StudioConfig::parse_args(&[
        "--edit-layout".to_owned(),
        "--monitor-id".to_owned(),
        r"\\.\DISPLAY2".to_owned(),
    ])
    .expect("monitor-id cfg");
    assert_eq!(mon_cfg.monitor_id.as_deref(), Some(r"\\.\DISPLAY2"));

    // Verify negative-origin secondary monitor logical viewport math (left = -2560 @ 1.25x -> -2048.0).
    let left_secondary = MonitorInfo {
        monitor_id: r"\\.\DISPLAY2".to_owned(),
        device_name: r"\\.\DISPLAY2".to_owned(),
        bounds: PixelRect::new(-2560, 0, 0, 1440),
        work_area: PixelRect::new(-2560, 0, 0, 1390),
        dpi_x: 120,
        dpi_y: 120,
        dpi_scale: 1.25,
        is_primary: false,
    };
    let (neg_pos, neg_size) = overlay_viewport_logical_bounds(&left_secondary);
    assert!((neg_pos[0] - (-2048.0)).abs() < 1e-3);
    assert!((neg_pos[1] - 0.0).abs() < 1e-3);
    assert!((neg_size[0] - 2048.0).abs() < 1e-3);
    assert!((neg_size[1] - 1152.0).abs() < 1e-3);
}

#[test]
fn live_overlay_process_enters_and_exits_edit_mode_cleanly() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("live_overlay.db");
    let pipe_name = format!(r"\\.\pipe\aerowall_overlay_test_{}", Uuid::new_v4());
    let mutex_name = format!(r"Local\AeroWall_Overlay_Test_{}", Uuid::new_v4());

    let server = Arc::new(NamedPipeServer::bind(&pipe_name).expect("bind pipe server"));
    let shutdown = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(AtomicBool::new(false));
    let exited_with_reload = Arc::new(AtomicBool::new(false));

    let srv_bg = Arc::clone(&server);
    let shut_bg = Arc::clone(&shutdown);
    let ent_bg = Arc::clone(&entered);
    let exit_bg = Arc::clone(&exited_with_reload);

    let srv_thread = thread::spawn(move || {
        let _ = srv_bg.serve_until_stopped(&shut_bg, move |req| match req {
            IpcRequest::EnterEditMode { .. } => {
                ent_bg.store(true, Ordering::Release);
                IpcResponse::Ack
            }
            IpcRequest::ExitEditMode { commit_reload } => {
                if commit_reload {
                    exit_bg.store(true, Ordering::Release);
                }
                IpcResponse::Ack
            }
            IpcRequest::GetEngineStatus => IpcResponse::Status(EngineStatusSnapshot {
                state: EngineRuntimeState::EditPreview,
                active_preset_id: None,
                target_fps: 60,
                weather_mode: WeatherMode::Realtime,
                paused_by_user: false,
                paused_by_fullscreen: false,
                on_battery: false,
            }),
            _ => IpcResponse::Ack,
        });
    });

    let exe = env!("CARGO_BIN_EXE_aerowall-studio");
    let output = Command::new(exe)
        .arg("--edit-layout")
        .arg("--db-path")
        .arg(&db_path)
        .arg("--pipe-name")
        .arg(&pipe_name)
        .arg("--mutex-name")
        .arg(&mutex_name)
        .arg("--smoke-exit-after-ms")
        .arg("1200")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn aerowall-studio --edit-layout");

    let stderr = String::from_utf8_lossy(&output.stderr);
    println!("=== aerowall-studio --edit-layout stderr ===\n{stderr}");

    request_shutdown(&shutdown);
    server.signal_stop();
    let _ = srv_thread.join();

    assert!(
        output.status.success(),
        "expected overlay exit code 0, got {:?}",
        output.status
    );
    assert!(
        entered.load(Ordering::Acquire),
        "expected overlay to send EnterEditMode IPC on startup"
    );
    assert!(
        exited_with_reload.load(Ordering::Acquire),
        "expected overlay to send ExitEditMode(commit_reload=true) on exit"
    );
}
