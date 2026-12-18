//! Where logins are kept between two runs: the system's keyring, through
//! the Secret Service (GNOME Keyring, KWallet, KeePassXC), and nowhere
//! else. One entry per character.

use super::{Problem, Token};
use serde::{Deserialize, Serialize};

/// A character's login. Printed, it doesn't show the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub name: String,
    /// What the user allowed.
    pub scopes: Vec<String>,
    /// The application it was given to: it counts for no other.
    pub client_id: String,
    /// None once EVE said that it doesn't count any more.
    pub refresh: Option<Token>,
    /// Those of earlier logins, which may count still: for Log Out.
    pub older: Vec<Token>,
}

/// The keyring, or in tests something that stands for it.
pub trait Keep: Send + Sync {
    /// Ask the user to unlock it if it's locked, and to make one if there's
    /// none. Only when they've just asked for something that needs it.
    fn unlock(&self) -> Result<(), Problem>;
    /// `Problem::Locked` if it's locked, without asking anybody.
    fn all(&self) -> Result<Vec<Record>, Problem>;
    fn read(&self, id: u64) -> Result<Option<Record>, Problem>;
    /// In place of what there was of that character.
    fn write(&self, record: &Record) -> Result<(), Problem>;
    fn remove(&self, id: u64) -> Result<(), Problem>;
}

/// The secret part of an entry.
#[derive(Serialize, Deserialize)]
struct Written {
    name: String,
    scopes: Vec<String>,
    client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    older_tokens: Vec<String>,
}

impl Record {
    fn written(&self) -> String {
        let written = Written {
            name: self.name.clone(),
            scopes: self.scopes.clone(),
            client_id: self.client_id.clone(),
            refresh_token: self.refresh.as_ref().map(|t| t.reveal().to_string()),
            older_tokens: self.older.iter().map(|t| t.reveal().to_string()).collect(),
        };
        serde_json::to_string(&written).unwrap_or_default()
    }

    fn read(id: u64, secret: &[u8]) -> Option<Record> {
        let written: Written = serde_json::from_slice(secret).ok()?;
        Some(Record {
            id,
            name: written.name,
            scopes: written.scopes,
            client_id: written.client_id,
            refresh: written.refresh_token.map(Token::new),
            older: written.older_tokens.into_iter().map(Token::new).collect(),
        })
    }
}

#[cfg(unix)]
pub use service::Keyring;

#[cfg(unix)]
mod service {
    use super::*;
    use futures::executor::block_on;
    use oo7::dbus::{Collection, Error, Item, Service};

    /// What our entries are found by. Not "dopamisk": other programs may
    /// keep tokens of theirs under it.
    const SERVICE: (&str, &str) = ("service", "dopamisk-eve-login");
    const CHARACTER: &str = "character";

    pub struct Keyring;

    fn problem(e: Error) -> Problem {
        match e {
            Error::Dismissed => Problem::Locked,
            Error::Service(oo7::dbus::ServiceError::IsLocked(_)) => Problem::Locked,
            e => Problem::Keyring(e.to_string()),
        }
    }

    async fn service() -> Result<Service, Problem> {
        Service::new().await.map_err(|e| {
            eprintln!("EVE login: no keyring: {e}");
            Problem::NoKeyring
        })
    }

    /// The user's own one. None if there's none yet.
    async fn collection() -> Result<Option<Collection>, Problem> {
        let service = service().await?;
        let found = service.with_alias(Service::DEFAULT_COLLECTION).await;
        found.map_err(problem)
    }

    async fn items(id: Option<u64>) -> Result<Vec<Item>, Problem> {
        let Some(collection) = collection().await? else {
            return Ok(Vec::new());
        };
        let id = id.map(|id| id.to_string());
        let mut attributes = vec![SERVICE];
        attributes.extend(id.as_ref().map(|id| (CHARACTER, id.as_str())));
        let items = collection.search_items(&attributes).await;
        let items = items.map_err(problem)?;
        if !items.is_empty() && collection.is_locked().await.map_err(problem)? {
            return Err(Problem::Locked);
        }
        Ok(items)
    }

