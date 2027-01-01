//! The Intel Scanner's window: scans in tabs, each the pilots of a Local
//! member list, in a table filled in as EVE's public API and zKillboard
//! answer, or a d-scan put in order.
//!
//! [`Scanner`] (the state) keeps the scans, asks about their pilots, and
//! lives on with the window closed. `view` draws it, `options` what the
//! user can choose, `share` copies a scan as a picture
//! or a link, `held` who was tackled where a d-scan was made. What a scan is,
//! and all that's asked, is in `crate::scanner`, without widgets.

mod held;
mod options;
mod share;
mod view;

use std::collections::HashSet;
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, FocusHandle, Task, WeakEntity, Window};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::clock::LocalTime;
use crate::config::{Config, ScannerSettings};
use crate::mining::copied::Copied as Mined;
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{icons, Act, Groups, MenuItem};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots;
use crate::scanner::clipboard::{Clipboard, Found, Pasted, Watched};
use crate::scanner::dscan::{DScan, Filter, Section};
use crate::scanner::fleet::Fleet;
use crate::scanner::focus::Game;
use crate::scanner::load::{self, Loading, Update};
use crate::scanner::parse::{self, Copied};
use crate::scanner::pilots::{sorted_by, Column, LeftOut, Roster};
use crate::tackled::held::Held;
use crate::tackled::message::To;
pub use view::ScannerView;

/// Scans kept; the oldest goes when another comes.
const SCANS: usize = 8;
/// Answers that come within this time are shown together.
const GATHER: Duration = Duration::from_millis(200);

pub struct Scanner {
    shared: Shared,
    /// Itself, for its window's menu.
    this: WeakEntity<Scanner>,
    /// Oldest first, as the tabs.
    scans: Vec<Scan>,
    /// The one shown, an index in `scans`.
    active: usize,
    /// The options are shown in place of the scan.
    options: bool,
    next_id: u64,
    /// None when there's no thread to watch it.
    clipboard: Option<Clipboard>,
    game: Game,
    /// Who's left out, as of the last scan or change.
    left_out: LeftOut,
    fleet: Fleet,
    /// The pointer is over the pilots: they stay in their places.
    held: bool,
    /// Friends are to be left out once it isn't.
    waits: bool,
    /// What went wrong, shown over the top right of the scan without moving
    /// anything. It stays until something else is done.
    problem: Option<String>,
    /// Sees what became of those held where a scan was made.
    held_task: Option<Task<()>>,
    /// The Paste button's.
    paste_focus: FocusHandle,
    /// The window's, while it's open.
    view: Option<WeakEntity<ScannerView>>,
}

/// Where one is in the window: the options, or a scan by its ID, if there's
/// any.
#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    Options,
    Scan(Option<u64>),
}

pub struct Scan {
    id: u64,
    /// When it was copied, EVE time: "18:04".
    at: String,
    copied: Copied,
    content: Content,
    /// Where it is on dscan.info, once it was shared.
    link: Option<SharedLink>,
    /// How far the button is that puts it there and copies the link, and the
    /// one that copies it as a picture.
    sharing: Act,
    copying: Act,
    /// Who of mine was held there.
    held: Option<Held>,
    /// Which of the texts for them was copied last.
    told: Option<(To, Act)>,
}

struct SharedLink {
    url: String,
    /// Since when it's there.
    at: i64,
}

pub enum Content {
    Pilots {
        roster: Roster,
        /// They stop asking when the scan is closed.
        loading: Vec<Loading>,
    },
    DScan {
        scan: DScan,
        filter: Filter,
        sections: Vec<Section>,
    },
}

impl Scan {
    /// The tab's label.
    fn title(&self) -> String {
        match &self.content {
            Content::Pilots { roster, .. } => match roster.order[..] {
                [only] => format!("{} {}", roster.pilots[only].name, self.at),
                _ => format!("{} Pilots {}", roster.order.len(), self.at),
            },
            Content::DScan { scan, .. } => {
                format!("{} {}", scan.system.unwrap_or("D-Scan"), self.at)
            }
        }
    }
}

