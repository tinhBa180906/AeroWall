//! Windows Named Pipe IPC transport secured with Current-User Protected DACL (`GAP-06`).

#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod security;

#[cfg(windows)]
pub use pipe::{NamedPipeClient, NamedPipeServer, request_shutdown, validate_pipe_name};
#[cfg(windows)]
pub use security::{CurrentUserSecurityDescriptor, current_user_sid_string};
