//! What a sync copies, by group ([`Group`]), and which of the main's chat
//! channels each character gets ([`Channel`]). The idea of the groups, and
//! some of the settings in them, are inspired by EVE Wrench.
//!
//! A character's open channels are a list in `core_char_`'s
//! `ui/chatchannels`, of (ID, ID with its corporation, system..., name).
//! Their windows, and the stacks these are tabs of, are under `windows`
//! with the ID in their names. Closing a channel in the game takes it off
//! the list and says its window isn't open; the window keeps its place in
//! its stack. [`merge`] does the same.

use super::marshal::{self, Error, Node};
use super::merge::{self, KEEP};

/// Settings copied together, or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    WindowLayout,
    ChatChannels,
    Neocom,
    InfoPanels,
    /// The colours of the client's windows. Custom themes are in the account's
    /// file: they're added to those it has.
    ColourTheme,
    /// All else in the character's file.
    OtherCharacter,
    Overview,
    Shortcuts,
    Sound,
    Camera,
    Market,
    ProbeFormations,
    Confirmations,
    /// All else in the account's file.
    OtherAccount,
}

type Paths = &'static [&'static [&'static str]];

impl Group {
    /// Those in a character's file.
    pub const CHARACTER: &[Group] = &[
        Group::WindowLayout,
        Group::ChatChannels,
        Group::Neocom,
        Group::InfoPanels,
        Group::ColourTheme,
        Group::OtherCharacter,
    ];
    /// Those in an account's.
    pub const ACCOUNT: &[Group] = &[
        Group::Overview,
        Group::Shortcuts,
        Group::Sound,
        Group::Camera,
        Group::Market,
        Group::ProbeFormations,
        Group::Confirmations,
        Group::OtherAccount,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::WindowLayout => "Window Layout",
            Group::ChatChannels => "Chat Channels",
            Group::Neocom => "Neocom",
            Group::InfoPanels => "Info Panels",
            Group::ColourTheme => "Colour Theme",
            Group::Overview => "Overview",
            Group::Shortcuts => "Keyboard Shortcuts",
            Group::Sound => "Sound",
            Group::Camera => "Camera and Effects",
            Group::Market => "Market and Contracts",
            Group::ProbeFormations => "Probe Formations",
            Group::Confirmations => "Silenced Confirmations",
            Group::OtherCharacter | Group::OtherAccount => "Everything Else",
        }
    }

    /// Where its settings are, as in [`KEEP`]. None for all that's in no
    /// other group.
    fn paths(self) -> Option<Paths> {
        Some(match self {
            Group::WindowLayout => &[
                &["windows", "*Windows"],
                &["windows", "windowSizes*"],
                &["windows", "preferredIdxInStack*"],
                &["dockPanels"],
            ],
            Group::ChatChannels => &[&["ui", "chatchannels"]],
            Group::Neocom => &[&["ui", "neocom*"]],
            Group::InfoPanels => &[&["ui", "InfoPanelModes_*"]],
            Group::ColourTheme => &[
                &["windows", "wndColorThemeID"],
                &["ui", "only_tint_active_window"],
                &["ui", "shiptheme"],
            ],
            Group::Overview => &[
                &["overview"],
                &["defaultoverview"],
                &["ui", "overview*"],
                &["tabgroups", "overview*"],
            ],
            Group::Shortcuts => &[&["cmd"]],
            Group::Sound => &[&["audio"]],
            Group::Camera => &[
                &["ui", "camera*"],
                &["ui", "spaceMouse*"],
                &["ui", "offsetUIwithCamera"],
                &["ui", "invertCameraZoom"],
                &["ui", "advancedCamera"],
                &["ui", "missilesEnabled"],
                &["ui", "turretsEnabled"],
                &["ui", "trailsEnabled"],
                &["ui", "effectsEnabled"],
                &["ui", "explosionEffectsEnabled"],
                &["ui", "gpuParticlesEnabled"],
                &["ui", "droneModelsEnabled"],
                &["ui", "modelSkinsInSpaceEnabled"],
                &["ui", "UI_ASTEROID_*"],
            ],
            Group::Market => &[
                &["ui", "market*"],
                &["ui", "minEdit_market*"],
                &["ui", "maxEdit_market*"],
                &["ui", "quickbar*"],
                &["ui", "contracts_search_*"],
                &["ui", "mycontracts_*"],
            ],
            Group::ProbeFormations => &[&["ui", "probescanning.*"]],
            Group::Confirmations => &[&["suppress"], &["ui", "suppress"]],
            Group::OtherCharacter | Group::OtherAccount => return None,
        })
    }
}

