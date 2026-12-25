//! Where a character's windows are in the game: the `windows` group of its
//! file (`core_char`), a map from a window's id to a value for each thing
//! kept of it.
//!
//! - `windowSizesAndPositions_1`: x, y, width, height, and the size of the
//!   screen they were saved on, in pixels;
//! - `openWindows`, `minimizedWindows`, `lockedWindows`, `compactWindows`:
//!   on or off;
//! - `stacksWindows`: the stack a window is a tab of. A stack is a window
//!   itself, called by a number (the main chat's is `ChatWindowStack`).
//!
//! A window that rests on the Neocom at the left is stored at x = 0 (and one
//! at the right up to the screen's edge): EVE adds the Neocom when it places
//! it, and so do we ([`Neocom`]).
//!
//! There's one layout for space and stations. EVE also keeps dialogs here,
//! open for ever: [`Layout::windows`] leaves those out, and nothing of
//! theirs is changed. Inspired by EVE Wrench.

use std::time::{SystemTime, UNIX_EPOCH};

use super::marshal::{Key, Node};

const RECTS: &str = "windowSizesAndPositions_1";
const OPEN: &str = "openWindows";
const MINIMIZED: &str = "minimizedWindows";
const LOCKED: &str = "lockedWindows";
const COMPACT: &str = "compactWindows";
const STACKS: &str = "stacksWindows";
const CHAT_STACK: &str = "ChatWindowStack";
const CHANNEL: &str = "chatchannel_";
/// One whose name isn't in the file.
const CHANNEL_NAME: &str = "Channel";

/// EVE's value for a Neocom at the right; any other is at the left.
const ALIGN_RIGHT: f64 = 6.0;
const NEOCOM_WIDTH: i32 = 48;

/// The smallest a window is made here.
pub const MIN: (i32, i32) = (100, 40);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Neocom {
    pub right: bool,
    pub width: i32,
}

impl Neocom {
    /// Where EVE shows what's stored.
    fn place(&self, mut r: Rect, screen: i32) -> Rect {
        if !self.right && r.x == 0 {
            r.x = self.width;
        } else if self.right && r.right() == screen {
            r.x -= self.width;
        }
        r
    }

    /// What EVE stores for what's shown.
    fn store(&self, mut r: Rect, screen: i32) -> Rect {
        if !self.right && r.x == self.width {
            r.x = 0;
        } else if self.right && r.right() == screen - self.width {
            r.x += self.width;
        }
        r
    }
}

/// Where a window can be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Anywhere,
    Space,
    Docked,
}

/// A window, or a stack of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Win {
    pub id: String,
    pub name: String,
    pub place: Place,
    /// Where it's shown.
    pub rect: Rect,
    /// As in the file: with it, what isn't moved is written as it was.
    stored: Rect,
    screen: (i32, i32),
    pub open: bool,
    pub minimized: bool,
    pub locked: bool,
    pub compact: bool,
    /// A stack's tabs: their ids and names, the open ones.
    pub tabs: Vec<(String, String)>,
    /// One Dopamisk has no name for: it may be a dialog, so it isn't drawn
    /// until it's picked.
    pub unknown: bool,
}

