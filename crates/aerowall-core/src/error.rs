//! Structured error types for `aerowall-core`.

use thiserror::Error;

/// Unified error type for domain validation, SQLite persistence, migrations,
/// `.awpreset` codec, and filesystem operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// A domain model or input failed invariant/range validation.
    #[error("validation error: {0}")]
    Validation(String),

    /// An underlying SQLite (`rusqlite`) operation failed.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// A schema migration failed or encountered inconsistent state.
    #[error("migration error: {0}")]
    Migration(String),

    /// Requested entity was not found in storage.
    #[error("not found: {0}")]
    NotFound(String),

    /// Operation violated a business invariant or uniqueness constraint.
    #[error("conflict: {0}")]
    Conflict(String),

    /// JSON, TOML, or Base64 encoding/decoding failed.
    #[error("serialization error: {0}")]
    Serialization(String),

    /// Preset document declares a `schema_version` newer than supported.
    #[error("unsupported preset schema_version {found} (maximum supported: {max_supported})")]
    UnsupportedSchemaVersion {
        /// Version declared inside the imported preset document.
        found: u32,
        /// Highest schema version supported by this build of `aerowall-core`.
        max_supported: u32,
    },

    /// Filesystem I/O error (e.g. atomic write failure).
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// IPC protocol version mismatch between client and server.
    #[error("IPC protocol version mismatch: expected {expected}, got {actual}")]
    IpcProtocolVersion {
        /// Supported protocol version expected by this build.
        expected: u32,
        /// Version received inside the IPC envelope.
        actual: u32,
    },

    /// IPC framing error (zero-length frame, oversized frame, or truncated payload).
    #[error("IPC frame error: {0}")]
    IpcFrame(String),
}

/// Convenience result alias for `aerowall-core`.
pub type CoreResult<T> = Result<T, CoreError>;