/// What belongs to the character rather than to its layout: a part of
/// [`KEEP`]. Each keeps its own unless it's chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Own {
    HudPositions,
    WeaponGroups,
    DroneGroups,
    AutoRepeat,
    Distances,
    Inventory,
    Tabs,
    Route,
    Notifications,
    Industry,
    Opportunities,
    Values,
}

impl Own {
    pub const ALL: &[Own] = &[
        Own::HudPositions,
        Own::WeaponGroups,
        Own::DroneGroups,
        Own::AutoRepeat,
        Own::Distances,
        Own::Inventory,
        Own::Tabs,
        Own::Route,
        Own::Notifications,
        Own::Industry,
        Own::Opportunities,
        Own::Values,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Own::HudPositions => "HUD Module Positions",
            Own::WeaponGroups => "Weapon Groups",
            Own::DroneGroups => "Drone Groups",
            Own::AutoRepeat => "Module Auto-Repeat",
            Own::Distances => "Orbit, Range and Warp Distances",
            Own::Inventory => "Inventory State",
            Own::Tabs => "Selected Chat and Intel Tabs",
            Own::Route => "Autopilot Route",
            Own::Notifications => "Read Notifications",
            Own::Industry => "Industry Jobs",
            Own::Opportunities => "Tracked Opportunities",
            Own::Values => "Asset and Contract Values",
        }
    }

    /// Its paths of [`KEEP`] in an account's file.
    fn of_account(self) -> Paths {
        match self {
            Own::HudPositions => &[&["ui", "slotOrder"]],
            Own::WeaponGroups => &[&["ui", "linkedWeapons_groupsDict"]],
            Own::DroneGroups => &[&["ui", "droneBlah2"], &["ui", "drones_favoriteGroupID_*"]],
            _ => &[],
        }
    }

    /// And in a character's.
    fn of_character(self) -> Paths {
        match self {
            Own::HudPositions | Own::WeaponGroups => &[],
            Own::DroneGroups => &[&["ui", "listgroups", "dronegroups"]],
            Own::AutoRepeat => &[&["autorepeat"], &["autoreload"]],
            Own::Distances => &[&["ui", "defaultType*Dist"]],
            Own::Inventory => &[
                &["unseenInventoryItems"],
                &["ui", "fittingInvCombo"],
                &["ui", "containerSortIconsBy_fittingInv_*"],
                &["ui", "invTreeViewEntryToggle_*"],
                &["ui", "invLastOpenContainerData_*"],
            ],
            Own::Tabs => &[&["tabgroups", "[0-9]*"], &["tabgroups", "ChatWindowStack*"]],
            Own::Route => &[&["ui", "autopilot_waypoints"], &["ui", "fleetReconnect"]],
            Own::Notifications => &[
                &["notifications", "lastSeenNotification*"],
                &["ui", "mail_lastnotification"],
            ],
            Own::Industry => &[&["ui", "industry_*"]],
            Own::Opportunities => &[&["ui", "tracked_opportunities_*"]],
            Own::Values => &[
                &["ui", "*_last_update"],
                &["ui", "*_requires_update"],
                &["ui", "assets_value"],
                &["ui", "contract_value"],
                &["ui", "market_value"],
                &["ui", "plex_value"],
                &["ui", "mycontracts_filter_owner"],
            ],
        }
    }

    /// Whether some of it is in an account's file.
    pub fn in_account(self) -> bool {
        !self.of_account().is_empty()
    }

    /// Whether some of it is in a character's.
    pub fn in_character(self) -> bool {
        !self.of_character().is_empty()
    }

    fn has(self, path: &[&str]) -> bool {
        let mut its = self.of_account().iter().chain(self.of_character());
        its.any(|p| *p == path)
    }
}

/// How one file is copied to another.
#[derive(Debug, Clone, Default)]
pub struct Choice<'a> {
    /// Copied too, though it's each character's own.
    pub own: &'a [Own],
    /// The target keeps its own of these.
    pub left_out: &'a [Group],
    /// IDs of the source's channels the target doesn't get.
    pub closed: &'a [String],
}