impl Win {
    pub fn is_stack(&self) -> bool {
        is_stack(&self.id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub screen: (i32, i32),
    pub neocom: Neocom,
    /// The windows and stacks, by name. No tabs: they go with their stack.
    pub windows: Vec<Win>,
}

impl Layout {
    pub fn get(&self, id: &str) -> Option<&Win> {
        self.windows.iter().find(|w| w.id == id)
    }

    /// The part of the screen windows go in: from, to.
    pub fn room(&self) -> (i32, i32) {
        match self.neocom.right {
            true => (0, self.screen.0 - self.neocom.width),
            false => (self.neocom.width, self.screen.0),
        }
    }

    pub fn set_rect(&mut self, id: &str, rect: Rect) {
        let (neocom, screen) = (self.neocom, self.screen);
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            if w.rect != rect {
                w.rect = rect;
                w.stored = neocom.store(rect, screen.0);
                w.screen = screen;
            }
        }
    }

    /// Those that aren't as in `before`.
    pub fn changed(&self, before: &Layout) -> Vec<Win> {
        let differs = |w: &&Win| before.get(&w.id) != Some(w);
        self.windows.iter().filter(differs).cloned().collect()
    }
}

fn is_stack(id: &str) -> bool {
    id == CHAT_STACK || (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// Windows by their id, with their name in the game, and where they're seen.
const KNOWN: &[(&str, &str, Place)] = {
    use Place::*;
    &[
        ("overview", "Overview", Anywhere),
        ("selecteditemview", "Selected Item", Space),
        ("droneview", "Drones", Space),
        ("directionalScannerWindow", "Directional Scanner", Space),
        ("probeScannerWindow", "Probe Scanner", Space),
        ("MoonScanner", "Moon Scanner", Space),
        ("MiningScanResultsWindow2", "Mining Scan Results", Space),
        ("cargoscanner", "Cargo Scanner", Space),
        ("lobbyWnd", "Station Services", Docked),
        ("repairshop", "Repair Shop", Docked),
        ("tradeWnd", "Trade", Docked),
        ("InventoryStation", "Inventory (Station)", Docked),
        ("InventoryStructure", "Inventory (Structure)", Docked),
        ("StationItems", "Item Hangar", Docked),
        ("StationShips", "Ship Hangar", Docked),
        ("StructureItemHangar", "Item Hangar (Structure)", Docked),
        ("StructureShipHangar", "Ship Hangar (Structure)", Docked),
        ("InventorySpace", "Inventory (Space)", Space),
        ("ActiveShipCargo", "Active Ship Cargo", Anywhere),
        ("ShipDroneBay", "Drone Bay", Anywhere),
        ("assets", "Personal Assets", Anywhere),
        ("fittingWnd", "Fitting", Anywhere),
        ("FittingMgmt", "Fitting Management", Anywhere),
        ("market", "Regional Market", Anywhere),
        ("marketOrders", "Market Orders", Anywhere),
        ("MultiBuy", "Multibuy", Anywhere),
        ("contracts", "Contracts", Anywhere),
        ("industryWnd", "Industry", Anywhere),
        ("planetWindow", "Planetary Industry", Anywhere),
        ("walletWindow", "Wallet", Anywhere),
        ("ledger", "Mining Ledger", Anywhere),
        ("fleetwindow", "Fleet", Anywhere),
        ("watchlistpanel", "Watch List", Anywhere),
        ("locations", "Locations", Anywhere),
        ("standaloneBookmarkWnd", "Locations in System", Anywhere),
        ("mail", "Mail", Anywhere),
        ("calendar", "Calendar", Anywhere),
        ("addressbook", "Contacts", Anywhere),
        ("corporation", "Corporation", Anywhere),
        ("charactersheet", "Character Sheet", Anywhere),
        ("SkillPlanner", "Skills", Anywhere),
        ("infowindow", "Show Info", Anywhere),
        ("AgencyWndNew", "The Agency", Anywhere),
        ("job_board", "Opportunities", Anywhere),
        ("primary_map_panel", "Map", Anywhere),
        ("mapbrowser", "Map Browser", Anywhere),
        ("StructureBrowser", "Structure Browser", Anywhere),
        ("ShipTree", "Ship Tree", Anywhere),
        ("KillReportWnd", "Kill Report", Anywhere),
        ("comparison_window", "Compare Tool", Anywhere),
        ("notepad", "Notepad", Anywhere),
        ("calculator", "Calculator", Anywhere),
        ("logger", "Log and Messages", Anywhere),
        ("XmppChatChannels", "Chat Channels", Anywhere),
        ("help", "Help", Anywhere),
        ("fpsMonitor2", "FPS Monitor", Anywhere),
        (CHAT_STACK, "Chat", Anywhere),
    ]
};

/// Dialogs, and windows about one thing: the client opens them where it
/// likes.
const DIALOGS: &[&str] = &[
    "message",
    "invitestack",
    "setNewName",
    "setQuantityPopup",
    "ship_name_dialog",
    "marketbuyaction",
    "createcontract",
    "contractdetails",
    "MapCmdWindow",
    "SellItemsWindow",
    "TransferMoney",
    "missingSkillbooksWnd",
    "joinFleetConfirmationWnd",
    "buyAllMessageBox",
    "DeliverToStructure",
    "AccessGroupsAddMember",
    "TaskConversationWindow",
    "bookmarkLocationWindow",
    "LinkedBookmarkFolderWindow",
    "select_jobboard_claim_location",
    "NewFeatureNotifyWnd",
    "CovidWindow",
    "telecom",
];
const DIALOG_STARTS: &[&str] = &[
    "contactmanagement_",
    "bookmarkFolderWindow_",
    "ChatInvitation_",
    "Save_ViewFitting_",
    "ViewFitting",
    "groupInfoWnd_",
    "mail_readingWnd_",
    "calendarNewEventWnd_",
];

fn is_dialog(id: &str) -> bool {
    // Those of bookmark folders aren't words: "('myPlaces', ...)".
    id.starts_with('(') || DIALOGS.contains(&id) || DIALOG_STARTS.iter().any(|s| id.starts_with(s))
}

/// Its name, where it's seen, and whether it's one we don't know.
fn describe(id: &str) -> (String, Place, bool) {
    if let Some((_, name, place)) = KNOWN.iter().find(|(known, ..)| *known == id) {
        let place = if id == "overview" {
            Place::Space
        } else {
            *place
        };
        return (name.to_string(), place, false);
    }
    if let Some(n) = id.strip_prefix("overview_").and_then(|n| n.parse().ok()) {
        let n: u32 = n;
        return (
            format!("Overview {}", n.saturating_add(1)),
            Place::Space,
            false,
        );
    }
    if let Some(channel) = id.strip_prefix(CHANNEL) {
        // The others are called by an ID.
        let name = match channel {
            "local" => "Local",
            "corp" => "Corp",
            "alliance" => "Alliance",
            "fleet" => "Fleet Chat",
            _ => CHANNEL_NAME,
        };
        return (name.into(), Place::Anywhere, false);
    }
    (spell_out(id), Place::Anywhere, true)
}

/// Where the window called `id` is seen.
pub fn place_of(id: &str) -> Place {
    describe(id).1
}

/// "PortraitWindow" -> "Portrait".
fn spell_out(id: &str) -> String {
    let short = id.trim_end_matches("Wnd").trim_end_matches("Window");
    let short = if short.is_empty() { id } else { short };
    let mut out = String::new();
    let mut before = ' ';
    for c in short.chars() {
        let c = if c == '_' { ' ' } else { c };
        if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
        }
        match before == ' ' {
            true => out.extend(c.to_uppercase()),
            false => out.push(c),
        }
        before = c;
    }
    out
}

fn entries<'a>(windows: &'a Node, map: &str) -> &'a [(Node, Node)] {
    match windows.get(map).map(Node::value) {
        Some(Node::Dict(items)) => items,
        _ => &[],
    }
}

