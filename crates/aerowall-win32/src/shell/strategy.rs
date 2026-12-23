//! Desktop wallpaper attachment Strategy Pattern (`LegacyWorkerW` vs `Win11_24H2RaisedDesktop`),
//! `Win+D`/`Win+Tab` safe styles (`EC-01`), `TaskbarCreated` (`FR-SHELL-02`), and clean
//! static wallpaper restoration (`FR-SHELL-04`).

use crate::display::PixelRect;
use crate::error::Win32Result;
use crate::os_version::WindowsVersion;
use crate::shell::inspector::DesktopHierarchy;

/// Selected Windows desktop shell attachment backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachBackend {
    /// Windows 10 / Windows 11 pre-24H2 sibling `WorkerW` backend.
    LegacyWorkerW,
    /// Windows 11 24H2+ Raised Desktop (`Progman` parent, Z-ordered directly behind `SHELLDLL_DefView`).
    Win11_24H2RaisedDesktop,
}

/// Record of an active wallpaper window attachment for deterministic cleanup on detach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachedWallpaperState {
    /// Attached wallpaper window `HWND`.
    pub wallpaper_hwnd: isize,
    /// Desktop host parent `HWND` (`Progman` or `WorkerW`).
    pub host_parent_hwnd: isize,
    /// Backend strategy used for this attachment.
    pub backend: AttachBackend,
}

/// Strategy abstraction decoupling wallpaper attachment from Windows shell versions (`FR-SHELL-01`).
pub trait WallpaperAttachStrategy: Send + Sync {
    /// Returns which backend this strategy implements.
    fn backend(&self) -> AttachBackend;

    /// Applies `Win+D`/`Win+Tab` safe styles, parents `wallpaper_hwnd` into the desktop shell,
    /// and positions it at `target_rect` in parent-relative coordinates.
    ///
    /// # Errors
    /// Returns [`crate::error::Win32Error::ShellHierarchy`] or [`crate::error::Win32Error::OsApi`].
    fn attach(
        &self,
        wallpaper_hwnd: isize,
        target_rect: PixelRect,
        hierarchy: &DesktopHierarchy,
    ) -> Win32Result<AttachedWallpaperState>;

    /// Hides and unparents the wallpaper window, then refreshes Windows' static desktop wallpaper
    /// so zero stale frame artifacts remain (`FR-SHELL-04`).
    ///
    /// # Errors
    /// Returns [`crate::error::Win32Error::OsApi`] on Win32 detach failure.
    fn detach(&self, state: &AttachedWallpaperState) -> Win32Result<()>;
}

/// Strategy for Windows 10 and Windows 11 pre-24H2 sibling `WorkerW` desktop hierarchy.
#[derive(Debug, Default, Clone, Copy)]
pub struct LegacyWorkerWStrategy;

/// Strategy for Windows 11 24H2+ Raised Desktop (`Progman` with `WS_EX_NOREDIRECTIONBITMAP`).
#[derive(Debug, Default, Clone, Copy)]
pub struct Win11_24H2RaisedDesktopStrategy;

/// Selects the optimal wallpaper attachment strategy from unshimmed OS build and live hierarchy.
#[must_use]
pub fn select_strategy(
    os_version: &WindowsVersion,
    hierarchy: &DesktopHierarchy,
) -> Box<dyn WallpaperAttachStrategy> {
    let use_24h2 = hierarchy.progman_has_noredirection
        || (os_version.is_24h2_or_newer()
            && hierarchy.legacy_sibling_workerw.is_none()
            && hierarchy.shelldll_parent == Some(hierarchy.progman));

    if use_24h2 {
        Box::new(Win11_24H2RaisedDesktopStrategy)
    } else {
        Box::new(LegacyWorkerWStrategy)
    }
}

/// Pure bitmask calculator for desktop wallpaper window styles (`EC-01` & 24H2 Raised Desktop).
///
/// Strips `WS_POPUP` and window chrome (`WS_CAPTION`, `WS_THICKFRAME`, `WS_BORDER`, etc.),
/// enforces `WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN`, strips `WS_EX_APPWINDOW`,
/// applies `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, and adds `WS_EX_LAYERED` on Windows 11 24H2+.
#[cfg(windows)]
#[must_use]
pub fn compute_wallpaper_styles(
    current_style: isize,
    current_ex_style: isize,
    is_24h2_raised: bool,
) -> (isize, isize) {
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DLGFRAME,
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    #[allow(clippy::cast_possible_wrap)]
    let strip_style = (WS_POPUP.0
        | WS_CAPTION.0
        | WS_BORDER.0
        | WS_DLGFRAME.0
        | WS_THICKFRAME.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0
        | WS_SYSMENU.0) as isize;
    #[allow(clippy::cast_possible_wrap)]
    let add_style = (WS_CHILD.0 | WS_VISIBLE.0 | WS_CLIPSIBLINGS.0 | WS_CLIPCHILDREN.0) as isize;
    let new_style = (current_style & !strip_style) | add_style;

    #[allow(clippy::cast_possible_wrap)]
    let mut add_ex = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
    if is_24h2_raised {
        #[allow(clippy::cast_possible_wrap)]
        {
            add_ex |= WS_EX_LAYERED.0 as isize;
        }
    }
    #[allow(clippy::cast_possible_wrap)]
    let new_ex = (current_ex_style | add_ex) & !(WS_EX_APPWINDOW.0 as isize);

    (new_style, new_ex)
}

