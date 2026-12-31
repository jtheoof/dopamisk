//! The window: the search, the types and the characters over the list, how many there are
//! below, or a contract's page.
//!
//! As in the Notifications window, rows wait while the pointer moves over the
//! list.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, FocusHandle, IntoElement,
    MouseMoveEvent, Pixels, Point, Render, RenderImage, ScrollHandle, SharedString, Subscription,
    Task, Window,
};

use super::model::{self, Asked, Line, Listed};
use super::rows::{self, Drawing};
use super::{edit, At, Contracts, Shared};
use crate::config::ContractSettings;
use crate::contracts::window::Wanted;
use crate::contracts::Kind;
use crate::eve_data;
use crate::eve_login::{Known as Logged, Problem};
use crate::eve_notifications::load::Who;
use crate::intel::positions::now;
use crate::panel::app::show_screen;
use crate::panel::contracts::{able, Forgotten, Lacks};
use crate::panel::kit::{
    content_size, icons, Button, CheckItem, CheckLine, CheckList, Checked, ContextMenu, Foot,
    InputEvent, InputState, Link, MenuItem, Note, TableScroll, TextInput, Tone,
};
use crate::panel::lineup::stay;
use crate::panel::pilots::{Drawn, Known, Viewer};
use crate::panel::routes;
use crate::panel::screens::intel_pictures::{self, Pictured};
use crate::panel::screens::intel_rows::{self, instead, part, Pointer, Rows};
use crate::panel::screens::logins;
use crate::panel::screens::map;
use crate::panel::screens::notifications::{about, middle, on_map};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel::waypoints;
use crate::pilots::pictures::Picture;
use crate::pilots::Page;
use crate::waypoint::listed;

const TICK: Duration = Duration::from_secs(1);
/// Rows beyond those in sight, on either side, that are asked about.
const AHEAD: usize = 5;

