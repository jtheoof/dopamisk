//! A made-up text for every type that has more to say than what it's
//! called, in the form EVE writes them.

use std::collections::HashSet;

use super::examples::{self, at, names};
use super::kinds::{find, Group, KINDS};
use super::message::{Asks, Message, Names, Raw};
use crate::eve_api::in_parallel;
use crate::standings::Standings;

/// 2026-12-19 20:20 EVE time.
pub const NOW: i64 = 1_797_711_600;
/// 2026-12-21 18:20 EVE time, as the game has it.
const LATER: &str = "134423508000000000";

pub fn raw(id: u64, kind: &str, time: i64, text: &str) -> Raw {
    Raw {
        id,
        kind: kind.into(),
        at: at(time),
        text: text.into(),
        sender: 0,
    }
}

fn message(kind: &str, text: &str) -> Message {
    let raw = raw(7, kind, NOW, text);
    Message::new(&raw, &names(), (1, "Ana Prime".into())).unwrap()
}

/// What its title is, and what's on its card.
fn says(kind: &str, text: &str) -> (String, String) {
    let message = message(kind, text);
    (message.title(), message.words(&Standings::default()))
}

const HAVEN: &str = "solarsystemID: 30001161\nstructureID: &id001 1000000000001\n\
                     structureShowInfoData:\n- showinfo\n- 35832\n- *id001\n\
                     structureTypeID: 35832\n";
const DRILL: &str = "moonID: 40000001\nsolarSystemID: 30001198\nstructureID: 1000000000002\n\
                     structureName: GE-8JV - Example Drill\nstructureTypeID: 35835\n\
                     oreVolumeByType:\n  45491: 10.5\n  45492: 20\n";
const WAR: &str = "againstID: 98000001\ncost: 100000000\ndeclaredByID: 98000002\n\
                   delayHours: 24\nhostileState: false\nwarHQ: <b>Example Fort</b>\n";
const BY: &str = "aggressorAllianceID: null\naggressorCorpID: 98000002\naggressorID: 90000002\n";
const HED: &str = "solarSystemID: 30001161\n";

