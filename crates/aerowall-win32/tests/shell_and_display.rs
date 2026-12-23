//! Automated unit and guarded real-Windows integration tests for OS build detection,
//! Single-Instance Mutex, multi-monitor/DPI enumeration, and 24H2+ desktop shell attachment.

#![cfg(windows)]

use std::error::Error;

use aerowall_win32::display::{
    PixelRect, enable_per_monitor_dpi_awareness, enumerate_monitors, virtual_desktop_bounds,
};
use aerowall_win32::memory::{
    query_current_process_handle_count, query_current_process_memory,
    query_current_process_working_set_bytes, trim_current_process_working_set,
};
use aerowall_win32::os_version::{WindowsVersion, query_windows_version};
use aerowall_win32::shell::{
    AttachBackend, DesktopHierarchy, compute_wallpaper_styles, inspect_desktop_hierarchy,
    is_window_valid, register_taskbar_created_message, select_strategy,
};
use aerowall_win32::single_instance::{SingleInstanceAcquisition, SingleInstanceGuard};
use uuid::Uuid;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetParent, GetWindowLongPtrW,
    WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_POPUP, WS_VISIBLE,
};
use windows::core::w;

type TestResult = Result<(), Box<dyn Error>>;

/// RAII guard ensuring our temporary test window is ALWAYS destroyed even on panic.
struct TestWindowGuard {
    hwnd: HWND,
}

impl TestWindowGuard {
    fn create_hidden() -> Result<Self, Box<dyn Error>> {
        // Use built-in "STATIC" window class so no custom WndProc registration is needed.
        // SAFETY: Built-in "STATIC" class is always registered by Win32; creating an
        // unshown 16x16 popup window owned by this process is safe and cleaned up on Drop.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("AeroWall_Phase1_TestWindow"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
        }?;
        Ok(Self { hwnd })
    }

    fn as_isize(&self) -> isize {
        self.hwnd.0 as isize
    }
}

