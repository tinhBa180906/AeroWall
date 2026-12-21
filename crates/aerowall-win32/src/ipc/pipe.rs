//! Windows Named Pipe server and client transport (`\\.\pipe\aerowall_ipc_v1`).
//!
//! Uses `FILE_FLAG_OVERLAPPED` + manual-reset event handles for deterministic,
//! non-hanging shutdown and bounded client/server I/O timeouts.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use aerowall_core::error::CoreError;
use aerowall_core::ipc::{
    IPC_PROTOCOL_VERSION, IpcErrorCode, IpcRequest, IpcRequestEnvelope, IpcResponse,
    IpcResponseEnvelope, MAX_IPC_FRAME_BYTES, decode_frame_from_reader, encode_frame,
    validate_request_envelope,
};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::HSTRING;

use crate::error::{Win32Error, Win32Result};
use crate::handle::OwnedHandle;
use crate::ipc::security::CurrentUserSecurityDescriptor;

const PIPE_BUFFER_SIZE_BYTES: u32 = 65_536;
const SERVER_IO_TIMEOUT: Duration = Duration::from_secs(5);
const SERVER_POLL_INTERVAL_MS: u32 = 50;

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

/// Validates that `pipe_name` starts with `\\.\pipe\` and contains no interior NULs.
///
/// # Errors
/// Returns [`Win32Error::InvalidPipeName`] if invalid.
pub fn validate_pipe_name(pipe_name: &str) -> Win32Result<()> {
    if !pipe_name.starts_with(r"\\.\pipe\") || pipe_name.len() <= r"\\.\pipe\".len() {
        return Err(Win32Error::InvalidPipeName(format!(
            "pipe name must start with '\\\\.\\pipe\\' and include a non-empty name (got '{pipe_name}')"
        )));
    }
    if pipe_name.contains('\0') {
        return Err(Win32Error::InvalidPipeName(
            "pipe name must not contain interior NUL bytes".to_owned(),
        ));
    }
    Ok(())
}

fn create_manual_reset_event() -> Win32Result<OwnedHandle> {
    // SAFETY: Creating an unnamed, initially unsignaled manual-reset event with
    // default security attributes requires no external pointers.
    let raw = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| Win32Error::from_windows_err("CreateEventW", &e))?;
    // SAFETY: `CreateEventW` succeeded and returned an owned event HANDLE.
    unsafe { OwnedHandle::from_raw("CreateEventW", raw) }
}

fn remaining_ms(deadline: Instant) -> u32 {
    let rem = deadline.saturating_duration_since(Instant::now());
    u32::try_from(rem.as_millis()).unwrap_or(u32::MAX)
}

fn overlapped_read_exact(
    pipe: HANDLE,
    event: HANDLE,
    buf: &mut [u8],
    deadline: Instant,
) -> Win32Result<()> {
    let mut offset = 0_usize;
    while offset < buf.len() {
        // SAFETY: `event` is a valid manual-reset event owned by the caller.
        unsafe { ResetEvent(event) }.map_err(|e| Win32Error::from_windows_err("ResetEvent", &e))?;

        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..OVERLAPPED::default()
        };

        let chunk = &mut buf[offset..];
        let mut bytes_read: u32 = 0;

        // SAFETY: `pipe` is a valid overlapped HANDLE; `chunk` remains valid and pinned
        // until `GetOverlappedResult` or `CancelIoEx` completes before returning.
        let read_res = unsafe {
            ReadFile(
                pipe,
                Some(chunk),
                Some(&raw mut bytes_read),
                Some(&raw mut overlapped),
            )
        };

        let transferred = match read_res {
            Ok(()) => bytes_read as usize,
            Err(err) => {
                // SAFETY: `GetLastError` reads thread-local Win32 error set by `ReadFile`.
                let code = unsafe { GetLastError() };
                if code == ERROR_IO_PENDING {
                    let wait_ms = remaining_ms(deadline);
                    if wait_ms == 0 {
                        // SAFETY: Cancel pending overlapped I/O before `chunk` and `overlapped` go out of scope.
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        let mut dummy = 0_u32;
                        let _ = unsafe {
                            GetOverlappedResult(pipe, &raw const overlapped, &raw mut dummy, true)
                        };
                        return Err(Win32Error::Timeout);
                    }
                    // SAFETY: `event` is a valid event HANDLE.
                    let wait_rc = unsafe { WaitForSingleObject(event, wait_ms) };
                    if wait_rc == WAIT_TIMEOUT {
                        // SAFETY: Cancel pending overlapped I/O before stack buffers drop.
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        let mut dummy = 0_u32;
                        let _ = unsafe {
                            GetOverlappedResult(pipe, &raw const overlapped, &raw mut dummy, true)
                        };
                        return Err(Win32Error::Timeout);
                    }
                    if wait_rc != WAIT_OBJECT_0 {
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        return Err(Win32Error::OsApi {
                            api: "WaitForSingleObject(ReadFile)",
                            code: wait_rc.0,
                            message: "unexpected wait return code".to_owned(),
                        });
                    }
                    let mut completed: u32 = 0;
                    // SAFETY: `overlapped` I/O completed on `pipe`.
                    unsafe {
                        GetOverlappedResult(pipe, &raw const overlapped, &raw mut completed, false)
                    }
                    .map_err(|e| {
                        let last = unsafe { GetLastError() };
                        if last == ERROR_BROKEN_PIPE || last == ERROR_NO_DATA {
                            Win32Error::Disconnected
                        } else {
                            Win32Error::from_windows_err("GetOverlappedResult(ReadFile)", &e)
                        }
                    })?;
                    completed as usize
                } else if code == ERROR_BROKEN_PIPE || code == ERROR_NO_DATA {
                    return Err(Win32Error::Disconnected);
                } else {
                    return Err(Win32Error::from_windows_err("ReadFile", &err));
                }
            }
        };

        if transferred == 0 {
            return Err(Win32Error::Disconnected);
        }
        offset += transferred;
    }
    Ok(())
}

