//! Shared, OS-agnostic IPC message contract and length-prefixed framing (`GAP-06`).
//!
//! Frame wire format: `[4-byte little-endian u32 length][UTF-8 JSON payload]`.
//! Payloads are capped at [`MAX_IPC_FRAME_BYTES`] (1 MiB) before allocation.

use std::io::Read;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::models::{WeatherMode, WeatherOverride, WidgetLayout};

/// Current IPC wire protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Default Windows Named Pipe path for Engine <-> Studio communication (`GAP-06`).
pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\aerowall_ipc_v1";

/// Maximum permitted IPC frame payload size (1 MiB) to guard against malformed/DoS frames.
pub const MAX_IPC_FRAME_BYTES: usize = 1_048_576;

/// Runtime lifecycle state of `aerowall-engine` matching the SRS State Machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EngineRuntimeState {
    /// Engine is acquiring mutex, loading DB, and attaching to the desktop shell.
    Initializing,
    /// Actively rendering at target FPS.
    ActiveRender,
    /// Throttled rendering for battery eco mode.
    EcoMode,
    /// Rendering halted (`0%` GPU) by Auto-Pause or user tray Pause.
    Paused,
    /// Studio Transparent Edit Overlay is active.
    EditPreview,
    /// Reattaching to Windows shell after `TaskbarCreated` or surface loss.
    Recovery,
}

/// Snapshot of live `aerowall-engine` runtime status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineStatusSnapshot {
    /// Current state machine phase.
    pub state: EngineRuntimeState,
    /// Active global preset ID (`presets.preset_id` UUID), if any.
    pub active_preset_id: Option<String>,
    /// Current target frame rate cap.
    pub target_fps: u32,
    /// Active weather mode (`REALTIME` or `OVERRIDE`).
    pub weather_mode: WeatherMode,
    /// Whether paused explicitly via System Tray.
    pub paused_by_user: bool,
    /// Whether paused automatically by fullscreen/maximized watchdog.
    pub paused_by_fullscreen: bool,
    /// Whether the system is currently running on battery power.
    pub on_battery: bool,
}

/// Typed IPC error classification returned inside [`IpcResponse::Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IpcErrorCode {
    /// Request payload failed domain validation.
    Validation,
    /// Envelope `protocol_version` is unsupported.
    UnsupportedProtocol,
    /// Engine is temporarily busy and cannot apply the request.
    Busy,
    /// Internal engine error.
    Internal,
    /// Referenced preset or monitor entity was not found.
    NotFound,
}

/// Strongly typed request messages sent from `aerowall-studio` (or tray helpers) to `aerowall-engine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IpcRequest {
    /// Liveness and protocol handshake check.
    Ping,
    /// Queries current engine state snapshot.
    GetEngineStatus,
    /// Instructs engine to reload settings/presets from SQLite WAL.
    ReloadConfig,
    /// Applies live manual weather slider overrides (`< 100 ms` path).
    ApplyLiveWeatherOverride(WeatherOverride),
    /// Applies live widget drag/typography preview updates.
    ApplyLiveWidgetLayout(WidgetLayout),
    /// Switches active preset globally or for a specific monitor (`presets.preset_id`, `monitor_profiles.monitor_id`).
    SetActivePreset {
        /// Target preset UUID.
        preset_id: String,
        /// Optional monitor ID; `None` applies globally.
        monitor_id: Option<String>,
    },
    /// Transitions engine into `EditPreview` mode for Transparent Edit Overlay.
    EnterEditMode {
        /// Optional monitor ID being edited.
        monitor_id: Option<String>,
    },
    /// Exits `EditPreview` mode, optionally triggering a config reload from SQLite.
    ExitEditMode {
        /// Whether engine should reload persisted widget layouts from SQLite.
        commit_reload: bool,
    },
    /// Sets user pause state (`true` = pause, `false` = resume).
    SetPaused(bool),
    /// Requests Process 1 to spawn or focus `aerowall-studio.exe`.
    OpenStudio,
    /// Requests clean engine shutdown and static wallpaper restoration.
    Shutdown,
}

/// Strongly typed response messages returned by `aerowall-engine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IpcResponse {
    /// Response to [`IpcRequest::Ping`].
    Pong {
        /// Wire protocol version spoken by engine.
        protocol_version: u32,
        /// Engine crate semantic version.
        engine_version: String,
    },
    /// Response to [`IpcRequest::GetEngineStatus`].
    Status(EngineStatusSnapshot),
    /// Generic success acknowledgement.
    Ack,
    /// Structured error response without dropping or panicking the pipe server.
    Error {
        /// Machine-readable error code.
        code: IpcErrorCode,
        /// Human-readable diagnostic message.
        message: String,
    },
}

/// Versioned request envelope wrapping [`IpcRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcRequestEnvelope {
    /// Must equal [`IPC_PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// Monotonic client-chosen correlation ID echoed back in [`IpcResponseEnvelope`].
    pub request_id: u64,
    /// Typed request payload.
    pub payload: IpcRequest,
}

impl IpcRequestEnvelope {
    /// Constructs a new v1 request envelope.
    #[must_use]
    pub const fn new(request_id: u64, payload: IpcRequest) -> Self {
        Self {
            protocol_version: IPC_PROTOCOL_VERSION,
            request_id,
            payload,
        }
    }
}

