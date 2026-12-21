//! Structured Win32 platform error types for `aerowall-win32`.

use aerowall_core::error::CoreError;
use thiserror::Error;

/// Unified error type for Win32 FFI, security descriptors, and Named Pipe IPC.
#[derive(Debug, Error)]
pub enum Win32Error {
    /// Error propagated from `aerowall-core` (framing, protocol version, validation).
    #[error("core error: {0}")]
    Core(#[from] CoreError),

    /// A Win32 API call returned an OS error code.
    #[error("Win32 API `{api}` failed (code {code}): {message}")]
    OsApi {
        /// Name of the failing Win32 API function.
        api: &'static str,
        /// Raw Win32 error code (`GetLastError` / `HRESULT`).
        code: u32,
        /// Human-readable diagnostic message.
        message: String,
    },

    /// Operation exceeded its configured timeout deadline.
    #[error("Win32 IPC operation timed out")]
    Timeout,

    /// Pipe name failed validation (must start with `\\.\pipe\` and contain no NULs).
    #[error("invalid Windows Named Pipe name: {0}")]
    InvalidPipeName(String),

    /// Failed to query current user SID or build SDDL security descriptor.
    #[error("security descriptor error: {0}")]
    SecurityDescriptor(String),

    /// Remote peer closed or broke the Named Pipe connection unexpectedly.
    #[error("Named Pipe peer disconnected")]
    Disconnected,

    /// Windows desktop shell (`Progman`/`WorkerW`/`SHELLDLL_DefView`) inspection or attachment failed.
    #[error("desktop shell error: {0}")]
    ShellHierarchy(String),

    /// Multi-monitor or per-monitor DPI enumeration failed.
    #[error("display enumeration error: {0}")]
    DisplayEnumeration(String),

    /// Standard I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience result alias for `aerowall-win32`.
pub type Win32Result<T> = Result<T, Win32Error>;

#[cfg(windows)]
impl Win32Error {
    /// Builds a [`Win32Error::OsApi`] from a `windows::core::Error`.
    #[must_use]
    pub fn from_windows_err(api: &'static str, err: &windows::core::Error) -> Self {
        #[allow(clippy::cast_sign_loss)]
        let code = err.code().0 as u32 & 0xFFFF;
        Self::OsApi {
            api,
            code,
            message: err.message(),
        }
    }

    /// Builds a [`Win32Error::OsApi`] from a raw `WIN32_ERROR` code.
    #[must_use]
    pub fn from_win32_code(api: &'static str, code: u32) -> Self {
        let hresult = windows::core::HRESULT::from_win32(code);
        let err = windows::core::Error::from_hresult(hresult);
        Self::OsApi {
            api,
            code,
            message: err.message(),
        }
    }
}
