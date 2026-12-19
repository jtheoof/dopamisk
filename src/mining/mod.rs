//! Where there's something to mine, from what players can get at: EVE's
//! public API has no ore anomalies. No widgets here.
//!
//! - `book`: what each source said of the sites, and what that makes of
//!   them now: a mined out one comes back by itself.
//! - `copied`: what's on the clipboard, if it's about sites.
//! - `listen`: where the script in the user's browser sends a page's tables;
//!   `script` makes it.
//! - `feed`: sites from a website that tells them as JSON; `keys` has the
//!   keys of those.
//! - `settings`: what the user set up.
//! - `table`: rows and columns out of a copied text; `html` out of a copied
//!   piece of a page.
//! - `columns`: which column says what, and the sites in a table.
//! - `time`: durations and dates as websites write them.

pub mod book;
pub mod columns;
pub mod copied;
pub mod feed;
pub mod html;
pub mod keys;
pub mod listen;
pub mod script;
pub mod settings;
pub mod table;
pub mod time;
