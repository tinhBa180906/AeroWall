//! Current-User Protected DACL construction via Windows SDDL (`GAP-06`, `NFR-SEC-01`).

use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PWSTR};

use crate::error::{Win32Error, Win32Result};
use crate::handle::{LocalAllocGuard, OwnedHandle};

/// Queries the current process token and returns the current Windows user SID string
/// (e.g. `S-1-5-21-...`).
///
/// # Errors
/// Returns [`Win32Error::OsApi`] or [`Win32Error::SecurityDescriptor`] if token
/// inspection or SID conversion fails.
pub fn current_user_sid_string() -> Win32Result<String> {
    let mut raw_token = HANDLE::default();
    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle that does not
    // require closing; `raw_token` is a valid out-pointer for `OpenProcessToken`.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut raw_token) }
        .map_err(|e| Win32Error::from_windows_err("OpenProcessToken", &e))?;

    // SAFETY: `OpenProcessToken` succeeded and returned an exclusively owned token HANDLE.
    let token = unsafe { OwnedHandle::from_raw("OpenProcessToken", raw_token) }?;

    // First call: determine exact required buffer size (zero hardcoded buffer assumptions).
    let mut required_len: u32 = 0;
    // SAFETY: Querying required length with `None` buffer and `0` length is the documented
    // Win32 two-call sizing pattern for `GetTokenInformation`.
    let first_res =
        unsafe { GetTokenInformation(token.raw(), TokenUser, None, 0, &raw mut required_len) };
    if first_res.is_ok() || required_len == 0 {
        return Err(Win32Error::SecurityDescriptor(
            "GetTokenInformation(TokenUser) returned unexpected size 0".to_owned(),
        ));
    }
    // SAFETY: `GetLastError` reads thread-local error state set by `GetTokenInformation`.
    let last_err = unsafe { GetLastError() };
    if last_err != ERROR_INSUFFICIENT_BUFFER {
        return Err(Win32Error::from_win32_code(
            "GetTokenInformation(size)",
            last_err.0,
        ));
    }

    let mut buffer = vec![0_u8; required_len as usize];
    let mut returned_len: u32 = 0;
    // SAFETY: `buffer` has at least `required_len` writable bytes; `token.raw()` is valid.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            required_len,
            &raw mut returned_len,
        )
    }
    .map_err(|e| Win32Error::from_windows_err("GetTokenInformation", &e))?;

    if (returned_len as usize) < std::mem::size_of::<TOKEN_USER>() {
        return Err(Win32Error::SecurityDescriptor(
            "GetTokenInformation returned truncated TOKEN_USER buffer".to_owned(),
        ));
    }

    // SAFETY: `GetTokenInformation` populated a valid `TOKEN_USER` at the start of `buffer`.
    // Using `read_unaligned` avoids any alignment assumptions on `Vec<u8>`.
    let token_user = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read_unaligned() };

    let mut raw_sid_str = PWSTR::null();
    // SAFETY: `token_user.User.Sid` points into `buffer` which remains alive for the
    // duration of this call; `raw_sid_str` receives a `LocalAlloc`-allocated UTF-16 string.
    unsafe { ConvertSidToStringSidW(token_user.User.Sid, &raw mut raw_sid_str) }
        .map_err(|e| Win32Error::from_windows_err("ConvertSidToStringSidW", &e))?;

    // SAFETY: `ConvertSidToStringSidW` allocates via `LocalAlloc` and must be freed via `LocalFree`.
    let _sid_guard = unsafe { LocalAllocGuard::new(raw_sid_str.0.cast::<c_void>()) };

    // SAFETY: `raw_sid_str` is a valid NUL-terminated UTF-16 string owned by `_sid_guard`.
    let sid_string = unsafe { raw_sid_str.to_string() }.map_err(|e| {
        Win32Error::SecurityDescriptor(format!("failed converting SID UTF-16 string: {e}"))
    })?;

    Ok(sid_string)
}

/// Owned Windows `SECURITY_DESCRIPTOR` restricting access strictly to the current user
/// via protected SDDL: `D:P(A;;GA;;;<USER_SID>)`.
#[derive(Debug)]
pub struct CurrentUserSecurityDescriptor {
    sddl: String,
    descriptor_guard: LocalAllocGuard,
}

impl CurrentUserSecurityDescriptor {
    /// Builds a protected Current-User DACL security descriptor for the active Windows user.
    ///
    /// # Errors
    /// Returns [`Win32Error::SecurityDescriptor`] or [`Win32Error::OsApi`] on failure.
    pub fn for_current_user() -> Win32Result<Self> {
        let sid = current_user_sid_string()?;
        let sddl = format!("D:P(A;;GA;;;{sid})");
        let sddl_wide = HSTRING::from(&sddl);

        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl_wide` is a valid NUL-terminated UTF-16 string; `sd` receives a
        // `LocalAlloc`-allocated security descriptor freed by `LocalAllocGuard` on Drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &sddl_wide,
                SDDL_REVISION_1,
                &raw mut sd,
                None,
            )
        }
        .map_err(|e| {
            Win32Error::from_windows_err("ConvertStringSecurityDescriptorToSecurityDescriptorW", &e)
        })?;

        if sd.0.is_null() {
            return Err(Win32Error::SecurityDescriptor(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW returned null descriptor"
                    .to_owned(),
            ));
        }

        // SAFETY: `sd.0` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`
        // and must be released with `LocalFree`.
        let descriptor_guard = unsafe { LocalAllocGuard::new(sd.0) };

        Ok(Self {
            sddl,
            descriptor_guard,
        })
    }

    /// Returns the SDDL string used to build this descriptor (`D:P(A;;GA;;;<SID>)`).
    #[must_use]
    pub fn sddl(&self) -> &str {
        &self.sddl
    }

    /// Builds a borrowing `SECURITY_ATTRIBUTES` pointing at this descriptor.
    ///
    /// The returned `SECURITY_ATTRIBUTES` must not outlive `&self`.
    #[must_use]
    pub fn as_security_attributes(&self) -> SECURITY_ATTRIBUTES {
        #[allow(clippy::cast_possible_truncation)]
        let len = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
        SECURITY_ATTRIBUTES {
            nLength: len,
            lpSecurityDescriptor: self.descriptor_guard.as_ptr(),
            bInheritHandle: windows::Win32::Foundation::FALSE,
        }
    }
}

// SAFETY: The underlying immutable `SECURITY_DESCRIPTOR` buffer allocated by Windows
// is only read by kernel APIs and freed once on `Drop`.
unsafe impl Send for CurrentUserSecurityDescriptor {}
// SAFETY: Shared immutable references to the `SECURITY_DESCRIPTOR` buffer are thread-safe.
unsafe impl Sync for CurrentUserSecurityDescriptor {}
