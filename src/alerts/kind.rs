//! The kinds of alerts there are: where one is made and listed, and what
//! can be switched off all at once.

use super::rules::When;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Intel,
    Watchers,
    Threat,
    Game,
    Mining,
    Eve,
    Sovereignty,
    Chat,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Intel,
        Kind::Watchers,
        Kind::Threat,
        Kind::Game,
        Kind::Mining,
        Kind::Eve,
        Kind::Sovereignty,
        Kind::Chat,
    ];

    /// Where such an alert is made and listed.
    pub fn of(when: &When) -> Kind {
        match when {
            When::Intel(_) => Kind::Intel,
            When::Watchers(_) => Kind::Watchers,
            When::Threat(_) => Kind::Threat,
            // From before threats had a place of their own.
            When::Game(game) if !game.of.is_empty() && game.of.iter().all(|h| h.is_threat()) => {
                Kind::Threat
            }
            When::Game(_) => Kind::Game,
            When::Mining(_) => Kind::Mining,
            When::Eve(_) => Kind::Eve,
            When::Sovereignty(_) => Kind::Sovereignty,
            When::Chat(_) => Kind::Chat,
        }
    }

    /// As config.toml has it.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Intel => "intel",
            Kind::Watchers => "watchers",
            Kind::Threat => "threat",
            Kind::Game => "game",
            Kind::Mining => "mining",
            Kind::Eve => "eve",
            Kind::Sovereignty => "sovereignty",
            Kind::Chat => "chat",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Intel => "Intel Is Reported",
            Kind::Watchers => "Intel Watchers See",
            Kind::Threat => "In-Game Threat",
            Kind::Game => "While You Play",
            Kind::Mining => "While You Mine",
            Kind::Eve => "EVE Notifies You",
            Kind::Sovereignty => "Sovereignty Is Contested",
            Kind::Chat => "Somebody Writes",
        }
    }

    /// What it is, for who hasn't made one yet.
    pub fn says(self) -> &'static str {
        match self {
            Kind::Intel => "Pilots, ships or a gate camp, near you or near a system.",
            Kind::Watchers => "Hostiles come and go where an intel watcher reads Local.",
            Kind::Threat => "You're tackled, attacked or decloaked, or a hostile shows up.",
            Kind::Game => "Combat is over, you're out of charges or invited to a conversation.",
            Kind::Mining => {
                "A hold is nearly full, a mining crystal is destroyed or an asteroid depleted."
            }
            Kind::Eve => "A structure is attacked, fuel runs low or a war is declared.",
            Kind::Sovereignty => {
                "A timer of any alliance is new or about to start, or its fight ends."
            }
            Kind::Chat => "A message from somebody, or with a word you choose.",
        }
    }
}