impl Drop for TestWindowGuard {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            // SAFETY: `TestWindowGuard` exclusively owns `self.hwnd`.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

#[test]
fn rtl_get_version_detects_unshimmed_windows_24h2_build() -> TestResult {
    let ver = query_windows_version()?;
    println!(
        "Detected unshimmed WindowsVersion: {}.{}.{} (is_24h2_or_newer={})",
        ver.major,
        ver.minor,
        ver.build,
        ver.is_24h2_or_newer()
    );
    assert_eq!(ver.major, 10);
    assert!(
        ver.build >= 26_100,
        "expected build >= 26100 on 24H2 machine, got {}",
        ver.build
    );
    assert!(ver.is_24h2_or_newer());
    Ok(())
}

#[test]
fn single_instance_mutex_enforces_exclusivity_and_releases_on_drop() -> TestResult {
    let mutex_name = format!(r"Local\AeroWall_Test_Mutex_{}", Uuid::new_v4());

    let first = SingleInstanceGuard::acquire(&mutex_name)?;
    let guard = match first {
        SingleInstanceAcquisition::Acquired(g) => g,
        SingleInstanceAcquisition::AlreadyRunning => {
            return Err("expected first acquire to succeed".into());
        }
    };
    assert_eq!(guard.name(), mutex_name);

    // Second acquire while guard is alive must report AlreadyRunning.
    let second = SingleInstanceGuard::acquire(&mutex_name)?;
    assert!(matches!(second, SingleInstanceAcquisition::AlreadyRunning));

    // Dropping guard must release the mutex cleanly.
    drop(guard);

    let third = SingleInstanceGuard::acquire(&mutex_name)?;
    assert!(matches!(third, SingleInstanceAcquisition::Acquired(_)));
    Ok(())
}

#[test]
fn enumerate_monitors_returns_valid_geometry_dpi_and_core_conversions() -> TestResult {
    let _dpi_enabled = enable_per_monitor_dpi_awareness();
    let mem = query_current_process_memory()?;
    assert!(mem.working_set_bytes > 0, "expected positive working set");
    assert!(
        mem.private_usage_bytes > 0,
        "expected positive private usage"
    );
    let ws_bytes = query_current_process_working_set_bytes()?;
    assert!(ws_bytes > 0, "expected positive process working set bytes");
    let handle_count = query_current_process_handle_count()?;
    assert!(handle_count > 0, "expected positive process handle count");
    trim_current_process_working_set()?;

    let monitors = enumerate_monitors()?;
    assert_ne!(monitors.len(), 0);

    let primary_count = monitors.iter().filter(|m| m.is_primary).count();
    assert_eq!(primary_count, 1, "expected exactly one primary monitor");

    for m in &monitors {
        println!(
            "Monitor: id={} res={}x{} dpi={}x{} scale={:.2} primary={}",
            m.monitor_id,
            m.bounds.width(),
            m.bounds.height(),
            m.dpi_x,
            m.dpi_y,
            m.dpi_scale,
            m.is_primary
        );
        assert!(m.bounds.width() > 0);
        assert!(m.bounds.height() > 0);
        assert!(m.dpi_scale >= 1.0);

        let rect = m.to_monitor_rect();
        assert!(rect.width_px > 0.0);
        assert!(rect.height_px > 0.0);
        assert!(rect.safe_insets.left >= 0.0);
        assert!(rect.safe_insets.top >= 0.0);
        assert!(rect.safe_insets.right >= 0.0);
        assert!(rect.safe_insets.bottom >= 0.0);

        let profile = m.to_monitor_profile(None);
        profile.validate()?;
    }

    let vbounds = virtual_desktop_bounds(&monitors)
        .ok_or("virtual_desktop_bounds returned None for non-empty monitors")?;
    for m in &monitors {
        assert!(vbounds.left <= m.bounds.left);
        assert!(vbounds.top <= m.bounds.top);
        assert!(vbounds.right >= m.bounds.right);
        assert!(vbounds.bottom >= m.bounds.bottom);
    }

    Ok(())
}

#[test]
fn select_strategy_handles_synthetic_legacy_and_24h2_hierarchies() {
    let legacy_os = WindowsVersion {
        major: 10,
        minor: 0,
        build: 19_045,
    };
    let legacy_hierarchy = DesktopHierarchy {
        progman: 0x1000,
        progman_has_noredirection: false,
        shelldll_defview: Some(0x2000),
        shelldll_parent: Some(0x1500),
        raised_child_workerw: None,
        legacy_sibling_workerw: Some(0x3000),
    };
    let legacy_strat = select_strategy(&legacy_os, &legacy_hierarchy);
    assert_eq!(legacy_strat.backend(), AttachBackend::LegacyWorkerW);

    let win11_24h2_os = WindowsVersion {
        major: 10,
        minor: 0,
        build: 26_100,
    };
    let raised_hierarchy = DesktopHierarchy {
        progman: 0x1000,
        progman_has_noredirection: true,
        shelldll_defview: Some(0x2000),
        shelldll_parent: Some(0x1000),
        raised_child_workerw: Some(0x3000),
        legacy_sibling_workerw: None,
    };
    let raised_strat = select_strategy(&win11_24h2_os, &raised_hierarchy);
    assert_eq!(
        raised_strat.backend(),
        AttachBackend::Win11_24H2RaisedDesktop
    );
}

#[test]
fn compute_wallpaper_styles_sets_child_and_24h2_layered_flags() {
    #[allow(clippy::cast_possible_wrap)]
    let winit_default_style = (WS_POPUP.0 | WS_CAPTION.0) as isize;
    #[allow(clippy::cast_possible_wrap)]
    let winit_default_ex = WS_EX_APPWINDOW.0 as isize;

    let (style_24h2, ex_24h2) =
        compute_wallpaper_styles(winit_default_style, winit_default_ex, true);
    #[allow(clippy::cast_possible_wrap)]
    {
        assert_ne!(
            style_24h2 & (WS_CHILD.0 as isize),
            0,
            "WS_CHILD must be set"
        );
        assert_ne!(
            style_24h2 & (WS_VISIBLE.0 as isize),
            0,
            "WS_VISIBLE must be set"
        );
        assert_eq!(
            style_24h2 & (WS_POPUP.0 as isize),
            0,
            "WS_POPUP must be stripped"
        );
        assert_eq!(
            style_24h2 & (WS_CAPTION.0 as isize),
            0,
            "WS_CAPTION must be stripped"
        );
        assert_ne!(
            ex_24h2 & (WS_EX_TOOLWINDOW.0 as isize),
            0,
            "WS_EX_TOOLWINDOW must be set"
        );
        assert_ne!(
            ex_24h2 & (WS_EX_NOACTIVATE.0 as isize),
            0,
            "WS_EX_NOACTIVATE must be set"
        );
        assert_ne!(
            ex_24h2 & (WS_EX_LAYERED.0 as isize),
            0,
            "WS_EX_LAYERED must be set for 24H2 raised desktop"
        );
        assert_eq!(
            ex_24h2 & (WS_EX_APPWINDOW.0 as isize),
            0,
            "WS_EX_APPWINDOW must be stripped"
        );
    }

    let (_, ex_legacy) = compute_wallpaper_styles(winit_default_style, winit_default_ex, false);
    #[allow(clippy::cast_possible_wrap)]
    {
        assert_eq!(
            ex_legacy & (WS_EX_LAYERED.0 as isize),
            0,
            "Legacy WorkerW should not force WS_EX_LAYERED"
        );
    }
}

#[test]
fn live_desktop_inspection_taskbar_msg_and_guarded_attach_detach() -> TestResult {
    let msg_id = register_taskbar_created_message()?;
    assert!(
        (0xC000..=0xFFFF).contains(&msg_id),
        "expected registered message ID in 0xC000..=0xFFFF, got 0x{msg_id:X}"
    );

    let os_ver = query_windows_version()?;
    let hierarchy = inspect_desktop_hierarchy()?;
    let strategy = select_strategy(&os_ver, &hierarchy);

    println!(
        "Live DesktopHierarchy: build={} progman=0x{:X} progman_has_noredirection={} shelldll_defview={:?} shelldll_parent={:?} raised_child_workerw={:?} legacy_sibling_workerw={:?} selected_backend={:?}",
        os_ver.build,
        hierarchy.progman,
        hierarchy.progman_has_noredirection,
        hierarchy.shelldll_defview,
        hierarchy.shelldll_parent,
        hierarchy.raised_child_workerw,
        hierarchy.legacy_sibling_workerw,
        strategy.backend(),
    );

    assert!(is_window_valid(hierarchy.progman));
    assert!(
        hierarchy.shelldll_defview.is_some(),
        "expected SHELLDLL_DefView to be found on running Windows desktop"
    );

    // Guarded live attach/detach on a tiny 16x16 temporary window.
    let test_win = TestWindowGuard::create_hidden()?;
    let state = strategy.attach(
        test_win.as_isize(),
        PixelRect::new(0, 0, 16, 16),
        &hierarchy,
    )?;

    // Ensure detach runs before returning even if an assertion below fails.
    let verify_res = (|| -> TestResult {
        // SAFETY: `test_win.hwnd` is a valid HWND owned by `test_win`.
        let actual_parent = unsafe { GetParent(test_win.hwnd) }?;
        assert_eq!(actual_parent.0 as isize, state.host_parent_hwnd);

        // SAFETY: Reading window style and extended window style on `test_win.hwnd`.
        let style = unsafe { GetWindowLongPtrW(test_win.hwnd, GWL_STYLE) };
        let ex_style = unsafe { GetWindowLongPtrW(test_win.hwnd, GWL_EXSTYLE) };
        #[allow(clippy::cast_possible_wrap)]
        let has_child = (style & (WS_CHILD.0 as isize)) != 0;
        #[allow(clippy::cast_possible_wrap)]
        let has_toolwindow = (ex_style & (WS_EX_TOOLWINDOW.0 as isize)) != 0;
        assert!(has_child, "WS_CHILD must be set for desktop attachment");
        assert!(has_toolwindow, "WS_EX_TOOLWINDOW must be set for EC-01");
        Ok(())
    })();

    let detach_res = strategy.detach(&state);
    drop(test_win);

    verify_res?;
    detach_res?;
    Ok(())
}
