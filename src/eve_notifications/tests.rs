//! A made-up text for every type that has more to say than what it's
//! called, in the form EVE writes them.

use std::collections::HashSet;

use super::examples::{self, at, names};
use super::kinds::{find, Group, KINDS};
use super::message::{Asks, Is, Message, Names, Raw};
use crate::eve_api::in_parallel;
use crate::pilots::pictures::Picture;
use crate::pilots::Page;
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
            "Under attack: Astrahus in HED-GP",
            format!("Example Haven, shield 94%, {by}"),
        ),
        (
            "StructureUnderAttack",
            format!("{HAVEN}{attacked}shieldPercentage: 0.0\n"),
            "Under attack: Astrahus in HED-GP",
            format!("Example Haven, armor 100%, {by}"),
        ),
        (
            "StructureLostShields",
            format!(
                "{HAVEN}timeLeft: 1656000000000\ntimestamp: {LATER}\nvulnerableTime: 9000000000\n"
            ),
            "Shields lost: Astrahus in HED-GP",
            "Attackable again 2026-12-21 18:20 EVE time. Example Haven".into(),
        ),
        (
            // Without the time itself, from how long it lasts.
            "StructureLostArmor",
            format!("{HAVEN}timeLeft: 1656000000000\nvulnerableTime: 9000000000\n"),
            "Armor lost: Astrahus in HED-GP",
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
            "Under attack: Customs Office in HED-GP",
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
            "Under attack: Orbital Skyhook in HED-GP",
            format!("Shield 60%, {by}"),
        ),
        (
            "SkyhookLostShields",
            format!("{HED}planetID: 40000002\ntimeLeft: 1656000000000\ntypeID: 81080\n"),
            "Shields lost: Orbital Skyhook in HED-GP",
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
            "Under attack: Mercenary Den in HED-GP",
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
            "Under attack: Caldari Control Tower in HED-GP",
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
            "Low on fuel: Astrahus in HED-GP",
            "Example Haven. 30 × Hydrogen Fuel Block left",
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
            "Low on fuel: Caldari Control Tower in HED-GP",
            "1,200 × Hydrogen Fuel Block left",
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
            "Started onlining: Orbital Skyhook in HED-GP",
            "Ready 2026-12-21 18:20 EVE time",
        ),
        (
            "OwnershipTransferred",
            format!(
                "{HAVEN}charID: 90000002\nnewOwnerCorpID: 98000002\n\
                 oldOwnerCorpID: 98000001\nstructureName: Example Haven\n"
            ),
            "Ownership transferred: Astrahus in HED-GP",
            "Example Haven. To Example Raiders. From Example Corp. By Jorin Vask",
        ),
        // Only what the text has.
        (
            "OwnershipTransferred",
            "structureName: Example Haven\ntoCorporationName: Example Raiders\n".into(),
            "Ownership transferred",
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
            "Being captured: Sovereignty Hub in HED-GP",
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
            "Command nodes decloak: Territorial Claim Unit in HED-GP",
            "",
        ),
        (
            "SovereigntyIHDamageMsg",
            format!("{HED}{BY}armorValue: 1.0\nhullValue: 1.0\nshieldValue: 0.25\n"),
            "Under attack: Sovereignty Hub in HED-GP",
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
            "Self-destruct initiated: Sovereignty Hub in HED-GP",
            "Goes off 2026-12-21 18:20 EVE time",
        ),
        (
            "InfrastructureHubBillAboutToExpire",
            format!("{HED}corpID: 98000001\ndueDate: {LATER}\n"),
            "Hub's bill about to expire in HED-GP",
            "Due 2026-12-21 18:20 EVE time",
        ),
        (
            "SovCorpBillLateMsg",
            format!("{HED}corporation: Example Corp\ndueInDays: 3\n"),
            "Sovereignty bill almost due in HED-GP",
            "Days left 3",
        ),
        (
            "SovAllClaimLostMsg",
            format!("{HED}corpID: 98000001\n"),
            "Sovereignty lost in HED-GP",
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
            "Extraction finished: Athanor in GE-8JV",
            "Breaks up 2026-12-21 18:20 EVE time. Example Drill. Ores: Bitumens, Sylvite",
        ),
        (
            "MoonminingLaserFired",
            format!("{DRILL}firedBy: 90000003\n"),
            "Moondrill fired: Athanor in GE-8JV",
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
            "Extraction autofractured: Athanor in GE-8JV",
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
            format!("CONCORD invalidates war: {sides}"),
            "Fighting ends 2026-12-21 18:20 EVE time",
        ),
        (
            "MutualWarInviteSent",
            format!("againstID: 98000001\ndeclaredByID: 98000002\nexpireTimeStamp: {LATER}\n"),
            format!("Mutual war invite: {sides}"),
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
            "Corporate vote".into(),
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
    let who = Standings::default();
    assert_eq!(raised.title(), "Standings increased: Example Corp");
    assert_eq!(raised.words(&who), "+0.1");
}

