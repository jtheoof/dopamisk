//! The contracts the player's characters issued, accepted or were assigned.
//!
//! They're private: all of it stays in memory, and none of it goes in a log,
//! an error or a window's title. What holds it has no `Debug`, for it not to
//! end up in a message by accident.
//!
//! Everything here waits for the network: call it from a worker thread.

pub mod load;
#[cfg(test)]
pub mod tests;
pub mod window;

use crate::eve_login::{Logins, Problem, Use};
use crate::eve_notifications::message::unix_time;
use serde::{Deserialize, Serialize};

/// What a contract to bring something somewhere is called.
pub const COURIER: &str = "Courier";

/// How far one is, as ESI says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Outstanding,
    InProgress,
    /// Done on one side: what's in it waits for the other.
    FinishedIssuer,
    FinishedContractor,
    Finished,
    Cancelled,
    Rejected,
    Failed,
    Deleted,
    Reversed,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    ItemExchange,
    Auction,
    Courier,
    Loan,
    #[serde(other)]
    Unknown,
}

impl Kind {
    /// Those the game lets one create, in its order.
    pub const ALL: [Kind; 3] = [Kind::Auction, Kind::Courier, Kind::ItemExchange];

    /// As the game calls it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::ItemExchange => "Item Exchange",
            Kind::Auction => "Auction",
            Kind::Courier => COURIER,
            Kind::Loan => "Loan",
            Kind::Unknown => "Contract",
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct Contract {
    #[serde(rename = "contract_id")]
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub status: Status,
    /// What its issuer wrote on it.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(rename = "issuer_id")]
    pub issuer: u64,
    /// The corporation of the issuer, and whether it's that one's contract.
    #[serde(rename = "issuer_corporation_id", default)]
    pub issuer_corporation: u64,
    #[serde(default)]
    pub for_corporation: bool,
    /// A character, corporation or alliance. 0: anybody may accept it.
    #[serde(rename = "assignee_id")]
    pub assignee: u64,
    /// 0: nobody accepted it yet.
    #[serde(rename = "acceptor_id")]
    pub acceptor: u64,
    /// In ISK, as the reward and the collateral, which couriers have.
    pub price: Option<f64>,
    pub reward: Option<f64>,
    pub collateral: Option<f64>,
    /// What ends an auction at once.
    pub buyout: Option<f64>,
    /// In m³.
    pub volume: Option<f64>,
    #[serde(rename = "start_location_id")]
    pub start: Option<u64>,
    #[serde(rename = "end_location_id")]
    pub end: Option<u64>,
    /// How long whoever accepts it has for it, for a courier.
    pub days_to_complete: Option<i64>,
    date_issued: String,
    date_expired: String,
    date_accepted: Option<String>,
    date_completed: Option<String>,
}

/// In Unix time.
impl Contract {
    pub fn issued(&self) -> Option<i64> {
        unix_time(&self.date_issued)
    }

    pub fn expires(&self) -> Option<i64> {
        unix_time(&self.date_expired)
    }

    pub fn accepted(&self) -> Option<i64> {
        unix_time(self.date_accepted.as_deref()?)
    }

    pub fn completed(&self) -> Option<i64> {
        unix_time(self.date_completed.as_deref()?)
    }
}

/// The contracts of the last 30 days, and those in progress.
pub fn ask(logins: &Logins, character: u64) -> Result<Vec<Contract>, Problem> {
    let path = format!("characters/{character}/contracts");
    let all = logins.list::<serde_json::Value>(character, Use::Contracts, &path)?;
    let read = all.items.into_iter();
    // One that's odd doesn't spoil the others.
    Ok(read.filter_map(|c| Contract::deserialize(c).ok()).collect())
}

/// Something in a contract.
#[derive(Clone, Deserialize)]
pub struct Item {
    #[serde(rename = "type_id")]
    pub kind: u64,
    pub quantity: u64,
    /// It's what the issuer gives, not what they want for it.
    pub is_included: bool,
    /// For a blueprint that isn't one of a stack, which of the two it is.
    #[serde(default)]
    pub raw_quantity: Option<i64>,
}

/// What somebody offers in an auction.
#[derive(Clone, Deserialize)]
pub struct Bid {
    #[serde(rename = "bidder_id")]
    pub bidder: u64,
    pub amount: f64,
    date_bid: String,
}

impl Bid {
    pub fn at(&self) -> Option<i64> {
        unix_time(&self.date_bid)
    }
}

/// What's in one. None: EVE doesn't tell any more.
pub fn items(logins: &Logins, character: u64, contract: u64) -> Result<Option<Vec<Item>>, Problem> {
    let path = format!("characters/{character}/contracts/{contract}/items");
    logins.find(character, Use::Contracts, &path)
}

/// The bids in an auction. None: EVE doesn't tell any more.
pub fn bids(logins: &Logins, character: u64, contract: u64) -> Result<Option<Vec<Bid>>, Problem> {
    let path = format!("characters/{character}/contracts/{contract}/bids");
    logins.find(character, Use::Contracts, &path)
}

/// Forget what EVE answered, which the client keeps beside what's shown.
pub fn forget_answers(logins: &Logins) {
    logins.api().forget_paths(|path| {
        let way = path.split('?').next().unwrap_or_default();
        let mut parts = way.split('/');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("characters"), _, Some("contracts")) => true,
            // Where they are.
            (Some("universe"), Some("structures"), _) => true,
            _ => false,
        }
    });
}
