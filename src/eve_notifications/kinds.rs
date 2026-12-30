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
    /// Not among EVE's notifications: see `crate::contracts`.
    Contracts,
    /// See `crate::mail`.
    Mail,
    Other,
}

impl Group {
    pub const ALL: [Group; 10] = [
        Group::Attacked,
        Group::RunningLow,
        Group::Structures,
        Group::Sovereignty,
        Group::Moons,
        Group::Wars,
        Group::Corporation,
        Group::Contracts,
        Group::Mail,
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
            Group::Contracts => "Contracts",
            Group::Mail => "Mail",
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
            Group::Contracts => "contracts",
            Group::Mail => "mail",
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
            Group::Contracts => "about contracts",
            Group::Mail => "by mail",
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
    /// "Shields lost".
    pub short: &'static str,
}

const fn kind(name: &'static str, group: Group, short: &'static str) -> Kind {
    Kind { name, group, short }
}

use Group::{
    Attacked, Contracts, Corporation, Mail, Moons, Other, RunningLow, Sovereignty, Structures, Wars,
};

pub const KINDS: &[Kind] = &[
    kind("StructureUnderAttack", Attacked, "Under attack"),
    kind("StructureLostShields", Attacked, "Shields lost"),
    kind("StructureLostArmor", Attacked, "Armor lost"),
    kind("StructureDestroyed", Attacked, "Destroyed"),
    kind("SkyhookUnderAttack", Attacked, "Under attack"),
    kind("SkyhookLostShields", Attacked, "Shields lost"),
    kind("SkyhookDestroyed", Attacked, "Destroyed"),
    kind("OrbitalAttacked", Attacked, "Under attack"),
    kind("OrbitalReinforced", Attacked, "Reinforced"),
    kind("MercenaryDenAttacked", Attacked, "Under attack"),
    kind("MercenaryDenReinforced", Attacked, "Reinforced"),
    kind("TowerAlertMsg", Attacked, "Under attack"),
    kind("StationAggressionMsg1", Attacked, "Under attack"),
    kind("StationAggressionMsg2", Attacked, "Under attack"),
    kind("DistrictAttacked", Attacked, "Under attack"),
    kind("StructureFuelAlert", RunningLow, "Low on fuel"),
    kind(
        "StructureLowReagentsAlert",
        RunningLow,
        "Low on Magmatic Gas",
    ),
    kind(
        "StructureNoReagentsAlert",
        RunningLow,
        "Out of Magmatic Gas",
    ),
    kind("StructureServicesOffline", RunningLow, "Services offline"),
    kind("StructureWentLowPower", RunningLow, "Low Power"),
    kind(
        "StructureImpendingAbandonmentAssetsAtRisk",
        RunningLow,
        "Soon abandoned",
    ),
    kind("TowerResourceAlertMsg", RunningLow, "Low on fuel"),
    kind("StructureAnchoring", Structures, "Anchoring"),
    kind("StructureOnline", Structures, "Online"),
    kind("StructureUnanchoring", Structures, "Unanchoring"),
    kind("StructureWentHighPower", Structures, "Full Power"),
    kind("OwnershipTransferred", Structures, "Ownership transferred"),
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
        "Moved into Asset Safety",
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
    kind("SkyhookDeployed", Structures, "Started onlining"),
    kind("SkyhookOnline", Structures, "Online"),
    kind("MercenaryDenNewMTO", Structures, "New mercenary operation"),
    kind("AllAnchoringMsg", Structures, "Control tower anchored"),
    kind("StationConquerMsg", Structures, "Station conquered"),
    kind("StationStateChangeMsg", Structures, "Station changed"),
    kind("EntosisCaptureStarted", Sovereignty, "Being captured"),
    kind("SovereigntyIHDamageMsg", Sovereignty, "Under attack"),
    kind("SovereigntySBUDamageMsg", Sovereignty, "Under attack"),
    kind("SovereigntyTCUDamageMsg", Sovereignty, "Under attack"),
    kind("SovStructureReinforced", Sovereignty, "Reinforced"),
    kind(
        "SovCommandNodeEventStarted",
        Sovereignty,
        "Command nodes decloak",
    ),
    kind("SovStructureDestroyed", Sovereignty, "Destroyed"),
    kind("SovStationEnteredFreeport", Sovereignty, "Freeport mode"),
    kind("SovDisruptorMsg", Sovereignty, "Blockade Unit detected"),
    kind("AllStructVulnerableMsg", Sovereignty, "Claim vulnerable"),
    kind("AllStrucInvulnerableMsg", Sovereignty, "Claim stable"),
    kind("SovAllClaimAquiredMsg", Sovereignty, "Claim gained"),
    kind("SovAllClaimLostMsg", Sovereignty, "Sovereignty lost"),
    kind("SovCorpClaimFailMsg", Sovereignty, "Claim failed"),
    kind("CorpStructLostMsg", Sovereignty, "Hub lost"),
    kind(
        "SovStructureSelfDestructRequested",
        Sovereignty,
        "Self-destruct initiated",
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
    kind(
        "SovCorpBillLateMsg",
        Sovereignty,
        "Sovereignty bill almost due",
    ),
    kind(
        "InfrastructureHubBillAboutToExpire",
        Sovereignty,
        "Hub's bill about to expire",
    ),
    kind(
        "IHubDestroyedByBillFailure",
        Sovereignty,
        "Self-destructed, bills unpaid",
    ),
    kind("MoonminingExtractionStarted", Moons, "Extraction started"),
    kind("MoonminingExtractionFinished", Moons, "Extraction finished"),
    kind(
        "MoonminingExtractionCancelled",
        Moons,
        "Extraction cancelled",
    ),
    kind("MoonminingLaserFired", Moons, "Moondrill fired"),
    kind(
        "MoonminingAutomaticFracture",
        Moons,
        "Extraction autofractured",
    ),
    kind("WarDeclared", Wars, "War declared"),
    kind("AllWarDeclaredMsg", Wars, "War declared"),
    kind("AllianceWarDeclaredV2", Wars, "War declared"),
    kind("CorpWarDeclaredMsg", Wars, "War declared"),
    kind("CorpWarDeclaredV2", Wars, "War declared"),
    kind("DeclareWar", Wars, "War declared"),
    kind("CorpWarFightingLegalMsg", Wars, "War started"),
    kind("WarRetracted", Wars, "War retracted"),
    kind("AllWarRetractedMsg", Wars, "War retracted"),
    kind("CorpWarRetractedMsg", Wars, "War retracted"),
    kind("RetractsWar", Wars, "War retracted"),
    kind("WarRetractedByConcord", Wars, "CONCORD invalidates war"),
    kind("WarConcordInvalidates", Wars, "CONCORD invalidates war"),
    kind("WarInvalid", Wars, "CONCORD invalidates war"),
    kind("AllWarInvalidatedMsg", Wars, "CONCORD invalidates war"),
    kind("CorpWarInvalidatedMsg", Wars, "CONCORD invalidates war"),
    kind(
        "WarEndedHqSecurityDrop",
        Wars,
        "War ends, headquarters unsafe",
    ),
    kind("WarHQRemovedFromSpace", Wars, "War HQ lost"),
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
    kind("OfferedToAlly", Wars, "Offered to ally"),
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
    kind("MutualWarInviteSent", Wars, "Mutual war invite"),
    kind("MutualWarInviteAccepted", Wars, "Mutual war accepted"),
    kind("MutualWarInviteRejected", Wars, "Mutual war declined"),
    kind("MutualWarExpired", Wars, "Mutual war expires"),
    kind(
        "CorpBecameWarEligible",
        Wars,
        "Eligible for war declarations",
    ),
    kind(
        "CorpNoLongerWarEligible",
        Wars,
        "No longer eligible for war declarations",
    ),
    kind("CorpAppNewMsg", Corporation, "New application"),
    kind("CorpAppInvitedMsg", Corporation, "Invited to join"),
    kind("CorpAppAcceptMsg", Corporation, "Application accepted"),
    kind("CorpAppRejectMsg", Corporation, "Application rejected"),
    kind(
        "CorpAppRejectCustomMsg",
        Corporation,
        "Application rejected",
    ),
    kind("CharAppAcceptMsg", Corporation, "New member"),
    kind("CharAppRejectMsg", Corporation, "Invitation rejected"),
    kind("CharAppWithdrawMsg", Corporation, "Application withdrawn"),
    kind("DustAppAcceptedMsg", Corporation, "Application accepted"),
    kind("CharLeftCorpMsg", Corporation, "Member left"),
    kind("CharTerminationMsg", Corporation, "Member retired"),
    kind("CorporationLeft", Corporation, "Quit a corporation"),
    kind("CorpKicked", Corporation, "Kicked from a corporation"),
    kind("CorpNewCEOMsg", Corporation, "New CEO"),
    kind("CorpVoteCEORevokedMsg", Corporation, "CEO's roles revoked"),
    kind("CorpVoteMsg", Corporation, "Corporate vote"),
    kind("CorpNewsMsg", Corporation, "Corporation news"),
    kind("CorpTaxChangeMsg", Corporation, "Tax rate changed"),
    kind("CorpDividendMsg", Corporation, "Dividend paid"),
    kind("CorpLiquidationMsg", Corporation, "Liquidation settlement"),
    kind("CorpOfficeExpirationMsg", Corporation, "Lease expiration"),
    kind(
        "OfficeLeaseCanceledInsufficientStandings",
        Corporation,
        "Office closed over standings",
    ),
    kind("CorpAllBillMsg", Corporation, "Bill to pay"),
    kind("AllMaintenanceBillMsg", Corporation, "Maintenance bill due"),
    kind(
        "BillOutOfMoneyMsg",
        Corporation,
        "Insufficient funds for bill",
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
    kind("AgentRetiredTrigravian", Other, "Agent unavailable"),
    kind(
        "BattlePunishFriendlyFire",
        Other,
        "Standings loss from friendly fire",
    ),
    kind("BountyClaimMsg", Other, "Bounty payment"),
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
    kind("ContactEdit", Other, "Contact level modified"),
    kind("ContainerPasswordMsg", Other, "Container password"),
    kind(
        "ContractRegionChangedToPochven",
        Other,
        "Contract region changed",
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
    kind(
        "DailyItemRewardAutoClaimed",
        Other,
        "Daily reward auto-redeemed",
    ),
    kind("ESSMainBankLink", Other, "ESS main bank intrusion"),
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
        "Alliance expelled from the militia",
    ),
    kind(
        "FWAllianceKickedCeoIndividualStanding",
        Other,
        "Alliance expelled from the militia",
    ),
    kind(
        "FWAllianceWarningMsg",
        Other,
        "Alliance's militia standing low",
    ),
    kind("FWCharKickMsg", Other, "Expelled from the militia"),
    kind("FWCharRankGainMsg", Other, "Militia promotion"),
    kind("FWCharRankLossMsg", Other, "Militia demotion"),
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
        "Corporation expelled from the militia",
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
        "Corporation expelled from the militia",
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
    kind("FacWarLPPayoutEvent", Other, "Militia LP awarded"),
    kind("FacWarLPPayoutKill", Other, "Militia LP awarded"),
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
    kind("FreelanceProjectCreated", Other, "Freelance job created"),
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
    kind("InsuranceInvalidatedMsg", Other, "Insurance invalidated"),
    kind("InsuranceIssuedMsg", Other, "Insurance issued"),
    kind("InsurancePayoutMsg", Other, "Insurance paid"),
    kind("InvasionCompletedMsg", Other, "Invasion over"),
    kind("InvasionSystemLogin", Other, "Invasion where you are"),
    kind("InvasionSystemStart", Other, "Invasion started"),
    kind("JumpCloneDeletedMsg1", Other, "Jump clone destroyed"),
    kind("JumpCloneDeletedMsg2", Other, "Jump clone destroyed"),
    kind("KillReportFinalBlow", Other, "Kill report"),
    kind("KillReportVictim", Other, "Loss report"),
    kind("KillRightAvailable", Other, "Kill right available"),
    kind("KillRightAvailableOpen", Other, "Kill right available"),
    kind("KillRightEarned", Other, "Kill right earned"),
    kind("KillRightUnavailable", Other, "Kill right unavailable"),
    kind("KillRightUnavailableOpen", Other, "Kill right unavailable"),
    kind("KillRightUsed", Other, "Kill right used"),
    kind("LPAutoRedeemed", Other, "Goal reward received"),
    kind("LocateCharMsg", Other, "Agent located a pilot"),
    kind("MissionCanceledTriglavian", Other, "Mission cancelled"),
    kind("MissionOfferExpirationMsg", Other, "Mission offer expired"),
    kind("MissionTimeoutMsg", Other, "Mission ran out of time"),
    kind("NPCStandingsChanged", Other, "Standings changed"),
    kind("NPCStandingsGained", Other, "Standings increased"),
    kind("NPCStandingsLost", Other, "Standings decreased"),
    kind("OldLscMessages", Other, "Old message"),
    kind("OperationFinished", Other, "Operation finished"),
    kind("RaffleCreated", Other, "HyperNet offer created"),
    kind("RaffleExpired", Other, "HyperNet offer expired"),
    kind("RaffleFinished", Other, "HyperNet offer completed"),
    kind("ReimbursementMsg", Other, "Reimbursed"),
    kind(
        "ResearchMissionAvailableMsg",
        Other,
        "Research mission available",
    ),
    kind("SPAutoRedeemed", Other, "Skill point reward received"),
    kind(
        "SeasonalChallengeCompleted",
        Other,
        "Event challenge completed",
    ),
    kind("SkinSequencingCompleted", Other, "SKIN sequenced"),
    kind(
        "StoryLineMissionAvailableMsg",
        Other,
        "Storyline mission available",
    ),
    kind("TransactionReversalMsg", Other, "Transaction reversed"),
    kind("TutorialMsg", Other, "Tutorial"),
    // Ours: EVE notifies of these in the game only.
    kind("ContractAccepted", Contracts, "Contract accepted"),
    kind("ContractFinished", Contracts, "Contract finished"),
    kind("ContractFailed", Contracts, "Contract failed"),
    kind("ContractRejected", Contracts, "Contract rejected"),
    kind("ContractExpired", Contracts, "Contract expired"),
    kind("ContractAssigned", Contracts, "Contract assigned to you"),
    kind("MailPersonal", Mail, "Personal"),
    kind("MailCorporation", Mail, "Corporation"),
    kind("MailAlliance", Mail, "Alliance"),
    kind("MailList", Mail, "Mailing Lists"),
];

/// Something the player can pick: a group, or what's called the same in it,
/// which may be several types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pick {
    Group(Group),
    Called(Group, &'static str),
}

impl Pick {
    pub fn group(self) -> Group {
        match self {
            Pick::Group(group) | Pick::Called(group, _) => group,
        }
    }

    /// "Sovereignty", or "Shields lost".
    pub fn label(self) -> &'static str {
        match self {
            Pick::Group(group) => group.label(),
            Pick::Called(_, short) => short,
        }
    }

    fn types(self) -> impl Iterator<Item = &'static Kind> {
        KINDS.iter().filter(move |k| match self {
            Pick::Group(group) => k.group == group,
            Pick::Called(group, short) => (k.group, k.short) == (group, short),
        })
    }

    /// What there is to pick in a group, each once, in the order of the types.
    pub fn within(group: Group) -> Vec<Pick> {
        let mut all: Vec<Pick> = Vec::new();
        for kind in KINDS.iter().filter(|k| k.group == group) {
            let pick = Pick::Called(group, kind.short);
            if !all.contains(&pick) {
                all.push(pick);
            }
        }
        all
    }
}

/// Whether a type is among these: groups, and single types of others.
pub fn has(groups: &[Group], types: &[String], group: Group, name: &str) -> bool {
    groups.contains(&group) || types.iter().any(|t| t.eq_ignore_ascii_case(name.trim()))
}

/// How much of `pick` is among them: all, some or none of it.
pub fn how_much(groups: &[Group], types: &[String], pick: Pick) -> Option<bool> {
    let mut there = pick.types().map(|k| has(groups, types, k.group, k.name));
    let first = there.next().unwrap_or(false);
    there.all(|there| there == first).then_some(first)
}

/// Put `pick` among them, or take it out. A group that's all there is one
/// again.
pub fn put(groups: &mut Vec<Group>, types: &mut Vec<String>, pick: Pick, there: bool) {
    let group = pick.group();
    let is = |kind: &Kind, name: &String| name.eq_ignore_ascii_case(kind.name);
    if groups.contains(&group) {
        groups.retain(|g| *g != group);
        types.extend(Pick::Group(group).types().map(|k| k.name.to_string()));
    }
    types.retain(|name| !pick.types().any(|k| is(k, name)));
    if there {
        types.extend(pick.types().map(|k| k.name.to_string()));
    }
    if Pick::Group(group)
        .types()
        .all(|k| types.iter().any(|name| is(k, name)))
    {
        types.retain(|name| !Pick::Group(group).types().any(|k| is(k, name)));
        groups.push(group);
        groups.sort_by_key(|g| *g as usize);
    }
}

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
    /// Those only Rift knows of.
    const RIFTS: usize = 1;
    /// Of contracts and mail.
    const OURS: usize = 10;

