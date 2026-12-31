//! What EVE is made of, built into the binary: systems, regions and gates
//! (`universe`), item types (`types`), places to mine (`sites`), what an overview lists
//! (`overview`), and English words to tell names from plain talk (`words`). From `assets/eve/`, made by
//! `scripts/eve-data.py`; see `docs/eve-data.md`.

pub mod by_id;
pub mod contents;
pub mod overview;
pub mod sites;
pub mod types;
pub mod universe;
pub mod words;

use contents::Contents;
use overview::Listed;
use sites::Sites;
use std::sync::OnceLock;
pub use types::kinds;
use types::Types;
use universe::Universe;

/// Every system, region and gate. Read on first use.
pub fn universe() -> &'static Universe {
    static DATA: OnceLock<Universe> = OnceLock::new();
    DATA.get_or_init(|| Universe::load().expect("assets/eve/universe.json"))
}

/// Every item type. Read on first use.
pub fn types() -> &'static Types {
    static DATA: OnceLock<Types> = OnceLock::new();
    DATA.get_or_init(|| Types::load().expect("assets/eve/types.json"))
}

/// Every place to mine. Read on first use.
pub fn sites() -> &'static Sites {
    static DATA: OnceLock<Sites> = OnceLock::new();
    DATA.get_or_init(|| Sites::load(types()).expect("assets/eve/sites.json"))
}

/// What a full site holds, for those that's known of. Read on first use.
pub fn contents() -> &'static Contents {
    static DATA: OnceLock<Contents> = OnceLock::new();
    DATA.get_or_init(|| Contents::load(sites()).expect("assets/eve/contents.json"))
}

/// Every group an overview's filter can show. Read on first use.
pub fn listed() -> &'static Listed {
    static DATA: OnceLock<Listed> = OnceLock::new();
    DATA.get_or_init(|| Listed::load().expect("assets/eve/overview.json"))
}