#[test]
fn structures_that_are_attacked() {
    let attacked = "allianceID: 99000001\nallianceName: Example Pact\narmorPercentage: 100.0\n\
                    charID: 90000002\ncorpLinkData:\n- showinfo\n- 2\n- 98000002\n\
                    corpName: Example Raiders\nhullPercentage: 100.0\n";
    let by = "by Jorin Vask (Example Raiders)";
    for (kind, text, title, words) in [
        (
            "StructureUnderAttack",
            format!("{HAVEN}{attacked}shieldPercentage: 94.2\n"),
            "Attacked: Astrahus in HED-GP",
            format!("Example Haven, shield 94%, {by}"),
        ),
        (
            "StructureUnderAttack",
            format!("{HAVEN}{attacked}shieldPercentage: 0.0\n"),
            "Attacked: Astrahus in HED-GP",
            format!("Example Haven, armor 100%, {by}"),
        ),
        (
            "StructureLostShields",
            format!(
                "{HAVEN}timeLeft: 1656000000000\ntimestamp: {LATER}\nvulnerableTime: 9000000000\n"
            ),
            "Shield gone: Astrahus in HED-GP",
            "Attackable again 2026-12-21 18:20 EVE time. Example Haven".into(),
        ),
        (
            // Without the time itself, from how long it lasts.
            "StructureLostArmor",
            format!("{HAVEN}timeLeft: 1656000000000\nvulnerableTime: 9000000000\n"),
            "Armor gone: Astrahus in HED-GP",
            "Attackable again 2026-12-21 18:20 EVE time. Example Haven".into(),
        ),
        (
            "StructureDestroyed",
            format!("{HAVEN}isAbandoned: false\nownerCorpName: Example Corp\n"),
            "Destroyed: Astrahus in HED-GP",
            "Example Haven".into(),
        ),
        (
            "OrbitalAttacked",
            format!("{HED}{BY}planetID: 40000002\nshieldLevel: 0.98\ntypeID: 2233\n"),
            "Attacked: Customs Office in HED-GP",
            format!("Shield 98%, {by}"),
        ),
        (
            "OrbitalReinforced",
            format!("{HED}{BY}planetID: 40000002\nreinforceExitTime: {LATER}\ntypeID: 2233\n"),
            "Reinforced: Customs Office in HED-GP",
            format!(
                "Attackable again 2026-12-21 18:20 EVE time. {}",
                by.replacen('b', "B", 1)
            ),
        ),
        (
            "SkyhookUnderAttack",
            format!("{HED}{attacked}planetID: 40000002\nshieldPercentage: 60\ntypeID: 81080\n"),
            "Attacked: Orbital Skyhook in HED-GP",
            format!("Shield 60%, {by}"),
        ),
        (
            "SkyhookLostShields",
            format!("{HED}planetID: 40000002\ntimeLeft: 1656000000000\ntypeID: 81080\n"),
            "Shield gone: Orbital Skyhook in HED-GP",
            "Attackable again 2026-12-21 18:20 EVE time".into(),
        ),
        (
            "SkyhookDestroyed",
            format!("{HED}planetID: 40000002\ntypeID: 81080\n"),
            "Destroyed: Orbital Skyhook in HED-GP",
            String::new(),
        ),
        (
            "MercenaryDenAttacked",
            format!("{HED}{BY}planetID: 40000002\nshieldPercentage: 80.0\n"),
            "Attacked: Mercenary Den in HED-GP",
            format!("Shield 80%, {by}"),
        ),
        (
            "MercenaryDenReinforced",
            format!("{HED}{BY}planetID: 40000002\ntimestampEntered: 1\ntimestampExited: {LATER}\n"),
            "Reinforced: Mercenary Den in HED-GP",
            format!(
                "Attackable again 2026-12-21 18:20 EVE time. {}",
                by.replacen('b', "B", 1)
            ),
        ),
        (
            "TowerAlertMsg",
            format!("{HED}{BY}moonID: 1\nshieldValue: 0.5\narmorValue: 1.0\ntypeID: 16213\n"),
            "Attacked: Caldari Control Tower in HED-GP",
            format!("Shield 50%, {by}"),
        ),
    ] {
        assert_eq!(says(kind, &text), (title.to_string(), words), "{kind}");
        assert!(message(kind, &text).danger, "{kind}");
    }
}

#[test]
fn structures_that_run_low_and_other_news_of_them() {
    let fuel = "listOfTypesAndQty:\n- - 30\n  - 4246\n";
    let offline = "listOfServiceModuleIDs:\n- 35894\n- 45009\n";
    for (kind, text, title, words) in [
        (
            "StructureFuelAlert",
            format!("{HAVEN}{fuel}"),
            "Fuel low: Astrahus in HED-GP",
            "Example Haven. 30 Hydrogen Fuel Block left",
        ),
        (
            "StructureServicesOffline",
            format!("{HAVEN}{offline}"),
            "Services offline: Astrahus in HED-GP",
            "Example Haven. Offline: Standup Cloning Center I, Standup Moon Drill I",
        ),
        (
            "StructureImpendingAbandonmentAssetsAtRisk",
            format!("{HAVEN}daysUntilAbandon: 1\nisCorpOwned: false\n"),
            "Soon abandoned: Astrahus in HED-GP",
            "Example Haven. You have things there. Abandoned in 1 day",
        ),
        (
            "TowerResourceAlertMsg",
            format!("{HED}typeID: 16213\nwants:\n- quantity: 1200\n  typeID: 4246\n"),
            "Fuel low: Caldari Control Tower in HED-GP",
            "1,200 Hydrogen Fuel Block left",
        ),
        (
            "StructureAnchoring",
            format!("{HAVEN}ownerCorpName: Example Corp\ntimeLeft: 1656000000000\n"),
            "Anchoring: Astrahus in HED-GP",
            "Ready 2026-12-21 18:20 EVE time. Example Haven",
        ),
        (
            "StructureUnanchoring",
            format!("{HAVEN}ownerCorpName: Example Corp\ntimeLeft: 1656000000000\n"),
            "Unanchoring: Astrahus in HED-GP",
            "Gone 2026-12-21 18:20 EVE time. Example Haven",
        ),
        (
            "SkyhookDeployed",
            format!("{HED}planetID: 1\ntimeLeft: 1656000000000\ntypeID: 81080\n"),
            "Deployed: Orbital Skyhook in HED-GP",
            "Ready 2026-12-21 18:20 EVE time",
        ),
        (
            "OwnershipTransferred",
            format!(
                "{HAVEN}charID: 90000002\nnewOwnerCorpID: 98000002\nstructureName: Example Haven\n"
            ),
            "New owner: Astrahus in HED-GP",
            "Example Haven. To Example Raiders",
        ),
        (
            "StructureItemsDelivered",
            format!("{HAVEN}charID: 90000003\n"),
            "Items delivered: Astrahus in HED-GP",
            "Example Haven. From Tess Arkin",
        ),
        (
            "StructuresReinforcementChanged",
            format!("hour: 18\nnumStructures: 2\ntimestamp: {LATER}\n"),
            "Reinforcement times changed",
            "Counts from 2026-12-21 18:20 EVE time",
        ),
    ] {
        assert_eq!(says(kind, &text), (title.into(), words.into()), "{kind}");
        assert!(!message(kind, &text).danger, "{kind}");
    }
}

