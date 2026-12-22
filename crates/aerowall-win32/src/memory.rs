//! Process Working Set and Private Usage RAM telemetry for `NFR-PERF-01` / `TD-01`.

use crate::error::Win32Result;

/// Snapshot of process memory consumption from Win32 `PROCESS_MEMORY_COUNTERS_EX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemoryMetrics {
    /// Total working set size in bytes (includes shared DLLs and mapped GPU driver pages).
    pub working_set_bytes: u64,
    /// Private commit charge (`PrivateUsage`) in bytes (true private process allocation).
    pub private_usage_bytes: u64,
}

impl ProcessMemoryMetrics {
    /// Returns total working set in MiB.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn working_set_mb(self) -> f64 {
        self.working_set_bytes as f64 / (1024.0 * 1024.0)
    }

    /// Returns private commit usage in MiB.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn private_usage_mb(self) -> f64 {
        self.private_usage_bytes as f64 / (1024.0 * 1024.0)
    }
}

/// Queries both `WorkingSetSize` and `PrivateUsage` for the current process via
/// `K32GetProcessMemoryInfo` with `PROCESS_MEMORY_COUNTERS_EX`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if the Win32 call fails.
#[cfg(windows)]
pub fn query_current_process_memory() -> Win32Result<ProcessMemoryMetrics> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    use crate::error::Win32Error;

    #[allow(clippy::cast_possible_truncation)]
    let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb,
        ..PROCESS_MEMORY_COUNTERS_EX::default()
    };

    // SAFETY: `PROCESS_MEMORY_COUNTERS_EX` is layout-compatible with `PROCESS_MEMORY_COUNTERS`
    // and `cb` is set to `size_of::<PROCESS_MEMORY_COUNTERS_EX>()`, which is the documented
    // Win32 pattern for querying `PrivateUsage` via `K32GetProcessMemoryInfo`.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            cb,
        )
    };
    if !ok.as_bool() {
        // SAFETY: Read thread-local Win32 error set by `K32GetProcessMemoryInfo`.
        let code = unsafe { GetLastError() }.0;
        return Err(Win32Error::from_win32_code("K32GetProcessMemoryInfo", code));
    }

    Ok(ProcessMemoryMetrics {
        working_set_bytes: counters.WorkingSetSize as u64,
        private_usage_bytes: counters.PrivateUsage as u64,
    })
}

/// Queries the current process Working Set size in bytes (delegates to [`query_current_process_memory`]).
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if the Win32 call fails.
#[cfg(windows)]
pub fn query_current_process_working_set_bytes() -> Win32Result<u64> {
    Ok(query_current_process_memory()?.working_set_bytes)
}

/// Queries the open Win32 kernel handle count for the current process via `GetProcessHandleCount`.
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if the Win32 call fails.
#[cfg(windows)]
pub fn query_current_process_handle_count() -> Win32Result<u32> {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    use crate::error::Win32Error;

    let mut count: u32 = 0;
    // SAFETY: `GetCurrentProcess()` returns the current process pseudo-handle and `count`
    // is a valid stack-allocated `u32` out-pointer.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) }
        .map_err(|err| Win32Error::from_windows_err("GetProcessHandleCount", &err))?;

    Ok(count)
}

/// Hints Windows to trim unused initialization/shader-compiler pages from the current process
/// working set via `K32EmptyWorkingSet` without freeing any live allocations (`TD-01`).
///
/// # Errors
/// Returns [`crate::error::Win32Error::OsApi`] if the Win32 call fails.
#[cfg(windows)]
pub fn trim_current_process_working_set() -> Win32Result<()> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    use crate::error::Win32Error;

    // SAFETY: `GetCurrentProcess()` returns the valid current-process pseudo-handle;
    // `K32EmptyWorkingSet` safely trims resident working-set pages back to the OS standby list.
    let ok = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
    if !ok.as_bool() {
        // SAFETY: Read thread-local Win32 error set by `K32EmptyWorkingSet`.
        let code = unsafe { GetLastError() }.0;
        return Err(Win32Error::from_win32_code("K32EmptyWorkingSet", code));
    }

    Ok(())
}