fn entry<'a>(windows: &'a Node, map: &str, id: &str) -> Option<&'a Node> {
    let mut all = entries(windows, map).iter();
    all.find(|(k, _)| k.key_str() == Some(id)).map(|(_, v)| v)
}

fn is_on(node: &Node) -> Option<bool> {
    match node.op() {
        Some(TRUE) => Some(true),
        Some(FALSE) => Some(false),
        _ => None,
    }
}

fn numbers(node: &Node) -> Option<[i32; 6]> {
    let Node::Seq { items, .. } = node else {
        return None;
    };
    let mut out = [0; 6];
    for (i, n) in out.iter_mut().enumerate() {
        *n = items.get(i)?.number()?.round() as i32;
    }
    Some(out)
}

/// The windows in a character's settings.
pub fn read(root: &Node) -> Result<Layout, String> {
    let windows = root
        .get("windows")
        .ok_or("this character has no windows saved")?;
    let ui = |key: &str| root.get("ui")?.get(key).map(Node::value);
    let neocom = Neocom {
        right: ui("neocomAlign").and_then(Node::number) == Some(ALIGN_RIGHT),
        width: ui("neocomWidth")
            .and_then(Node::number)
            .map_or(NEOCOM_WIDTH, |w| w as i32),
    };
    let compact = ui("window_compact_mode_default")
        .and_then(is_on)
        .unwrap_or(false);
    let on = |map: &str, id: &str| entry(windows, map, id).and_then(is_on);

    let stacks: Vec<(&str, &str)> = entries(windows, STACKS)
        .iter()
        .filter_map(|(k, v)| Some((k.key_str()?, v.key_str()?)))
        .collect();
    let rects: Vec<(&str, [i32; 6])> = entries(windows, RECTS)
        .iter()
        .filter_map(|(k, v)| Some((k.key_str()?, numbers(v)?)))
        .collect();
    // The screen most were saved on: some are left from before.
    let screen = rects
        .iter()
        .map(|(_, r)| (r[4], r[5]))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .max_by_key(|s| {
            let same = rects.iter().filter(|(_, r)| (r[4], r[5]) == *s).count();
            (same, *s)
        })
        .ok_or("this character has no windows saved")?;

    // A player's channel is an ID in its window: its name is in the list of
    // the open ones, (ID, ID with its corporation..., name).
    let listed = match ui("chatchannels") {
        Some(Node::Seq { items, .. }) => &items[..],
        _ => &[],
    };
    let channel = |id: &str| {
        let id = id.strip_prefix(CHANNEL)?;
        listed.iter().find_map(|entry| match entry {
            Node::Seq { items, .. } if items.first()?.key_str() == Some(id) => {
                items.get(2)?.key_str().filter(|name| !name.is_empty())
            }
            _ => None,
        })
    };
    let describe = |id: &str| {
        let (name, place, unknown) = describe(id);
        let name = match channel(id) {
            Some(its) if name == CHANNEL_NAME => its.to_string(),
            _ => name,
        };
        (name, place, unknown)
    };

    let mut out = Vec::new();
    for (id, r) in &rects {
        let stacked = |(window, _): &&(&str, &str)| window == id;
        if is_dialog(id) || stacks.iter().any(|s| stacked(&s)) {
            continue;
        }
        let (mut name, mut place, unknown) = describe(id);
        let mut tabs = Vec::new();
        if is_stack(id) {
            let mut places = Vec::new();
            for (tab, _) in stacks.iter().filter(|(_, stack)| stack == id) {
                if on(OPEN, tab) == Some(true) {
                    let (name, place, _) = describe(tab);
                    tabs.push((tab.to_string(), name));
                    places.push(place);
                }
            }
            tabs.sort_by(|a, b| a.1.cmp(&b.1));
            // One without tabs is left from before: EVE doesn't show it.
            let Some((_, first)) = tabs.first() else {
                continue;
            };
            if *id != CHAT_STACK {
                name = first.clone();
            }
            place = places[0];
            if places.iter().any(|p| *p != place) {
                place = Place::Anywhere;
            }
        }
        let stored = Rect {
            x: r[0],
            y: r[1],
            w: r[2],
            h: r[3],
        };
        out.push(Win {
            name,
            place,
            rect: neocom.place(stored, r[4]),
            stored,
            screen: (r[4], r[5]),
            open: on(OPEN, id).unwrap_or(false) || !tabs.is_empty(),
            minimized: on(MINIMIZED, id).unwrap_or(false),
            locked: on(LOCKED, id).unwrap_or(false),
            compact: on(COMPACT, id).unwrap_or(compact),
            unknown: unknown && tabs.is_empty(),
            tabs,
            id: id.to_string(),
        });
    }
    out.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(Layout {
        screen,
        neocom,
        windows: out,
    })
}