#[test]
fn sovereignty_and_moons() {
    for (kind, text, title, words) in [
        (
            "EntosisCaptureStarted",
            format!("{HED}structureTypeID: 32458\n"),
            "Entosis link started: Sovereignty Hub in HED-GP",
            "",
        ),
        (
            "SovStructureReinforced",
            format!("{HED}campaignEventType: 2\ndecloakTime: {LATER}\n"),
            "Reinforced: Sovereignty Hub in HED-GP",
            "Command nodes appear 2026-12-21 18:20 EVE time",
        ),
        (
            "SovCommandNodeEventStarted",
            format!("{HED}campaignEventType: 1\nconstellationID: 20000169\n"),
            "Command nodes appear: Territorial Claim Unit in HED-GP",
            "",
        ),
        (
            "SovereigntyIHDamageMsg",
            format!("{HED}{BY}armorValue: 1.0\nhullValue: 1.0\nshieldValue: 0.25\n"),
            "Attacked: Sovereignty Hub in HED-GP",
            "Shield 25%, by Jorin Vask (Example Raiders)",
        ),
        (
            "SovStationEnteredFreeport",
            format!("{HED}freeportexittime: {LATER}\nstructureTypeID: 32458\n"),
            "Freeport mode: Sovereignty Hub in HED-GP",
            "Ends 2026-12-21 18:20 EVE time",
        ),
        (
            "SovStructureSelfDestructRequested",
            format!("{HED}charID: 90000002\ndestructTime: {LATER}\nstructureTypeID: 32458\n"),
            "Self-destruct started: Sovereignty Hub in HED-GP",
            "Goes off 2026-12-21 18:20 EVE time",
        ),
        (
            "InfrastructureHubBillAboutToExpire",
            format!("{HED}corpID: 98000001\ndueDate: {LATER}\n"),
            "Hub's bill due in HED-GP",
            "Due 2026-12-21 18:20 EVE time",
        ),
        (
            "SovCorpBillLateMsg",
            format!("{HED}corporation: Example Corp\ndueInDays: 3\n"),
            "Sovereignty bill due in HED-GP",
            "Days left 3",
        ),
        (
            "SovAllClaimLostMsg",
            format!("{HED}corpID: 98000001\n"),
            "Claim lost in HED-GP",
            "",
        ),
        (
            "MoonminingExtractionStarted",
            format!("{DRILL}readyTime: {LATER}\nautoTime: {LATER}\nstartedBy: 90000003\n"),
            "Extraction started: Athanor in GE-8JV",
            "Ready 2026-12-21 18:20 EVE time. Example Drill. Ores: Bitumens, Sylvite. By Tess Arkin",
        ),
        (
            "MoonminingExtractionFinished",
            format!("{DRILL}autoTime: {LATER}\n"),
            "Moon chunk ready: Athanor in GE-8JV",
            "Breaks up 2026-12-21 18:20 EVE time. Example Drill. Ores: Bitumens, Sylvite",
        ),
        (
            "MoonminingLaserFired",
            format!("{DRILL}firedBy: 90000003\n"),
            "Moon chunk fractured: Athanor in GE-8JV",
            "Example Drill. Ores: Bitumens, Sylvite. By Tess Arkin",
        ),
        (
            "MoonminingExtractionCancelled",
            format!("{DRILL}cancelledBy: null\n"),
            "Extraction cancelled: Athanor in GE-8JV",
            "Example Drill. Ores: Bitumens, Sylvite",
        ),
        (
            "MoonminingAutomaticFracture",
            DRILL.into(),
            "Moon chunk fractured by itself: Athanor in GE-8JV",
            "Example Drill. Ores: Bitumens, Sylvite",
        ),
    ] {
        assert_eq!(says(kind, &text), (title.into(), words.into()), "{kind}");
    }
    assert!(message("EntosisCaptureStarted", HED).danger);
    assert!(!message("SovCorpBillLateMsg", HED).danger);
}

