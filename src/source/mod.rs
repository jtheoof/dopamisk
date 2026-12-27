//! What a website tells Dopamisk as JSON at an address the user set up:
//! Mining's data addresses. No widgets here, and nothing of what the answers
//! are about.
//!
//! - `address`: what the user typed, as an address the key may go to.
//! - `ask`: asking it, and why there's no answer.
//! - `keys`: the keys, in the system's keyring.
//! - `renewed`: cookies that a website sends anew.

pub mod address;
pub mod ask;
pub mod keys;
pub mod renewed;
