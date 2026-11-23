//! Versioned helper/app protocol over the named pipe.

pub mod frame;
pub mod protocol;
pub mod validate;

pub use frame::{MAX_FRAME, read_frame, write_frame};
pub use protocol::*;
pub use validate::validate;

#[cfg(windows)]
pub mod win;