impl Screen for Scanner {
    const TITLE: &'static str = "Intel Scanner";
    const ICON: IconName = IconName::Radar;
    const DEFAULT_SIZE: (u32, u32) = (1100, 640);
    type View = ScannerView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let game = Game::default();
        let clipboard = watch(shared, &game, cx);
        cx.observe(&shared.store, |this, _, cx| {
            if let Some(clipboard) = &this.clipboard {
                clipboard.watch(watched(this.shared.config(cx), this.shared.mines(cx)));
            }
        })
        .detach();
        cx.observe(&shared.mining, |this, _, cx| {
            if let Some(clipboard) = &this.clipboard {
                clipboard.watch(watched(this.shared.config(cx), this.shared.mines(cx)));
            }
        })
        .detach();
        // Who turned out to be a friend.
        cx.observe(&shared.standings, |this, _, cx| this.tell_apart(cx))
            .detach();
        Scanner {
            shared: shared.clone(),
            this: cx.weak_entity(),
            scans: Vec::new(),
            active: 0,
            options: false,
            next_id: 0,
            clipboard,
            game,
            left_out: LeftOut::default(),
            fleet: Fleet::read(&crate::paths::log_dir()),
            held: false,
            waits: false,
            problem: None,
            held_task: None,
            paste_focus: cx.focus_handle(),
            view: None,
        }
    }

    fn icon() -> Icon {
        icons::scanner()
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ScannerView>,
    ) -> ScannerView {
        let view = cx.weak_entity();
        state.update(cx, |s, cx| {
            s.view = Some(view);
            s.held = false;
            s.hold_totals(false, cx);
        });
        ScannerView::new(state, shared, window, cx)
    }

    fn menu(&self, _: &App) -> Groups {
        if self.scans.is_empty() {
            return Groups::new();
        }
        let (others, all) = (self.this.clone(), self.this.clone());
        vec![vec![
            MenuItem::new("Close Other Scans", move |_, cx| {
                let _ = others.update(cx, Scanner::close_others);
            })
            // None is shown while the options are.
            .disabled(self.options || self.scans.len() < 2),
            MenuItem::new("Close All Scans", move |window, cx| {
                // The button this menu opened from goes with the scans.
                let paste = all.update(cx, |s, cx| {
                    s.close_all(cx);
                    s.paste_focus.clone()
                });
                if let Ok(paste) = paste {
                    paste.focus(window, cx);
                }
            }),
        ]]
    }

    fn place(&self, _: &App) -> Place {
        Place::new(match self.options {
            true => At::Options,
            false => At::Scan(self.scan().map(|scan| scan.id)),
        })
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let there = match to.get() {
            Some(At::Scan(Some(id))) => self.scans.iter().position(|s| s.id == *id),
            Some(At::Scan(None)) if self.scans.is_empty() => Some(0),
            Some(At::Scan(None)) => None,
            _ => {
                if !self.options {
                    self.toggle_options(cx);
                }
                return Arrival::There;
            }
        };
        let Some(index) = there else {
            return Arrival::Gone;
        };
        self.select(index, cx);
        Arrival::There
    }
}

/// `mines`: the Mining window is open.
fn watched(config: &Config, mines: bool) -> Watched {
    let mining = config.mining.watch_copies;
    let reminds = config.alerts.nearly_full().is_some();
    Watched {
        pilots: config.scanner.watch_pilots,
        dscans: config.scanner.watch_dscans,
        mining,
        holds: mining && (mines || reminds),
        surveys: mining && mines,
        // Whoever has neither read wants nothing read.
        probes: mining || config.scanner.watch_dscans,
    }
}

/// Watch the clipboard: a scan copied in the game opens the window. Sites to
/// mine go on to `shared.mining`: one thread has the clipboard.
fn watch(shared: &Shared, game: &Game, cx: &mut Context<Scanner>) -> Option<Clipboard> {
    if shared.status.read(cx).one_window {
        return None;
    }
    let (send, mut found) = mpsc::unbounded();
    let (in_game, game) = (game.clone(), game.clone());
    let clipboard = Clipboard::start(
        watched(shared.config(cx), shared.mines(cx)),
        move || in_game.focused(),
        move |found, client| {
            let character = client.and_then(|c| game.character(c));
            let _ = send.unbounded_send((found, client, character));
        },
    );
    let clipboard = match clipboard {
        Ok(clipboard) => {
            let asking = clipboard.asking();
            (shared.copying).update(cx, |c, _| c.use_clipboard(asking));
            clipboard
        }
        Err(e) => {
            eprintln!("Scanner: can't watch the clipboard: {e:#}");
            return None;
        }
    };
    cx.spawn(async move |this, cx| {
        while let Some((found, client, character)) = found.next().await {
            let taken = this.update(cx, |s, cx| match found {
                Found::Scan(copied) => s.found(copied, client, character, cx),
                Found::Mining(Mined::Hold(stacks)) => s.shared.crew.update(cx, |o, cx| {
                    // A hangar somewhere else, or a list on a page.
                    if client.is_some() {
                        o.hold_copied(stacks, character, cx);
                    }
                }),
                Found::Probes(found) => s.shared.intel.update(cx, |intel, cx| {
                    if let Some(character) = &character {
                        intel.probed(&found, character, cx);
                    }
                }),
                Found::Mining(copied) => s.shared.mining.update(cx, |mining, cx| {
                    mining.copied(copied, character.as_deref(), cx);
                }),
            });
            if taken.is_err() {
                break;
            }
        }
    })
    .detach();
    Some(clipboard)
}