#[cfg(windows)]
fn apply_wallpaper_window_styles(hwnd: windows::Win32::Foundation::HWND, is_24h2_raised: bool) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes,
        SetWindowLongPtrW,
    };

    // SAFETY: `hwnd` is a valid caller-owned window handle.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    // SAFETY: `hwnd` is a valid caller-owned window handle.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let (new_style, new_ex) = compute_wallpaper_styles(style, ex_style, is_24h2_raised);

    // SAFETY: Updating extended styles on `hwnd` to survive `Win+D` / `Win+Tab` (`EC-01`)
    // and enable 24H2 `Progman` layered composition when required.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex) };
    // SAFETY: Converting `hwnd` to a borderless `WS_CHILD` before `SetParent`.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, new_style) };

    if is_24h2_raised {
        // SAFETY: `hwnd` has `WS_EX_LAYERED`; setting full opacity (`255`) ensures DWM
        // composites the DXGI flip-model surface cleanly under 24H2 `Progman`.
        let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) };
    }
}

#[cfg(windows)]
fn screen_to_parent_client(
    parent: windows::Win32::Foundation::HWND,
    rect: PixelRect,
) -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;

    let mut pt = POINT {
        x: rect.left,
        y: rect.top,
    };
    // SAFETY: `parent` is a valid host HWND and `pt` is a valid mutable stack `POINT`.
    let _ = unsafe { ScreenToClient(parent, &raw mut pt) };
    (pt.x, pt.y)
}

#[cfg(windows)]
fn detach_common(state: &AttachedWallpaperState) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SetParent, ShowWindow};

    use crate::shell::inspector::isize_to_hwnd;

    let hwnd = isize_to_hwnd(state.wallpaper_hwnd);
    if is_window_valid(state.wallpaper_hwnd) {
        // SAFETY: Hiding and unparenting a valid window handle owned by this process.
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        let _ = unsafe { SetParent(hwnd, HWND::default()) };
    }

    refresh_windows_desktop_wallpaper();
}

#[cfg(windows)]
impl WallpaperAttachStrategy for LegacyWorkerWStrategy {
    fn backend(&self) -> AttachBackend {
        AttachBackend::LegacyWorkerW
    }

    fn attach(
        &self,
        wallpaper_hwnd: isize,
        target_rect: PixelRect,
        hierarchy: &DesktopHierarchy,
    ) -> Win32Result<AttachedWallpaperState> {
        use windows::Win32::UI::WindowsAndMessaging::{
            HWND_TOP, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowPos,
        };

        use crate::error::Win32Error;
        use crate::shell::inspector::isize_to_hwnd;

        let host_raw = hierarchy
            .legacy_sibling_workerw
            .or(hierarchy.raised_child_workerw)
            .ok_or_else(|| {
                Win32Error::ShellHierarchy(
                    "LegacyWorkerWStrategy could not locate a WorkerW host window".to_owned(),
                )
            })?;

        let hwnd = isize_to_hwnd(wallpaper_hwnd);
        let host = isize_to_hwnd(host_raw);

        apply_wallpaper_window_styles(hwnd, false);

        // SAFETY: Both `hwnd` and `host` are valid Win32 HWNDs.
        let _ = unsafe { SetParent(hwnd, host) };

        let (local_x, local_y) = screen_to_parent_client(host, target_rect);
        // SAFETY: Positioning `hwnd` inside `host` at parent-relative client coordinates.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOP,
                local_x,
                local_y,
                target_rect.width(),
                target_rect.height(),
                SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            )
        }
        .map_err(|e| Win32Error::from_windows_err("SetWindowPos(LegacyWorkerW)", &e))?;

        Ok(AttachedWallpaperState {
            wallpaper_hwnd,
            host_parent_hwnd: host_raw,
            backend: AttachBackend::LegacyWorkerW,
        })
    }

    fn detach(&self, state: &AttachedWallpaperState) -> Win32Result<()> {
        detach_common(state);
        Ok(())
    }
}

#[cfg(windows)]
impl WallpaperAttachStrategy for Win11_24H2RaisedDesktopStrategy {
    fn backend(&self) -> AttachBackend {
        AttachBackend::Win11_24H2RaisedDesktop
    }

