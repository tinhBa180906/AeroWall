//! Safe RAII wrappers for Win32 kernel `HANDLE`s and `LocalAlloc` buffers.

#[cfg(windows)]
use std::ffi::c_void;

#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};

#[cfg(windows)]
use crate::error::{Win32Error, Win32Result};

/// RAII owner of a valid Win32 kernel `HANDLE` (calls `CloseHandle` on `Drop`).
#[cfg(windows)]
#[derive(Debug)]
pub struct OwnedHandle(HANDLE);

#[cfg(windows)]
impl OwnedHandle {
    /// Takes ownership of a raw Win32 `HANDLE` after verifying it is neither
    /// null nor `INVALID_HANDLE_VALUE`.
    ///
    /// # Safety
    /// `handle` must be an exclusively owned, open Win32 kernel handle that is
    /// valid to close via `CloseHandle`.
    ///
    /// # Errors
    /// Returns [`Win32Error::OsApi`] if `handle` is null or `INVALID_HANDLE_VALUE`.
    pub unsafe fn from_raw(api: &'static str, handle: HANDLE) -> Win32Result<Self> {
        if handle.is_invalid() || handle.0.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(Win32Error::OsApi {
                api,
                code: 6, // ERROR_INVALID_HANDLE
                message: "Win32 API returned an invalid or null HANDLE".to_owned(),
            });
        }
        Ok(Self(handle))
    }

    /// Returns the underlying raw `HANDLE` for passing to Win32 APIs.
    #[must_use]
    pub const fn raw(&self) -> HANDLE {
        self.0
    }
}

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `OwnedHandle` exclusively owns a valid Win32 kernel handle
            // verified in `from_raw`; closing it exactly once on Drop prevents leaks.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

// SAFETY: Win32 kernel HANDLEs (events, pipes, tokens) are opaque kernel table
// indices that can safely be transferred or shared across threads; `CloseHandle`
// is only invoked in `Drop` once exclusive ownership is reclaimed.
#[cfg(windows)]
unsafe impl Send for OwnedHandle {}
// SAFETY: Sharing `&OwnedHandle` only exposes the copyable kernel `HANDLE` value
// while preventing `Drop` until all shared references end.
#[cfg(windows)]
unsafe impl Sync for OwnedHandle {}

/// RAII owner of a Win32 `LocalAlloc` buffer (calls `LocalFree` on `Drop`).
#[cfg(windows)]
#[derive(Debug)]
pub struct LocalAllocGuard {
    ptr: *mut c_void,
}

#[cfg(windows)]
impl LocalAllocGuard {
    /// Takes ownership of a non-null pointer allocated by Win32 `LocalAlloc`
    /// (such as from `ConvertSidToStringSidW` or `ConvertStringSecurityDescriptorToSecurityDescriptorW`).
    ///
    /// # Safety
    /// `ptr` must have been allocated by Windows `LocalAlloc` and must not be freed elsewhere.
    #[must_use]
    pub unsafe fn new(ptr: *mut c_void) -> Self {
        Self { ptr }
    }

    /// Returns the raw pointer without relinquishing ownership.
    #[must_use]
    pub const fn as_ptr(&self) -> *mut c_void {
        self.ptr
    }
}

#[cfg(windows)]
impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: `self.ptr` was allocated by a Win32 API documented to require
            // `LocalFree`, and `LocalAllocGuard` is its sole owner.
            let _ = unsafe { LocalFree(HLOCAL(self.ptr)) };
        }
    }
}
