//! Intel: what players report in the intel channels, after Rift (see
//! `docs/rift-features.md`).
//!
//! - `chat_log` follows the chat channels' logs, all characters together.
//! - `read` tells what each word of a message is.
//! - `kills` follows the kills zKillboard gets.
//! - `source` names where intel comes from.
//! - `scans` reads the scans linked in the channels.
//! - `state` keeps what's known of each system.
//! - `website` reads who's in Local where a website has somebody watching, and
//!   `watched` keeps it.
//! - `wormholes` keeps those reported, for hours.
//! - `finds`: those the player's own characters found.
//! - `jumps`: those they went through.
//! - `lookback` finds those reported before Dopamisk was started.
//! - `popup`: what's said of a system, for whoever shows it.
//! - `positions` tells where my characters are.
//! - `range`: how near intel is to count.
//! - `follow` does it all on a thread, for `panel::intel`.

pub mod chat_log;
pub mod finds;
pub mod follow;
pub mod jumps;
pub mod kills;
pub mod lookback;
pub mod own_local;
pub mod popup;
pub mod positions;
pub mod range;
pub mod read;
pub mod scans;
pub mod source;
pub mod state;
pub mod watched;
pub mod website;
pub mod wormholes;