/// By the ID that EVE sent, whoever it is.
#[test]
fn a_standing_has_the_logo_of_whoever_changed_it() {
    let picture = |kind: &str, text: &str, sender: u64| {
        let mut raw = raw(1, kind, NOW, text);
        raw.sender = sender;
        let message = Message::new(&raw, &names(), (1, "Ana Prime".into()));
        message.unwrap().picture
    };
    let lost = |sender| picture("NPCStandingsLost", "- [5, 6, -0.1]\n", sender);
    let logo = |id| Some(Picture::Corporation(id));
    // An empire, a pirate faction, a corporation of its own, and an agent.
    assert_eq!(lost(500_003), logo(500_003));
    assert_eq!(lost(500_019), logo(500_019));
    assert_eq!(lost(1_000_161), logo(1_000_161));
    assert_eq!(lost(3_000_001), Some(Picture::Pilot(3_000_001)));
    assert_eq!(lost(0), None);
    // The militia that pays, and otherwise who sent it.
    let paid = "amount: 1200\ncorpID: 1000179\n";
    assert_eq!(picture("FacWarLPPayoutKill", paid, 1), logo(1_000_179));
    let insured = picture("InsurancePayoutMsg", "amount: 5.0\n", 1_000_132);
    assert_eq!(insured, logo(1_000_132));
}

/// After what Rift makes of them: nobody has seen a real one here.
#[test]
fn standings_say_how_much_or_nothing() {
    let standing = |kind: &str, text: &str, to: u64| {
        let mut raw = raw(to, kind, NOW, text);
        raw.sender = 98_000_001;
        Message::new(&raw, &names(), (to, format!("Pilot {to}"))).unwrap()
    };
    let change = |kind: &str, text: &str| {
        let message = standing(kind, text, 1);
        (message.short.clone(), message.change)
    };
    let (up, down) = ("Standings increased", "Standings decreased");
    for (kind, text, wanted) in [
        (
            "NPCStandingsLost",
            "- - 5\n  - 6\n  - -0.0021\n",
            (down, Some(-21)),
        ),
        ("NPCStandingsGained", "- [5, 6, 0.012]\n", (up, Some(120))),
        (
            "NPCStandingsChanged",
            "- [5, 6, -0.5]\n",
            (down, Some(-5000)),
        ),
        // Too little to say, too much to be one, or not what the title says.
        ("NPCStandingsGained", "- [5, 6, 0.00001]\n", (up, None)),
        ("NPCStandingsGained", "- [5, 6, 12]\n", (up, None)),
        ("NPCStandingsGained", "- [5, 6, -0.1]\n", (up, None)),
        ("NPCStandingsGained", "- [5, 6]\n", (up, None)),
        ("NPCStandingsGained", "- 5\n", (up, None)),
        ("NPCStandingsLost", "amount: 3\n", (down, None)),
        ("NPCStandingsLost", "", (down, None)),
        ("NPCStandingsChanged", "- x\n", ("Standings changed", None)),
    ] {
        let (short, amount) = change(kind, text);
        assert_eq!((short.as_str(), amount), wanted, "{kind} {text}");
    }
    let more = standing("NPCStandingsGained", "- [5, 6, 0.012]\n- [7, 6, 0.01]\n", 1);
    assert_eq!(more.more, ["+0.12", "1 other changed"]);
    // The same mission, done by two.
    let of = |to| standing("NPCStandingsGained", "- [5, 6, 0.012]\n", to);
    assert!(of(1).is(&of(2)));
    let mut both = of(1);
    both.take_in(of(2));
    assert_eq!(both.told_to(), "Pilot 1, Pilot 2");
    assert!(both.has_id(2) && both.is(&of(2)));
    // Told once more, it's another.
    let mut next = of(1);
    next.id = 3;
    assert!(!both.is(&next));
}

#[test]
fn what_it_is_about_is_named() {
    for (kind, text, title, words) in [
        (
            "DailyItemRewardAutoClaimed",
            "item_type_id: 35832\nstation_id: 60003760\n",
            "Daily reward auto-redeemed: Astrahus in Jita",
            "",
        ),
        (
            "CharMedalMsg",
            "issuerCorp: Example Corp\nreason: Being there\ntitle: Example Medal\n",
            "Medal awarded: Example Medal",
            "From Example Corp. For Being there",
        ),
        (
            "CustomsMsg",
            "factionName: Example State\nsolarSystemID: 30000142\ntotal: 1500000.0\n",
            "Contraband confiscated in Jita",
            "By Example State. Fine 1,500,000 ISK",
        ),
        (
            "KillRightEarned",
            "charID: 90000002\ncharName: Jorin Vask\n",
            "Kill right earned",
            "Against Jorin Vask",
        ),
        (
            "KillRightAvailable",
            "amount: 5000000\navailableToName: Example Corp\ncharName: Jorin Vask\n",
            "Kill right available",
            "Held by Jorin Vask. For Example Corp. 5,000,000 ISK",
        ),
    ] {
        assert_eq!(says(kind, text), (title.into(), words.into()), "{kind}");
        assert_eq!(says(kind, "").1, "", "{kind}");
    }
}

