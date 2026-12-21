//! Process Working Set RAM telemetry for `NFR-PERF-01` verification.

use crate::error::Win32Result;

/// Queries the current process Working Set size in bytes via `K32GetProcessMemoryInfo`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if the Win32 call fails.
#[cfg(windows)]
pub fn query_current_process_working_set_bytes() -> Win32Result<u64> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    use crate::error::Win32Error;

    #[allow(clippy::cast_possible_truncation)]
    let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb,
        ..PROCESS_MEMORY_COUNTERS::default()
    };

    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle and `counters` is
    // initialized with its exact byte size `cb`.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, cb) };
    if !ok.as_bool() {
        // SAFETY: Read thread-local Win32 error set by `K32GetProcessMemoryInfo`.
        let code = unsafe { GetLastError() }.0;
        return Err(Win32Error::from_win32_code("K32GetProcessMemoryInfo", code));
    }

    Ok(counters.WorkingSetSize as u64)
}