impl Choice<'_> {
    /// Whether it's the source's file as it is.
    pub fn is_whole(&self) -> bool {
        Own::ALL.iter().all(|o| self.own.contains(o))
            && self.left_out.is_empty()
            && self.closed.is_empty()
    }
}

/// `src`, whose groups are `groups`, with what's chosen of it left as it is
/// in `tgt`. Without a `tgt` that's left out.
pub fn merge(
    src: &[u8],
    tgt: Option<&[u8]>,
    groups: &[Group],
    choice: &Choice,
) -> Result<Vec<u8>, Error> {
    let dict = |data: &[u8]| match marshal::load(data)? {
        Node::Dict(items) => Ok(items),
        _ => Err(Error("unexpected settings layout".into())),
    };
    let src = dict(src)?;
    let tgt = tgt.map(dict).transpose()?.unwrap_or_default();
    let paths_of = |out: bool| {
        groups
            .iter()
            .filter(move |g| choice.left_out.contains(g) == out)
            .filter_map(|g| g.paths())
            .flatten()
    };
    let rest_left_out = groups
        .iter()
        .any(|g| g.paths().is_none() && choice.left_out.contains(g));
    let mut items = if rest_left_out {
        // The other way round: its own file, with what is copied.
        merge::take(&tgt, &src, paths_of(false))
    } else {
        merge::take(&src, &tgt, paths_of(true))
    };
    let (copied, kept): (Vec<_>, Vec<_>) =
        (KEEP.iter()).partition(|path| choice.own.iter().any(|o| o.has(path)));
    items = merge::take(&items, &tgt, kept.into_iter());
    // Also of a group that isn't.
    items = merge::take(&items, &src, copied.into_iter());
    let in_account = groups.contains(&Group::OtherAccount);
    if in_account {
        // The account's own, whatever else is copied: the main's are added.
        items = merge::take(&items, &tgt, [CUSTOM_THEMES].iter());
    }
    let mut root = Node::Dict(items);
    if in_account && !choice.left_out.contains(&Group::ColourTheme) {
        add_themes(&mut root, &Node::Dict(src));
    }
    let chat = choice.left_out.contains(&Group::ChatChannels);
    if !chat {
        close(&mut root, choice.closed);
    }
    if chat || !choice.closed.is_empty() || choice.left_out.contains(&Group::WindowLayout) {
        open_windows_as_listed(&mut root);
    }
    marshal::dump_checked(&root, "merged")
}

/// An account's custom colour themes: a list, each with its `id`.
const CUSTOM_THEMES: &[&str] = &["ui", "custom_color_themes"];

/// The setting with an account's custom themes.
fn custom_themes(root: &Node) -> Option<&Node> {
    root.get("ui")?.get("custom_color_themes")
}

/// The custom themes in it, if they're a list, as EVE writes them.
fn theme_list(setting: &Node) -> Option<&[Node]> {
    match setting.value().get("themes")? {
        Node::Seq { items, .. } => Some(items),
        _ => None,
    }
}

fn theme_id(theme: &Node) -> Option<&str> {
    theme.get("id")?.key_str()
}

/// Whether an account has custom themes that aren't among `src`'s.
pub fn has_other_themes(src: &[u8], tgt: &[u8]) -> bool {
    let (Ok(src), Ok(tgt)) = (marshal::load(src), marshal::load(tgt)) else {
        return false;
    };
    let ids = |root: &Node| -> Vec<String> {
        let list = custom_themes(root).and_then(theme_list).unwrap_or_default();
        (list.iter().filter_map(theme_id))
            .map(String::from)
            .collect()
    };
    let known = ids(&src);
    ids(&tgt).iter().any(|id| !known.contains(id))
}

/// The custom theme a character has on, by its ID: none if it's one of EVE's.
pub fn custom_theme_of(character: &[u8]) -> Option<String> {
    let root = marshal::load(character).ok()?;
    let id = root.get("windows")?.get("wndColorThemeID")?;
    let id = id.value().key_str()?;
    (!id.contains('/')).then(|| id.to_string())
}

/// `tgt`, an account's file, with the custom themes of `src` as well. None if
/// it has them all as they are.
pub fn with_themes(src: &[u8], tgt: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let (src, mut tgt) = (marshal::load(src)?, marshal::load(tgt)?);
    if !add_themes(&mut tgt, &src) {
        return Ok(None);
    }
    marshal::dump_checked(&tgt, "themes").map(Some)
}

