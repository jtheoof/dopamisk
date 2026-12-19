//! Where there's something to mine, from what players can get at: EVE's
//! public API has no ore anomalies. No widgets here.
//!
//! - `book`: what each source said of the sites, and what that makes of
//!   them now: a mined out one comes back by itself.
//! - `copied`: what's on the clipboard, if it's about sites.
//! - `settings`: what the user set up.
//! - `table`: rows and columns out of a copied text.
//! - `columns`: which column says what, and the sites in a table.
//! - `time`: durations and dates as websites write them.

pub mod book;
pub mod columns;
pub mod copied;
pub mod settings;
pub mod table;
pub mod time;
