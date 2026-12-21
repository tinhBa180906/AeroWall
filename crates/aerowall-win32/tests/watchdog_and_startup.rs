//! Integration tests for Auto-Pause Watchdog evaluation, live Win32 probes,
//! and isolated UAC-free HKCU Registry startup round-trips (`TASK-3.2`).

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::Path;

use aerowall_core::models::{AutoPauseMode, AutoPauseWhitelistEntry, WhitelistMatchRule};
use aerowall_win32::display::{MonitorInfo, PixelRect};
use aerowall_win32::startup::{
    delete_test_subkey, is_startup_enabled_in_subkey, set_startup_enabled_in_subkey,
};
use aerowall_win32::watchdog::{
    ForegroundWindowSample, is_ignored_system_window, matches_whitelist, query_foreground_window,
    query_power_status, rect_coverage_ratio, should_autopause,
};

fn primary_monitor_1080p() -> MonitorInfo {
    MonitorInfo {
        monitor_id: r"\\.\DISPLAY1".to_owned(),
        device_name: r"\\.\DISPLAY1".to_owned(),
        bounds: PixelRect::new(0, 0, 1920, 1080),
        work_area: PixelRect::new(0, 0, 1920, 1040),
        dpi_x: 96,
        dpi_y: 96,
        dpi_scale: 1.0,
        is_primary: true,
    }
}

fn sample_window(rect: PixelRect) -> ForegroundWindowSample {
    ForegroundWindowSample {
        hwnd: 0x1234,
        pid: 4242,
        class_name: "TestAppClass".to_owned(),
        process_name: Some("game.exe".to_owned()),
        rect,
        is_visible: true,
        is_minimized: false,
        is_maximized: false,
        notification_fullscreen: false,
    }
}

fn wl(process_name: &str, match_rule: WhitelistMatchRule) -> AutoPauseWhitelistEntry {
    AutoPauseWhitelistEntry {
        whitelist_id: 1,
        process_name: process_name.to_owned(),
        match_rule,
        created_at: "2026-01-01T00:00:00Z".to_owned(),
    }
}

#[test]
fn system_window_classes_and_own_pid_are_ignored() {
    assert!(is_ignored_system_window("Progman", 100, 999));
    assert!(is_ignored_system_window("workerw", 100, 999));
    assert!(is_ignored_system_window("Shell_TrayWnd", 100, 999));
    assert!(is_ignored_system_window("Shell_SecondaryTrayWnd", 100, 999));
    assert!(is_ignored_system_window(
        "NotifyIconOverflowWindow",
        100,
        999
    ));
    assert!(is_ignored_system_window("TaskListThumbnailWnd", 100, 999));
    assert!(is_ignored_system_window("MultitaskingViewFrame", 100, 999));
    assert!(is_ignored_system_window("RandomAppClass", 999, 999));
    assert!(!is_ignored_system_window("Chrome_WidgetWin_1", 100, 999));
}

#[test]
fn whitelist_matches_exact_prefix_and_contains_case_insensitively() {
    let entries = vec![
        wl("Spotify.exe", WhitelistMatchRule::Exact),
        wl("discord", WhitelistMatchRule::Prefix),
        wl("overlay", WhitelistMatchRule::Contains),
    ];

    assert!(matches_whitelist("spotify.exe", &entries));
    assert!(matches_whitelist("  SPOTIFY.EXE ", &entries));
    assert!(!matches_whitelist("spotify_helper.exe", &entries));

    assert!(matches_whitelist("DiscordPTB.exe", &entries));
    assert!(matches_whitelist("my_overlay_tool.exe", &entries));
    assert!(!matches_whitelist("valorant.exe", &entries));
}

