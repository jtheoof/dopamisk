//! What EVE is made of, built into the binary: systems, regions and gates
//! (`universe`), item types (`types`), and English words to tell names
//! from plain talk (`words`). From `assets/eve/`, made by
//! `scripts/eve-data.py`; see `docs/eve-data.md`.

pub mod types;
pub mod universe;
pub mod words;

use std::sync::OnceLock;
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