#[test]
fn wars_and_corporations() {
    let sides = "Example Raiders against Example Corp";
    for (kind, text, title, words) in [
        (
            "WarDeclared",
            WAR.into(),
            format!("War declared: {sides}"),
            "Fighting starts 2026-12-20 20:20 EVE time. Headquarters Example Fort",
        ),
        (
            "WarInvalid",
            format!("againstID: 98000001\ndeclaredByID: 98000002\nendDate: {LATER}\n"),
            format!("War ended by CONCORD: {sides}"),
            "Fighting ends 2026-12-21 18:20 EVE time",
        ),
        (
            "MutualWarInviteSent",
            format!("againstID: 98000001\ndeclaredByID: 98000002\nexpireTimeStamp: {LATER}\n"),
            format!("Invited to a mutual war: {sides}"),
            "Open until 2026-12-21 18:20 EVE time",
        ),
        (
            "WarSurrenderOfferMsg",
            "iskValue: 1500000000\nowner1: 98000002\nowner2: 98000001\n".into(),
            "Surrender offered".into(),
            "Offered by Example Raiders. For 1,500,000,000 ISK",
        ),
        (
            "AcceptedAlly",
            "allyID: 98000002\ncharID: 90000003\nenemyID: 98000001\niskValue: 0\n".into(),
            "Ally accepted".into(),
            "Ally Example Raiders. Enemy Example Corp",
        ),
        (
            "CorpAppNewMsg",
            "applicationText: ' Hello! '\ncharID: 90000003\ncorpID: 98000001\n".into(),
            "New application: Example Corp".into(),
            "From Tess Arkin",
        ),
        (
            "CharLeftCorpMsg",
            "charID: 90000003\ncorpID: 98000001\n".into(),
            "Member left: Example Corp".into(),
            "Pilot Tess Arkin",
        ),
        (
            "CorpNewCEOMsg",
            "corpID: 98000001\nnewCeoID: 90000003\noldCeoID: 90000002\n".into(),
            "New CEO: Example Corp".into(),
            "New CEO Tess Arkin",
        ),
        (
            "CorpTaxChangeMsg",
            "corpID: 98000001\nnewTaxRate: 12.5\noldTaxRate: 10.0\n".into(),
            "Tax rate changed: Example Corp".into(),
            "From 10.0% to 12.5%",
        ),
        (
            "CorpAllBillMsg",
            format!("amount: 2500000.0\nbillTypeID: 7\ncreditorID: 98000002\ndebtorID: 98000001\ndueDate: {LATER}\n"),
            "Bill to pay".into(),
            "Due 2026-12-21 18:20 EVE time. To Example Raiders. 2,500,000 ISK",
        ),
        (
            "CorpVoteMsg",
            "body: Long words\nsubject: Who leads\n".into(),
            "Vote".into(),
            "About Who leads",
        ),
    ] {
        assert_eq!(says(kind, &text), (title, words.into()), "{kind}");
    }
}