impl Scanner {
    fn settings<'a>(&self, cx: &'a App) -> &'a ScannerSettings {
        &self.shared.config(cx).scanner
    }

    fn scan(&self) -> Option<&Scan> {
        self.scans.get(self.active)
    }

    fn roster_mut(&mut self, id: u64) -> Option<(&mut Roster, &mut Vec<Loading>)> {
        let scan = self.scans.iter_mut().find(|s| s.id == id)?;
        match &mut scan.content {
            Content::Pilots { roster, loading } => Some((roster, loading)),
            Content::DScan { .. } => None,
        }
    }

    /// Whether scans can open by themselves on this desktop.
    fn can_watch(&self) -> bool {
        self.clipboard.as_ref().is_some_and(Clipboard::works)
    }

    /// Something was copied, in `client` by `character` if it was in the game.
    fn found(
        &mut self,
        copied: Copied,
        client: Option<u32>,
        character: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let by = character.as_deref();
        let there = by.and_then(|who| self.shared.tackled.read(cx).place_of(who, cx));
        if let (Copied::DScan(entries), Some(there)) = (&copied, there) {
            let scan = DScan::new(entries.clone(), Some(there));
            (self.shared.intel).update(cx, |intel, cx| intel.dscanned(&scan, there, cx));
        }
        self.add(copied, by, cx);
        let open = self.view.as_ref().is_some_and(|v| v.upgrade().is_some());
        if open {
            return;
        }
        panel_bridge::request(UiRequest::OpenFeature(Self::TITLE));
        if let Some(client) = client {
            let game = self.game.clone();
            cx.background_spawn(async move { game.keep_focus(client) })
                .detach();
        }
    }

    /// The Paste button: scan what's on the clipboard.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let asking = self.clipboard.as_ref().map(Clipboard::asking);
        let pasted = cx.background_spawn(async move {
            // Another program may take its time to hand it over.
            asking.map_or(Pasted::NoText, |a| a.paste())
        });
        cx.spawn(async move |this, cx| {
            let pasted = pasted.await;
            let _ = this.update(cx, |s, cx| s.pasted(pasted, cx));
        })
        .detach();
    }

    fn pasted(&mut self, pasted: Pasted, cx: &mut Context<Self>) {
        let copied = match pasted {
            Pasted::Scan(copied) => Some(copied),
            Pasted::OtherText => None,
            // The window that has the focus may have another way to it.
            Pasted::NoText => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                text.as_deref().and_then(parse::read)
            }
        };
        match copied {
            Some(copied) => self.add(copied, None, cx),
            None => self.went_wrong(
                "The clipboard holds neither a list of pilots nor a d-scan.".into(),
                cx,
            ),
        }
    }

    /// Show a scan of what was copied, the one there is if it's the same.
    /// `by`: which of my characters copied it, if that's known.
    fn add(&mut self, copied: Copied, by: Option<&str>, cx: &mut Context<Self>) {
        self.moved_on();
        self.options = false;
        self.refresh_left_out(cx);
        // Where they are says where a d-scan was made that names no system.
        let there = by.and_then(|who| self.shared.tackled.read(cx).place_of(who, cx));
        if let Some(same) = self.scans.iter().position(|s| s.copied == copied) {
            self.active = same;
            if let Content::DScan { scan, .. } = &mut self.scans[same].content {
                // Pasted before, say.
                if scan.system.is_none() {
                    scan.be_in(there);
                }
            }
            // Copied again since they were caught.
            if let Some(held) = self.held_in(&self.scans[same].content, by, cx) {
                self.scans[same].held = Some(held);
                self.follow_held(cx);
            }
            self.ask(self.scans[same].id, cx);
            cx.notify();
            return;
        }
        if copied.pilots().is_some() {
            let standings = self.shared.standings.clone();
            standings.update(cx, |s, cx| s.need(cx));
        }
        let id = self.next_id;
        self.next_id += 1;
        let content = match &copied {
            Copied::Pilots(names) | Copied::Fleet { pilots: names, .. } => {
                let mut roster = Roster::new(names);
                roster.leave_out(&self.left_out);
                Content::Pilots {
                    roster,
                    loading: Vec::new(),
                }
            }
            Copied::DScan(entries) => {
                let scan = DScan::new(entries.clone(), there);
                let filter = self.settings(cx).grid;
                Content::DScan {
                    sections: scan.sections(filter),
                    scan,
                    filter,
                }
            }
        };
        let held = self.held_in(&content, by, cx);
        let now = LocalTime::from_secs(pilots::now());
        self.scans.push(Scan {
            id,
            at: format!("{:02}:{:02}", now.hour, now.minute),
            copied,
            content,
            link: None,
            sharing: Act::Ready,
            copying: Act::Ready,
            held,
            told: None,
        });
        if self.scans.len() > SCANS {
            self.scans.remove(0);
        }
        self.active = self.scans.len() - 1;
        self.follow_held(cx);
        self.ask(id, cx);
        cx.notify();
    }

    /// Find out about the pilots of the scan `id` nobody has asked about
    /// yet, or who got no answer.
    fn ask(&mut self, id: u64, cx: &mut Context<Self>) {
        let left_out = self.left_out.clone();
        let Some((roster, loading)) = self.roster_mut(id) else {
            return;
        };
        let names = roster.take_unanswered();
        roster.settle(None, pilots::now());
        if names.is_empty() {
            return;
        }
        let (send, mut answers) = mpsc::unbounded();
        loading.push(load::start(names, left_out, move |update| {
            let _ = send.unbounded_send(update);
        }));
        cx.spawn(async move |this, cx| {
            while let Some(first) = answers.next().await {
                let mut updates = vec![first];
                while let Ok(update) = answers.try_recv() {
                    updates.push(update);
                }
                if this.update(cx, |s, cx| s.learn(id, updates, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(GATHER).await;
            }
        })
        .detach();
    }

    fn learn(&mut self, id: u64, updates: Vec<Update>, cx: &mut Context<Self>) {
        let sort = (!self.held).then(|| self.sort(cx));
        let who = self.shared.standings.read(cx).known();
        let left_out = std::mem::take(&mut self.left_out);
        if let Some((roster, _)) = self.roster_mut(id) {
            for update in updates {
                // A corporation is only known now.
                let is_who = matches!(update, Update::Who(_));
                roster.apply(update);
                if is_who {
                    roster.tell_apart(&who);
                    roster.leave_out(&left_out);
                }
            }
            roster.settle(sort, pilots::now());
            cx.notify();
        }
        self.left_out = left_out;
    }

    /// The pointer came over the pilots, or left them: they're put in
    /// order again when it isn't about to pick one.
    fn hold(&mut self, over: bool, cx: &mut Context<Self>) {
        self.held = over;
        if over {
            return;
        }
        match std::mem::take(&mut self.waits) {
            true => self.leave_out_again(cx),
            false => self.sort_again(cx),
        }
    }

    /// The totals stay too while it's over them: a click is for what was
    /// there.
    fn hold_totals(&mut self, over: bool, cx: &mut Context<Self>) {
        self.keep_totals(over);
        cx.notify();
    }

    fn keep_totals(&mut self, over: bool) {
        for scan in &mut self.scans {
            if let Content::Pilots { roster, .. } = &mut scan.content {
                roster.keep_totals(over);
            }
        }
    }

    fn sort_again(&mut self, cx: &mut Context<Self>) {
        let sort = self.sort(cx);
        for scan in &mut self.scans {
            if let Content::Pilots { roster, .. } = &mut scan.content {
                roster.sort(sort, pilots::now());
            }
        }
        cx.notify();
    }

    /// Who's a friend may be another by now.
    fn tell_apart(&mut self, cx: &mut Context<Self>) {
        // First of all: it has my contacts, and they go when I log out.
        if self.left_out.friends.is_some() {
            self.refresh_left_out(cx);
        }
        if self.scans.is_empty() {
            return;
        }
        let who = self.shared.standings.read(cx).known();
        let mut news = false;
        for scan in &mut self.scans {
            if let Content::Pilots { roster, .. } = &mut scan.content {
                if roster.tell_apart(&who) {
                    roster.settle(None, pilots::now());
                    news = true;
                }
            }
        }
        if !news {
            return;
        }
        let leaves_out = self.settings(cx).leave_out_friends;
        if self.held {
            self.waits = leaves_out;
        } else if leaves_out {
            self.leave_out_again(cx);
        } else {
            self.sort_again(cx);
        }
        cx.notify();
    }

    fn refresh_left_out(&mut self, cx: &App) {
        let config = self.shared.config(cx);
        let names = config
            .scanner
            .left_out
            .iter()
            .map(|n| n.to_lowercase())
            .collect();
        let fleet = self.fleet.names().iter();
        let mut pilots: HashSet<String> = fleet.map(|n| n.to_lowercase()).collect();
        if config.scanner.leave_out_own {
            let accounts = self.shared.accounts(cx).unwrap_or_default();
            let listed = accounts.list.into_iter().flat_map(|a| a.characters);
            let own = config.characters.iter().chain(&config.main_character);
            pilots.extend(own.cloned().chain(listed).map(|n| n.to_lowercase()));
        }
        let who = || (*self.shared.standings.read(cx).known()).clone();
        self.left_out = LeftOut {
            friends: config.scanner.leave_out_friends.then(who),
            names,
            pilots,
        };
    }

    /// The player does something else: a problem is no news any more, and
    /// the pointer is over other rows, if any.
    fn moved_on(&mut self) {
        self.held = false;
        self.keep_totals(false);
        self.problem = None;
    }

    fn went_wrong(&mut self, how: String, cx: &mut Context<Self>) {
        self.problem = Some(how);
        cx.notify();
    }

    fn scan_mut(&mut self, id: u64) -> Option<&mut Scan> {
        self.scans.iter_mut().find(|s| s.id == id)
    }

    /// The clipboard is about to have something else: what was copied before
    /// isn't there any more, so no button says so.
    fn copies_anew(&mut self) {
        self.problem = None;
        for scan in &mut self.scans {
            for act in [&mut scan.sharing, &mut scan.copying] {
                if !act.is_busy() {
                    *act = Act::Ready;
                }
            }
            scan.told = None;
        }
    }

    /// Whether a picture or a link of any scan is being made: one at a time,
    /// as each goes to the clipboard when it's done.
    fn is_making(&self) -> bool {
        let busy = |s: &Scan| s.sharing.is_busy() || s.copying.is_busy();
        self.scans.iter().any(busy)
    }

    /// The same, once that takes time.
    fn says_making(&self) -> bool {
        let says = |s: &Scan| s.sharing.says_busy() || s.copying.says_busy();
        self.scans.iter().any(says)
    }

    /// Whether ships are pictures: the map's options have it.
    fn has_pictures(&self, cx: &App) -> bool {
        self.shared.config(cx).map.pictures
    }

    /// The pilots' columns, left to right.
    fn columns(&self, cx: &App) -> Vec<Column> {
        Column::from_config(&self.settings(cx).columns)
    }

    fn sort(&self, cx: &App) -> (Column, bool) {
        let settings = self.settings(cx);
        let column = Column::from_key(&settings.sort).unwrap_or(Column::Standing);
        sorted_by(&self.columns(cx), (column, settings.largest_first))
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index != self.active || self.options {
            self.moved_on();
            self.active = index;
            self.options = false;
            cx.notify();
        }
    }

    fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.scans.len() {
            return;
        }
        self.moved_on();
        self.scans.remove(index);
        if self.active > index || self.active == self.scans.len() {
            self.active = self.active.saturating_sub(1);
        }
        cx.notify();
    }

    /// All but the one shown.
    fn close_others(&mut self, cx: &mut Context<Self>) {
        if self.active >= self.scans.len() {
            return;
        }
        self.moved_on();
        let shown = self.scans.swap_remove(self.active);
        self.scans = vec![shown];
        self.active = 0;
        cx.notify();
    }

    fn close_all(&mut self, cx: &mut Context<Self>) {
        self.moved_on();
        self.scans.clear();
        self.active = 0;
        cx.notify();
    }

    fn toggle_options(&mut self, cx: &mut Context<Self>) {
        self.moved_on();
        self.options = !self.options;
        cx.notify();
    }

    /// A header of the pilots' table: sort by it, or the other way round.
    fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
        let largest_first = match self.sort(cx) {
            (now, largest_first) if now == column => !largest_first,
            _ => column.largest_first(),
        };
        self.shared.edit(cx, move |c| {
            c.scanner.sort = column.key().into();
            c.scanner.largest_first = largest_first;
        });
        self.sort_again(cx);
    }

    fn set_filter(&mut self, to: Filter, cx: &mut Context<Self>) {
        if let Some(Scan {
            content:
                Content::DScan {
                    scan,
                    filter,
                    sections,
                },
            ..
        }) = self.scans.get_mut(self.active)
        {
            *filter = to;
            *sections = scan.sections(to);
            cx.notify();
            // The next one begins with it.
            self.shared.edit(cx, move |c| c.scanner.grid = to);
        }
    }

    fn is_folded(&self, part: &Section, narrow: bool, cx: &App) -> bool {
        let by_hand = self.settings(cx).folded.get(&part.key()).copied();
        by_hand.unwrap_or(part.starts_folded(narrow))
    }

    /// The same for the scans to come.
    fn fold(&mut self, part: String, folded: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            c.scanner.folded.insert(part.clone(), folded);
        });
        cx.notify();
    }

    fn toggle_totals(&mut self, cx: &mut Context<Self>) {
        // The pointer can't leave what's gone.
        self.keep_totals(false);
        self.shared
            .edit(cx, |c| c.scanner.show_totals = !c.scanner.show_totals);
        cx.notify();
    }

    fn set_columns(&mut self, columns: &[Column], cx: &mut Context<Self>) {
        let keys: Vec<String> = columns.iter().map(|c| c.key().to_string()).collect();
        self.shared
            .edit(cx, move |c| c.scanner.columns = keys.clone());
        cx.notify();
    }

    /// Back to the usual ones, whatever those are in a later version.
    fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.set_columns(&[], cx);
    }

    fn show_column(&mut self, column: Column, on: bool, cx: &mut Context<Self>) {
        let mut columns = self.columns(cx);
        columns.retain(|&c| c != column);
        if on {
            columns.push(column);
        }
        self.set_columns(&columns, cx);
    }

    fn move_column(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let mut columns = self.columns(cx);
        if from < columns.len() && to < columns.len() {
            let column = columns.remove(from);
            columns.insert(to, column);
            self.set_columns(&columns, cx);
        }
    }

    fn set_leave_out_own(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.scanner.leave_out_own = on);
        self.leave_out_again(cx);
    }

    fn set_leave_out_friends(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| c.scanner.leave_out_friends = on);
        self.leave_out_again(cx);
    }

    fn add_left_out(&mut self, name: String, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            let names = &mut c.scanner.left_out;
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                names.push(name.clone());
            }
        });
        self.leave_out_again(cx);
    }

    fn remove_left_out(&mut self, name: String, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| c.scanner.left_out.retain(|n| *n != name));
        self.leave_out_again(cx);
    }

    /// How many of the scan shown, also of those left out, aren't in the
    /// fleet yet. None: it has no pilots.
    fn not_in_fleet(&self) -> Option<usize> {
        match &self.scan()?.content {
            Content::Pilots { roster, .. } => {
                let names = roster.pilots.iter().map(|p| p.name.as_str());
                Some(self.fleet.new_ones(names).len())
            }
            Content::DScan { .. } => None,
        }
    }

    /// All the pilots of the scan shown are the player's fleet.
    fn add_fleet(&mut self, cx: &mut Context<Self>) {
        let Some(Content::Pilots { roster, .. }) = self.scans.get(self.active).map(|s| &s.content)
        else {
            return;
        };
        self.fleet
            .add(roster.pilots.iter().map(|p| p.name.as_str()));
        self.leave_out_again(cx);
    }

    fn clear_fleet(&mut self, cx: &mut Context<Self>) {
        self.fleet.clear();
        self.leave_out_again(cx);
    }

    /// Who's left out changed: the scans there are lose them, or have
    /// them back.
    fn leave_out_again(&mut self, cx: &mut Context<Self>) {
        self.refresh_left_out(cx);
        let ids: Vec<u64> = self.scans.iter().map(|s| s.id).collect();
        for id in ids {
            let left_out = std::mem::take(&mut self.left_out);
            if let Some((roster, _)) = self.roster_mut(id) {
                roster.leave_out(&left_out);
            }
            self.left_out = left_out;
            self.ask(id, cx);
        }
        self.sort_again(cx);
    }

    fn set_watch(&mut self, pilots: bool, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            if pilots {
                c.scanner.watch_pilots = on;
            } else {
                c.scanner.watch_dscans = on;
            }
        });
        cx.notify();
    }
}