/// EVE has all of them in the same field.
#[test]
fn points_are_not_isk() {
    for (kind, text, title, words) in [
        (
            "FacWarLPPayoutKill",
            "amount: 1250\n",
            "Militia LP awarded",
            "1,250 LP",
        ),
        (
            "FacWarLPPayoutEvent",
            "amount: 20000\nevent: 363\n",
            "Militia LP awarded",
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
            "Militia LP awarded",
            "",
        ),
        (
            "LPAutoRedeemed",
            "amount: 300\nissuer_id: 1000002\n",
            "Goal reward received",
            "300 LP",
        ),
        (
            "LPAutoRedeemed",
            "amount: 300\nissuer_id: 1000419\n",
            "Goal reward received",
            "300 EverMarks",
        ),
        (
            "LPAutoRedeemed",
            "amount: 300\n",
            "Goal reward received",
            "",
        ),
        (
            "SPAutoRedeemed",
            "amount: 10000\n",
            "Skill point reward received",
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
    assert_eq!(message.title(), "Under attack: Astrahus in HED-GP");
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
    assert_eq!(broken.title(), "Under attack");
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
    (two.id, two.to) = (8, vec![(2, "Mira Testpilot".into())]);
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
    let war = message("WarDeclared", WAR);
    let other = Message {
        id: 9,
        to: vec![(2, "Mira Testpilot".into())],
        ..war.clone()
    };
    assert!(war.is(&other));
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
    assert_eq!(attacked.within_title(), "Astrahus under attack in HED-GP");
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

/// Whoever is named leads to a page, if they have one.
#[test]
fn names_have_their_pages() {
    let pages = |kind: &str, text: &str, sender: u64, names: &Names| {
        let raw = Raw {
            sender,
            ..raw(7, kind, NOW, text)
        };
        let message = Message::new(&raw, names, (1, "Ana Prime".into())).unwrap();
        let details = message.details(&Standings::default());
        let all = message.what.iter().chain(&details);
        let all = all.flat_map(|words| words.names().map(|(name, page)| (name.to_string(), page)));
        all.collect::<Vec<_>>()
    };
    let (vask, raiders, corp) = (
        ("Jorin Vask".to_string(), Page::Pilot(90_000_002)),
        ("Example Raiders".to_string(), Page::Corporation(98_000_002)),
        ("Example Corp".to_string(), Page::Corporation(98_000_001)),
    );
    let given = "charID: 90000002\nnewOwnerCorpID: 98000002\noldOwnerCorpID: 98000001\n";
    let there = pages("OwnershipTransferred", given, 0, &names());
    assert_eq!(there, [raiders.clone(), corp.clone(), vask.clone()]);
    let there = pages("WarDeclared", WAR, 0, &names());
    assert_eq!(there, [raiders.clone(), corp]);
    // Its name is in the text, whose ID is elsewhere in it.
    let attack = "charID: 90000002\ncorpName: Example Raiders\n\
                  corpLinkData:\n- showinfo\n- 2\n- 98000002\n";
    let there = pages("StructureUnderAttack", attack, 0, &names());
    assert_eq!(there, [vask, raiders]);
    // Without an ID it's a name and no more.
    assert!(pages("CustomsMsg", "factionName: Example State\n", 0, &names()).is_empty());

    // Of those that aren't players' only corporations have a page.
    let standing = "- - 5\n  - 6\n  - -0.01\n";
    let mut known = names();
    let mut of = |id: u64, is: Option<Is>| {
        known.all.insert(id, "Somebody".into());
        is.map(|is| known.is.insert(id, is));
        let there = pages("NPCStandingsLost", standing, id, &known);
        there.first().map(|(_, page)| *page)
    };
    assert_eq!(of(1_000_161, None), Some(Page::Corporation(1_000_161)));
    assert_eq!(of(500_019, Some(Is::Other)), None);
    assert_eq!(of(500_003, None), None);
    assert_eq!(of(3_000_001, Some(Is::Pilot)), None);
    // Old IDs don't say what they're of, but ESI does.
    assert_eq!(of(150_000_001, None), None);
    let alliance = of(150_000_001, Is::of("alliance"));
    assert_eq!(alliance, Some(Page::Alliance(150_000_001)));
}

/// A starbase has no ID in what EVE tells of it, only its moon's.
#[test]
fn two_starbases_in_a_system_are_two() {
    let tower = |id: u64, moon: u64| {
        let text = format!("{HED}{BY}moonID: {moon}\nshieldValue: 0.5\ntypeID: 16213\n");
        let raw = raw(id, "TowerAlertMsg", NOW, &text);
        Message::new(&raw, &names(), (id, format!("Pilot {id}"))).unwrap()
    };
    let (one, other) = (tower(1, 40_000_001), tower(2, 40_000_002));
    assert!(!one.is(&other) && one.is(&tower(2, 40_000_001)));
    assert_eq!(one.about, Some(40_000_001));
}
