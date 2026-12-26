//! What EVE's own filters are called. In the settings they're only
//! `DefaultPreset_<number>`, and CCP's public data doesn't have their names:
//! these are the English ones that the client shows, by the number they have
//! in its language file (December 2026).

const NAMES: [(u32, &str); 36] = [
    (639431, "Carriers"),
    (639432, "Fleet"),
    (639433, "Supercarriers"),
    (639434, "Flag Cruisers"),
    (639435, "Titans"),
    (639436, "All - No Drones"),
    (639437, "All"),
    (639438, "Cruisers"),
    (639439, "Jump"),
    (639440, "Stealth Bombers"),
    (639441, "Fighters"),
    (639442, "Mining"),
    (639443, "All"),
    (639444, "NPSI Fleet"),
    (639445, "Frigates / Destroyers"),
    (639446, "Recons"),
    (639447, "Capitals"),
    (639448, "Escape"),
    (639449, "Command Ships / T3"),
    (639450, "Point of Interest"),
    (639451, "Command Destroyers"),
    (639452, "General"),
    (639453, "Force Auxiliaries"),
    (639454, "War Targets"),
    (639455, "Dock"),
    (639456, "Capsules"),
    (639457, "Interdictors"),
    (639458, "Battleships"),
    (639459, "Supercapitals"),
    (639460, "Dreadnoughts"),
    (639461, "Logistics"),
    (639462, "Clean - No Wrecks, Collidables"),
    (639463, "Drones"),
    (639464, "Incursion"),
    (639465, "Battlecruisers"),
    (639466, "Factional Warfare"),
];

/// None for one that's newer than this.
pub fn name(number: &str) -> Option<&'static str> {
    let number: u32 = number.parse().ok()?;
    let at = NAMES.iter().find(|(n, _)| *n == number)?;
    Some(at.1)
}
