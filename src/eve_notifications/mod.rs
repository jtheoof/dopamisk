//! What EVE notifies the player's characters of: a structure attacked, fuel
//! running low, a war declared. After Rift's notifications.
//!
//! - `load` asks ESI for them, and for the names in them, as a character
//!   that's logged in.
//! - `book` knows which of them are news. In memory only.
//! - `seen` keeps up to when the player has seen them.
//! - `text` reads their texts, which are YAML, `message` puts them into
//!   words, and `kinds` has every type there is, in a few groups.
//! - `personal` is what contracts and mail have in common, which EVE has
//!   apart from these: `crate::contracts` and `crate::mail` make messages of
//!   them that are listed with the rest.
//! - `examples` are made up, to see what they look like.
//!
//! They're private: nothing of what's in them is logged, also not by
//! `Debug`, and nothing is written to a file but the time of the last one
//! seen, by the character's ID, and the pictures of the pilots and
//! corporations in them, which are cached with all the others. ESI has new
//! ones every 10 minutes, so they're late by nature: whatever shows one says
//! when it happened.

pub mod book;
pub mod examples;
pub mod kinds;
pub mod load;
pub mod message;
pub mod personal;
pub mod seen;
#[cfg(test)]
mod tests;
pub mod text;
pub mod words;