const TRUE: u8 = 0x1F;
const FALSE: u8 = 0x20;

fn raw(op: u8, payload: &[u8], key: Option<Key>) -> Node {
    let mut bytes = vec![op];
    bytes.extend_from_slice(payload);
    Node::Raw { bytes, key }
}

/// A number as EVE writes it: as short as it gets.
fn int(n: i32) -> Node {
    let key = Some(Key::Int(n.into()));
    match n {
        -1 => raw(0x07, &[], key),
        0 => raw(0x08, &[], key),
        1 => raw(0x09, &[], key),
        _ => match (i8::try_from(n), i16::try_from(n)) {
            (Ok(n), _) => raw(0x06, &n.to_le_bytes(), key),
            (_, Ok(n)) => raw(0x05, &n.to_le_bytes(), key),
            _ => raw(0x04, &n.to_le_bytes(), key),
        },
    }
}

fn boolean(on: bool) -> Node {
    raw(if on { TRUE } else { FALSE }, &[], None)
}

/// Text of the client's own, which is ASCII.
fn string(s: &str) -> Node {
    let mut payload = vec![s.len() as u8];
    payload.extend_from_slice(s.as_bytes());
    raw(0x13, &payload, Some(Key::Str(s.into())))
}

/// Now, as EVE counts it: 100 ns since 1601.
fn now() -> Node {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let since = since.unwrap_or_default().as_nanos() / 100;
    let time = since as i64 + 116_444_736_000_000_000;
    let mut payload = vec![8];
    payload.extend_from_slice(&time.to_le_bytes());
    raw(0x2F, &payload, Some(Key::Int(time.into())))
}

