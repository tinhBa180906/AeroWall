//! Multi-monitor and per-monitor DPI enumeration (`FR-SHELL-03`, `TR-03`).

use aerowall_core::layout::{MonitorRect, SafeInsets};
use aerowall_core::models::MonitorProfile;

use crate::error::Win32Result;

/// Enables Per-Monitor V2 DPI awareness for the current process so Windows returns
/// native physical monitor bounds and DPI scaling instead of DPI-virtualized metrics.
///
/// Returns `true` if `SetProcessDpiAwarenessContext` succeeded, or `false` if already
/// configured by the OS/manifest or unsupported.
#[cfg(windows)]
#[must_use]
pub fn enable_per_monitor_dpi_awareness() -> bool {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };

    // SAFETY: `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` is a predefined static
    // pseudo-handle constant; calling `SetProcessDpiAwarenessContext` at startup is safe
    // and returns an error if awareness was already set.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.is_ok()
}

/// Physical screen-space pixel rectangle (`[left, right) x [top, bottom)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    /// Left X coordinate in virtual desktop physical pixels.
    pub left: i32,
    /// Top Y coordinate in virtual desktop physical pixels.
    pub top: i32,
    /// Right X coordinate (exclusive).
    pub right: i32,
    /// Bottom Y coordinate (exclusive).
    pub bottom: i32,
}

impl PixelRect {
    /// Constructs a `PixelRect`.
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Physical width in pixels (clamped to `>= 0`).
    #[must_use]
    pub const fn width(&self) -> i32 {
        let diff = self.right - self.left;
        if diff > 0 { diff } else { 0 }
    }

    /// Physical height in pixels (clamped to `>= 0`).
    #[must_use]
    pub const fn height(&self) -> i32 {
        let diff = self.bottom - self.top;
        if diff > 0 { diff } else { 0 }
    }
}

/// Physical geometry, work area, and per-monitor DPI metadata for one Windows display.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    /// Stable normalized identifier derived from Win32 device name (e.g. `\\.\DISPLAY1`).
    pub monitor_id: String,
    /// Raw Win32 display device name (e.g. `\\.\DISPLAY1`).
    pub device_name: String,
    /// Full physical monitor rectangle.
    pub bounds: PixelRect,
    /// Monitor work area excluding Windows taskbar and docked appbars.
    pub work_area: PixelRect,
    /// Effective horizontal DPI (standard 100% = `96`).
    pub dpi_x: u32,
    /// Effective vertical DPI (standard 100% = `96`).
    pub dpi_y: u32,
    /// Computed DPI scaling factor (`dpi_x as f32 / 96.0`).
    pub dpi_scale: f32,
    /// Whether this monitor is the Windows primary display.
    pub is_primary: bool,
}

impl MonitorInfo {
    /// Converts this monitor into an `aerowall_core::layout::MonitorRect` with exact
    /// taskbar safe insets computed from `bounds` vs `work_area`.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn to_monitor_rect(&self) -> MonitorRect {
        let left = (self.work_area.left - self.bounds.left).max(0) as f32;
        let top = (self.work_area.top - self.bounds.top).max(0) as f32;
        let right = (self.bounds.right - self.work_area.right).max(0) as f32;
        let bottom = (self.bounds.bottom - self.work_area.bottom).max(0) as f32;

        MonitorRect::new(
            self.bounds.width() as f32,
            self.bounds.height() as f32,
            self.dpi_scale,
            SafeInsets::new(left, top, right, bottom),
        )
    }

    /// Converts this monitor into a validated `aerowall_core::models::MonitorProfile`.
    #[must_use]
    pub fn to_monitor_profile(&self, active_preset_id: Option<String>) -> MonitorProfile {
        MonitorProfile {
            monitor_id: self.monitor_id.clone(),
            device_name: self.device_name.clone(),
            resolution: format!("{}x{}", self.bounds.width(), self.bounds.height()),
            dpi_scale: self.dpi_scale,
            active_preset_id,
        }
    }
}