#[test]
fn anything_else() {
    let says = |kind: &str, text: &str| says(kind, text);
    let paid = says("InsurancePayoutMsg", "amount: 12500000.0\nitemID: 1\n");
    assert_eq!(paid, ("Insurance paid".into(), "12,500,000 ISK".into()));
    let project = says("CorporationGoalCreated", "goal_name: Mine it all\n");
    assert_eq!(project.1, "About Mine it all");
    let mut raised = raw(1, "NPCStandingsGained", NOW, "- - 1\n  - 2\n  - 0.01\n");
    raised.sender = 98_000_001;
    let raised = Message::new(&raised, &names(), (1, "Ana Prime".into())).unwrap();
    assert_eq!(raised.words(&Standings::default()), "With Example Corp");
}

/// EVE has all of them in the same field.
#[test]
fn points_are_not_isk() {
    for (kind, text, title, words) in [
        (
            "FacWarLPPayoutKill",
            "amount: 1250\n",
            "Militia LP paid",
            "1,250 LP",
        ),
        (
            "FacWarLPPayoutEvent",
            "amount: 20000\nevent: 363\n",
            "Militia LP paid",
            "20,000 LP",
        ),
        (
            "FacWarLPPayoutEvent",
            "amount: 0\nevent: 359\n",
            "No militia LP",
            "",
        ),
        (
            "FacWarLPPayoutEvent",
            "amount: 5\nevent: 371\n",
            "Militia LP paid",
            "",
        ),
        (
            "LPAutoRedeemed",
            "amount: 300\nissuer_id: 1000002\n",
            "LP redeemed",
            "300 LP",
        ),
        (
            "LPAutoRedeemed",
            "amount: 300\nissuer_id: 1000419\n",
            "LP redeemed",
            "300 EverMarks",
        ),
        ("LPAutoRedeemed", "amount: 300\n", "LP redeemed", ""),
        (
            "SPAutoRedeemed",
            "amount: 10000\n",
            "Skill points redeemed",
            "10,000 skill points",
        ),
        ("SomethingPaid", "amount: 300\n", "Something paid", ""),
    ] {
        assert_eq!(says(kind, text), (title.into(), words.into()), "{kind}");
    }
}

#[test]
fn what_eve_does_not_name_is_not_made_up() {
    let text = format!("{HAVEN}charID: 90000002\nshieldPercentage: 94.2\n");
    let raw = raw(1, "StructureUnderAttack", NOW, &text);
    let message = Message::new(&raw, &Names::default(), (1, "Ana Prime".into())).unwrap();
    let who = Standings::default();
    assert_eq!(message.title(), "Attacked: Astrahus in HED-GP");
    assert_eq!(
        message.words(&who),
        "Shield 94%, by a pilot EVE didn't name"
    );
    // Nothing of the IDs.
    let all = format!("{:?} {:?}", message.rows(&who), message.facts(&who));
    assert!(!all.contains("90000002") && !all.contains("1000000000001"));
    let mut asks = Asks::default();
    asks.add(&raw);
    assert_eq!(asks.names, HashSet::from([90_000_002]));
    assert_eq!(asks.structures, HashSet::from([1_000_000_000_001]));
}

#[test]
fn a_type_or_text_that_is_not_known_is_shown_all_the_same() {
    let new = message("StructureWentAstray", HAVEN);
    assert_eq!(new.title(), "Structure went astray: Astrahus in HED-GP");
    assert_eq!(new.group, Group::Structures);
    let broken = message("StructureUnderAttack", "a: [");
    assert!(broken.unread && broken.danger);
    assert_eq!(broken.title(), "Attacked");
    let says = broken.words(&Standings::default());
    assert!(says.starts_with("EVE's text couldn't be read."), "{says}");
    assert_eq!(message("", "").title(), "Something EVE doesn't name");
}