#[test]
fn should_autopause_handles_fullscreen_borderless_maximized_per_monitor_and_minimized() {
    let mon = primary_monitor_1080p();
    let own_pid = 9999;

    // 1. Borderless fullscreen (>= 95% bounds coverage) triggers Fullscreen mode (EC-02).
    let borderless = sample_window(PixelRect::new(0, 0, 1920, 1080));
    assert!((rect_coverage_ratio(borderless.rect, mon.bounds) - 1.0).abs() < 1e-4);
    assert!(should_autopause(
        &borderless,
        &mon,
        AutoPauseMode::Fullscreen,
        &[],
        own_pid
    ));

    // 2. Whitelisted borderless app does NOT trigger Auto-Pause.
    let whitelist = vec![wl("game.exe", WhitelistMatchRule::Exact)];
    assert!(!should_autopause(
        &borderless,
        &mon,
        AutoPauseMode::Fullscreen,
        &whitelist,
        own_pid
    ));

    // 3. Minimized or invisible windows never trigger Auto-Pause.
    let mut minimized = borderless.clone();
    minimized.is_minimized = true;
    assert!(!should_autopause(
        &minimized,
        &mon,
        AutoPauseMode::Maximized,
        &[],
        own_pid
    ));

    let mut hidden = borderless;
    hidden.is_visible = false;
    assert!(!should_autopause(
        &hidden,
        &mon,
        AutoPauseMode::Maximized,
        &[],
        own_pid
    ));

    // 4. Maximized app covering work_area (1920x1040, ~96.3% of 1080p) vs smaller work_area:
    // Use a monitor with a taller taskbar so bounds coverage < 95% while work_area coverage = 100%.
    let mut tall_taskbar_mon = mon.clone();
    tall_taskbar_mon.work_area = PixelRect::new(0, 0, 1920, 980);
    let mut maximized_app = sample_window(PixelRect::new(0, 0, 1920, 980));
    maximized_app.is_maximized = true;
    assert!(!should_autopause(
        &maximized_app,
        &tall_taskbar_mon,
        AutoPauseMode::Fullscreen,
        &[],
        own_pid
    ));
    assert!(should_autopause(
        &maximized_app,
        &tall_taskbar_mon,
        AutoPauseMode::Maximized,
        &[],
        own_pid
    ));

    // 5. PerMonitor mode ignores a fullscreen window residing on Monitor 2 (X = 1920..3840).
    let mut mon2_fullscreen = sample_window(PixelRect::new(1920, 0, 3840, 1080));
    mon2_fullscreen.notification_fullscreen = true;
    assert!(!should_autopause(
        &mon2_fullscreen,
        &mon,
        AutoPauseMode::PerMonitor,
        &[],
        own_pid
    ));
    assert!(should_autopause(
        &mon2_fullscreen,
        &mon,
        AutoPauseMode::Fullscreen,
        &[],
        own_pid
    ));
}

#[test]
fn live_foreground_window_and_power_status_probes_succeed() {
    let power = query_power_status().expect("GetSystemPowerStatus should succeed on Windows");
    if let Some(pct) = power.battery_percent {
        assert!(pct <= 100);
    }

    let fg = query_foreground_window().expect("query_foreground_window should not fail");
    println!(
        "Live probe: on_battery={}, battery_percent={:?}, fg_present={}",
        power.on_battery,
        power.battery_percent,
        fg.is_some()
    );
}

struct TestSubkeyCleanup(String);

impl Drop for TestSubkeyCleanup {
    fn drop(&mut self) {
        let _ = delete_test_subkey(&self.0);
    }
}

#[test]
fn hkcu_startup_isolated_subkey_round_trip_and_cleanup() {
    let unique = format!("Software\\AeroWall_Test_{}", std::process::id());
    let _cleanup = TestSubkeyCleanup(unique.clone());
    let value_name = "AeroWallTestValue";
    let fake_exe = Path::new(r"C:\Program Files\AeroWall\aerowall-engine.exe");

    // Clean start: key does not exist yet -> false.
    assert!(
        !is_startup_enabled_in_subkey(&unique, value_name)
            .expect("initial query on missing subkey should succeed")
    );

    // Enable -> true.
    set_startup_enabled_in_subkey(&unique, value_name, true, fake_exe)
        .expect("enabling HKCU test startup key should succeed");
    assert!(
        is_startup_enabled_in_subkey(&unique, value_name)
            .expect("query after enable should succeed")
    );

    // Disable -> false (idempotent on second call).
    set_startup_enabled_in_subkey(&unique, value_name, false, fake_exe)
        .expect("disabling HKCU test startup key should succeed");
    assert!(
        !is_startup_enabled_in_subkey(&unique, value_name)
            .expect("query after disable should succeed")
    );
    set_startup_enabled_in_subkey(&unique, value_name, false, fake_exe)
        .expect("idempotent disable should succeed");
}
