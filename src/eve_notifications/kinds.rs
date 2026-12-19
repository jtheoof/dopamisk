//! Every type of notification EVE has: which group it's in, and what it's
//! called in a few words. After Rift's `EveNotificationTemplates` and
//! `NotificationTypesRepository`.

use serde::{Deserialize, Serialize};

/// What the player can choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    Attacked,
    RunningLow,
    Structures,
    Sovereignty,
    Moons,
    Wars,
    Corporation,
    Other,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Attacked,
        Group::RunningLow,
        Group::Structures,
        Group::Sovereignty,
        Group::Moons,
        Group::Wars,
        Group::Corporation,
        Group::Other,
    ];

    /// In Title Case, for a checkbox.
    pub fn label(self) -> &'static str {
        match self {
            Group::Attacked => "Structures Attacked",
            Group::RunningLow => "Structures Running Low",
            Group::Structures => "Other Structure News",
            Group::Sovereignty => "Sovereignty",
            Group::Moons => "Moon Mining",
            Group::Wars => "Wars",
            Group::Corporation => "Corporation",
            Group::Other => "Anything Else",
        }
    }

    /// After "When EVE notifies you of".
    pub fn words(self) -> &'static str {
        match self {
            Group::Attacked => "attacked structures",
            Group::RunningLow => "structures running low",
            Group::Structures => "other structure news",
            Group::Sovereignty => "sovereignty",
            Group::Moons => "moon mining",
            Group::Wars => "wars",
            Group::Corporation => "your corporation",
            Group::Other => "anything else",
        }
    }

    /// What so many of them are, on the card that counts the rest.
    pub fn counted(self) -> &'static str {
        match self {
            Group::Attacked => "attacked",
            Group::RunningLow => "running low",
            Group::Structures => "about other structures",
            Group::Sovereignty => "about sovereignty",
            Group::Moons => "about moon mining",
            Group::Wars => "about wars",
            Group::Corporation => "about your corporation",
            Group::Other => "about other things",
        }
    }
}

/// A type that's known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// As EVE calls it.
    pub name: &'static str,
    pub group: Group,
    /// "Shield gone".
    pub short: &'static str,
}

const fn kind(name: &'static str, group: Group, short: &'static str) -> Kind {
    Kind { name, group, short }
}

use Group::{Attacked, Corporation, Moons, Other, RunningLow, Sovereignty, Structures, Wars};