/// Every type, with every field there could be, with none, and with what
/// nobody would write in them.
#[test]
fn no_text_breaks_a_type() {
    let fields = [
        HAVEN,
        BY,
        WAR,
        DRILL,
        "amount: 1\noldTaxRate: 1\nnewTaxRate: 2\ntimeLeft: 1\n",
    ];
    let fields: HashSet<&str> = fields.iter().flat_map(|f| f.lines()).collect();
    let keys: HashSet<&str> = (fields.iter())
        .filter_map(|line| line.split_once(':'))
        .map(|(key, _)| key.trim())
        .chain(["wants", "listOfTypesAndQty", "corpLinkData", "timestamp"])
        .chain(["dueDate", "dueInDays", "subject", "endDate", "goal_name"])
        .collect();
    let odd = [
        "",
        "-1",
        "0",
        "1e308",
        ".nan",
        "99999999999999999999999",
        "9223372036854775807",
        "-9223372036854775808",
        "[]",
        "[[]]",
        "[[1]]",
        "{a: b}",
        "[-1, [x, y]]",
        "'\u{202e}é'",
        "~",
        "true",
        "<a href=",
    ];
    let who = Standings::default();
    let names_of_types = KINDS.iter().map(|k| k.name);
    let kinds: Vec<&str> = names_of_types.chain(["Sov", "Nové", "war_x"]).collect();
    in_parallel(&kinds, |kind| {
        let all = format!("{HAVEN}{BY}amount: 1\n");
        let odd = odd.iter().map(|value| {
            let fields = keys.iter().map(|key| format!("{key}: {value}\n"));
            fields.collect::<String>()
        });
        for text in odd.chain([all, String::new(), "- 1".into(), "x".into()]) {
            let raw = raw(1, kind, NOW, &text);
            Asks::default().add(&raw);
            let message = Message::new(&raw, &names(), (1, "Ana Prime".into())).unwrap();
            let title = message.title();
            assert!(!title.is_empty() && !title.contains('\u{202e}'));
            let (words, facts) = (message.words(&who), message.facts(&who));
            assert!(!words.contains('\u{202e}') && !facts.iter().any(String::is_empty));
            message.rows(&who);
            message.within_title();
        }
        assert!(message(kind, "").words(&who).is_empty(), "{kind}");
    });
}

#[test]
fn times_are_read_or_refused() {
    let time = |at: &str| {
        Raw {
            at: at.into(),
            ..raw(1, "X", 0, "")
        }
        .time()
    };
    assert_eq!(time("2026-12-19T20:20:00Z"), Some(NOW));
    assert_eq!(time("1970-01-01T00:00:00Z"), None);
    assert_eq!(time("2000-02-29T00:00:00Z"), Some(951_782_400));
    for odd in [
        "",
        "T",
        "2026-12-19",
        "2026-13-19T20:20:00Z",
        "2026-12-19T2é:20:00Z",
        "99999999999999-1-1T00:00:00Z",
        "2026-12-19T20:20",
        "--T::",
    ] {
        assert_eq!(time(odd), None, "{odd}");
    }
}

#[test]
fn the_same_told_to_two_is_one() {
    let attacked = format!("{HAVEN}charID: 90000002\nshieldPercentage: 94.2\n");
    let one = message("StructureUnderAttack", &attacked);
    let mut two = one.clone();
    two.id = 8;
    assert!(one.is(&two));
    two.time += 1;
    assert!(!one.is(&two));
    // Two of the same second may be of two things, if nothing tells.
    let paid = message("InsurancePayoutMsg", "amount: 5");
    let other = Message {
        id: 9,
        ..paid.clone()
    };
    assert!(!paid.is(&other) && paid.is(&paid));
}

#[test]
fn there_is_an_example_of_each_group() {
    let who = Standings::default();
    for group in Group::ALL {
        let example = examples::of(group, NOW).unwrap();
        assert_eq!((example.group, example.unread), (group, false));
        assert!(!example.title().is_empty());
        assert!(find(&example.kind).is_some());
    }
    let attacked = examples::of(Group::Attacked, NOW).unwrap();
    assert_eq!(attacked.within_title(), "Astrahus attacked in HED-GP");
    let facts = attacked.facts(&who);
    let wanted = [
        "Shield 94%",
        "Jorin Vask (Example Raiders)",
        "Astrahus Example Haven",
    ];
    assert_eq!(facts, wanted);
    // What's a player's isn't in what a log could have.
    assert!(!format!("{attacked:?}").contains("Haven"));
}
