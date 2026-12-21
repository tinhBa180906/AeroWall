//! UAC-free `HKEY_CURRENT_USER` Launch at Startup Registry management (`FR-SYS-03`, `NFR-SEC-01`).
//!
//! Strictly operates on `HKEY_CURRENT_USER` so zero Administrator privileges are ever required.

use std::path::Path;

use crate::error::Win32Result;

/// Standard Windows per-user auto-start Registry subkey under `HKEY_CURRENT_USER`.
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Registry value name for `AeroWall` under [`RUN_SUBKEY`].
pub const STARTUP_VALUE_NAME: &str = "AeroWall";

/// Returns `true` if `AeroWall` is currently registered in `HKCU\...\Run`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if an unexpected Registry read failure occurs.
#[cfg(windows)]
pub fn is_startup_enabled() -> Win32Result<bool> {
    is_startup_enabled_in_subkey(RUN_SUBKEY, STARTUP_VALUE_NAME)
}

/// Enables or disables `AeroWall` auto-start in `HKCU\...\Run` with a cleanly quoted executable path.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if Registry write or delete fails.
#[cfg(windows)]
pub fn set_startup_enabled(enabled: bool, exe_path: &Path) -> Win32Result<()> {
    set_startup_enabled_in_subkey(RUN_SUBKEY, STARTUP_VALUE_NAME, enabled, exe_path)
}

#[cfg(windows)]
struct OwnedRegKey(windows::Win32::System::Registry::HKEY);

#[cfg(windows)]
impl OwnedRegKey {
    const fn raw(&self) -> windows::Win32::System::Registry::HKEY {
        self.0
    }
}

#[cfg(windows)]
impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `OwnedRegKey` exclusively owns a valid `HKEY` opened via `RegOpenKeyExW`
            // or `RegCreateKeyExW`; closing it once in `Drop` prevents handle leaks.
            let _ = unsafe { windows::Win32::System::Registry::RegCloseKey(self.0) };
        }
    }
}

#[cfg(windows)]
fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Checks whether `value_name` exists as a non-empty `REG_SZ` string under `HKCU\<subkey>`.
///
/// Exposed for isolated integration testing under a temporary subkey.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] on unexpected Registry errors.
#[cfg(windows)]
pub fn is_startup_enabled_in_subkey(subkey: &str, value_name: &str) -> Win32Result<bool> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, REG_VALUE_TYPE, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    use crate::error::Win32Error;

    let subkey_wide = to_wide_nul(subkey);
    let mut raw_key = HKEY::default();
    // SAFETY: `subkey_wide` is NUL-terminated UTF-16 and `raw_key` is a valid stack out-pointer.
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            0,
            KEY_READ,
            &raw mut raw_key,
        )
    };
    if open_err == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if open_err != ERROR_SUCCESS {
        return Err(Win32Error::from_win32_code("RegOpenKeyExW", open_err.0));
    }
    let key = OwnedRegKey(raw_key);

    let value_wide = to_wide_nul(value_name);
    let mut value_type = REG_VALUE_TYPE::default();
    let mut data_len: u32 = 0;
    // SAFETY: Passing `None` for the data buffer queries only the type and byte length safely.
    let query_err = unsafe {
        RegQueryValueExW(
            key.raw(),
            PCWSTR(value_wide.as_ptr()),
            None,
            Some(&raw mut value_type),
            None,
            Some(&raw mut data_len),
        )
    };
    if query_err == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if query_err != ERROR_SUCCESS {
        return Err(Win32Error::from_win32_code("RegQueryValueExW", query_err.0));
    }

    // A non-empty UTF-16 NUL-terminated string is strictly larger than 2 bytes.
    Ok(value_type == REG_SZ && data_len > 2)
}

/// Sets or removes `value_name` under `HKCU\<subkey>` with a cleanly quoted `exe_path`.
///
/// Exposed for isolated integration testing under a temporary subkey.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if Registry write or delete fails.
#[cfg(windows)]
pub fn set_startup_enabled_in_subkey(
    subkey: &str,
    value_name: &str,
    enabled: bool,
    exe_path: &Path,
) -> Win32Result<()> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCreateKeyExW,
        RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    use crate::error::Win32Error;

    let subkey_wide = to_wide_nul(subkey);
    let value_wide = to_wide_nul(value_name);

    if enabled {
        let mut raw_key = HKEY::default();
        // SAFETY: `subkey_wide` is NUL-terminated UTF-16 and `raw_key` is a valid out-pointer.
        let create_err = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_wide.as_ptr()),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &raw mut raw_key,
                None,
            )
        };
        if create_err != ERROR_SUCCESS {
            return Err(Win32Error::from_win32_code("RegCreateKeyExW", create_err.0));
        }
        let key = OwnedRegKey(raw_key);

        let quoted = format!("\"{}\"", exe_path.display());
        let data_wide = to_wide_nul(&quoted);
        let data_bytes: Vec<u8> = data_wide.into_iter().flat_map(u16::to_le_bytes).collect();

        // SAFETY: `data_bytes` contains a valid NUL-terminated UTF-16LE string for `REG_SZ`.
        let set_err = unsafe {
            RegSetValueExW(
                key.raw(),
                PCWSTR(value_wide.as_ptr()),
                0,
                REG_SZ,
                Some(&data_bytes),
            )
        };
        if set_err != ERROR_SUCCESS {
            return Err(Win32Error::from_win32_code("RegSetValueExW", set_err.0));
        }
        return Ok(());
    }

    let mut raw_key = HKEY::default();
    // SAFETY: `subkey_wide` is NUL-terminated UTF-16 and `raw_key` is a valid out-pointer.
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            0,
            KEY_SET_VALUE,
            &raw mut raw_key,
        )
    };
    if open_err == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_err != ERROR_SUCCESS {
        return Err(Win32Error::from_win32_code("RegOpenKeyExW", open_err.0));
    }
    let key = OwnedRegKey(raw_key);

    // SAFETY: `value_wide` is NUL-terminated UTF-16 and `key` is open with `KEY_SET_VALUE`.
    let del_err = unsafe { RegDeleteValueW(key.raw(), PCWSTR(value_wide.as_ptr())) };
    if del_err != ERROR_SUCCESS && del_err != ERROR_FILE_NOT_FOUND {
        return Err(Win32Error::from_win32_code("RegDeleteValueW", del_err.0));
    }
    Ok(())
}

/// Recursively deletes a temporary test subkey under `HKEY_CURRENT_USER` (ignoring missing keys).
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if `RegDeleteTreeW` fails with an unexpected error.
#[cfg(windows)]
pub fn delete_test_subkey(subkey: &str) -> Win32Result<()> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::PCWSTR;

    use crate::error::Win32Error;

    let subkey_wide = to_wide_nul(subkey);
    // SAFETY: `subkey_wide` is a valid NUL-terminated UTF-16 subkey path under `HKEY_CURRENT_USER`.
    let err = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_wide.as_ptr())) };
    if err != ERROR_SUCCESS && err != ERROR_FILE_NOT_FOUND {
        return Err(Win32Error::from_win32_code("RegDeleteTreeW", err.0));
    }
    Ok(())
}