    fn attach(
        &self,
        wallpaper_hwnd: isize,
        target_rect: PixelRect,
        hierarchy: &DesktopHierarchy,
    ) -> Win32Result<AttachedWallpaperState> {
        use windows::Win32::UI::WindowsAndMessaging::{
            HWND_BOTTOM, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowPos,
        };

        use crate::error::Win32Error;
        use crate::shell::inspector::isize_to_hwnd;

        let progman = isize_to_hwnd(hierarchy.progman);
        let hwnd = isize_to_hwnd(wallpaper_hwnd);

        apply_wallpaper_window_styles(hwnd, true);

        // SAFETY: Parenting `hwnd` directly to `Progman` for Windows 11 24H2+ Raised Desktop.
        let _ = unsafe { SetParent(hwnd, progman) };

        let insert_after = hierarchy
            .shelldll_defview
            .map_or(HWND_BOTTOM, isize_to_hwnd);
        let (local_x, local_y) = screen_to_parent_client(progman, target_rect);

        // SAFETY: Positioning `hwnd` directly behind `SHELLDLL_DefView` so desktop icons remain
        // interactive above the wallpaper while sitting in front of `Progman`'s child `WorkerW`.
        unsafe {
            SetWindowPos(
                hwnd,
                insert_after,
                local_x,
                local_y,
                target_rect.width(),
                target_rect.height(),
                SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            )
        }
        .map_err(|e| Win32Error::from_windows_err("SetWindowPos(Win11_24H2RaisedDesktop)", &e))?;

        Ok(AttachedWallpaperState {
            wallpaper_hwnd,
            host_parent_hwnd: hierarchy.progman,
            backend: AttachBackend::Win11_24H2RaisedDesktop,
        })
    }

    fn detach(&self, state: &AttachedWallpaperState) -> Win32Result<()> {
        detach_common(state);
        Ok(())
    }
}

/// Restores/refreshes the user's static Windows desktop wallpaper after detaching (`FR-SHELL-04`).
///
/// Queries `SPI_GETDESKWALLPAPER` and re-applies it via `SPI_SETDESKWALLPAPER` (`SPIF_SENDCHANGE`),
/// falling back to `RedrawWindow` on `Progman` if the user uses a solid-color desktop background.
#[cfg(windows)]
pub fn refresh_windows_desktop_wallpaper() {
    use std::ffi::c_void;

    use windows::Win32::Graphics::Gdi::{
        RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE,
        SystemParametersInfoW,
    };
    use windows::core::w;

    let mut path_buf = [0_u16; 260];
    #[allow(clippy::cast_possible_truncation)]
    let buf_len = path_buf.len() as u32;

    // SAFETY: `path_buf` has `buf_len` writable UTF-16 code units for `SPI_GETDESKWALLPAPER`.
    let got_path = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf_len,
            Some(path_buf.as_mut_ptr().cast::<c_void>()),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };

    if got_path.is_ok() && path_buf[0] != 0 {
        // SAFETY: `path_buf` is NUL-terminated and valid for the duration of `SPI_SETDESKWALLPAPER`.
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(path_buf.as_mut_ptr().cast::<c_void>()),
                SPIF_SENDCHANGE,
            )
        };
        return;
    }

    // Solid color or slideshow fallback: force `Progman` repaint.
    // SAFETY: `w!("Progman")` is a static UTF-16 string; `RedrawWindow` safely repaints it.
    if let Ok(progman) = unsafe { FindWindowW(w!("Progman"), None) }
        && !progman.0.is_null()
    {
        let _ = unsafe {
            RedrawWindow(
                progman,
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
            )
        };
    }
}

/// Registers the Windows `"TaskbarCreated"` broadcast message ID used to detect
/// `explorer.exe` restarts and auto-reattach within `< 3 s` (`FR-SHELL-02`).
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if `RegisterWindowMessageW` returns `0`.
#[cfg(windows)]
pub fn register_taskbar_created_message() -> Win32Result<u32> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    use windows::core::w;

    use crate::error::Win32Error;

    // SAFETY: `w!("TaskbarCreated")` is a valid static NUL-terminated UTF-16 string.
    let msg_id = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if msg_id == 0 {
        // SAFETY: Read thread-local Win32 error set by `RegisterWindowMessageW`.
        let code = unsafe { GetLastError() }.0;
        return Err(Win32Error::from_win32_code("RegisterWindowMessageW", code));
    }
    Ok(msg_id)
}

/// Returns `true` if `hwnd` currently refers to a live Win32 window (`IsWindow`).
#[cfg(windows)]
#[must_use]
pub fn is_window_valid(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    use crate::shell::inspector::isize_to_hwnd;

    if hwnd == 0 {
        return false;
    }
    // SAFETY: `IsWindow` safely validates any arbitrary `HWND` value without UB.
    unsafe { IsWindow(isize_to_hwnd(hwnd)) }.as_bool()
}