/// Add the custom themes of `src` to those of an account, in the place of the
/// same ones it has. Whether anything changed.
fn add_themes(root: &mut Node, src: &Node) -> bool {
    let Some(theirs) = custom_themes(src) else {
        return false;
    };
    let Some(new) = theme_list(theirs) else {
        return false;
    };
    let mut all = match custom_themes(root) {
        Some(own) => match theme_list(own) {
            Some(own) => own.to_vec(),
            // Not as EVE writes them now: better left alone.
            None => return false,
        },
        None => Vec::new(),
    };
    let before = all.clone();
    for theme in new {
        // One that can't be told from another would be added at each sync.
        // No character can have it on either: that goes by the ID.
        let Some(id) = theme_id(theme) else {
            continue;
        };
        match all.iter_mut().find(|t| theme_id(t) == Some(id)) {
            Some(there) => there.clone_from(theme),
            None => all.push(theme.clone()),
        }
    }
    if all == before {
        return false;
    }
    let mut setting = theirs.clone();
    let list = child(value(&mut setting), "themes").expect("it has a list");
    // A list with its length, whatever that is.
    *list = Node::Seq {
        op: 0x15,
        items: all,
    };
    let Node::Dict(groups) = root else {
        return false;
    };
    let is = |name: &'static str| move |(k, _): &(Node, Node)| k.key_str() == Some(name);
    let Node::Dict(from) = src else { return false };
    if !groups.iter().any(is("ui")) {
        let name = from.iter().find(|entry| is("ui")(entry));
        let Some((name, _)) = name else { return false };
        groups.push((name.clone(), Node::Dict(Vec::new())));
    }
    let Some(Node::Dict(ui)) = child(root, "ui") else {
        return false;
    };
    match ui.iter_mut().find(|entry| is("custom_color_themes")(entry)) {
        Some((_, there)) => *there = setting,
        None => {
            let Some(Node::Dict(its)) = src.get("ui") else {
                return false;
            };
            let Some((name, _)) = its.iter().find(|entry| is("custom_color_themes")(entry)) else {
                return false;
            };
            ui.push((name.clone(), setting));
        }
    }
    true
}

/// `tgt` with `group` as it is in `src`.
pub fn copy(src: &Node, tgt: &Node, group: Group) -> Node {
    let (Node::Dict(src), Node::Dict(tgt)) = (src, tgt) else {
        return tgt.clone();
    };
    let paths = group.paths().into_iter().flatten();
    Node::Dict(merge::take(tgt, src, paths))
}

/// One of a character's open channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: String,
    pub name: String,
}

/// The channels open in a character's file that can be chosen: not Local,
/// Corp, Alliance and Fleet, which EVE opens by itself, nor private
/// conversations.
pub fn channels(data: &[u8]) -> Result<Vec<Channel>, Error> {
    let root = marshal::load(data)?;
    let list = root.get("ui").and_then(|ui| ui.get("chatchannels"));
    let Some(Node::Seq { items, .. }) = list.map(Node::value) else {
        return Ok(Vec::new());
    };
    let channel = |entry: &Node| {
        let Node::Seq { items, .. } = entry else {
            return None;
        };
        let id = items.first()?.key_str()?.to_string();
        if !(id.starts_with("player_") || id.starts_with("system_")) {
            return None;
        }
        let name = items.get(2).and_then(Node::key_str).unwrap_or(&id);
        let name = name.to_string();
        Some(Channel { id, name })
    };
    Ok(items.iter().filter_map(channel).collect())
}

fn child<'a>(node: &'a mut Node, key: &str) -> Option<&'a mut Node> {
    let Node::Dict(items) = node else {
        return None;
    };
    let (_, value) = items.iter_mut().find(|(k, _)| k.key_str() == Some(key))?;
    Some(value)
}

/// What's in a setting, which is stored as (last access time, value).
fn value(node: &mut Node) -> &mut Node {
    if !matches!(node, Node::Seq { op: 0x2C, items } if items.len() == 2) {
        return node;
    }
    match node {
        Node::Seq { items, .. } => &mut items[1],
        _ => unreachable!("a pair"),
    }
}

fn id_of(entry: &Node) -> Option<&str> {
    match entry {
        Node::Seq { items, .. } => items.first()?.key_str(),
        _ => None,
    }
}

