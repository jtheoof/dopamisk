//! The dialogs with "Don't show again" that an account doesn't see any
//! more. The client keeps them in its `suppress` group, each as
//! `suppress.<dialog>` -> (when, button), and answers the dialog with that
//! button by itself: a dialog can only be silenced with the button its
//! asker goes on for, Yes (6) or OK (1).
//!
//! `assets/eve/confirmations.json` has the dialogs, with that button where
//! it's known. Inspired by EVE Wrench, whose list it is.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::marshal::{self, Key, Node};

const GROUP: &str = "suppress";
const PREFIX: &str = "suppress.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Question,
    Warning,
    Notice,
    /// The page that introduces a window.
    Welcome,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Dialog {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// The button it's silenced with, if it's known.
    pub answer: Option<u8>,
}

/// All of them, by title.
pub fn all() -> &'static [Dialog] {
    static ALL: LazyLock<Vec<Dialog>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../assets/eve/confirmations.json"))
            .expect("the list of dialogs is valid")
    });
    &ALL
}

/// None and False: it's shown.
fn is_silenced(setting: &Node) -> bool {
    !matches!(setting.value().op(), Some(0x01 | 0x20))
}

/// The dialogs an account has silenced, also those that aren't in [`all`].
pub fn silenced(root: &Node) -> BTreeSet<String> {
    let Some(Node::Dict(items)) = root.get(GROUP) else {
        return BTreeSet::new();
    };
    let on = items.iter().filter(|(_, v)| is_silenced(v));
    on.filter_map(|(k, _)| Some(k.key_str()?.strip_prefix(PREFIX)?.to_string()))
        .collect()
}

/// Silence the dialogs that are true in `changes`, and show the others
/// again. Those silenced already keep their answer.
pub fn change(root: &mut Node, changes: &BTreeMap<String, bool>) -> Result<(), String> {
    let odd = "its settings aren't as expected; nothing changed";
    if root.get(GROUP).is_none() {
        let Node::Dict(groups) = root else {
            return Err(odd.into());
        };
        groups.push((text(GROUP), Node::Dict(Vec::new())));
    }
    let Some(Node::Dict(items)) = root.get_mut(GROUP) else {
        return Err(odd.into());
    };
    for (dialog, &silence) in changes {
        let name = format!("{PREFIX}{dialog}");
        let at = items.iter().position(|(k, _)| k.key_str() == Some(&name));
        let was = at.is_some_and(|at| is_silenced(&items[at].1));
        if silence == was {
            continue;
        }
        if let Some(at) = at {
            items.remove(at);
        }
        if silence {
            let known = all().iter().find(|d| d.key == *dialog);
            let answer = known
                .and_then(|d| d.answer)
                .ok_or_else(|| format!("nobody knows the answer to {dialog}; nothing changed"))?;
            let setting = Node::Seq {
                op: 0x2C,
                items: vec![now(), byte(answer)],
            };
            items.push((text(&name), setting));
        }
    }
    Ok(())
}

fn text(s: &str) -> Node {
    let mut bytes = vec![0x13];
    marshal::size(s.len(), &mut bytes);
    bytes.extend(s.bytes());
    Node::Raw {
        bytes,
        key: Some(Key::Str(s.into())),
    }
}

/// A small whole number as the client writes it: 1 has an opcode.
fn byte(n: u8) -> Node {
    let bytes = match n {
        1 => vec![0x09],
        _ => vec![0x06, n],
    };
    Node::Raw {
        bytes,
        key: Some(Key::Int(n.into())),
    }
}

/// The time now, as a FILETIME: 100 ns since 1601.
fn now() -> Node {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let time = (since.as_nanos() / 100) as i64 + 116_444_736_000_000_000;
    let mut bytes = vec![0x2F, 8];
    bytes.extend(time.to_le_bytes());
    Node::Raw {
        bytes,
        key: Some(Key::Int(time.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::super::marshal::test_util::*;
    use super::*;

    fn set(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    fn account() -> Node {
        let off = Node::Raw {
            bytes: vec![0x20],
            key: None,
        };
        let off = Node::Seq {
            op: 0x2C,
            items: vec![now(), off],
        };
        dict(vec![
            (s("ui"), dict(vec![])),
            (
                s("suppress"),
                dict(vec![
                    (s("suppress.AskQuitGame"), setting(i(6))),
                    (s("suppress.SomethingNew"), setting(i(6))),
                    (s("suppress.Shown"), off),
                    (s("other"), setting(i(3))),
                ]),
            ),
        ])
    }

    #[test]
    fn the_list_is_sound() {
        let keys: BTreeSet<&str> = all().iter().map(|d| &*d.key).collect();
        assert_eq!(keys.len(), all().len());
        assert!(all().iter().all(|d| matches!(d.answer, None | Some(1 | 6))));
        assert!(all().iter().all(|d| !d.title.is_empty()));
    }

    #[test]
    fn reads_and_changes_them() {
        let mut root = account();
        assert_eq!(silenced(&root), set(&["AskQuitGame", "SomethingNew"]));
        let kept = root.get("suppress").unwrap().get("suppress.AskQuitGame");
        let kept = kept.cloned();
        let changes = [
            ("AskQuitGame", true),
            ("SomethingNew", false),
            ("ConfirmPlugInImplant", true),
            ("Shown", false),
        ];
        let changes = changes.map(|(k, on)| (k.to_string(), on)).into();
        change(&mut root, &changes).unwrap();
        assert_eq!(
            silenced(&root),
            set(&["AskQuitGame", "ConfirmPlugInImplant"])
        );
        let group = root.get("suppress").unwrap();
        assert_eq!(group.get("suppress.AskQuitGame").cloned(), kept);
        assert!(group.get("other").is_some());
        // As it's written and read again.
        let data = marshal::dump_checked(&root, "test").unwrap();
        assert_eq!(marshal::load(&data).unwrap(), root);
    }

    #[test]
    fn an_account_without_any_gets_the_group() {
        let mut root = dict(vec![(s("ui"), dict(vec![]))]);
        change(&mut root, &[("AskQuitGame".to_string(), true)].into()).unwrap();
        assert_eq!(silenced(&root), set(&["AskQuitGame"]));
        marshal::dump_checked(&root, "test").unwrap();
    }

    #[test]
    fn an_unknown_answer_is_refused() {
        let unknown = all().iter().find(|d| d.answer.is_none()).unwrap();
        assert!(change(&mut account(), &[(unknown.key.clone(), true)].into()).is_err());
    }
}