/// Have `map` say `value` of the window called `id`, or nothing if None.
fn put(windows: &mut Node, map: &str, id: &str, value: Option<Node>) -> Result<(), String> {
    if entry(windows, map, id) == value.as_ref() {
        return Ok(());
    }
    if windows.get(map).is_none() {
        let Node::Dict(items) = windows else {
            return Err("unexpected windows in the settings".into());
        };
        let empty = Node::Seq {
            op: 0x2C,
            items: vec![now(), Node::Dict(Vec::new())],
        };
        items.push((string(map), empty));
    }
    let Some(Node::Seq { op: 0x2C, items }) = windows.get_mut(map) else {
        return Err(format!("unexpected {map} in the settings"));
    };
    let [time, Node::Dict(all)] = &mut items[..] else {
        return Err(format!("unexpected {map} in the settings"));
    };
    *time = now();
    let at = all.iter().position(|(k, _)| k.key_str() == Some(id));
    match (at, value) {
        (Some(at), Some(value)) => all[at].1 = value,
        (Some(at), None) => drop(all.remove(at)),
        (None, Some(value)) => all.push((string(id), value)),
        (None, None) => {}
    }
    Ok(())
}

fn put_rect(windows: &mut Node, id: &str, r: Rect, screen: (i32, i32)) -> Result<(), String> {
    let all = [r.x, r.y, r.w, r.h, screen.0, screen.1];
    if entry(windows, RECTS, id).and_then(numbers) == Some(all) {
        return Ok(());
    }
    let items = all.into_iter().map(int).collect();
    put(windows, RECTS, id, Some(Node::Seq { op: 0x14, items }))
}

/// Off is what a window without an entry is: none is made for it.
fn put_flag(windows: &mut Node, map: &str, id: &str, on: bool) -> Result<(), String> {
    let is = entry(windows, map, id).and_then(is_on);
    if is == Some(on) || (is.is_none() && !on) {
        return Ok(());
    }
    put(windows, map, id, Some(boolean(on)))
}

/// Have the windows in `changed` be so in a character's settings. For
/// `another` character than the one they were read from, they're stacked as
/// there too, but for the chat channels it doesn't have.
pub fn write(root: &mut Node, changed: &[Win], another: bool) -> Result<(), String> {
    let compact = root
        .get("ui")
        .and_then(|ui| ui.get("window_compact_mode_default"))
        .and_then(|v| is_on(v.value()))
        .unwrap_or(false);
    let windows = root
        .get_mut("windows")
        .ok_or("this character has no windows saved")?;
    for w in changed {
        let has = |windows: &Node, id: &str| entry(windows, RECTS, id).is_some();
        if another && w.id.starts_with(CHANNEL) && !has(windows, &w.id) {
            continue;
        }
        let before = entry(windows, RECTS, &w.id).and_then(numbers);
        put_rect(windows, &w.id, w.stored, w.screen)?;
        put_flag(windows, MINIMIZED, &w.id, w.minimized)?;
        put_flag(windows, LOCKED, &w.id, w.locked)?;
        put_flag(windows, OPEN, &w.id, w.open)?;
        let is = entry(windows, COMPACT, &w.id).and_then(is_on);
        if is.unwrap_or(compact) != w.compact {
            put(windows, COMPACT, &w.id, Some(boolean(w.compact)))?;
        }
        if another && !w.is_stack() {
            put(windows, STACKS, &w.id, None)?;
        }
        for (tab, _) in &w.tabs {
            if another {
                if tab.starts_with(CHANNEL) && !has(windows, tab) {
                    continue;
                }
                put(windows, STACKS, tab, Some(string(&w.id)))?;
                put_flag(windows, OPEN, tab, true)?;
            }
            // A tab that was where its stack is stays with it.
            let at = entry(windows, RECTS, tab).and_then(numbers);
            if at.is_none() || at == before {
                put_rect(windows, tab, w.stored, w.screen)?;
            }
        }
    }
    Ok(())
}

/// Lines a window's edges snap to.
#[derive(Debug, Clone, Default)]
pub struct Lines {
    pub xs: Vec<i32>,
    pub ys: Vec<i32>,
}

/// Many windows end this far from the edges of the screen: EVE leaves it
/// around them when it places them itself.
const MARGIN: i32 = 16;

