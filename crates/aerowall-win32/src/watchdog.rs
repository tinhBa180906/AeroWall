//! Auto-Pause foreground window watchdog and battery power status probes
//! (`UC-05`, `FR-SYS-03`, `EC-02`, `TR-04`).
//!
//! Strictly uses read-only Win32 queries (`GetForegroundWindow`, `GetWindowRect`,
//! `PROCESS_QUERY_LIMITED_INFORMATION`, `SHQueryUserNotificationState`, and
//! `GetSystemPowerStatus`) with zero global hooks and zero UAC elevation.

use aerowall_core::models::{AutoPauseMode, AutoPauseWhitelistEntry, WhitelistMatchRule};

use crate::display::{MonitorInfo, PixelRect};

/// Known Windows desktop shell window classes that must never trigger Auto-Pause (`TR-04`).
const IGNORED_SYSTEM_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TaskListThumbnailWnd",
    "MultitaskingViewFrame",
];

/// Minimum monitor bounds coverage ratio (`>= 95%`) to classify a window as Borderless Fullscreen (`EC-02`).
pub const FULLSCREEN_COVERAGE_THRESHOLD: f32 = 0.95;

/// Minimum monitor work-area coverage ratio (`>= 90%`) for maximized window detection.
pub const MAXIMIZED_COVERAGE_THRESHOLD: f32 = 0.90;

/// Snapshot of the current Windows foreground window used for pure Auto-Pause evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ForegroundWindowSample {
    /// Raw Win32 `HWND` value.
    pub hwnd: isize,
    /// Owning process identifier.
    pub pid: u32,
    /// Win32 window class name (e.g. `"Chrome_WidgetWin_1"`).
    pub class_name: String,
    /// Lowercase executable basename if accessible (e.g. `"chrome.exe"`), or `None` for protected processes.
    pub process_name: Option<String>,
    /// Outer window rectangle in physical virtual-desktop coordinates.
    pub rect: PixelRect,
    /// Whether `IsWindowVisible` is true.
    pub is_visible: bool,
    /// Whether `IsIconic` (minimized) is true.
    pub is_minimized: bool,
    /// Whether `IsZoomed` (maximized) is true.
    pub is_maximized: bool,
    /// Whether `SHQueryUserNotificationState` indicates fullscreen / D3D / presentation mode.
    pub notification_fullscreen: bool,
}

/// Laptop / desktop AC & battery power status reported by `GetSystemPowerStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerStatus {
    /// `true` when `ACLineStatus == 0` (running on battery power).
    pub on_battery: bool,
    /// Battery charge percentage (`0..=100`), or `None` when unknown / no battery present.
    pub battery_percent: Option<u8>,
}

/// Returns `true` if the window belongs to `AeroWall` itself or a known Windows desktop shell class (`TR-04`).
#[must_use]
pub fn is_ignored_system_window(class_name: &str, pid: u32, own_pid: u32) -> bool {
    if pid != 0 && pid == own_pid {
        return true;
    }
    let trimmed = class_name.trim();
    IGNORED_SYSTEM_CLASSES
        .iter()
        .any(|ignored| trimmed.eq_ignore_ascii_case(ignored))
}

/// Returns `true` if `process_name` matches any entry in `whitelist` (case-insensitive).
#[must_use]
pub fn matches_whitelist(process_name: &str, entries: &[AutoPauseWhitelistEntry]) -> bool {
    let candidate = process_name.trim().to_ascii_lowercase();
    if candidate.is_empty() {
        return false;
    }

    entries.iter().any(|entry| {
        let pattern = entry.process_name.trim().to_ascii_lowercase();
        if pattern.is_empty() {
            return false;
        }
        match entry.match_rule {
            WhitelistMatchRule::Exact => candidate == pattern,
            WhitelistMatchRule::Prefix => candidate.starts_with(&pattern),
            WhitelistMatchRule::Contains => candidate.contains(&pattern),
        }
    })
}

/// Computes the fraction of `target_rect` covered by `window_rect` in `[0.0, 1.0]`.
///
/// Uses `i64` arithmetic so multi-monitor virtual coordinates never overflow.
#[must_use]
pub fn rect_coverage_ratio(window_rect: PixelRect, target_rect: PixelRect) -> f32 {
    let target_w = i64::from(target_rect.width());
    let target_h = i64::from(target_rect.height());
    let target_area = target_w.saturating_mul(target_h);
    if target_area <= 0 {
        return 0.0;
    }

    let inter_left = i64::from(window_rect.left).max(i64::from(target_rect.left));
    let inter_top = i64::from(window_rect.top).max(i64::from(target_rect.top));
    let inter_right = i64::from(window_rect.right).min(i64::from(target_rect.right));
    let inter_bottom = i64::from(window_rect.bottom).min(i64::from(target_rect.bottom));

    let inter_w = (inter_right - inter_left).max(0);
    let inter_h = (inter_bottom - inter_top).max(0);
    let inter_area = inter_w.saturating_mul(inter_h);

    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let ratio = (inter_area as f64 / target_area as f64) as f32;
    ratio.clamp(0.0, 1.0)
}