fn overlapped_write_all(
    pipe: HANDLE,
    event: HANDLE,
    data: &[u8],
    deadline: Instant,
) -> Win32Result<()> {
    let mut offset = 0_usize;
    while offset < data.len() {
        // SAFETY: `event` is a valid manual-reset event HANDLE.
        unsafe { ResetEvent(event) }.map_err(|e| Win32Error::from_windows_err("ResetEvent", &e))?;

        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..OVERLAPPED::default()
        };

        let chunk = &data[offset..];
        let mut bytes_written: u32 = 0;

        // SAFETY: `pipe` is a valid overlapped HANDLE; `chunk` and `overlapped` remain
        // valid until completion or cancellation before function return.
        let write_res = unsafe {
            WriteFile(
                pipe,
                Some(chunk),
                Some(&raw mut bytes_written),
                Some(&raw mut overlapped),
            )
        };

        let transferred = match write_res {
            Ok(()) => bytes_written as usize,
            Err(err) => {
                // SAFETY: Read thread-local error set by `WriteFile`.
                let code = unsafe { GetLastError() };
                if code == ERROR_IO_PENDING {
                    let wait_ms = remaining_ms(deadline);
                    if wait_ms == 0 {
                        // SAFETY: Cancel pending I/O before stack buffers drop.
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        let mut dummy = 0_u32;
                        let _ = unsafe {
                            GetOverlappedResult(pipe, &raw const overlapped, &raw mut dummy, true)
                        };
                        return Err(Win32Error::Timeout);
                    }
                    // SAFETY: `event` is a valid event HANDLE.
                    let wait_rc = unsafe { WaitForSingleObject(event, wait_ms) };
                    if wait_rc == WAIT_TIMEOUT {
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        let mut dummy = 0_u32;
                        let _ = unsafe {
                            GetOverlappedResult(pipe, &raw const overlapped, &raw mut dummy, true)
                        };
                        return Err(Win32Error::Timeout);
                    }
                    if wait_rc != WAIT_OBJECT_0 {
                        let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                        return Err(Win32Error::OsApi {
                            api: "WaitForSingleObject(WriteFile)",
                            code: wait_rc.0,
                            message: "unexpected wait return code".to_owned(),
                        });
                    }
                    let mut completed: u32 = 0;
                    // SAFETY: Overlapped write completed on `pipe`.
                    unsafe {
                        GetOverlappedResult(pipe, &raw const overlapped, &raw mut completed, false)
                    }
                    .map_err(|e| {
                        let last = unsafe { GetLastError() };
                        if last == ERROR_BROKEN_PIPE || last == ERROR_NO_DATA {
                            Win32Error::Disconnected
                        } else {
                            Win32Error::from_windows_err("GetOverlappedResult(WriteFile)", &e)
                        }
                    })?;
                    completed as usize
                } else if code == ERROR_BROKEN_PIPE || code == ERROR_NO_DATA {
                    return Err(Win32Error::Disconnected);
                } else {
                    return Err(Win32Error::from_windows_err("WriteFile", &err));
                }
            }
        };

        if transferred == 0 {
            return Err(Win32Error::Disconnected);
        }
        offset += transferred;
    }
    Ok(())
}

