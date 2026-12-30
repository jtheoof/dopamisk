//! Made-up notifications: one of each group, to see what they look like
//! before EVE has one. Nobody in them is real, nor is anything that happens.

use super::kinds::Group;
use super::message::{Message, Names, Raw};
use crate::clock::LocalTime;

/// Who's in them.
const PILOT: u64 = 90_000_002;
const APPLICANT: u64 = 90_000_003;
const RAIDERS: u64 = 98_000_002;
const OWN: u64 = 98_000_001;
const HAVEN: u64 = 1_000_000_000_001;
const DRILL: u64 = 1_000_000_000_002;

pub fn names() -> Names {
    let all = [
        (PILOT, "Jorin Vask"),
        (APPLICANT, "Tess Arkin"),
        (RAIDERS, "Example Raiders"),
        (OWN, "Example Corp"),
    ];
    let structures = [(HAVEN, "Example Haven"), (DRILL, "Example Drill")];
    Names {
        all: all.map(|(id, name)| (id, name.into())).into(),
        structures: structures.map(|(id, name)| (id, name.into())).into(),
        ..Names::default()
    }
}

/// One of `group`, as if it had just happened.
pub fn of(group: Group, now: i64) -> Option<Message> {
    let own = || (0, String::new());
    let (kind, text) = match group {
        Group::Contracts => {
            let mut message = Message::bare(0, now, "ContractAccepted", own());
            message.what = Some("Drake".into());
            message.system = crate::eve_data::universe().find("HED-GP");
            message.more = vec!["By Tess Mockup".into(), "62,000,000 ISK".into()];
            return Some(message);
        }
        Group::Mail => {
            let mut message = Message::bare(0, now, "MailCorporation", own());
            message.short = "Roam on Friday".into();
            message.more = vec!["Mail from Tess Mockup".into(), "To Example Corp".into()];
            return Some(message);
        }
        Group::Attacked => (
            "StructureUnderAttack",
            "charID: 90000002\ncorpName: Example Raiders\nshieldPercentage: 94.2\n\
             armorPercentage: 100.0\nhullPercentage: 100.0\nsolarsystemID: 30001161\n\
             structureID: 1000000000001\nstructureTypeID: 35832\n",
        ),
        Group::RunningLow => (
            "StructureFuelAlert",
            "listOfTypesAndQty:\n- - 30\n  - 4246\nsolarsystemID: 30001161\n\
             structureID: 1000000000001\nstructureTypeID: 35832\n",
        ),
        Group::Structures => (
            "StructureOnline",
            "solarsystemID: 30001161\nstructureID: 1000000000001\nstructureTypeID: 35832\n",
        ),
        Group::Sovereignty => (
            "EntosisCaptureStarted",
            "solarSystemID: 30001161\nstructureTypeID: 32458\n",
        ),
        Group::Moons => (
            "MoonminingExtractionFinished",
            "oreVolumeByType:\n  45491: 120000.0\n  45492: 310000.0\nsolarSystemID: 30001198\n\
             structureID: 1000000000002\nstructureTypeID: 35835\n",
        ),
        Group::Wars => (
            "WarDeclared",
            "againstID: 98000001\ndeclaredByID: 98000002\ndelayHours: 24\n",
        ),
        Group::Corporation => ("CorpAppNewMsg", "charID: 90000003\ncorpID: 98000001\n"),
        Group::Other => ("InsurancePayoutMsg", "amount: 12500000.0\n"),
    };
    let raw = Raw {
        id: 0,
        kind: kind.into(),
        at: at(now),
        text: text.into(),
        sender: 0,
    };
    Message::new(&raw, &names(), (0, String::new()))
}

/// As ESI writes a time.
pub fn at(time: i64) -> String {
    let t = LocalTime::from_secs(time);
    let date = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
    format!("{date}T{:02}:{:02}:{:02}Z", t.hour, t.minute, t.second)
}