pub struct ContractsView {
    pub(super) state: Entity<Contracts>,
    pub(super) shared: Shared,
    own: ContractSettings,
    search: Entity<InputState>,
    types: Entity<CheckList>,
    characters: Entity<CheckList>,
    /// Those in its list, in order.
    who: Vec<Who>,
    /// They're in another order, once their list is closed.
    waits: bool,
    /// The names of the player's characters, by ID.
    pub(super) names: HashMap<u64, String>,
    rows: Rows<Line>,
    /// Those in the list, to keep the ones that say the same.
    lines: HashMap<usize, Rc<Line>>,
    counts: Listed,
    /// What's finished is listed too.
    finished: bool,
    /// The keyboard's place on each row, by its contract.
    focuses: HashMap<u64, FocusHandle>,
    pointer: Pointer,
    /// What a right click opens, and the contract it's of.
    menu: Entity<ContextMenu>,
    menu_of: Option<u64>,
    /// Where one was at the last look.
    pub(super) at: At,
    pub(super) page_scroll: ScrollHandle,
    /// The tables of what a buyer pays and gets there, and how far down in
    /// the page each begins.
    pub(super) item_tables: [(TableScroll, Rc<Cell<Pixels>>); 2],
    pub(super) page_focus: FocusHandle,
    pub(super) narrow: bool,
    dated: bool,
    looking: Option<Task<()>>,
    /// Pixels to a logical one, when last drawn.
    scale: f32,
    /// The minute the times were last drawn at.
    minute: i64,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl ContractsView {
    pub fn new(
        state: Entity<Contracts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let types = cx.new(|cx| CheckList::new("Types", window, cx));
        let characters = cx.new(|cx| CheckList::new("Characters", window, cx));
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let subs = vec![
            routes::keep_up(&menu, shared, cx),
            cx.observe(&menu, |this, menu, cx| {
                if !menu.read(cx).is_open() {
                    this.menu_of = None;
                }
                cx.notify();
            }),
            cx.observe(&state, |this, state, cx| {
                let at = state.read(cx).at;
                if this.at != at {
                    this.at = at;
                    this.page_scroll.set_offset(Default::default());
                    // What came while the page hid the list.
                    this.update(cx);
                }
            }),
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.rows.go_to_top();
                    this.update(cx);
                }
            }),
            cx.subscribe(&types, |this, _, ev: &Checked, cx| {
                let ev = *ev;
                this.pointer = Pointer::default();
                edit(&this.shared, cx, move |c| {
                    tick(&mut c.left_out_types, &Kind::ALL, ev)
                });
            }),
            cx.subscribe(&characters, |this, _, ev: &Checked, cx| {
                let (all, ev) = (this.who.iter().map(|who| who.id), *ev);
                let all: Vec<u64> = all.collect();
                this.pointer = Pointer::default();
                edit(&this.shared, cx, move |c| {
                    tick(&mut c.left_out_characters, &all, ev)
                });
            }),
            cx.observe(&characters, |this, list, cx| {
                if !list.read(cx).is_open() && std::mem::take(&mut this.waits) {
                    this.update(cx);
                }
            }),
            cx.observe(&shared.contracts, |this, _, cx| this.changed(cx)),
            cx.subscribe_in(
                &shared.contracts,
                window,
                |this, _, _: &Forgotten, window, cx| {
                    // They may have a contract's places and people in them.
                    this.menu.update(cx, |menu, cx| menu.close(window, cx));
                    this.lines.clear();
                    this.update(cx);
                },
            ),
            cx.observe(&shared.store, |this, _, cx| {
                let own = this.shared.config(cx).contracts.clone();
                if own != this.own {
                    this.own = own;
                    // They may all be of another height.
                    this.rows.remeasure();
                    this.update(cx);
                }
            }),
            cx.observe(&shared.logins, |this, _, cx| this.update(cx)),
            cx.observe(&shared.waypoints, |_, _, cx| cx.notify()),
            cx.observe(&shared.pilots, |this, _, cx| {
                this.show_characters(cx);
                cx.notify();
            }),
            cx.on_release(|this, cx| {
                let pilots = this.shared.pilots.clone();
                pilots.update(cx, |known, _| known.close(Viewer::Contracts));
            }),
        ];
        // The window's: no ticking without one.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let tick = |this: &mut Self, cx: &mut Context<Self>| {
                if now() / 60 != this.minute || this.pointer.waiting.is_some() {
                    this.changed(cx);
                }
            };
            if this.update(cx, tick).is_err() {
                break;
            }
        });
        let at = state.read(cx).at;
        let mut view = ContractsView {
            state,
            shared: shared.clone(),
            own: shared.config(cx).contracts.clone(),
            search,
            types,
            characters,
            who: Vec::new(),
            waits: false,
            names: HashMap::new(),
            rows: Rows::new(false, cx),
            lines: HashMap::new(),
            counts: Listed::default(),
            finished: false,
            focuses: HashMap::new(),
            pointer: Pointer::default(),
            menu,
            menu_of: None,
            at,
            page_scroll: ScrollHandle::new(),
            item_tables: Default::default(),
            page_focus: cx.focus_handle().tab_stop(true),
            narrow: false,
            dated: false,
            looking: None,
            scale: window.scale_factor(),
            minute: 0,
            _tick: tick,
            _subs: subs,
        };
        view.update(cx);
        view
    }

    pub(super) fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// Something came: it waits for the pointer to rest.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let on_list = self.at == At::List;
        if on_list && (self.pointer.holds(now) || self.menu_of.is_some()) {
            self.pointer.waiting.get_or_insert(now);
            return;
        }
        self.update(cx);
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        let (term, now) = (self.term(cx), now());
        self.minute = now / 60;
        let contracts = self.shared.contracts.read(cx);
        match &self.shared.logins.read(cx).known {
            known @ Logged::Read(logins) => {
                self.names = logins.iter().map(|l| (l.id, l.name.clone())).collect();
                let mut who = able(known);
                self.waits = self.characters.read(cx).is_open()
                    && stay(&mut who, |who| {
                        self.who.iter().position(|one| one.id == who.id)
                    });
                self.who = who;
            }
            // Those there were are still the player's.
            _ => model::add_told(&mut self.names, contracts.all(), contracts.learned()),
        }
        let asked = Asked {
            term: &term,
            own: &self.own,
            finished: self.finished,
            now,
        };
        let mut listed = model::list(contracts.all(), &self.names, contracts.learned(), &asked);
        let lines = std::mem::take(&mut listed.lines).into_iter();
        let key = <Line as intel_rows::Row>::key;
        let lines: Vec<Rc<Line>> = lines
            .map(Rc::new)
            .map(|line| match self.lines.get(&key(&line)) {
                Some(old) if **old == *line => old.clone(),
                _ => line,
            })
            .collect();
        self.lines = lines.iter().map(|l| (key(l), l.clone())).collect();
        self.counts = listed;
        let mut before = std::mem::take(&mut self.focuses);
        let ids = lines.iter().filter_map(|line| match &**line {
            Line::Row(row) => Some(row.id),
            Line::Band { .. } => None,
        });
        self.focuses = ids
            .map(|id| {
                let kept = before.remove(&id);
                (id, kept.unwrap_or_else(|| cx.focus_handle().tab_stop(true)))
            })
            .collect();
        let height = rows::height(self.own.compact);
        self.rows.set(lines, height, self.pointer.at);
        self.show_types(cx);
        self.show_characters(cx);
        cx.notify();
    }

    /// The Types field and its list.
    fn show_types(&mut self, cx: &mut Context<Self>) {
        let lines = Kind::ALL.map(|kind| {
            CheckItem::Line(CheckLine {
                label: kind.name().into(),
                on: self.own.lists(kind),
                count: self.counts.kinds.get(&kind).copied().unwrap_or(0),
                ..CheckLine::default()
            })
        });
        let all = Kind::ALL.len();
        let on = Kind::ALL.into_iter().filter(|kind| self.own.lists(*kind));
        let says = match on.count() {
            on if on == all => "All Types".to_string(),
            on => format!("{on} of {all} Types"),
        };
        self.types.update(cx, |list, cx| {
            list.set(says, lines.into(), Foot::default(), cx)
        });
    }

    /// The Characters field and its list.
    fn show_characters(&mut self, cx: &mut Context<Self>) {
        let known = self.shared.pilots.read(cx);
        let who = &self.who;
        let left_out = &self.own.left_out_characters;
        let lines = who.iter().map(|who| {
            CheckItem::Line(CheckLine {
                label: who.name.clone().into(),
                icon: Some(icons::portrait()),
                picture: self.picture(Picture::Pilot(who.id), size::POPUP_PICTURE, known),
                on: !left_out.contains(&who.id),
                count: self.counts.characters.get(&who.id).copied().unwrap_or(0),
                ..CheckLine::default()
            })
        });
        let lines: Vec<CheckItem> = lines.collect();
        let on = who.iter().filter(|w| !left_out.contains(&w.id)).count();
        let says = match who.len() {
            0 => "Characters".to_string(),
            all if all == on => "All Characters".to_string(),
            all => format!("{on} of {all} Characters"),
        };
        self.characters.update(cx, |list, cx| {
            list.set_disabled(lines.is_empty(), cx);
            list.set(says, lines, Foot::default(), cx);
        });
    }

    /// Show what's finished, or fold it.
    pub(super) fn fold(&mut self, cx: &mut Context<Self>) {
        self.finished = !self.finished;
        self.pointer.moved = None;
        self.update(cx);
    }

    /// A contract's page.
    pub(super) fn open(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.show(At::Page(id), cx));
        // Once the history knows which row had the keyboard.
        let page = self.page_focus.clone();
        window.defer(cx, move |window, cx| page.focus(window, cx));
    }

    pub(super) fn focus_of(&self, id: u64) -> Option<FocusHandle> {
        self.focuses.get(&id).cloned()
    }

    /// Whether the menu that's open is of this contract.
    pub(super) fn has_menu(&self, id: u64) -> bool {
        self.menu_of == Some(id)
    }

    /// The menu of a row: its places, and whoever it's with.
    pub(super) fn open_menu(
        &mut self,
        id: u64,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.rows.all().find_map(|line| match &**line {
            Line::Row(row) if row.id == id => Some(line.clone()),
            _ => None,
        });
        let Some(Line::Row(row)) = rows.as_deref() else {
            return;
        };
        let systems = [row.from, row.system].into_iter().flatten();
        let mut places: Vec<MenuItem> = Vec::new();
        let mut seen = HashSet::new();
        for system in systems.filter(|system| seen.insert(*system)) {
            let system = &eve_data::universe().systems[system];
            if system.map.is_some() {
                places.push(on_map(format!("Show {} on Map", system.name), system.id));
            }
        }
        let with = row.with.names();
        let with =
            with.map(|(name, page)| MenuItem::submenu_of(name.to_string(), about(name, page)));
        let groups = vec![places, with.collect()];
        if groups.iter().all(Vec::is_empty) {
            return;
        }
        self.menu_of = Some(id);
        self.menu
            .update(cx, |m, cx| m.open(groups, at, by_key, window, cx));
    }

    /// The menu of somebody's name.
    pub(super) fn open_menu_of(
        &mut self,
        id: u64,
        name: &str,
        page: Page,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_of = Some(id);
        let groups = about(name, page);
        self.menu
            .update(cx, |m, cx| m.open(groups, at, None, window, cx));
    }

    pub(super) fn open_system_menu(
        &mut self,
        id: u64,
        system: usize,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_of = Some(id);
        let info = vec![on_map(
            "Show on Map".into(),
            eve_data::universe().systems[system].id,
        )];
        // Looking for its structures would write the system to the disk.
        let make = map::system_menu_unasked(&self.shared, system, info, window, cx);
        self.menu
            .update(cx, |m, cx| m.open_live(make, at, by_key, window, cx));
    }

    fn pixels(&self, side: Pixels) -> u32 {
        (f32::from(side) * self.scale).round() as u32
    }

    pub(super) fn picture(
        &self,
        picture: Picture,
        side: Pixels,
        known: &Known,
    ) -> Option<Arc<RenderImage>> {
        match known.drawn(picture, self.pixels(side)) {
            Drawn::There(there) => Some(there),
            _ => None,
        }
    }

    fn toolbar(&self, window: &Window) -> Div {
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let (types, characters) = (self.types.clone(), self.characters.clone());
        intel_rows::three_fields(search, types, characters, window)
    }

    /// Whose contracts can't be read, while others' are, or that EVE doesn't
    /// answer.
    fn lacks(&self, cx: &App) -> Option<Div> {
        let logins = self.shared.logins.clone();
        let lacks = Lacks::of(&logins.read(cx).known);
        let nothing = self.counts.all == 0;
        if nothing && lacks.as_ref().is_some_and(Lacks::is_all) {
            // It's said in the place of the list.
            return None;
        }
        let characters = |label| Link::to("lacks", label, |cx| show_screen("EVE Logins", cx));
        let (says, link) = match lacks {
            Some(Lacks::Keyring(problem)) => {
                let link = match problem {
                    Problem::Locked => Link::to("lacks", "Unlock Keyring", move |cx| {
                        logins.update(cx, |l, cx| l.unlock(cx))
                    }),
                    _ => characters("Open Characters"),
                };
                let says = format!("{problem} These may not be up to date.");
                (says, Some(link))
            }
            Some(Lacks::LeaveOf(names)) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let says = format!("Log in again to see the contracts of {}.", listed(&names));
                (says, Some(characters("Log In on Characters")))
            }
            _ if nothing && !self.shared.contracts.read(cx).is_answered() => return None,
            _ if self.shared.contracts.read(cx).is_silent() => {
                let says = match nothing {
                    true => "EVE didn't answer for every character.",
                    false => "EVE didn't answer: these may not be up to date.",
                };
                (says.into(), None)
            }
            _ => return None,
        };
        Some(
            (div().flex().flex_none().flex_wrap().items_center())
                .gap(size::S8)
                .px(size::S12)
                .pb(size::S8)
                .text_size(text::BODY)
                .child(Note::new(says, Tone::Normal))
                .children(link),
        )
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.lines.is_empty() {
            let nothing = self.nothing(window, cx);
            return (div().flex_1().min_h_0().child(nothing)).into_any_element();
        }
        let view = cx.entity();
        let (narrow, dated) = (self.narrow, self.dated);
        let draw = move |line: &Rc<Line>, window: &mut Window, cx: &mut App| {
            let t = tokens(window, cx);
            let key = <Line as intel_rows::Row>::key(line);
            let over = window.use_keyed_state(("over", key), cx, |_, _| false);
            // gpui keeps the one the pointer was on when it left the window.
            let here = window.is_window_hovered();
            let pointed = here && *over.read(cx);
            let this = view.read(cx);
            let drawing = Drawing {
                view: &view,
                this,
                known: this.shared.pilots.read(cx),
                compact: this.own.compact,
                narrow,
                dated,
                here,
                t: &t,
            };
            drawing.line(line, over, pointed, window)
        };
        let list = self.rows.element("contracts", draw, window, cx);
        list.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
            this.pointer.moved = Some(Instant::now());
            this.pointer.at = Some(ev.position.y);
        }))
        .on_hover(cx.listener(|this, over: &bool, _, cx| {
            if !over {
                (this.pointer.moved, this.pointer.at) = (None, None);
                if this.pointer.waiting.is_some() {
                    this.update(cx);
                }
            }
        }))
        .into_any_element()
    }

    /// Why nothing is listed, and what helps.
    fn nothing(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let searched = !self.term(cx).is_empty();
        let own = &self.own;
        let left_out = !own.left_out_types.is_empty() || !own.left_out_characters.is_empty();
        let picked = |id: &u64| !own.left_out_characters.contains(id);
        let nobody = !self.who.is_empty() && !self.who.iter().any(|who| picked(&who.id));
        if self.counts.all > 0 {
            let shared = self.shared.clone();
            let all = left_out.then(|| {
                Button::new("all", "Show All").on_click(move |_, _, cx| {
                    edit(&shared, cx, |c| {
                        c.left_out_types.clear();
                        c.left_out_characters.clear();
                    })
                })
            });
            if nobody {
                return instead("No character is picked.", all);
            }
            if !Kind::ALL.into_iter().any(|kind| own.lists(kind)) {
                return instead("No type is picked.", all);
            }
            return match (searched, left_out) {
                (true, true) => instead("None of the types and characters picked matches.", all),
                (true, false) => instead("No contract matches.", None),
                _ => instead("No contracts of the types and characters picked.", all),
            };
        }
        let t = tokens(window, cx);
        if let Some(says) = self.unable(&t, cx) {
            return says;
        }
        let contracts = self.shared.contracts.read(cx);
        let (title, why) = match (contracts.is_answered(), contracts.is_silent()) {
            (true, _) => ("No Contracts", "EVE has those of the last 30 days."),
            (false, true) => ("EVE Didn't Answer", "Dopamisk asks again in a minute."),
            (false, false) => ("Asking EVE…", ""),
        };
        middle(icons::CONTRACT, title, why, div().into_any_element(), &t)
    }

    /// Why no contract can be read, and what helps. None: some can be.
    pub(super) fn unable(&self, t: &Tokens, cx: &App) -> Option<AnyElement> {
        let logins = self.shared.logins.clone();
        let icon = icons::CONTRACT;
        Some(match Lacks::of(&logins.read(cx).known)? {
            Lacks::Keyring(problem) => {
                let open = match problem {
                    Problem::Locked => logins::doing(&logins, cx).unwrap_or_else(|| {
                        Button::new("unlock", "Unlock Keyring")
                            .primary()
                            .on_click(move |_, _, cx| logins.update(cx, |l, cx| l.unlock(cx)))
                            .into_any_element()
                    }),
                    _ => Button::new("characters", "Open Characters")
                        .on_click(|_, _, cx| show_screen("EVE Logins", cx))
                        .into_any_element(),
                };
                let why = "Without it, contracts can't be read.";
                middle(icon, problem.to_string(), why, open, t)
            }
            lacks @ (Lacks::Login | Lacks::Leave) => {
                let (title, why) = match lacks {
                    Lacks::Login => (
                        "No Character Is Logged In",
                        "Log in to see their contracts.",
                    ),
                    _ => (
                        "Not Allowed Yet",
                        "Log in again to let Dopamisk read contracts.",
                    ),
                };
                let button = logins::doing(&logins, cx).unwrap_or_else(|| {
                    Button::new("log-in", "Log In with EVE")
                        .primary()
                        .on_click(move |_, _, cx| logins.update(cx, |l, cx| l.log_in(cx)))
                        .into_any_element()
                });
                middle(icon, title, why, button, t)
            }
            Lacks::LeaveOf(_) => return None,
        })
    }

    /// "23 contracts". While something is searched for, also how many it may
    /// be in that aren't read yet.
    fn foot(&self, cx: &App) -> Option<SharedString> {
        let (shown, all) = (self.counts.shown, self.counts.all);
        let s = if all == 1 { "" } else { "s" };
        let mut says = match all {
            0 => return None,
            all if all == shown => format!("{all} contract{s}"),
            all => format!("{shown} of {all} contract{s}"),
        };
        let unread = self.counts.unread;
        if unread > 0 && !self.term(cx).is_empty() {
            let s = if unread == 1 { "" } else { "s" };
            says += &format!(" · Still reading {unread} contract{s}");
        }
        Some(says.into())
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = tokens(window, cx);
        let line = || div().flex_none().h(size::LINE).bg(color(t.divider));
        let foot = self.foot(cx).map(|said| {
            (div().flex().flex_none().items_center())
                .h(size::CHECK_ROW)
                .px(size::S12)
                .text_size(text::DETAIL)
                .child(part(color(t.text_secondary), said))
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .pt(size::S8)
            .child(self.toolbar(window))
            .children(self.lacks(cx))
            .child(line())
            .child(self.body(window, cx))
            .children(foot.map(|foot| {
                (div().flex().flex_col().flex_none())
                    .child(line())
                    .child(foot)
            }))
    }

    /// What to ask EVE about: first the contract that's open, or those in
    /// sight, then the others, for a search finds what's in any of them.
    fn wanted(&self) -> Wanted {
        let later = self.counts.picked.clone();
        if let At::Page(id) = self.at {
            let now = vec![id];
            return Wanted { now, later };
        }
        let rows = self.rows.around(AHEAD);
        let ids = rows.filter_map(|line| match &**line {
            Line::Row(row) => Some(row.id),
            Line::Band { .. } => None,
        });
        let now = ids.collect();
        Wanted { now, later }
    }
}

/// What a list's checkboxes leave out, of all it has.
fn tick<T: Clone + PartialEq>(left_out: &mut Vec<T>, all: &[T], ev: Checked) {
    match ev {
        Checked::All(true) => left_out.clear(),
        Checked::All(false) => *left_out = all.to_vec(),
        Checked::Switch(i, on) => {
            let Some(one) = all.get(i) else {
                return;
            };
            left_out.retain(|other| other != one);
            if !on {
                left_out.push(one.clone());
            }
        }
        Checked::Only(only) => {
            let others = all.iter().enumerate().filter(|(i, _)| *i != only);
            *left_out = others.map(|(_, one)| one.clone()).collect();
        }
        Checked::Open(_) | Checked::Bell(_) | Checked::Link => {}
    }
}

impl Pictured for ContractsView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        self.rows.drawn()
    }

    /// The player's own characters, and what's in the contract that's open,
    /// which isn't kept: see [`Viewer::Contracts`]. And what's in all contracts.
    fn want_pictures(&self, cx: &mut Context<Self>) {
        let compact = self.own.compact;
        let small = compact.then_some(size::CONTRACT_FACE);
        let sides = [size::ASSET_PICTURE, size::POPUP_PICTURE];
        let sides = sides.into_iter().chain(small).map(|side| self.pixels(side));
        let faces = sides.flat_map(|side| {
            let each = self.who.iter();
            each.map(move |who| (Picture::Pilot(who.id), side))
        });
        let side = self.pixels(size::ROW_PICTURE);
        let items = self.item_pictures(cx).into_iter().map(|item| (item, side));
        let faces: Vec<(Picture, u32)> = faces.chain(items).collect();
        self.shared.pilots.update(cx, |known, cx| {
            if let Some(missing) = known.missing_pictures(Viewer::Contracts, faces) {
                known.open(Viewer::Contracts, cx);
                known.want(Viewer::Contracts, missing, cx);
            }
        });
        let wanted = self.wanted();
        let open = match self.at {
            At::Page(id) => Some(id),
            At::List => None,
        };
        (self.shared.contracts).update(cx, |c, cx| c.want(wanted, open, cx));
    }
}

impl Render for ContractsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        let width = content_size(window).width;
        self.narrow = width < size::CONTRACTS_NARROW;
        self.dated = width >= size::CONTRACTS_DATED;
        intel_pictures::look(self, cx);
        let t = tokens(window, cx);
        let inside = match self.at {
            At::List => self.list(window, cx),
            At::Page(id) => self.page(id, &t, window, cx),
        };
        let said = waypoints::said(&self.shared.waypoints, &t, cx);
        div()
            .relative()
            .size_full()
            .text_color(color(t.text))
            .child(inside)
            .children(said.map(|said| {
                let line = div().absolute().bottom(size::S12).flex();
                line.left(size::S12).right(size::S12).child(said)
            }))
            .child(self.menu.clone())
    }
}