fn read_framed_bytes(pipe: HANDLE, event: HANDLE, deadline: Instant) -> Win32Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    overlapped_read_exact(pipe, event, &mut header, deadline)?;

    let payload_len = u32::from_le_bytes(header) as usize;
    if payload_len == 0 {
        return Err(Win32Error::Core(CoreError::IpcFrame(
            "received zero-length IPC frame".to_owned(),
        )));
    }
    if payload_len > MAX_IPC_FRAME_BYTES {
        return Err(Win32Error::Core(CoreError::IpcFrame(format!(
            "received oversized IPC frame ({payload_len} bytes > max {MAX_IPC_FRAME_BYTES} bytes)"
        ))));
    }

    let mut frame = Vec::with_capacity(4 + payload_len);
    frame.extend_from_slice(&header);
    frame.resize(4 + payload_len, 0);
    overlapped_read_exact(pipe, event, &mut frame[4..], deadline)?;
    Ok(frame)
}

/// Windows Named Pipe IPC server secured with Current-User Protected DACL and
/// `PIPE_REJECT_REMOTE_CLIENTS` (`GAP-06`, `NFR-SEC-01`).
#[derive(Debug)]
pub struct NamedPipeServer {
    pipe_name: String,
    security: CurrentUserSecurityDescriptor,
    pipe_handle: OwnedHandle,
    stop_event: OwnedHandle,
}

impl NamedPipeServer {
    /// Binds a new exclusive Named Pipe server instance (`FILE_FLAG_FIRST_PIPE_INSTANCE`)
    /// secured with the current Windows user's protected SDDL DACL.
    ///
    /// # Errors
    /// Returns [`Win32Error`] if the pipe name is invalid, DACL creation fails,
    /// or `CreateNamedPipeW` fails (e.g. another process already owns the pipe).
    pub fn bind(pipe_name: impl Into<String>) -> Win32Result<Self> {
        let pipe_name = pipe_name.into();
        validate_pipe_name(&pipe_name)?;

        let security = CurrentUserSecurityDescriptor::for_current_user()?;
        let sa = security.as_security_attributes();
        let wide_name = HSTRING::from(&pipe_name);

        let open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED;
        let pipe_mode =
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;

        // SAFETY: `wide_name` is a valid NUL-terminated UTF-16 string and `sa` points
        // to `security`'s live `SECURITY_DESCRIPTOR` for the duration of this call.
        let raw_pipe = unsafe {
            CreateNamedPipeW(
                &wide_name,
                open_mode,
                pipe_mode,
                1,
                PIPE_BUFFER_SIZE_BYTES,
                PIPE_BUFFER_SIZE_BYTES,
                0,
                Some(&raw const sa),
            )
        };

        // SAFETY: `raw_pipe` is validated non-null and non-INVALID_HANDLE_VALUE before wrapping.
        let pipe_handle = unsafe { OwnedHandle::from_raw("CreateNamedPipeW", raw_pipe) }?;
        let stop_event = create_manual_reset_event()?;

        Ok(Self {
            pipe_name,
            security,
            pipe_handle,
            stop_event,
        })
    }

    /// Returns the bound Windows Named Pipe path.
    #[must_use]
    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    /// Returns the Current-User Protected SDDL string applied to this pipe.
    #[must_use]
    pub fn security_sddl(&self) -> &str {
        self.security.sddl()
    }

    /// Signals the internal overlapped stop event to wake `serve_until_stopped` immediately.
    pub fn signal_stop(&self) {
        // SAFETY: `self.stop_event` is a valid manual-reset event HANDLE.
        let _ = unsafe { SetEvent(self.stop_event.raw()) };
    }

