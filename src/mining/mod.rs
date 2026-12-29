//! Where there's something to mine, from what players can get at: EVE's
//! public API has no ore anomalies. No widgets here.
//!
//! - `book`: what each source said of the sites, and what that makes of
//!   them now: a mined out one comes back by itself.
//! - `copied`: what's on the clipboard, if it's about sites.
//! - `listen`: where the script in the user's browser sends a page's tables;
//!   `script` makes it.
//! - `feed`: sites from a website that tells them as JSON, asked by
//!   `crate::source`.
//! - `holds`: how full my characters' holds are, by those logs.
//! - `log`: what my characters mine, from EVE's game logs; `survey` a copied
//!   survey scan; `tally` makes totals, rates and what's left of them, and
//!   `sessions` keeps those of each session.
//! - `learned`: what a full site holds, from the player's own scans; `whole`
//!   whether what's left can be counted from that.
//! - `settings`: what the user set up.
//! - `table`: rows and columns out of a copied text; `html` out of a copied
//!   piece of a page.
//! - `columns`: which column says what, and the sites in a table.
//! - `time`: durations and dates as websites write them.

pub mod book;
pub mod columns;
pub mod copied;
pub mod feed;
pub mod full;
pub mod holds;
pub mod html;
pub mod learned;
pub mod listen;
pub mod log;
pub mod names;
pub mod price;
pub mod reminder;
pub mod rows;
pub mod script;
pub mod sessions;
pub mod settings;
pub mod site;
pub mod survey;
pub mod table;
pub mod tally;
pub mod time;
pub mod whole;
pub mod words;
