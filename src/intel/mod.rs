//! Intel: what players report in the intel channels, after Rift (see
//! `docs/rift-features.md`).
//!
//! - `chat_log` follows the chat channels' logs, all characters together.
//! - `read` tells what each word of a message is.
//! - `state` keeps what's known of each system.

pub mod chat_log;
pub mod read;
pub mod state;