    /// Runs the sequential Named Pipe accept/dispatch loop until `shutdown_flag` is set
    /// or [`Self::signal_stop`] is called.
    ///
    /// Incoming envelopes are validated before invoking `handler`; protocol/validation
    /// errors return structured [`IpcResponse::Error`] responses without panicking.
    ///
    /// # Errors
    /// Returns [`Win32Error`] on fatal Win32 event/pipe errors.
    pub fn serve_until_stopped<F>(
        &self,
        shutdown_flag: &Arc<AtomicBool>,
        handler: F,
    ) -> Win32Result<()>
    where
        F: Fn(IpcRequest) -> IpcResponse,
    {
        let io_event = create_manual_reset_event()?;

        while !shutdown_flag.load(Ordering::Acquire) {
            // SAFETY: `io_event` is a valid manual-reset event HANDLE.
            unsafe { ResetEvent(io_event.raw()) }
                .map_err(|e| Win32Error::from_windows_err("ResetEvent", &e))?;

            let mut overlapped = OVERLAPPED {
                hEvent: io_event.raw(),
                ..OVERLAPPED::default()
            };

            // SAFETY: `pipe_handle` is a valid overlapped server pipe; `overlapped` stays
            // live until `GetOverlappedResult` or `CancelIoEx` finishes before loop exit.
            let connect_res =
                unsafe { ConnectNamedPipe(self.pipe_handle.raw(), Some(&raw mut overlapped)) };

            let connected = match connect_res {
                Ok(()) => true,
                Err(err) => {
                    // SAFETY: Read thread-local Win32 error set by `ConnectNamedPipe`.
                    let code = unsafe { GetLastError() };
                    if code == ERROR_PIPE_CONNECTED {
                        true
                    } else if code == ERROR_IO_PENDING {
                        self.wait_for_connect_or_stop(&overlapped, io_event.raw(), shutdown_flag)?
                    } else {
                        return Err(Win32Error::from_windows_err("ConnectNamedPipe", &err));
                    }
                }
            };

            if !connected {
                break;
            }

            // Handle one request/response exchange on this client connection.
            let _ = self.handle_single_client(io_event.raw(), &handler);

            // SAFETY: Flush pending response bytes and reset server pipe for next client.
            let _ = unsafe { FlushFileBuffers(self.pipe_handle.raw()) };
            let _ = unsafe { DisconnectNamedPipe(self.pipe_handle.raw()) };
        }

        Ok(())
    }

    fn wait_for_connect_or_stop(
        &self,
        overlapped: &OVERLAPPED,
        io_event: HANDLE,
        shutdown_flag: &Arc<AtomicBool>,
    ) -> Win32Result<bool> {
        let handles = [io_event, self.stop_event.raw()];
        loop {
            if shutdown_flag.load(Ordering::Acquire) {
                // SAFETY: Cancel pending `ConnectNamedPipe` before `overlapped` drops.
                let _ = unsafe { CancelIoEx(self.pipe_handle.raw(), Some(overlapped)) };
                let mut dummy = 0_u32;
                let _ = unsafe {
                    GetOverlappedResult(self.pipe_handle.raw(), overlapped, &raw mut dummy, true)
                };
                return Ok(false);
            }

            // SAFETY: Both handles in `handles` are valid event HANDLEs owned by this stack/struct.
            let wait_rc =
                unsafe { WaitForMultipleObjects(&handles, false, SERVER_POLL_INTERVAL_MS) };

            if wait_rc == WAIT_OBJECT_0 {
                let mut dummy = 0_u32;
                // SAFETY: `ConnectNamedPipe` overlapped operation signaled completion.
                unsafe {
                    GetOverlappedResult(self.pipe_handle.raw(), overlapped, &raw mut dummy, false)
                }
                .map_err(|e| {
                    Win32Error::from_windows_err("GetOverlappedResult(ConnectNamedPipe)", &e)
                })?;
                return Ok(true);
            }
            if wait_rc.0 == WAIT_OBJECT_0.0 + 1 {
                // Stop event signaled.
                let _ = unsafe { CancelIoEx(self.pipe_handle.raw(), Some(overlapped)) };
                let mut dummy = 0_u32;
                let _ = unsafe {
                    GetOverlappedResult(self.pipe_handle.raw(), overlapped, &raw mut dummy, true)
                };
                return Ok(false);
            }
            if wait_rc == WAIT_TIMEOUT {
                continue;
            }

            let _ = unsafe { CancelIoEx(self.pipe_handle.raw(), Some(overlapped)) };
            return Err(Win32Error::OsApi {
                api: "WaitForMultipleObjects",
                code: wait_rc.0,
                message: "unexpected wait status in NamedPipeServer".to_owned(),
            });
        }
    }