impl Lines {
    /// The edges of the screen, and of `others`.
    pub fn new(layout: &Layout, others: impl Iterator<Item = Rect>) -> Lines {
        let ((left, right), bottom) = (layout.room(), layout.screen.1);
        let mut xs = vec![left, left + MARGIN, right - MARGIN, right];
        let mut ys = vec![0, MARGIN, bottom - MARGIN, bottom];
        for r in others {
            xs.extend([r.x, r.right()]);
            ys.extend([r.y, r.bottom()]);
        }
        Lines { xs, ys }
    }
}

/// How far to the nearest line from one of `edges`, if it's within `reach`.
fn to_line(lines: &[i32], edges: &[i32], reach: i32) -> i32 {
    let all = edges.iter().flat_map(|e| lines.iter().map(move |l| l - e));
    let near = all.filter(|d| d.abs() <= reach);
    near.min_by_key(|d| d.abs()).unwrap_or(0)
}

/// What of a window is dragged: -1 its left or top edge, 1 its right or
/// bottom edge, 0 neither. (0, 0) moves it.
pub type Grip = (i8, i8);

/// `from` with `grip` dragged by `by`, kept on the screen. It snaps to
/// `lines` within `reach`: none if that's negative.
pub fn drag(
    layout: &Layout,
    from: Rect,
    grip: Grip,
    by: (i32, i32),
    lines: &Lines,
    reach: i32,
) -> Rect {
    let ((left, right), bottom) = (layout.room(), layout.screen.1);
    if grip == (0, 0) {
        let (mut x, mut y) = (from.x + by.0, from.y + by.1);
        x += to_line(&lines.xs, &[x, x + from.w], reach);
        y += to_line(&lines.ys, &[y, y + from.h], reach);
        return Rect {
            x: x.min(right - from.w).max(left),
            y: y.min(bottom - from.h).max(0),
            ..from
        };
    }
    // One axis: its start and end after the drag.
    let axis = |grip: i8, (a, b): (i32, i32), by, lines: &[i32], (low, high), min| {
        let to = |edge: i32| {
            let edge = edge + by;
            edge + to_line(lines, &[edge], reach)
        };
        match grip {
            -1 => (to(a).max(low).min(b - min), b),
            1 => (a, to(b).min(high).max(a + min)),
            _ => (a, b),
        }
    };
    let across = (from.x, from.right());
    let (x, x2) = axis(grip.0, across, by.0, &lines.xs, (left, right), MIN.0);
    let down = (from.y, from.bottom());
    let (y, y2) = axis(grip.1, down, by.1, &lines.ys, (0, bottom), MIN.1);
    Rect {
        x,
        y,
        w: x2 - x,
        h: y2 - y,
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::marshal::test_util::{dict, i, s, seq, setting, u};
    use super::super::marshal::{dump, load};
    use super::*;

    fn at(r: [i32; 4]) -> Node {
        let items = r.into_iter().chain([1920, 1080]).map(i).collect();
        Node::Seq { op: 0x14, items }
    }

    pub fn settings() -> Node {
        let yes = || boolean(true);
        let windows = dict(vec![
            (
                s(RECTS),
                setting(dict(vec![
                    (s("overview"), at([1400, 16, 504, 600])),
                    (s("market"), at([200, 200, 900, 600])),
                    (s("42"), at([0, 700, 400, 380])),
                    (s("99"), at([5, 5, 200, 200])),
                    (s("chatchannel_corp"), at([0, 700, 400, 380])),
                    (u("chatchannel_abc"), at([0, 700, 400, 380])),
                    (s("setNewName"), at([800, 500, 300, 200])),
                    (s("SomethingNewWindow"), at([800, 500, 300, 200])),
                ])),
            ),
            (
                s(OPEN),
                setting(dict(vec![
                    (s("overview"), yes()),
                    (s("42"), yes()),
                    (s("99"), yes()),
                    (s("chatchannel_corp"), yes()),
                    (u("chatchannel_abc"), yes()),
                    (s("setNewName"), yes()),
                ])),
            ),
            (
                s(STACKS),
                setting(dict(vec![
                    (s("chatchannel_corp"), s("42")),
                    (u("chatchannel_abc"), s("42")),
                ])),
            ),
        ]);
        let ui = dict(vec![(s("neocomWidth"), setting(i(50)))]);
        dict(vec![(s("windows"), windows), (s("ui"), ui)])
    }

    #[test]
    fn dialogs_and_empty_stacks_are_left_out() {
        let layout = read(&settings()).unwrap();
        let names: Vec<&str> = layout.windows.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(
            names,
            ["Channel", "Overview", "Regional Market", "Something New"]
        );
        assert_eq!(layout.screen, (1920, 1080));
        assert_eq!(layout.get("42").unwrap().tabs.len(), 2);
        // On the Neocom.
        assert_eq!(layout.get("42").unwrap().rect.x, 50);
        assert!(layout.get("SomethingNewWindow").unwrap().unknown);
    }

    #[test]
    fn channels_have_their_names() {
        let mut root = settings();
        let entry = |id, name| seq(vec![s(id), s(id), u(name)]);
        let list = seq(vec![entry("corp", "corp"), entry("abc", "Ana's Fleet")]);
        if let Some(Node::Dict(ui)) = root.get_mut("ui") {
            ui.push((s("chatchannels"), setting(list)));
        }
        let layout = read(&root).unwrap();
        let tabs = layout.get("42").unwrap().tabs.iter();
        let names: Vec<&str> = tabs.map(|(_, name)| name.as_str()).collect();
        assert_eq!(names, ["Ana's Fleet", "Corp"]);
    }

    #[test]
    fn only_what_changed_is_written() {
        let mut root = settings();
        let before = read(&root).unwrap();
        write(&mut root, &before.windows, false).unwrap();
        assert_eq!(root, settings());

        let mut after = before.clone();
        after.set_rect(
            "42",
            Rect {
                x: 50,
                y: 600,
                w: 500,
                h: 400,
            },
        );
        let changed = after.changed(&before);
        assert_eq!(changed.len(), 1);
        write(&mut root, &changed, false).unwrap();
        let root = load(&dump(&root)).unwrap();
        assert_eq!(read(&root).unwrap(), after);
        let windows = root.get("windows").unwrap();
        // Stored without the Neocom, and its tabs went along.
        for id in ["42", "chatchannel_corp", "chatchannel_abc"] {
            let r = numbers(entry(windows, RECTS, id).unwrap()).unwrap();
            assert_eq!(r, [0, 600, 500, 400, 1920, 1080]);
        }
        let old = settings();
        let old = old.get("windows").unwrap();
        for id in ["overview", "setNewName", "99"] {
            assert_eq!(entry(windows, RECTS, id), entry(old, RECTS, id));
        }
        assert_eq!(windows.get(OPEN), old.get(OPEN));
    }

    #[test]
    fn another_character_gets_no_channel_of_this_one() {
        let layout = read(&settings()).unwrap();
        let mut other = settings();
        let windows = other.get_mut("windows").unwrap();
        for map in [RECTS, OPEN, STACKS] {
            put(windows, map, "chatchannel_abc", None).unwrap();
        }
        // Its corp channel is beside the stack.
        put(windows, STACKS, "chatchannel_corp", None).unwrap();
        write(&mut other, &layout.windows, true).unwrap();
        let tabs = &read(&other).unwrap().get("42").unwrap().tabs.clone();
        assert_eq!(tabs, &[("chatchannel_corp".into(), "Corp".into())]);
        let windows = other.get("windows").unwrap();
        assert!(entry(windows, RECTS, "chatchannel_abc").is_none());
    }

    #[test]
    fn drags_snap_and_stay_on_the_screen() {
        let layout = read(&settings()).unwrap();
        let from = layout.get("market").unwrap().rect;
        let over = layout.get("overview").unwrap().rect;
        let lines = Lines::new(&layout, [over].into_iter());
        // Its right edge to the overview's left one.
        let r = drag(&layout, from, (0, 0), (295, 0), &lines, 10);
        assert_eq!(r.right(), 1400);
        let r = drag(&layout, from, (0, 0), (295, 0), &lines, -1);
        assert_eq!(r.right(), 1395);
        let r = drag(&layout, from, (0, 0), (-900, 2000), &lines, 10);
        assert_eq!((r.x, r.bottom()), (50, 1080));
        // An edge stops before the window is too small.
        let r = drag(&layout, from, (-1, 1), (5000, 0), &lines, 10);
        assert_eq!((r.w, r.right(), r.h), (MIN.0, 1100, 600));
    }

    #[test]
    fn numbers_read_back() {
        for n in [-40_000, -300, -1, 0, 1, 7, 127, 128, 2160, 40_000] {
            assert_eq!(load(&dump(&int(n))).unwrap(), int(n));
            assert_eq!(int(n).number(), Some(n.into()));
        }
    }
}