pub const KINDS: &[Kind] = &[
    kind("StructureUnderAttack", Attacked, "Attacked"),
    kind("StructureLostShields", Attacked, "Shield gone"),
    kind("StructureLostArmor", Attacked, "Armor gone"),
    kind("StructureDestroyed", Attacked, "Destroyed"),
    kind("SkyhookUnderAttack", Attacked, "Attacked"),
    kind("SkyhookLostShields", Attacked, "Shield gone"),
    kind("SkyhookDestroyed", Attacked, "Destroyed"),
    kind("OrbitalAttacked", Attacked, "Attacked"),
    kind("OrbitalReinforced", Attacked, "Reinforced"),
    kind("MercenaryDenAttacked", Attacked, "Attacked"),
    kind("MercenaryDenReinforced", Attacked, "Reinforced"),
    kind("TowerAlertMsg", Attacked, "Attacked"),
    kind("StationAggressionMsg1", Attacked, "Attacked"),
    kind("StationAggressionMsg2", Attacked, "Attacked"),
    kind("DistrictAttacked", Attacked, "Attacked"),
    kind("StructureFuelAlert", RunningLow, "Fuel low"),
    kind("StructureLowReagentsAlert", RunningLow, "Magmatic Gas low"),
    kind(
        "StructureNoReagentsAlert",
        RunningLow,
        "Out of Magmatic Gas",
    ),
    kind("StructureServicesOffline", RunningLow, "Services offline"),
    kind("StructureWentLowPower", RunningLow, "Low power"),
    kind(
        "StructureImpendingAbandonmentAssetsAtRisk",
        RunningLow,
        "Soon abandoned",
    ),
    kind("TowerResourceAlertMsg", RunningLow, "Fuel low"),
    kind("StructureAnchoring", Structures, "Anchoring"),
    kind("StructureOnline", Structures, "Online"),
    kind("StructureUnanchoring", Structures, "Unanchoring"),
    kind("StructureWentHighPower", Structures, "Full power"),
    kind("OwnershipTransferred", Structures, "New owner"),
    kind("StructuresJobsPaused", Structures, "Industry jobs paused"),
    kind(
        "StructuresJobsCancelled",
        Structures,
        "Industry jobs cancelled",
    ),
    kind(
        "StructuresReinforcementChanged",
        Structures,
        "Reinforcement times changed",
    ),
    kind("StructureItemsDelivered", Structures, "Items delivered"),
    kind(
        "StructureItemsMovedToSafety",
        Structures,
        "Items moved to asset safety",
    ),
    kind(
        "StructureCourierContractChanged",
        Structures,
        "Courier destination changed",
    ),
    kind(
        "StructurePaintPurchased",
        Structures,
        "Structure paint bought",
    ),
    kind("SkyhookDeployed", Structures, "Deployed"),
    kind("SkyhookOnline", Structures, "Online"),
    kind("MercenaryDenNewMTO", Structures, "New mercenary operation"),
    kind("AllAnchoringMsg", Structures, "Starbase anchored"),
    kind("StationConquerMsg", Structures, "Station conquered"),
    kind("StationStateChangeMsg", Structures, "Station changed"),
    kind("EntosisCaptureStarted", Sovereignty, "Entosis link started"),
    kind("SovereigntyIHDamageMsg", Sovereignty, "Attacked"),
    kind("SovereigntySBUDamageMsg", Sovereignty, "Attacked"),
    kind("SovereigntyTCUDamageMsg", Sovereignty, "Attacked"),
    kind("SovStructureReinforced", Sovereignty, "Reinforced"),
    kind(
        "SovCommandNodeEventStarted",
        Sovereignty,
        "Command nodes appear",
    ),
    kind("SovStructureDestroyed", Sovereignty, "Destroyed"),
    kind("SovStationEnteredFreeport", Sovereignty, "Freeport mode"),
    kind("SovDisruptorMsg", Sovereignty, "Blockade unit found"),
    kind("AllStructVulnerableMsg", Sovereignty, "Claim vulnerable"),
    kind("AllStrucInvulnerableMsg", Sovereignty, "Claim stable again"),
    kind("SovAllClaimAquiredMsg", Sovereignty, "Claim gained"),
    kind("SovAllClaimLostMsg", Sovereignty, "Claim lost"),
    kind("SovCorpClaimFailMsg", Sovereignty, "Claim failed"),
    kind("CorpStructLostMsg", Sovereignty, "Hub lost"),
    kind(
        "SovStructureSelfDestructRequested",
        Sovereignty,
        "Self-destruct started",
    ),
    kind(
        "SovStructureSelfDestructCancel",
        Sovereignty,
        "Self-destruct cancelled",
    ),
    kind(
        "SovStructureSelfDestructFinished",
        Sovereignty,
        "Self-destructed",
    ),
    kind("StationServiceDisabled", Sovereignty, "Service disabled"),
    kind("StationServiceEnabled", Sovereignty, "Service enabled"),
    kind("AllianceCapitalChanged", Sovereignty, "New capital system"),
    kind("SovCorpBillLateMsg", Sovereignty, "Sovereignty bill due"),
    kind(
        "InfrastructureHubBillAboutToExpire",
        Sovereignty,
        "Hub's bill due",
    ),
    kind(
        "IHubDestroyedByBillFailure",
        Sovereignty,
        "Destroyed, bill unpaid",
    ),
    kind("MoonminingExtractionStarted", Moons, "Extraction started"),
    kind("MoonminingExtractionFinished", Moons, "Moon chunk ready"),
    kind(
        "MoonminingExtractionCancelled",
        Moons,
        "Extraction cancelled",
    ),
    kind("MoonminingLaserFired", Moons, "Moon chunk fractured"),
    kind(
        "MoonminingAutomaticFracture",
        Moons,
        "Moon chunk fractured by itself",
    ),
    kind("WarDeclared", Wars, "War declared"),
    kind("AllWarDeclaredMsg", Wars, "War declared"),
    kind("AllianceWarDeclaredV2", Wars, "War declared"),
    kind("CorpWarDeclaredMsg", Wars, "War declared"),
    kind("CorpWarDeclaredV2", Wars, "War declared"),
    kind("DeclareWar", Wars, "War declared"),
    kind("CorpWarFightingLegalMsg", Wars, "War begun"),
    kind("WarRetracted", Wars, "War retracted"),
    kind("AllWarRetractedMsg", Wars, "War retracted"),
    kind("CorpWarRetractedMsg", Wars, "War retracted"),
    kind("RetractsWar", Wars, "War retracted"),
    kind("WarRetractedByConcord", Wars, "War ended by CONCORD"),
    kind("WarConcordInvalidates", Wars, "War ended by CONCORD"),
    kind("WarInvalid", Wars, "War ended by CONCORD"),
    kind("AllWarInvalidatedMsg", Wars, "War ended by CONCORD"),
    kind("CorpWarInvalidatedMsg", Wars, "War ended by CONCORD"),
    kind(
        "WarEndedHqSecurityDrop",
        Wars,
        "War ends, headquarters unsafe",
    ),
    kind("WarHQRemovedFromSpace", Wars, "War headquarters gone"),
    kind("AllWarSurrenderMsg", Wars, "Surrendered"),
    kind("CorpWarSurrenderMsg", Wars, "Surrendered"),
    kind("AcceptedSurrender", Wars, "Surrender accepted"),
    kind("OfferedSurrender", Wars, "Surrender offered"),
    kind("WarSurrenderOfferMsg", Wars, "Surrender offered"),
    kind("WarSurrenderDeclinedMsg", Wars, "Surrender declined"),
    kind("AcceptedAlly", Wars, "Ally accepted"),
    kind("AllyJoinedWarAggressorMsg", Wars, "Ally joins against you"),
    kind("AllyJoinedWarAllyMsg", Wars, "Ally joins a war"),
    kind("AllyJoinedWarDefenderMsg", Wars, "Ally joins your war"),
    kind("AllyContractCancelled", Wars, "Ally agreement cancelled"),
    kind("OfferedToAlly", Wars, "Offered to be an ally"),
    kind("OfferToAllyRetracted", Wars, "Offer to ally retracted"),
    kind("WarAllyOfferDeclinedMsg", Wars, "Offer to ally declined"),
    kind("MercOfferedNegotiationMsg", Wars, "Mercenary offer"),
    kind("MercOfferRetractedMsg", Wars, "Mercenary offer retracted"),
    kind(
        "AllWarCorpJoinedAllianceMsg",
        Wars,
        "War enemy joins an alliance",
    ),
    kind("WarAdopted", Wars, "War taken over"),
    kind("WarInherited", Wars, "War goes on with who left"),
    kind("WarAllyInherited", Wars, "War goes on with who left"),
    kind("MadeWarMutual", Wars, "War made mutual"),
    kind("MutualWarInviteSent", Wars, "Invited to a mutual war"),
    kind("MutualWarInviteAccepted", Wars, "Mutual war accepted"),
    kind("MutualWarInviteRejected", Wars, "Mutual war declined"),
    kind("MutualWarExpired", Wars, "Mutual war over"),
    kind("CorpBecameWarEligible", Wars, "Wars can be declared on you"),
    kind(
        "CorpNoLongerWarEligible",
        Wars,
        "No more wars can be declared on you",
    ),
    kind("CorpAppNewMsg", Corporation, "New application"),
    kind("CorpAppInvitedMsg", Corporation, "Invited to a corporation"),
    kind("CorpAppAcceptMsg", Corporation, "Application accepted"),
    kind("CorpAppRejectMsg", Corporation, "Application rejected"),
    kind(
        "CorpAppRejectCustomMsg",
        Corporation,
        "Application rejected",
    ),
    kind("CharAppAcceptMsg", Corporation, "New member"),
    kind("CharAppRejectMsg", Corporation, "Invitation declined"),
    kind("CharAppWithdrawMsg", Corporation, "Application withdrawn"),
    kind("DustAppAcceptedMsg", Corporation, "Application accepted"),
    kind("CharLeftCorpMsg", Corporation, "Member left"),
    kind("CharTerminationMsg", Corporation, "Member retired"),
    kind("CorporationLeft", Corporation, "Left a corporation"),
    kind("CorpKicked", Corporation, "Kicked from a corporation"),
    kind("CorpNewCEOMsg", Corporation, "New CEO"),
    kind("CorpVoteCEORevokedMsg", Corporation, "CEO's roles revoked"),
    kind("CorpVoteMsg", Corporation, "Vote"),
    kind("CorpNewsMsg", Corporation, "Corporation news"),
    kind("CorpTaxChangeMsg", Corporation, "Tax rate changed"),
    kind("CorpDividendMsg", Corporation, "Dividend paid"),
    kind("CorpLiquidationMsg", Corporation, "Corporation liquidated"),
    kind("CorpOfficeExpirationMsg", Corporation, "Office lease over"),
    kind(
        "OfficeLeaseCanceledInsufficientStandings",
        Corporation,
        "Office closed over standings",
    ),
    kind("CorpAllBillMsg", Corporation, "Bill to pay"),
    kind("AllMaintenanceBillMsg", Corporation, "Alliance's bill due"),
    kind(
        "BillOutOfMoneyMsg",
        Corporation,
        "Too little ISK for a bill",
    ),
    kind("BillPaidCorpAllMsg", Corporation, "Bill paid"),
    kind(
        "CorpFriendlyFireEnableTimerStarted",
        Corporation,
        "Friendly fire becomes legal",
    ),
    kind(
        "CorpFriendlyFireEnableTimerCompleted",
        Corporation,
        "Friendly fire is legal",
    ),
    kind(
        "CorpFriendlyFireDisableTimerStarted",
        Corporation,
        "Friendly fire becomes illegal",
    ),
    kind(
        "CorpFriendlyFireDisableTimerCompleted",
        Corporation,
        "Friendly fire is illegal",
    ),
    kind("AgentRetiredTrigravian", Other, "Agent retired"),
    kind(
        "BattlePunishFriendlyFire",
        Other,
        "Standing lost over friendly fire",
    ),
    kind("BountyClaimMsg", Other, "Bounty paid"),
    kind("BountyESSShared", Other, "ESS bounties shared"),
    kind("BountyESSTaken", Other, "ESS bounties taken"),
    kind("BountyPlacedAlliance", Other, "Bounty on your alliance"),
    kind("BountyPlacedChar", Other, "Bounty on you"),
    kind("BountyPlacedCorp", Other, "Bounty on your corporation"),
    kind("BountyYourBountyClaimed", Other, "Bounty on you claimed"),
    kind("BuddyConnectContactAdd", Other, "Added as a contact"),
    kind("CharMedalMsg", Other, "Medal awarded"),
    kind("CloneActivationMsg", Other, "Clone activated"),
    kind("CloneActivationMsg2", Other, "Clone activated"),
    kind("CloneMovedMsg", Other, "Clone moved"),
    kind("CloneRevokedMsg1", Other, "Clone contract revoked"),
    kind("CloneRevokedMsg2", Other, "Clone contract revoked"),
    kind(
        "CombatOperationFinished",
        Other,
        "Combat operation finished",
    ),
    kind("ContactAdd", Other, "Added as a contact"),
    kind("ContactEdit", Other, "Contact changed"),
    kind("ContainerPasswordMsg", Other, "Container password"),
    kind(
        "ContractRegionChangedToPochven",
        Other,
        "Contract moved to Pochven",
    ),
    kind("CorporationGoalClosed", Other, "Project closed"),
    kind("CorporationGoalCompleted", Other, "Project completed"),
    kind("CorporationGoalCreated", Other, "New project"),
    kind("CorporationGoalExpired", Other, "Project expired"),
    kind(
        "CorporationGoalLimitReached",
        Other,
        "Project limit reached",
    ),
    kind("CorporationGoalNameChange", Other, "Project renamed"),
    kind("CustomsMsg", Other, "Contraband confiscated"),
    kind("DailyItemRewardAutoClaimed", Other, "Daily reward claimed"),
    kind("ESSMainBankLink", Other, "ESS main bank accessed"),
    kind("ExpertSystemExpired", Other, "Expert system expired"),
    kind("ExpertSystemExpiryImminent", Other, "Expert system expires"),
    kind(
        "FWAllianceKickCeoIndividualStandingWarning",
        Other,
        "Alliance may be kicked from the militia",
    ),
    kind(
        "FWAllianceKickMsg",
        Other,
        "Alliance kicked from the militia",
    ),
    kind(
        "FWAllianceKickedCeoIndividualStanding",
        Other,
        "Alliance kicked from the militia",
    ),
    kind(
        "FWAllianceWarningMsg",
        Other,
        "Alliance's militia standing low",
    ),
    kind("FWCharKickMsg", Other, "Kicked from the militia"),
    kind("FWCharRankGainMsg", Other, "Militia rank gained"),
    kind("FWCharRankLossMsg", Other, "Militia rank lost"),
    kind("FWCharWarningMsg", Other, "Militia standing low"),
    kind(
        "FWCharacterKickFromCorpIndividualStandingWarning",
        Other,
        "You may be kicked over standing",
    ),
    kind(
        "FWCharacterKickedFromCorpIndividualStanding",
        Other,
        "Kicked over standing",
    ),
    kind("FWCorpJoinMsg", Other, "Corporation joined the militia"),
    kind(
        "FWCorpKickMsg",
        Other,
        "Corporation kicked from the militia",
    ),
    kind("FWCorpLeaveMsg", Other, "Corporation left the militia"),
    kind(
        "FWCorpWarningMsg",
        Other,
        "Corporation's militia standing low",
    ),
    kind(
        "FWCorporationKickCeoIndividualStandingWarning",
        Other,
        "Corporation may be kicked from the militia",
    ),
    kind(
        "FWCorporationKickedCeoIndividualStanding",
        Other,
        "Corporation kicked from the militia",
    ),
    kind(
        "FacWarCorpJoinRequestMsg",
        Other,
        "Corporation asks to join the militia",
    ),
    kind(
        "FacWarCorpJoinWithdrawMsg",
        Other,
        "Corporation won't join the militia",
    ),
    kind(
        "FacWarCorpLeaveRequestMsg",
        Other,
        "Corporation asks to leave the militia",
    ),
    kind(
        "FacWarCorpLeaveWithdrawMsg",
        Other,
        "Corporation stays in the militia",
    ),
    kind(
        "FacWarDirectEnlistmentRevoked",
        Other,
        "Militia enlistment revoked",
    ),
    kind("FacWarLPDisqualifiedEvent", Other, "No militia LP"),
    kind("FacWarLPDisqualifiedKill", Other, "No militia LP"),
    kind("FacWarLPPayoutEvent", Other, "Militia LP paid"),
    kind("FacWarLPPayoutKill", Other, "Militia LP paid"),
    kind(
        "FreelanceProjectACLDeleted",
        Other,
        "Freelance job's access list deleted",
    ),
    kind("FreelanceProjectClosed", Other, "Freelance job closed"),
    kind(
        "FreelanceProjectCompleted",
        Other,
        "Freelance job completed",
    ),
    kind("FreelanceProjectCreated", Other, "New freelance job"),
    kind("FreelanceProjectExpired", Other, "Freelance job expired"),
    kind(
        "FreelanceProjectLimitReached",
        Other,
        "Freelance job's limit reached",
    ),
    kind(
        "FreelanceProjectParticipantKicked",
        Other,
        "Kicked from a freelance job",
    ),
    kind("GameTimeAdded", Other, "Game time added"),
    kind("GameTimeReceived", Other, "Game time received"),
    kind("GameTimeSent", Other, "Game time sent"),
    kind("GiftReceived", Other, "Gift received"),
    kind("IncursionCompletedMsg", Other, "Incursion over"),
    kind(
        "IndustryOperationFinished",
        Other,
        "Industry operation finished",
    ),
    kind("IndustryTeamAuctionLost", Other, "Team auction lost"),
    kind("IndustryTeamAuctionWon", Other, "Team auction won"),
    kind("InsuranceExpirationMsg", Other, "Insurance expired"),
    kind("InsuranceFirstShipMsg", Other, "First ship insured"),
    kind("InsuranceInvalidatedMsg", Other, "Insurance void"),
    kind("InsuranceIssuedMsg", Other, "Ship insured"),
    kind("InsurancePayoutMsg", Other, "Insurance paid"),
    kind("InvasionCompletedMsg", Other, "Invasion over"),
    kind("InvasionSystemLogin", Other, "Invasion where you are"),
    kind("InvasionSystemStart", Other, "Invasion started"),
    kind("JumpCloneDeletedMsg1", Other, "Jump clone lost"),
    kind("JumpCloneDeletedMsg2", Other, "Jump clone lost"),
    kind("KillReportFinalBlow", Other, "Kill report"),
    kind("KillReportVictim", Other, "Loss report"),
    kind("KillRightAvailable", Other, "Kill right available"),
    kind("KillRightAvailableOpen", Other, "Kill right available"),
    kind("KillRightEarned", Other, "Kill right earned"),
    kind("KillRightUnavailable", Other, "Kill right withdrawn"),
    kind("KillRightUnavailableOpen", Other, "Kill right withdrawn"),
    kind("KillRightUsed", Other, "Kill right used"),
    kind("LPAutoRedeemed", Other, "LP redeemed"),
    kind("LocateCharMsg", Other, "Agent located a pilot"),
    kind("MissionCanceledTriglavian", Other, "Mission cancelled"),
    kind("MissionOfferExpirationMsg", Other, "Mission offer expired"),
    kind("MissionTimeoutMsg", Other, "Mission ran out of time"),
    kind("NPCStandingsGained", Other, "Standing raised"),
    kind("NPCStandingsLost", Other, "Standing lowered"),
    kind("OldLscMessages", Other, "Old message"),
    kind("OperationFinished", Other, "Operation finished"),
    kind("RaffleCreated", Other, "HyperNet offer created"),
    kind("RaffleExpired", Other, "HyperNet offer expired"),
    kind("RaffleFinished", Other, "HyperNet offer finished"),
    kind("ReimbursementMsg", Other, "Reimbursed"),
    kind(
        "ResearchMissionAvailableMsg",
        Other,
        "Research mission available",
    ),
    kind("SPAutoRedeemed", Other, "Skill points redeemed"),
    kind("SeasonalChallengeCompleted", Other, "Challenge completed"),
    kind("SkinSequencingCompleted", Other, "SKIN sequenced"),
    kind(
        "StoryLineMissionAvailableMsg",
        Other,
        "Storyline mission available",
    ),
    kind("TransactionReversalMsg", Other, "Transaction reversed"),
    kind("TutorialMsg", Other, "Tutorial"),
];