/// Versioned response envelope wrapping [`IpcResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcResponseEnvelope {
    /// Wire protocol version (`IPC_PROTOCOL_VERSION`).
    pub protocol_version: u32,
    /// Correlation ID echoed from the corresponding [`IpcRequestEnvelope`].
    pub request_id: u64,
    /// Typed response payload.
    pub payload: IpcResponse,
}

impl IpcResponseEnvelope {
    /// Constructs a new v1 response envelope.
    #[must_use]
    pub const fn new(request_id: u64, payload: IpcResponse) -> Self {
        Self {
            protocol_version: IPC_PROTOCOL_VERSION,
            request_id,
            payload,
        }
    }
}

/// Validates an incoming [`IpcRequestEnvelope`]: checks `protocol_version == IPC_PROTOCOL_VERSION`
/// and validates any embedded domain payloads (`WeatherOverride`, `WidgetLayout`, `SetActivePreset`).
///
/// # Errors
/// Returns [`CoreError::IpcProtocolVersion`] or [`CoreError::Validation`].
pub fn validate_request_envelope(envelope: &IpcRequestEnvelope) -> CoreResult<()> {
    if envelope.protocol_version != IPC_PROTOCOL_VERSION {
        return Err(CoreError::IpcProtocolVersion {
            expected: IPC_PROTOCOL_VERSION,
            actual: envelope.protocol_version,
        });
    }

    match &envelope.payload {
        IpcRequest::ApplyLiveWeatherOverride(weather) => weather.validate()?,
        IpcRequest::ApplyLiveWidgetLayout(widget) => widget.validate()?,
        IpcRequest::SetActivePreset {
            preset_id,
            monitor_id,
        } => {
            if preset_id.trim().is_empty() {
                return Err(CoreError::Validation(
                    "SetActivePreset.preset_id must not be empty".to_owned(),
                ));
            }
            if let Some(mon) = monitor_id
                && mon.trim().is_empty()
            {
                return Err(CoreError::Validation(
                    "SetActivePreset.monitor_id must be None rather than empty".to_owned(),
                ));
            }
        }
        IpcRequest::EnterEditMode { monitor_id } => {
            if let Some(mon) = monitor_id
                && mon.trim().is_empty()
            {
                return Err(CoreError::Validation(
                    "EnterEditMode.monitor_id must be None rather than empty".to_owned(),
                ));
            }
        }
        IpcRequest::Ping
        | IpcRequest::GetEngineStatus
        | IpcRequest::ReloadConfig
        | IpcRequest::ExitEditMode { .. }
        | IpcRequest::SetPaused(_)
        | IpcRequest::OpenStudio
        | IpcRequest::Shutdown => {}
    }

    Ok(())
}

/// Encodes `value` into a length-prefixed frame: `[u32 LE length][UTF-8 JSON]`.
///
/// Rejects serialized payloads exceeding [`MAX_IPC_FRAME_BYTES`].
///
/// # Errors
/// Returns [`CoreError::Serialization`] or [`CoreError::IpcFrame`].
pub fn encode_frame<T: Serialize>(value: &T) -> CoreResult<Vec<u8>> {
    let payload = serde_json::to_vec(value)
        .map_err(|e| CoreError::Serialization(format!("IPC JSON encode failed: {e}")))?;

    if payload.is_empty() {
        return Err(CoreError::IpcFrame(
            "encoded IPC payload is empty".to_owned(),
        ));
    }
    if payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(CoreError::IpcFrame(format!(
            "encoded IPC payload ({} bytes) exceeds maximum {} bytes",
            payload.len(),
            MAX_IPC_FRAME_BYTES
        )));
    }

    let len_u32 = u32::try_from(payload.len())
        .map_err(|_| CoreError::IpcFrame("IPC payload length overflows u32".to_owned()))?;

    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&len_u32.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Reads and decodes a single length-prefixed IPC frame from `reader`.
///
/// Validates `0 < len <= MAX_IPC_FRAME_BYTES` **before** allocating the payload buffer.
///
/// # Errors
/// Returns [`CoreError::IpcFrame`] on EOF/truncation/invalid length, or [`CoreError::Serialization`] on invalid JSON.
pub fn decode_frame_from_reader<R: Read, T: DeserializeOwned>(reader: &mut R) -> CoreResult<T> {
    let mut len_buf = [0_u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| CoreError::IpcFrame(format!("failed reading 4-byte frame header: {e}")))?;

    let frame_len = u32::from_le_bytes(len_buf) as usize;
    if frame_len == 0 {
        return Err(CoreError::IpcFrame(
            "received zero-length IPC frame".to_owned(),
        ));
    }
    if frame_len > MAX_IPC_FRAME_BYTES {
        return Err(CoreError::IpcFrame(format!(
            "received oversized IPC frame ({frame_len} bytes > max {MAX_IPC_FRAME_BYTES} bytes)"
        )));
    }

    let mut payload = vec![0_u8; frame_len];
    reader.read_exact(&mut payload).map_err(|e| {
        CoreError::IpcFrame(format!(
            "truncated IPC frame payload (expected {frame_len} bytes): {e}"
        ))
    })?;

    serde_json::from_slice(&payload)
        .map_err(|e| CoreError::Serialization(format!("IPC JSON decode failed: {e}")))
}