    fn handle_single_client<F>(&self, io_event: HANDLE, handler: &F) -> Win32Result<()>
    where
        F: Fn(IpcRequest) -> IpcResponse,
    {
        let deadline = Instant::now() + SERVER_IO_TIMEOUT;
        let frame_bytes = read_framed_bytes(self.pipe_handle.raw(), io_event, deadline)?;
        let mut cursor = Cursor::new(frame_bytes);

        let response_envelope = match decode_frame_from_reader::<_, IpcRequestEnvelope>(&mut cursor)
        {
            Ok(req_env) => {
                let req_id = req_env.request_id;
                match validate_request_envelope(&req_env) {
                    Ok(()) => IpcResponseEnvelope::new(req_id, handler(req_env.payload)),
                    Err(CoreError::IpcProtocolVersion { expected, actual }) => {
                        IpcResponseEnvelope::new(
                            req_id,
                            IpcResponse::Error {
                                code: IpcErrorCode::UnsupportedProtocol,
                                message: format!(
                                    "unsupported protocol_version {actual} (expected {expected})"
                                ),
                            },
                        )
                    }
                    Err(CoreError::Validation(msg)) => IpcResponseEnvelope::new(
                        req_id,
                        IpcResponse::Error {
                            code: IpcErrorCode::Validation,
                            message: msg,
                        },
                    ),
                    Err(other) => IpcResponseEnvelope::new(
                        req_id,
                        IpcResponse::Error {
                            code: IpcErrorCode::Internal,
                            message: other.to_string(),
                        },
                    ),
                }
            }
            Err(err) => IpcResponseEnvelope::new(
                0,
                IpcResponse::Error {
                    code: IpcErrorCode::Validation,
                    message: err.to_string(),
                },
            ),
        };

        let out_frame = encode_frame(&response_envelope)?;
        overlapped_write_all(self.pipe_handle.raw(), io_event, &out_frame, deadline)?;
        Ok(())
    }
}

/// Signals `shutdown_flag` to cleanly stop a running [`NamedPipeServer`] loop.
pub fn request_shutdown(shutdown_flag: &AtomicBool) {
    shutdown_flag.store(true, Ordering::Release);
}

/// Windows Named Pipe IPC client for sending typed [`IpcRequest`]s to [`NamedPipeServer`].
#[derive(Debug, Default, Clone, Copy)]
pub struct NamedPipeClient;

impl NamedPipeClient {
    /// Connects to `pipe_name`, sends a framed [`IpcRequest`], and awaits the framed
    /// [`IpcResponse`] within `timeout`.
    ///
    /// # Errors
    /// Returns [`Win32Error::Timeout`], [`Win32Error::InvalidPipeName`], [`Win32Error::OsApi`],
    /// [`Win32Error::Disconnected`], or [`Win32Error::Core`].
    pub fn send(
        pipe_name: &str,
        request: IpcRequest,
        timeout: Duration,
    ) -> Win32Result<IpcResponse> {
        validate_pipe_name(pipe_name)?;
        let deadline = Instant::now() + timeout;
        let pipe = connect_with_retry(pipe_name, deadline)?;
        let io_event = create_manual_reset_event()?;

        let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let envelope = IpcRequestEnvelope::new(request_id, request);
        let frame = encode_frame(&envelope)?;

        overlapped_write_all(pipe.raw(), io_event.raw(), &frame, deadline)?;

        let resp_bytes = read_framed_bytes(pipe.raw(), io_event.raw(), deadline)?;
        let mut cursor = Cursor::new(resp_bytes);
        let resp_env: IpcResponseEnvelope = decode_frame_from_reader(&mut cursor)?;

        if resp_env.protocol_version != IPC_PROTOCOL_VERSION {
            return Err(Win32Error::Core(CoreError::IpcProtocolVersion {
                expected: IPC_PROTOCOL_VERSION,
                actual: resp_env.protocol_version,
            }));
        }
        if resp_env.request_id != request_id {
            return Err(Win32Error::Core(CoreError::IpcFrame(format!(
                "response request_id mismatch: expected {request_id}, got {}",
                resp_env.request_id
            ))));
        }

        Ok(resp_env.payload)
    }
}

fn connect_with_retry(pipe_name: &str, deadline: Instant) -> Win32Result<OwnedHandle> {
    let wide_name = HSTRING::from(pipe_name);
    loop {
        // SAFETY: `wide_name` is a valid NUL-terminated UTF-16 pipe path.
        let open_res = unsafe {
            CreateFileW(
                &wide_name,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };

        match open_res {
            Ok(raw_handle) => {
                // SAFETY: `CreateFileW` succeeded and returned an owned client pipe HANDLE.
                return unsafe { OwnedHandle::from_raw("CreateFileW", raw_handle) };
            }
            Err(err) => {
                // SAFETY: Read thread-local error set by `CreateFileW`.
                let code = unsafe { GetLastError() };
                if code == ERROR_PIPE_BUSY {
                    let wait_ms = remaining_ms(deadline);
                    if wait_ms == 0 {
                        return Err(Win32Error::Timeout);
                    }
                    // SAFETY: `wide_name` is a valid UTF-16 string; wait up to `wait_ms` ms.
                    let waited = unsafe { WaitNamedPipeW(&wide_name, wait_ms) };
                    if !waited.as_bool() {
                        if Instant::now() >= deadline {
                            return Err(Win32Error::Timeout);
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    continue;
                }
                return Err(Win32Error::from_windows_err("CreateFileW", &err));
            }
        }
    }
}