/// The type called so. EVE has one with a blank after its name.
pub fn find(name: &str) -> Option<&'static Kind> {
    let name = name.trim();
    KINDS.iter().find(|k| k.name.eq_ignore_ascii_case(name))
}

/// The group of a type that isn't known, by the words in its name.
pub fn guess(name: &str) -> Group {
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let starts = |words: &[&str]| words.iter().any(|w| name.starts_with(w));
    if starts(&["Sov"]) {
        Sovereignty
    } else if has(&["Attack", "LostShields", "LostArmor", "Destroyed"]) {
        Attacked
    } else if starts(&["Structure", "Skyhook", "MercenaryDen"]) {
        Structures
    } else if starts(&["Moonmining"]) {
        Moons
    } else if starts(&["War", "AllWar", "CorpWar", "MutualWar"]) {
        Wars
    } else if starts(&["CorporationGoal"]) {
        Other
    } else if starts(&["Corp"]) {
        Corporation
    } else {
        Other
    }
}

/// "StructureWentAstray" as "Structure went astray".
pub fn in_words(name: &str) -> String {
    let name = name.trim();
    let name = name.strip_suffix("Msg").unwrap_or(name);
    let chars: Vec<char> = name.chars().collect();
    let mut words = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| chars[b]);
        let after = chars.get(i + 1);
        // A capital begins a word, unless it's one of several.
        let ends = before.is_some_and(|b| !b.is_uppercase() && b != ' ');
        let begins = after.is_some_and(|a| a.is_lowercase());
        let new = c.is_uppercase() && i > 0 && (ends || begins);
        if new && !words.ends_with(' ') {
            words.push(' ');
        }
        // Not those of "ESS".
        let alone = begins || after.is_none_or(|a| !a.is_uppercase()) && ends;
        match c {
            '_' => words.push(' '),
            c if i > 0 && alone => words.extend(c.to_lowercase()),
            c => words.push(c),
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Those of ESI on 2026-12-01.
    const ESI: usize = 254;

    #[test]
    fn every_type_is_there_once() {
        let names: HashSet<&str> = KINDS.iter().map(|k| k.name).collect();
        assert_eq!((names.len(), KINDS.len()), (ESI, ESI));
        assert_eq!(find("WarAdopted ").map(|k| k.group), Some(Wars));
        for group in Group::ALL {
            assert!(KINDS.iter().any(|k| k.group == group), "{group:?}");
        }
        for kind in KINDS {
            assert!(
                kind.short.len() <= 44 && !kind.short.ends_with('.'),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_new_type_goes_by_its_words() {
        for (name, group, words) in [
            (
                "StructureAttackedAgain",
                Attacked,
                "Structure attacked again",
            ),
            ("SkyhookWentAstrayMsg", Structures, "Skyhook went astray"),
            ("SovHubDestroyed", Sovereignty, "Sov hub destroyed"),
            ("MoonminingPaused", Moons, "Moonmining paused"),
            ("WarPaused", Wars, "War paused"),
            ("CorpPicnic", Corporation, "Corp picnic"),
            ("ESSBankEmpty", Other, "ESS bank empty"),
            ("", Other, ""),
            ("日本", Other, "日本"),
        ] {
            assert_eq!(find(name), None);
            assert_eq!((guess(name), in_words(name).as_str()), (group, words));
        }
    }
}
