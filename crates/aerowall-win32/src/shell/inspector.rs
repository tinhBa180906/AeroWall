//! Live Windows desktop shell window hierarchy inspection (`Progman` / `SHELLDLL_DefView` / `WorkerW`).

use crate::error::Win32Result;

/// Snapshot of the live Windows desktop shell window hierarchy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopHierarchy {
    /// Raw `HWND` value of `Progman`.
    pub progman: isize,
    /// `true` when `Progman` carries `WS_EX_NOREDIRECTIONBITMAP` (Windows 11 24H2+ Raised Desktop).
    pub progman_has_noredirection: bool,
    /// Raw `HWND` of `SHELLDLL_DefView` (host of desktop icons), if located.
    pub shelldll_defview: Option<isize>,
    /// Immediate parent `HWND` owning `SHELLDLL_DefView` (`Progman` on 24H2+, or a `WorkerW` on legacy).
    pub shelldll_parent: Option<isize>,
    /// Child `WorkerW` directly under `Progman` (present in Windows 11 24H2+ Raised Desktop).
    pub raised_child_workerw: Option<isize>,
    /// Top-level sibling `WorkerW` immediately following the window owning `SHELLDLL_DefView` (Win10 / pre-24H2).
    pub legacy_sibling_workerw: Option<isize>,
}

#[cfg(windows)]
pub(crate) fn hwnd_to_isize(hwnd: windows::Win32::Foundation::HWND) -> isize {
    hwnd.0 as isize
}

#[cfg(windows)]
pub(crate) fn isize_to_hwnd(raw: isize) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(raw as *mut std::ffi::c_void)
}

/// Sends undocumented message `0x052C` to `Progman` via `SendMessageTimeoutW` (`1000 ms`)
/// to ensure Windows initializes its desktop `WorkerW` layer without hanging.
#[cfg(windows)]
pub fn spawn_workerw_via_progman(progman: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SMTO_NORMAL, SendMessageTimeoutW};

    const WM_SPAWN_WORKERW: u32 = 0x052C;

    let mut result: usize = 0;
    // SAFETY: `progman` is a valid top-level shell window; `SendMessageTimeoutW`
    // bounds execution to 1000ms so a busy shell cannot deadlock AeroWall.
    let res = unsafe {
        SendMessageTimeoutW(
            progman,
            WM_SPAWN_WORKERW,
            WPARAM(0xD),
            LPARAM(0x1),
            SMTO_NORMAL,
            1000,
            Some(&raw mut result),
        )
    };

    if res.0 == 0 {
        let mut fallback_res: usize = 0;
        // SAFETY: Fallback legacy parameter pair `(0, 0)` with 1000ms timeout.
        let _ = unsafe {
            SendMessageTimeoutW(
                progman,
                WM_SPAWN_WORKERW,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                1000,
                Some(&raw mut fallback_res),
            )
        };
    }
}

/// Inspects the running Windows desktop shell window tree (`Progman`, `SHELLDLL_DefView`,
/// `WS_EX_NOREDIRECTIONBITMAP`, raised child `WorkerW`, and legacy sibling `WorkerW`).
///
/// # Errors
/// Returns [`crate::error::Win32Error::ShellHierarchy`] if `Progman` cannot be found.
#[cfg(windows)]
pub fn inspect_desktop_hierarchy() -> Win32Result<DesktopHierarchy> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GetWindowLongPtrW,
        WS_EX_NOREDIRECTIONBITMAP,
    };
    use windows::core::w;

    use crate::error::Win32Error;

    struct EnumCtx {
        defview: Option<HWND>,
        parent: Option<HWND>,
        sibling_workerw: Option<HWND>,
    }

    unsafe extern "system" fn find_defview_proc(top_hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to `EnumCtx` alive on `inspect_desktop_hierarchy`'s stack.
        let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };

        // SAFETY: `top_hwnd` is a valid top-level HWND provided by `EnumWindows`.
        if let Ok(defview) =
            unsafe { FindWindowExW(top_hwnd, HWND::default(), w!("SHELLDLL_DefView"), None) }
            && !defview.0.is_null()
        {
            ctx.defview = Some(defview);
            ctx.parent = Some(top_hwnd);

            // Legacy WorkerW is the top-level WorkerW immediately after `top_hwnd` in Z-order.
            // SAFETY: Searching top-level desktop children starting after `top_hwnd`.
            if let Ok(workerw) =
                unsafe { FindWindowExW(HWND::default(), top_hwnd, w!("WorkerW"), None) }
                && !workerw.0.is_null()
            {
                ctx.sibling_workerw = Some(workerw);
            }
            return BOOL(0); // Stop enumeration once found.
        }

        TRUE
    }

    // SAFETY: `w!("Progman")` is a valid static NUL-terminated UTF-16 class name.
    let progman = unsafe { FindWindowW(w!("Progman"), None) }
        .map_err(|e| Win32Error::ShellHierarchy(format!("failed to locate Progman window: {e}")))?;
    if progman.0.is_null() {
        return Err(Win32Error::ShellHierarchy(
            "FindWindowW(Progman) returned null HWND".to_owned(),
        ));
    }

    spawn_workerw_via_progman(progman);

    // SAFETY: `progman` is a valid HWND returned by `FindWindowW`.
    let ex_style = unsafe { GetWindowLongPtrW(progman, GWL_EXSTYLE) };
    #[allow(clippy::cast_possible_wrap)]
    let progman_has_noredirection = (ex_style & (WS_EX_NOREDIRECTIONBITMAP.0 as isize)) != 0;

    // 1. Check direct children of `Progman` (Windows 11 24H2+ Raised Desktop and clean Win10).
    // SAFETY: `progman` is valid; class names are static NUL-terminated UTF-16 strings.
    let direct_defview =
        unsafe { FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), None) }
            .ok()
            .filter(|h| !h.0.is_null());

    // SAFETY: `progman` is valid; searching for direct child `WorkerW`.
    let raised_child_workerw =
        unsafe { FindWindowExW(progman, HWND::default(), w!("WorkerW"), None) }
            .ok()
            .filter(|h| !h.0.is_null())
            .map(hwnd_to_isize);

    let mut shelldll_defview = direct_defview.map(hwnd_to_isize);
    let mut shelldll_parent = direct_defview.map(|_| hwnd_to_isize(progman));
    let mut legacy_sibling_workerw: Option<isize> = None;

    // 2. Enumerate top-level windows to locate `SHELLDLL_DefView` under a `WorkerW`
    //    (legacy Win10 / Win11 pre-24H2) and the sibling `WorkerW` behind it.
    let mut ctx = EnumCtx {
        defview: None,
        parent: None,
        sibling_workerw: None,
    };
    let ctx_ptr = (&raw mut ctx) as isize;
    // SAFETY: `EnumWindows` executes `find_defview_proc` synchronously on this thread.
    let _ = unsafe { EnumWindows(Some(find_defview_proc), LPARAM(ctx_ptr)) };

    if shelldll_defview.is_none() {
        shelldll_defview = ctx.defview.map(hwnd_to_isize);
        shelldll_parent = ctx.parent.map(hwnd_to_isize);
    }
    if let Some(sibling) = ctx.sibling_workerw {
        legacy_sibling_workerw = Some(hwnd_to_isize(sibling));
    }

    Ok(DesktopHierarchy {
        progman: hwnd_to_isize(progman),
        progman_has_noredirection,
        shelldll_defview,
        shelldll_parent,
        raised_child_workerw,
        legacy_sibling_workerw,
    })
}
