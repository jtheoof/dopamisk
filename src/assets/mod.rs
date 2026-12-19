//! What the user's characters have, and where.
//!
//! - `load`: asking ESI, and keeping what it said on disk.
//! - `filter`: the player's filters, kept in config.toml.
//! - `tree`: that as places with things in them, and finding some.
//!
//! All of it is private: who has what, where, and that the characters are
//! one person's. It's in no log, and asked of no one but ESI. The errors
//! printed here say nothing of it.
//!
//! Nothing here is for the UI thread: it waits for the network and the disk,
//! or goes through thousands of things.

// The screen uses it from the next commits on.
#[allow(dead_code)]
pub mod filter;
pub mod load;
pub mod tree;