/// The list of open channels. EVE writes a tuple of three for each.
fn listed(root: &mut Node) -> Option<&mut Node> {
    let list = value(child(child(root, "ui")?, "chatchannels")?);
    matches!(list, Node::Seq { .. }).then_some(list)
}

fn close(root: &mut Node, ids: &[String]) {
    let Some(Node::Seq { op, items }) = listed(root) else {
        return;
    };
    items.retain(|entry| id_of(entry).is_none_or(|id| !ids.iter().any(|i| i == id)));
    // Those of none, one and two are written without their number.
    *op = match *op {
        0x14 | 0x24 | 0x25 | 0x2C => 0x14,
        list => list,
    };
}

/// Have the window of each channel open if the channel is on the list. EVE
/// makes one for those without.
fn open_windows_as_listed(root: &mut Node) {
    let Some(Node::Seq { items, .. }) = listed(root) else {
        return;
    };
    let open: Vec<String> = items.iter().filter_map(id_of).map(String::from).collect();
    let windows = child(root, "windows").and_then(|w| child(w, "openWindows"));
    let Some(Node::Dict(windows)) = windows.map(value) else {
        return;
    };
    for (window, is_open) in windows {
        let id = (window.key_str()).and_then(|w| w.strip_prefix("chatchannel_"));
        // Private conversations are never on the list.
        if let Some(id) = id.filter(|id| !id.starts_with("private_")) {
            *is_open = true_or_false(open.iter().any(|o| o == id));
        }
    }
}

