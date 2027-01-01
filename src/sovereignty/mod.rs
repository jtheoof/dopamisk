//! The timers of Sovereignty Hubs: when a fight over one starts, and how it
//! stands, from EVE's public API. No login is needed, and they're those of
//! every alliance.
//!
//! - `timer`: one of them, as EVE tells it, and what its score means.
//! - `book`: what changed since the last answer.
//!
//! EVE doesn't tell who attacks, who won or where the command nodes are, and
//! nothing here guesses it.

pub mod book;
pub mod timer;