/// Computes the enclosing virtual desktop bounding box across all monitors (for `SPAN` mode).
#[must_use]
pub fn virtual_desktop_bounds(monitors: &[MonitorInfo]) -> Option<PixelRect> {
    let first = monitors.first()?;
    let mut left = first.bounds.left;
    let mut top = first.bounds.top;
    let mut right = first.bounds.right;
    let mut bottom = first.bounds.bottom;

    for m in &monitors[1..] {
        left = left.min(m.bounds.left);
        top = top.min(m.bounds.top);
        right = right.max(m.bounds.right);
        bottom = bottom.max(m.bounds.bottom);
    }

    Some(PixelRect::new(left, top, right, bottom))
}

/// Enumerates all active Windows display monitors along with physical bounds,
/// work area, and per-monitor effective DPI (`MDT_EFFECTIVE_DPI`).
///
/// # Errors
/// Returns [`crate::error::Win32Error::DisplayEnumeration`] if Win32 enumeration fails
/// or returns zero monitors.
#[cfg(windows)]
pub fn enumerate_monitors() -> Win32Result<Vec<MonitorInfo>> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    use crate::error::Win32Error;

    struct EnumState {
        monitors: Vec<MonitorInfo>,
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: `lparam` carries a valid `&mut EnumState` pointer created on the stack
        // of `enumerate_monitors` and alive for the entire synchronous `EnumDisplayMonitors` call.
        let state = unsafe { &mut *(lparam.0 as *mut EnumState) };

        #[allow(clippy::cast_possible_truncation)]
        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
                ..MONITORINFO::default()
            },
            szDevice: [0; 32],
        };

        // SAFETY: `info` has `cbSize` set to `size_of::<MONITORINFOEXW>()`, which is
        // the documented Win32 pattern for passing `MONITORINFOEXW` to `GetMonitorInfoW`.
        let ok = unsafe { GetMonitorInfoW(hmonitor, (&raw mut info).cast::<MONITORINFO>()) };
        if !ok.as_bool() {
            return TRUE;
        }

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        // SAFETY: `hmonitor` is a valid monitor handle provided by `EnumDisplayMonitors`.
        if unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) }
            .is_err()
            || dpi_x == 0
            || dpi_y == 0
        {
            dpi_x = 96;
            dpi_y = 96;
        }

        let nul_pos = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..nul_pos]);
        let monitor_id = if device_name.trim().is_empty() {
            format!("MONITOR_{}", state.monitors.len() + 1)
        } else {
            device_name.trim().to_owned()
        };

        let r = info.monitorInfo.rcMonitor;
        let w = info.monitorInfo.rcWork;
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

        #[allow(clippy::cast_precision_loss)]
        let dpi_scale = dpi_x as f32 / 96.0;

        state.monitors.push(MonitorInfo {
            monitor_id,
            device_name,
            bounds: PixelRect::new(r.left, r.top, r.right, r.bottom),
            work_area: PixelRect::new(w.left, w.top, w.right, w.bottom),
            dpi_x,
            dpi_y,
            dpi_scale,
            is_primary,
        });

        TRUE
    }

    let mut state = EnumState {
        monitors: Vec::new(),
    };
    let state_ptr = (&raw mut state) as isize;

    // SAFETY: `EnumDisplayMonitors` invokes `enum_proc` synchronously on the current
    // thread before returning, so `state` remains valid for the entire callback lifetime.
    let ok =
        unsafe { EnumDisplayMonitors(HDC::default(), None, Some(enum_proc), LPARAM(state_ptr)) };
    if !ok.as_bool() {
        return Err(Win32Error::DisplayEnumeration(
            "EnumDisplayMonitors returned FALSE".to_owned(),
        ));
    }
    if state.monitors.is_empty() {
        return Err(Win32Error::DisplayEnumeration(
            "EnumDisplayMonitors found zero active monitors".to_owned(),
        ));
    }

    Ok(state.monitors)
}
