//! Named-pipe transport (Windows).

mod client;
mod security;
mod server;

/// The helper's pipe.
pub const PIPE_NAME: &str = r"\\.\pipe\lanhawk";

pub use client::{ClientError, PipeClient};
pub use security::{current_user_sid, pipe_sddl, token_sid};
pub use server::{Handler, PipeListener, bind};
