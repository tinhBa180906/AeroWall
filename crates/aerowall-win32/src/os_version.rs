//! Unshimmed Windows OS build detection via `ntdll!RtlGetVersion`.
//!
//! Avoids manifest-shimmed `GetVersionExW` and Registry `ProductName` strings
//! (e.g. Windows 10 `IoT` LTSC 2024 reports build `26100` with a Win10 product name).

use crate::error::Win32Result;

/// First Windows 11 24H2 build number introducing Raised Desktop `Progman` changes.
pub const WIN11_24H2_BUILD: u32 = 26_100;

/// Unshimmed Windows kernel version triple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsVersion {
    /// Major OS version (e.g. `10`).
    pub major: u32,
    /// Minor OS version (e.g. `0`).
    pub minor: u32,
    /// Exact OS build number (e.g. `19045`, `22631`, `26100`).
    pub build: u32,
}

impl WindowsVersion {
    /// Returns `true` if the OS kernel build is Windows 11 24H2 (`26100`) or newer.
    #[must_use]
    pub const fn is_24h2_or_newer(&self) -> bool {
        self.build >= WIN11_24H2_BUILD
    }
}

#[cfg(windows)]
#[repr(C)]
struct RtlOsVersionInfoW {
    dw_os_version_info_size: u32,
    dw_major_version: u32,
    dw_minor_version: u32,
    dw_build_number: u32,
    dw_platform_id: u32,
    sz_csd_version: [u16; 128],
}

/// Queries the unshimmed Windows kernel version via `ntdll.dll!RtlGetVersion`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if `ntdll.dll` or `RtlGetVersion`
/// cannot be resolved or returns a non-zero `NTSTATUS`.
#[cfg(windows)]
pub fn query_windows_version() -> Win32Result<WindowsVersion> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{PCSTR, w};

    use crate::error::Win32Error;

    type RtlGetVersionFn = unsafe extern "system" fn(*mut RtlOsVersionInfoW) -> i32;

    // SAFETY: `ntdll.dll` is always loaded in every Win32 user-mode process and
    // `w!("ntdll.dll")` is a valid static NUL-terminated UTF-16 string.
    let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }
        .map_err(|e| Win32Error::from_windows_err("GetModuleHandleW(ntdll.dll)", &e))?;

    let proc_name = PCSTR(c"RtlGetVersion".as_ptr().cast::<u8>());
    // SAFETY: `ntdll` is a valid module handle and `proc_name` is a NUL-terminated ASCII string.
    let proc = unsafe { GetProcAddress(ntdll, proc_name) }.ok_or_else(|| Win32Error::OsApi {
        api: "GetProcAddress(RtlGetVersion)",
        code: 127, // ERROR_PROC_NOT_FOUND
        message: "RtlGetVersion symbol not found in ntdll.dll".to_owned(),
    })?;

    // SAFETY: `RtlGetVersion` in `ntdll.dll` has the exact C ABI signature
    // `NTSTATUS WINAPI RtlGetVersion(PRTL_OSVERSIONINFOW)`.
    let rtl_get_version: RtlGetVersionFn = unsafe { std::mem::transmute(proc) };

    #[allow(clippy::cast_possible_truncation)]
    let mut info = RtlOsVersionInfoW {
        dw_os_version_info_size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
        dw_major_version: 0,
        dw_minor_version: 0,
        dw_build_number: 0,
        dw_platform_id: 0,
        sz_csd_version: [0; 128],
    };

    // SAFETY: `info` is properly initialized with its exact byte size and valid pointer.
    let status = unsafe { rtl_get_version(&raw mut info) };
    if status != 0 {
        #[allow(clippy::cast_sign_loss)]
        return Err(Win32Error::OsApi {
            api: "RtlGetVersion",
            code: status as u32,
            message: format!("RtlGetVersion returned non-zero NTSTATUS 0x{status:08X}"),
        });
    }

    Ok(WindowsVersion {
        major: info.dw_major_version,
        minor: info.dw_minor_version,
        build: info.dw_build_number,
    })
}