/// Pure, deterministic Auto-Pause evaluation rule (`UC-05`, `FR-SYS-03`, `EC-02`).
#[must_use]
pub fn should_autopause(
    sample: &ForegroundWindowSample,
    target_monitor: &MonitorInfo,
    mode: AutoPauseMode,
    whitelist: &[AutoPauseWhitelistEntry],
    own_pid: u32,
) -> bool {
    if !sample.is_visible
        || sample.is_minimized
        || is_ignored_system_window(&sample.class_name, sample.pid, own_pid)
    {
        return false;
    }

    if sample
        .process_name
        .as_deref()
        .is_some_and(|name| matches_whitelist(name, whitelist))
    {
        return false;
    }

    let bounds_coverage = rect_coverage_ratio(sample.rect, target_monitor.bounds);
    let work_coverage = rect_coverage_ratio(sample.rect, target_monitor.work_area);

    match mode {
        AutoPauseMode::Fullscreen => {
            sample.notification_fullscreen || bounds_coverage >= FULLSCREEN_COVERAGE_THRESHOLD
        }
        AutoPauseMode::Maximized => {
            sample.notification_fullscreen
                || bounds_coverage >= FULLSCREEN_COVERAGE_THRESHOLD
                || (sample.is_maximized && work_coverage >= MAXIMIZED_COVERAGE_THRESHOLD)
                || work_coverage >= FULLSCREEN_COVERAGE_THRESHOLD
        }
        AutoPauseMode::PerMonitor => {
            bounds_coverage >= FULLSCREEN_COVERAGE_THRESHOLD
                || (sample.is_maximized && work_coverage >= MAXIMIZED_COVERAGE_THRESHOLD)
        }
    }
}

/// Queries the current Windows foreground window metadata and D3D/fullscreen notification state.
///
/// Returns `Ok(None)` if no foreground window exists or the window closed mid-query.
/// Protected/elevated processes gracefully yield `process_name = None` without failing.
///
/// # Errors
/// Returns [`crate::error::Win32Error`] only on unexpected unrecoverable OS errors.
#[cfg(windows)]
pub fn query_foreground_window() -> crate::error::Win32Result<Option<ForegroundWindowSample>> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        SHQueryUserNotificationState,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, IsZoomed,
    };

    // SAFETY: `GetForegroundWindow` is always safe to call and returns a null HWND when none exists.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return Ok(None);
    }

    // SAFETY: `hwnd` is a non-null window handle; Win32 visibility/state queries tolerate stale handles safely.
    let is_visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    // SAFETY: `IsIconic` safely returns FALSE if `hwnd` is no longer valid.
    let is_minimized = unsafe { IsIconic(hwnd) }.as_bool();
    // SAFETY: `IsZoomed` safely returns FALSE if `hwnd` is no longer valid.
    let is_maximized = unsafe { IsZoomed(hwnd) }.as_bool();

    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid stack-allocated `RECT` passed by mutable pointer.
    if unsafe { GetWindowRect(hwnd, &raw mut rect) }.is_err() {
        return Ok(None);
    }

    let mut class_buf = [0_u16; 256];
    // SAFETY: `class_buf` is a valid writable UTF-16 buffer of length 256.
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let class_name = if class_len > 0 {
        #[allow(clippy::cast_sign_loss)]
        String::from_utf16_lossy(&class_buf[..class_len as usize])
    } else {
        String::new()
    };

    let mut pid: u32 = 0;
    // SAFETY: `pid` is a valid stack-allocated `u32` pointer.
    let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };

    let process_name = if pid != 0 {
        query_process_basename(pid)
    } else {
        None
    };

    // SAFETY: `SHQueryUserNotificationState` takes no pointers and returns a shell enum value.
    let notification_fullscreen = unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| {
        matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        )
    });

    Ok(Some(ForegroundWindowSample {
        hwnd: hwnd.0 as isize,
        pid,
        class_name,
        process_name,
        rect: PixelRect::new(rect.left, rect.top, rect.right, rect.bottom),
        is_visible,
        is_minimized,
        is_maximized,
        notification_fullscreen,
    }))
}

#[cfg(windows)]
fn query_process_basename(pid: u32) -> Option<String> {
    use std::path::Path;

    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    use crate::handle::OwnedHandle;

    // SAFETY: Requesting only `PROCESS_QUERY_LIMITED_INFORMATION` requires no elevation
    // and safely returns `ERROR_ACCESS_DENIED` on protected processes.
    let raw_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: `raw_handle` was returned by a successful `OpenProcess` call and is owned here.
    let handle = unsafe { OwnedHandle::from_raw("OpenProcess", raw_handle) }.ok()?;

    let mut buf = vec![0_u16; 1024];
    #[allow(clippy::cast_possible_truncation)]
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is a valid writable UTF-16 buffer of `len` elements and `handle` is valid.
    unsafe {
        QueryFullProcessImageNameW(
            handle.raw(),
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;

    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full_path)
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
}

/// Queries the current Windows AC/Battery power status via `GetSystemPowerStatus`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if `GetSystemPowerStatus` fails.
#[cfg(windows)]
pub fn query_power_status() -> crate::error::Win32Result<PowerStatus> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    use crate::error::Win32Error;

    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid stack-allocated `SYSTEM_POWER_STATUS` struct.
    unsafe { GetSystemPowerStatus(&raw mut status) }
        .map_err(|err| Win32Error::from_windows_err("GetSystemPowerStatus", &err))?;

    let on_battery = status.ACLineStatus == 0;
    let battery_percent = (status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);

    Ok(PowerStatus {
        on_battery,
        battery_percent,
    })
}