    async fn record(item: &Item) -> Result<Option<Record>, Problem> {
        let attributes = item.attributes().await.map_err(problem)?;
        let id = attributes.get(CHARACTER).and_then(|id| id.parse().ok());
        let secret = item.secret().await.map_err(problem)?;
        let record = id.and_then(|id| Record::read(id, secret.as_bytes()));
        if record.is_none() {
            eprintln!("EVE login: an entry in the keyring can't be read");
        }
        Ok(record)
    }

    impl Keep for Keyring {
        fn unlock(&self) -> Result<(), Problem> {
            block_on(async {
                let service = service().await?;
                let collection = service.default_collection().await.map_err(problem)?;
                if collection.is_locked().await.map_err(problem)? {
                    collection.unlock(None).await.map_err(problem)?;
                }
                // Whatever the service said of it.
                match collection.is_locked().await.map_err(problem)? {
                    true => Err(Problem::Locked),
                    false => Ok(()),
                }
            })
        }

        fn all(&self) -> Result<Vec<Record>, Problem> {
            block_on(async {
                let mut records = Vec::new();
                for item in items(None).await? {
                    records.extend(record(&item).await?);
                }
                Ok(records)
            })
        }

        fn read(&self, id: u64) -> Result<Option<Record>, Problem> {
            block_on(async {
                match items(Some(id)).await?.first() {
                    Some(item) => record(item).await,
                    None => Ok(None),
                }
            })
        }

        fn write(&self, record: &Record) -> Result<(), Problem> {
            block_on(async {
                let collection = collection().await?.ok_or(Problem::NoKeyring)?;
                let id = record.id.to_string();
                let attributes = vec![SERVICE, (CHARACTER, id.as_str())];
                // What the keyring's own window shows.
                let label = format!("Dopamisk: {}'s login with EVE", record.name);
                let secret = oo7::Secret::text(record.written());
                let made = collection.create_item(&label, &attributes, secret, true, None);
                made.await.map(|_| ()).map_err(problem)
            })
        }

        fn remove(&self, id: u64) -> Result<(), Problem> {
            block_on(async {
                for item in items(Some(id)).await? {
                    item.delete(None).await.map_err(problem)?;
                }
                Ok(())
            })
        }
    }
}

/// Windows isn't supported for now.
#[cfg(windows)]
pub struct Keyring;

#[cfg(windows)]
impl Keep for Keyring {
    fn unlock(&self) -> Result<(), Problem> {
        Err(Problem::NoKeyring)
    }
    fn all(&self) -> Result<Vec<Record>, Problem> {
        Err(Problem::NoKeyring)
    }
    fn read(&self, _: u64) -> Result<Option<Record>, Problem> {
        Err(Problem::NoKeyring)
    }
    fn write(&self, _: &Record) -> Result<(), Problem> {
        Err(Problem::NoKeyring)
    }
    fn remove(&self, _: u64) -> Result<(), Problem> {
        Err(Problem::NoKeyring)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_written_and_read_and_shows_no_token() {
        let record = Record {
            id: 7,
            name: "Ana Prime".into(),
            scopes: vec!["some.scope.v1".into()],
            client_id: "client".into(),
            refresh: Some(Token::new("made-up".into())),
            older: vec![Token::new("made-up-before".into())],
        };
        let written = record.written();
        assert_eq!(Record::read(7, written.as_bytes()), Some(record.clone()));
        assert!(!format!("{record:?}").contains("made-up"));
        let gone = Record {
            refresh: None,
            ..record
        };
        assert_eq!(Record::read(7, gone.written().as_bytes()), Some(gone));
        assert_eq!(Record::read(7, b"{"), None);
    }
}
