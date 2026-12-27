//! The keys of the addresses, kept in the system's keyring, one entry per
//! source. A key is only for the website it was given for: one for another
//! isn't found, so that it can't be sent there once the address is changed.

use super::renewed::replace;
use crate::eve_login::Token;
use futures::executor::block_on;
use oo7::dbus::{Collection, Error, Service};

/// The keys of one kind of source.
#[derive(Debug, Clone, Copy)]
pub struct Keys {
    /// What their entries are found by, apart from the others'.
    pub service: &'static str,
    /// What an entry is, before the source's name: "key of the mining
    /// source".
    pub what: &'static str,
}

const SERVICE: &str = "service";
const SOURCE: &str = "source";
/// The origin of its address, such as `https://mining.example`.
const SITE: &str = "site";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoKeyring,
    Locked,
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::NoKeyring => f.write_str(
                "There's no keyring to keep the key in. Install and start one, such as GNOME \
                 Keyring or KWallet.",
            ),
            Trouble::Locked => f.write_str("The keyring is locked."),
            Trouble::Other(why) => write!(f, "The keyring didn't work: {why}."),
        }
    }
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Self {
        match e {
            Error::Dismissed => Trouble::Locked,
            Error::Service(oo7::dbus::ServiceError::IsLocked(_)) => Trouble::Locked,
            e => Trouble::Other(e.to_string()),
        }
    }
}

async fn service() -> Result<Service, Trouble> {
    Service::new().await.map_err(|_| Trouble::NoKeyring)
}

impl Keys {
    /// The key of the source `id` for `site`; None if it has none. These wait,
    /// for the keyring or the user: not for the UI thread.
    pub fn read(&self, id: &str, site: &str) -> Result<Option<Token>, Trouble> {
        block_on(async {
            let service = service().await?;
            let found = service.with_alias(Service::DEFAULT_COLLECTION).await?;
            let Some(collection) = found else {
                return Ok(None);
            };
            let found = [(SERVICE, self.service), (SOURCE, id), (SITE, site)];
            let items = collection.search_items(&found).await?;
            let Some(item) = items.first() else {
                return Ok(None);
            };
            // Nobody is asked to unlock it for something in the background.
            if collection.is_locked().await? {
                return Err(Trouble::Locked);
            }
            let secret = item.secret().await?;
            let key = String::from_utf8(secret.as_bytes().to_vec());
            Ok(key.ok().map(Token::new))
        })
    }

    /// What it's called in the keyring.
    pub fn label(&self, name: &str) -> String {
        format!("Dopamisk: the {} {name}", self.what)
    }

    /// Keep `key` for the source `id` at `site`. The user may be asked to unlock the
    /// keyring.
    pub fn write(&self, id: &str, site: &str, name: &str, key: &Token) -> Result<(), Trouble> {
        block_on(async {
            let service = service().await?;
            let collection = service.default_collection().await?;
            unlock_it(&collection).await?;
            let label = self.label(name);
            let secret = oo7::Secret::text(key.reveal());
            let attributes = [(SERVICE, self.service), (SOURCE, id), (SITE, site)];
            collection
                .create_item(&label, &attributes, secret, true, None)
                .await?;
            Ok(())
        })
    }

    /// Put `key` in the place of `was`, if that's still what the source `id`
    /// has for `site`. Whether it was. Nobody is asked to unlock the keyring.
    pub fn renew(&self, id: &str, site: &str, was: &Token, key: &Token) -> Result<bool, Trouble> {
        let write = |key: &Token| self.set(id, site, key);
        replace(was, key, || self.read(id, site), write)
    }

    /// Change the key that's there.
    fn set(&self, id: &str, site: &str, key: &Token) -> Result<(), Trouble> {
        block_on(async {
            let service = service().await?;
            let found = service.with_alias(Service::DEFAULT_COLLECTION).await?;
            let Some(collection) = found else {
                return Ok(());
            };
            let found = [(SERVICE, self.service), (SOURCE, id), (SITE, site)];
            let items = collection.search_items(&found).await?;
            if let Some(item) = items.first() {
                item.set_secret(oo7::Secret::text(key.reveal())).await?;
            }
            Ok(())
        })
    }

    /// Delete the keys of the source `id`, but for the one for `site`.
    pub fn keep_only(&self, id: &str, site: Option<&str>) -> Result<(), Trouble> {
        block_on(async {
            let service = service().await?;
            let found = service.with_alias(Service::DEFAULT_COLLECTION).await?;
            if let Some(collection) = found {
                let ours = [(SERVICE, self.service), (SOURCE, id)];
                // Searched for, as a locked keyring may not say what an item's
                // attributes are.
                let keep = match site {
                    Some(site) => {
                        let keep = [(SERVICE, self.service), (SOURCE, id), (SITE, site)];
                        collection.search_items(&keep).await?
                    }
                    None => Vec::new(),
                };
                for item in collection.search_items(&ours).await? {
                    if !keep.iter().any(|k| k.path() == item.path()) {
                        item.delete(None).await?;
                    }
                }
            }
            Ok(())
        })
    }
}

pub fn unlock() -> Result<(), Trouble> {
    block_on(async {
        let service = service().await?;
        unlock_it(&service.default_collection().await?).await
    })
}

async fn unlock_it(collection: &Collection) -> Result<(), Trouble> {
    if collection.is_locked().await? {
        collection.unlock(None).await?;
    }
    // Whatever the service said of it.
    match collection.is_locked().await? {
        true => Err(Trouble::Locked),
        false => Ok(()),
    }
}