    #[test]
    fn every_type_is_there_once() {
        let names: HashSet<&str> = KINDS.iter().map(|k| k.name).collect();
        let all = ESI + RIFTS + OURS;
        assert_eq!((names.len(), KINDS.len()), (all, all));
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
    fn groups_and_single_types_are_picked() {
        let (mut groups, mut types) = (vec![Moons], Vec::new());
        let ready = Pick::Called(Moons, "Extraction finished");
        put(&mut groups, &mut types, ready, false);
        assert_eq!((groups.len(), types.len()), (0, 4));
        let much = |groups: &[Group], types: &[String], pick| how_much(groups, types, pick);
        assert_eq!(much(&groups, &types, Pick::Group(Moons)), None);
        assert_eq!(much(&groups, &types, ready), Some(false));
        assert!(has(&groups, &types, Moons, "MoonminingLaserFired"));
        assert!(!has(&groups, &types, Moons, "MoonminingExtractionFinished"));
        // All of it is the group again, also what EVE adds to it.
        put(&mut groups, &mut types, ready, true);
        assert_eq!((groups.clone(), types.len()), (vec![Moons], 0));
        assert!(has(&groups, &types, Moons, "MoonminingPaused"));
        // Six types are called the same.
        let declared = Pick::Called(Wars, "War declared");
        put(&mut groups, &mut types, declared, true);
        assert!(has(&groups, &types, Wars, "CorpWarDeclaredMsg") && types.len() == 6);
        put(&mut groups, &mut types, Pick::Group(Wars), true);
        assert_eq!((groups.clone(), types.len()), (vec![Moons, Wars], 0));
        put(&mut groups, &mut types, Pick::Group(Wars), false);
        assert_eq!((groups, types.len()), (vec![Moons], 0));
        for group in Group::ALL {
            let within = Pick::within(group);
            assert!(!within.is_empty());
            let unique: HashSet<&Pick> = within.iter().collect();
            assert_eq!(unique.len(), within.len());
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
