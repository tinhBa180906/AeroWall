//! RAII Single-Instance Windows Named Mutex (`EC-05`).

#[cfg(windows)]
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
#[cfg(windows)]
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
#[cfg(windows)]
use windows::core::HSTRING;

#[cfg(windows)]
use crate::error::{Win32Error, Win32Result};
#[cfg(windows)]
use crate::handle::OwnedHandle;

/// Default global mutex name per `docs/SRS.md` (`EC-05`).
pub const DEFAULT_MUTEX_NAME: &str = r"Global\AeroWall_SingleInstance_Mutex";

/// Session-local fallback mutex name used ONLY when `Global\` returns `ERROR_ACCESS_DENIED`.
pub const LOCAL_FALLBACK_MUTEX_NAME: &str = r"Local\AeroWall_SingleInstance_Mutex";

/// Result of attempting to acquire the single-instance mutex.
#[cfg(windows)]
#[derive(Debug)]
pub enum SingleInstanceAcquisition {
    /// This process is the sole owner and may proceed.
    Acquired(SingleInstanceGuard),
    /// Another instance already holds the mutex.
    AlreadyRunning,
}

/// RAII guard owning an acquired Windows Named Mutex.
///
/// Releases the mutex and closes its `HANDLE` automatically on `Drop`.
#[cfg(windows)]
#[derive(Debug)]
pub struct SingleInstanceGuard {
    handle: OwnedHandle,
    name: String,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    /// Attempts to acquire a named Windows mutex.
    ///
    /// Returns [`SingleInstanceAcquisition::AlreadyRunning`] if another live instance
    /// already owns `name`, without releasing that other owner's lock.
    ///
    /// # Errors
    /// Returns [`Win32Error::OsApi`] if `name` is empty or `CreateMutexW` fails.
    pub fn acquire(name: &str) -> Win32Result<SingleInstanceAcquisition> {
        if name.trim().is_empty() || name.contains('\0') {
            return Err(Win32Error::OsApi {
                api: "CreateMutexW",
                code: 87, // ERROR_INVALID_PARAMETER
                message: "mutex name must be non-empty and contain no NUL bytes".to_owned(),
            });
        }

        let wide_name = HSTRING::from(name);
        // SAFETY: `wide_name` is a valid NUL-terminated UTF-16 string; passing `None`
        // uses default process security attributes and requests initial ownership.
        let raw_handle = unsafe { CreateMutexW(None, true, &wide_name) }
            .map_err(|e| Win32Error::from_windows_err("CreateMutexW", &e))?;

        // SAFETY: `GetLastError` must be checked immediately after `CreateMutexW` to
        // distinguish creating a new mutex from opening an existing one.
        let last_err = unsafe { GetLastError() };

        // SAFETY: `CreateMutexW` succeeded and returned a valid kernel mutex HANDLE.
        let handle = unsafe { OwnedHandle::from_raw("CreateMutexW", raw_handle) }?;

        if last_err == ERROR_ALREADY_EXISTS {
            // Drop `handle` (closes our duplicate reference without calling `ReleaseMutex`).
            drop(handle);
            return Ok(SingleInstanceAcquisition::AlreadyRunning);
        }

        Ok(SingleInstanceAcquisition::Acquired(Self {
            handle,
            name: name.to_owned(),
        }))
    }

    /// Acquires [`DEFAULT_MUTEX_NAME`], falling back to [`LOCAL_FALLBACK_MUTEX_NAME`]
    /// ONLY if `ERROR_ACCESS_DENIED` occurs in a restricted Windows session.
    ///
    /// # Errors
    /// Returns [`Win32Error::OsApi`] if mutex creation fails for any other reason.
    pub fn acquire_default() -> Win32Result<SingleInstanceAcquisition> {
        match Self::acquire(DEFAULT_MUTEX_NAME) {
            Ok(acq) => Ok(acq),
            Err(Win32Error::OsApi { code, .. }) if code == ERROR_ACCESS_DENIED.0 => {
                Self::acquire(LOCAL_FALLBACK_MUTEX_NAME)
            }
            Err(other) => Err(other),
        }
    }

    /// Returns the mutex name owned by this guard.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // SAFETY: `SingleInstanceGuard` is only constructed when `CreateMutexW`
        // created the mutex with `bInitialOwner = true`, so this process owns it.
        let _ = unsafe { ReleaseMutex(self.handle.raw()) };
    }
}