/// True or False.
fn true_or_false(on: bool) -> Node {
    Node::Raw {
        bytes: vec![if on { 0x1F } else { 0x20 }],
        key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::marshal::test_util::*;
    use super::*;

    const OPS: &str = "player_0a";
    const INTEL: &str = "player_0b";

    fn channel(id: &str, name: &str) -> Node {
        seq(vec![s(id), s(id), u(name)])
    }

    /// A character's file: its channels, a window for each of `windows`, all
    /// tabs of one stack, and its Neocom.
    fn file(open: &[(&str, &str)], windows: &[(&str, bool)], neocom: i32) -> Vec<u8> {
        let mut list = vec![seq(vec![s("local"), s("local_30001161"), s("Local")])];
        list.extend(open.iter().map(|(id, name)| channel(id, name)));
        let window = |id: &str| s(&format!("chatchannel_{id}"));
        let is_open = windows
            .iter()
            .map(|(id, on)| (window(id), true_or_false(*on)));
        let stacks = windows.iter().map(|(id, _)| (window(id), s("575")));
        marshal::dump(&dict(vec![
            (
                s("ui"),
                dict(vec![
                    (s("chatchannels"), setting(seq(list))),
                    (s("neocomWidth"), setting(i(neocom))),
                    (s("other"), setting(i(neocom))),
                ]),
            ),
            (
                s("windows"),
                dict(vec![
                    (s("openWindows"), setting(dict(is_open.collect()))),
                    (s("stacksWindows"), setting(dict(stacks.collect()))),
                ]),
            ),
        ]))
    }

    fn names(data: &[u8]) -> Vec<String> {
        channels(data)
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect()
    }

    fn at<'a>(root: &'a Node, group: &str, key: &str) -> &'a Node {
        root.get(group).unwrap().get(key).unwrap().value()
    }

    fn both() -> (Vec<u8>, Vec<u8>) {
        let main = [(OPS, "Ana's Ops"), (INTEL, "Catch Intel")];
        (
            file(&main, &[(OPS, true), (INTEL, true), ("private_1", true)], 1),
            file(&[(OPS, "Ana's Ops")], &[(OPS, true)], 2),
        )
    }

    #[test]
    fn lists_the_channels_there_is_a_choice_of() {
        assert_eq!(names(&both().0), ["Ana's Ops", "Catch Intel"]);
        assert!(names(&marshal::dump(&dict(vec![]))).is_empty());
    }

    #[test]
    fn a_channel_not_for_it_is_closed_as_eve_does() {
        let (main, alt) = both();
        let closed = [OPS.to_string()];
        let choice = Choice {
            closed: &closed,
            ..Choice::default()
        };
        let out = merge(&main, Some(&alt), Group::CHARACTER, &choice).unwrap();
        assert_eq!(names(&out), ["Catch Intel"]);
        let root = marshal::load(&out).unwrap();
        let open = at(&root, "windows", "openWindows");
        assert_eq!(
            open.get("chatchannel_player_0a"),
            Some(&true_or_false(false))
        );
        assert_eq!(
            open.get("chatchannel_player_0b"),
            Some(&true_or_false(true))
        );
        assert_eq!(
            open.get("chatchannel_private_1"),
            Some(&true_or_false(true))
        );
        // It keeps its place in the stack.
        let stacks = at(&root, "windows", "stacksWindows");
        assert_eq!(stacks.get("chatchannel_player_0a"), Some(&s("575")));
    }

    #[test]
    fn all_ticked_is_what_it_was() {
        let (main, alt) = both();
        let out = merge(&main, Some(&alt), Group::CHARACTER, &Choice::default()).unwrap();
        assert_eq!(out, merge::merge(&main, &alt).unwrap().data);
    }

    #[test]
    fn keeps_its_own_of_a_group_left_out() {
        let (main, alt) = both();
        let choice = Choice {
            left_out: &[Group::ChatChannels, Group::Neocom],
            ..Choice::default()
        };
        let out = merge(&main, Some(&alt), Group::CHARACTER, &choice).unwrap();
        assert_eq!(names(&out), ["Ana's Ops"]);
        let root = marshal::load(&out).unwrap();
        assert_eq!(at(&root, "ui", "neocomWidth"), &i(2));
        assert_eq!(at(&root, "ui", "other"), &i(1));
        // The main's windows, with only its own channels open.
        let open = at(&root, "windows", "openWindows");
        assert_eq!(
            open.get("chatchannel_player_0b"),
            Some(&true_or_false(false))
        );
    }

    fn theme(id: &str, name: &str) -> Node {
        dict(vec![(s("id"), s(id)), (s("name"), u(name))])
    }

    /// An account's file with these custom themes, in a list as EVE writes one
    /// of that length.
    fn account(themes: Vec<Node>, other: i32) -> Vec<u8> {
        let op = match themes.len() {
            0 => 0x26,
            1 => 0x27,
            _ => 0x15,
        };
        let list = Node::Seq { op, items: themes };
        let themes = dict(vec![(s("themes"), list), (s("version"), i(1))]);
        marshal::dump(&dict(vec![(
            s("ui"),
            dict(vec![
                (s("custom_color_themes"), setting(themes)),
                (s("other"), setting(i(other))),
            ]),
        )]))
    }

    fn themes_in(data: &[u8]) -> Vec<(String, String)> {
        let root = marshal::load(data).unwrap();
        let list = custom_themes(&root).and_then(theme_list).unwrap_or(&[]);
        let of = |t: &Node, k| t.get(k).unwrap().key_str().unwrap().to_string();
        list.iter().map(|t| (of(t, "id"), of(t, "name"))).collect()
    }

    #[test]
    fn custom_themes_are_added_to_those_there() {
        let main = account(vec![theme("a", "New"), theme("b", "Ore")], 1);
        let alt = account(vec![theme("c", "Red"), theme("a", "Old")], 2);
        let its = |left_out: &[Group]| {
            let choice = Choice {
                left_out,
                ..Choice::default()
            };
            merge(&main, Some(&alt), Group::ACCOUNT, &choice).unwrap()
        };
        let pair = |id: &str, name: &str| (id.to_string(), name.to_string());
        let added = [pair("c", "Red"), pair("a", "New"), pair("b", "Ore")];
        let own = [pair("c", "Red"), pair("a", "Old")];
        assert_eq!(themes_in(&its(&[])), added);
        assert_eq!(themes_in(&its(&[Group::ColourTheme])), own);
        // Whether the rest of the file is copied has no say in it.
        let out = its(&[Group::OtherAccount]);
        assert_eq!(themes_in(&out), added);
        let root = marshal::load(&out).unwrap();
        assert_eq!(at(&root, "ui", "other"), &i(2));
        let out = its(&[Group::OtherAccount, Group::ColourTheme]);
        assert_eq!(themes_in(&out), own);
        // Alone, for accounts that nothing else is copied to.
        let alone = with_themes(&main, &alt).unwrap().unwrap();
        assert_eq!(themes_in(&alone), added);
        assert_eq!(with_themes(&main, &alone).unwrap(), None);
        // One that never had any.
        let bare = marshal::dump(&dict(vec![(s("cmd"), dict(vec![]))]));
        let first = with_themes(&main, &bare).unwrap().unwrap();
        assert_eq!(themes_in(&first), themes_in(&main));
        assert!(has_other_themes(&main, &alt) && !has_other_themes(&main, &bare));
    }

    #[test]
    fn a_custom_theme_without_an_id_is_not_added() {
        let nameless = dict(vec![(s("name"), u("Odd"))]);
        let main = account(vec![nameless.clone(), theme("a", "New")], 1);
        let alt = account(vec![nameless.clone()], 2);
        let synced = with_themes(&main, &alt).unwrap().unwrap();
        let root = marshal::load(&synced).unwrap();
        let list = custom_themes(&root).and_then(theme_list).unwrap();
        assert_eq!(list, [nameless, theme("a", "New")]);
        assert_eq!(with_themes(&main, &synced).unwrap(), None);
    }

    #[test]
    fn a_character_keeps_its_theme_if_it_is_not_copied() {
        let of = |id: &str, other| {
            let ui = [("only_tint_active_window", other), ("other", other)];
            let ui = ui.map(|(k, v)| (s(k), setting(i(v)))).to_vec();
            marshal::dump(&dict(vec![
                (s("ui"), dict(ui)),
                (
                    s("windows"),
                    dict(vec![(s("wndColorThemeID"), setting(s(id)))]),
                ),
            ]))
        };
        let main = of("a5bc3bf9-15ce-49e6-bc02-2eab1ff44e4a", 1);
        let alt = of("UI/ColorThemes/ORE", 2);
        assert!(custom_theme_of(&main).is_some() && custom_theme_of(&alt).is_none());
        for (left_out, id, tint) in [(&[][..], &main, 1), (&[Group::ColourTheme], &alt, 2)] {
            let choice = Choice {
                left_out,
                ..Choice::default()
            };
            let out = merge(&main, Some(&alt), Group::CHARACTER, &choice).unwrap();
            let (root, from) = (marshal::load(&out).unwrap(), marshal::load(id).unwrap());
            let theme = |root| at(root, "windows", "wndColorThemeID").clone();
            assert_eq!(theme(&root), theme(&from));
            assert_eq!(at(&root, "ui", "only_tint_active_window"), &i(tint));
            assert_eq!(at(&root, "ui", "other"), &i(1));
        }
    }

    #[test]
    fn what_is_its_own_is_in_one_part_each() {
        for path in KEEP {
            let parts = Own::ALL.iter().filter(|o| o.has(path)).count();
            assert_eq!(parts, 1, "{path:?}");
        }
        let paths = |o: &Own| o.of_account().len() + o.of_character().len();
        assert_eq!(Own::ALL.iter().map(paths).sum::<usize>(), KEEP.len());
    }

    #[test]
    fn copies_a_part_of_its_own_alone() {
        let ship = |n| {
            let own = [("slotOrder", n), ("linkedWeapons_groupsDict", n), ("x", n)];
            let own = own.map(|(k, v)| (s(k), setting(i(v)))).to_vec();
            marshal::dump(&dict(vec![(s("ui"), dict(own))]))
        };
        let (main, alt) = (ship(1), ship(2));
        for left_out in [&[][..], Group::ACCOUNT] {
            let choice = Choice {
                own: &[Own::HudPositions],
                left_out,
                ..Choice::default()
            };
            let out = merge(&main, Some(&alt), Group::ACCOUNT, &choice).unwrap();
            let root = marshal::load(&out).unwrap();
            assert_eq!(at(&root, "ui", "slotOrder"), &i(1));
            assert_eq!(at(&root, "ui", "linkedWeapons_groupsDict"), &i(2));
            let rest = if left_out.is_empty() { 1 } else { 2 };
            assert_eq!(at(&root, "ui", "x"), &i(rest));
        }
    }

    #[test]
    fn copies_only_a_group_without_the_rest() {
        let (main, alt) = both();
        let choice = Choice {
            left_out: &[
                Group::WindowLayout,
                Group::ChatChannels,
                Group::InfoPanels,
                Group::ColourTheme,
                Group::OtherCharacter,
            ],
            ..Choice::default()
        };
        let out = merge(&main, Some(&alt), Group::CHARACTER, &choice).unwrap();
        assert_eq!(names(&out), ["Ana's Ops"]);
        let root = marshal::load(&out).unwrap();
        assert_eq!(at(&root, "ui", "neocomWidth"), &i(1));
        assert_eq!(at(&root, "ui", "other"), &i(2));
    }
}
