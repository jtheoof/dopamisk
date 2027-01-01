//! The Intel window (docs/design.md, Intel): all that came in, from the
//! intel channels, zKillboard, threats to my characters, EVE and Dopamisk,
//! word for word. Over the map the same view lists the systems instead:
//! where hostiles are.
//!
//! - `model`: what's listed, worked out from the window's own filters.
//! - `crowds`: what one source says of a system, made short.
//! - `systems` and `messages`: how a row of each list is drawn.
//! - `details`: what's below a system's row once it's open.
//!
//! What a window shows is its entry of `config.intel.windows`, by its number.
//! What's in the lists is in `shared`.
//!
//! Rows come and go every few seconds. While the pointer moves over the list
//! they wait, for a click to land on what was aimed at, and the one it rests
//! on stays under it.

mod crowds;
mod details;
pub mod messages;
mod model;
mod systems;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement,
    KeyDownEvent, MouseMoveEvent, Pixels, Point, Render, SharedString, Subscription, Task, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use self::details::Details;
use self::model::{Asked, Listed, Message, Says, System, Told};
use super::intel_pictures::{self, Pictured, Pictures};
use super::intel_rows::{self, elsewhere, instead, nothing_near, part, source_icon, Pointer, Rows};
use super::intel_search::{Flying, STILL_ASKING};
use super::{Screen, Shared};
use crate::alerts::kind;
use crate::alerts::rules::{Rule, When};
use crate::clock::ago;
use crate::config::{IntelKind, IntelWindow as Filters, Near};
use crate::eve_data;
use crate::eve_login::Problem;
use crate::feed::{Entry, News};
use crate::intel::own_local::Heres;
use crate::intel::positions::now;
use crate::intel::range::{label, Range};
use crate::intel::source::Source;
use crate::intel::state::{with_own, with_sights, Known as Reported, Said};
use crate::intel::watched::Sights;
use crate::intel::wormholes::Wormhole;
use crate::panel::app::show_screen;
use crate::panel::eve_notifications::Lacks;
use crate::panel::history::{self, Arrival};
use crate::panel::intel::Reading;
use crate::panel::kit::{
    content_size, icons, Button, CheckItem, CheckLine, CheckList, Checked, Choice, Choices,
    ContextMenu, Dropdown, Foot, Groups, InputEvent, InputState, Link, MenuItem, Note, TextInput,
    Tip as _, Tone,
};
use crate::panel::pilots::{Known, Viewer};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// How often the ages are looked at.
const TICK: Duration = Duration::from_secs(1);
const SOURCES: &str = "Intel Sources";
/// The choices of jumps.
const JUMPS: [u32; 4] = [3, 5, 7, 9];

/// What a window shows: its entry in the config.
fn filters(shared: &Shared, number: u32, cx: &App) -> Filters {
    shared.config(cx).intel.window(number)
}

fn edit(shared: &Shared, number: u32, cx: &mut App, set: impl Fn(&mut Filters) + Send + 'static) {
    shared.edit(cx, move |c| {
        if let Some(own) = c.intel.windows.iter_mut().find(|w| w.number == number) {
            set(own);
        }
    });
}

/// What the main window shows of near and far, for what goes by it.
pub fn chosen(shared: &Shared, cx: &App) -> String {
    let main = shared.config(cx).intel.main();
    label(main.near, main.jumps)
}

/// Why there can't be any intel with the main window on "Only Alerts", if
/// that's so. And whether Alerts can help.
pub fn no_alerts(shared: &Shared, cx: &App) -> Option<(&'static str, bool)> {
    let config = shared.config(cx);
    if config.intel.main().near != Near::Alerts {
        return None;
    }
    let intel = |r: &Rule| matches!(r.when, When::Intel(_)) && r.when.problem().is_none();
    if shared.status.read(cx).one_window {
        return Some(("Alerts need Dopamisk running", false));
    }
    (!config.alerts.active().any(intel)).then_some(("No alert for intel is on", true))
}

/// What a view lists: the window its messages, the map its systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Systems,
    Messages,
}

/// How much the player hasn't seen of what a window and the map's list
/// have.
pub fn news(shared: &Shared, number: u32, cx: &App) -> News {
    let own = filters(shared, number, cx);
    let (config, intel) = (shared.config(cx), shared.intel.read(cx));
    let asked = Asked {
        window: &own,
        term: "",
        flying: &Flying::default(),
        jumps: &intel.jumps,
        range: &Range::of(own.near, own.jumps, config, &intel.positions),
        who: &shared.standings.read(cx).known(),
        now: now(),
        expires: i64::from(config.intel.expire_secs),
    };
    let happened = shared.happened.read(cx);
    happened.news_of(happened.kept().iter().filter(|e| asked.lists(e)))
}

pub struct IntelWindow {
    shared: Shared,
    number: u32,
    /// Messages in the window, Systems over the map.
    tab: Tab,
    /// The system the messages are about alone.
    only: Option<usize>,
}

/// Where one is in the window: the system its messages are about alone.
pub type At = Option<usize>;

impl IntelWindow {
    /// What the map lists: the systems, by the main window's choices.
    pub fn for_map(shared: &Shared) -> Self {
        IntelWindow {
            shared: shared.clone(),
            number: 1,
            tab: Tab::Systems,
            only: None,
        }
    }

    pub fn at(&self) -> At {
        self.only
    }

    pub fn go_to(&mut self, only: At, cx: &mut Context<Self>) {
        self.open(only, cx);
    }

    fn open(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        if only != self.only {
            self.only = only;
            cx.notify();
        }
    }
}

impl Screen for IntelWindow {
    const TITLE: &'static str = "Intel";
    const ICON: IconName = IconName::Rss;
    const DEFAULT_SIZE: (u32, u32) = (640, 480);
    type View = IntelWindowView;

    fn new(shared: &Shared, _: &mut Context<Self>) -> Self {
        IntelWindow {
            shared: shared.clone(),
            number: 1,
            tab: Tab::Messages,
            only: None,
        }
    }

    fn icon() -> Icon {
        icons::history()
    }

    fn menu(&self, cx: &App) -> Groups {
        let own = filters(&self.shared, self.number, cx);
        let switch = |set: fn(&mut Filters, bool)| {
            let (shared, number) = (self.shared.clone(), self.number);
            move |on, _: &mut Window, cx: &mut App| edit(&shared, number, cx, move |w| set(w, on))
        };
        let order = |label, on: bool, value: bool, set: fn(&mut Filters, bool)| {
            let set = switch(set);
            let pick = move |window: &mut Window, cx: &mut App| set(value, window, cx);
            MenuItem::radio("Order", label, on, pick)
        };
        let compact = MenuItem::compact_mode(own.compact, switch(|w, on| w.compact = on));
        let (last, set) = (own.newest_last, |w: &mut Filters, on| w.newest_last = on);
        let orders = vec![
            order("Newest First", !last, false, set),
            order("Newest Last", last, true, set),
        ];
        // The map's list has these too.
        let parts = vec![
            MenuItem::check("Pictures", own.pictures, switch(|w, on| w.pictures = on)),
            MenuItem::check(
                "Region",
                own.show_region,
                switch(|w, on| w.show_region = on),
            ),
            MenuItem::check(
                "Source Names",
                own.show_sources,
                switch(|w, on| w.show_sources = on),
            ),
            MenuItem::check(
                "Reporter",
                own.show_reporter,
                switch(|w, on| w.show_reporter = on),
            ),
        ];
        vec![vec![compact], orders, parts]
    }

    fn place(&self, _: &App) -> history::Place {
        history::Place::new(self.at())
    }

    fn go(&mut self, to: &history::Place, cx: &mut Context<Self>) -> Arrival {
        if let Some(&at) = to.get::<At>() {
            self.go_to(at, cx);
        }
        Arrival::There
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::ShowHistory(system) = *request {
            let systems = &eve_data::universe().systems;
            let only = system.and_then(|id| systems.iter().position(|s| s.id == id));
            self.open(only, cx);
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowHistory(_))
    }

    fn news(&self, cx: &App) -> News {
        news(&self.shared, self.number, cx)
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<IntelWindowView>,
    ) -> IntelWindowView {
        IntelWindowView::new(state, Place::Window, shared, window, cx)
    }
}

/// A line of the first tab.
enum Line {
    /// What the systems after it are.
    Wormholes,
    Earlier,
    System(System),
}

impl intel_rows::Row for Line {
    fn key(line: &Rc<Self>) -> usize {
        match &**line {
            Line::Wormholes => usize::MAX - 1,
            Line::Earlier => usize::MAX,
            Line::System(row) => row.system,
        }
    }
}

impl intel_rows::Row for Message {
    fn key(message: &Rc<Self>) -> usize {
        Message::key(message)
    }
}

/// How much is listed, and how much isn't.
#[derive(Default)]
struct Counts {
    rows: usize,
    filtered: usize,
    farther: usize,
    /// Of those farther, how many have what's searched for.
    found_farther: usize,
    of: HashMap<Source, usize>,
}

impl Counts {
    fn of<T>(listed: &Listed<T>) -> Self {
        Counts {
            rows: listed.rows.len(),
            filtered: listed.filtered,
            farther: listed.farther,
            found_farther: listed.found_farther,
            of: listed.counts.clone(),
        }
    }

    /// "1 of 37 Messages", and why the others aren't listed, unless there
    /// aren't any: the sources `left_out`, what's `searched` for, how near.
    fn say(
        &self,
        tab: Tab,
        own: &Filters,
        left_out: bool,
        searched: bool,
    ) -> Option<(String, Option<String>)> {
        let all = self.rows + self.filtered + self.farther;
        let what = match (tab, all) {
            (_, 0) => return None,
            (Tab::Systems, 1) => "System",
            (Tab::Systems, _) => "Systems",
            (Tab::Messages, 1) => "Message",
            (Tab::Messages, _) => "Messages",
        };
        if self.rows == all {
            return Some((format!("{all} {what}"), None));
        }
        let by = match (left_out, searched) {
            (true, false) => "Sources",
            (false, true) => "Search",
            _ => "Sources and Search",
        };
        let hidden = (self.filtered > 0).then(|| format!("{} hidden by {by}", self.filtered));
        let far = self.farther;
        let far = (far > 0).then(|| match (own.near, own.jumps) {
            (Near::Jumps, 1) => format!("{far} farther than 1 jump"),
            (Near::Jumps, n) => format!("{far} farther than {n} jumps"),
            (Near::Regions, _) => format!("{far} outside your characters' regions"),
            (Near::Map, _) => format!("{far} outside the regions open on the map"),
            (Near::Alerts, _) => format!("{far} not from your alerts"),
            // Nobody can follow them there.
            (Near::Everywhere, _) => format!("{far} in the Abyss"),
        });
        let why: Vec<String> = hidden.into_iter().chain(far).collect();
        Some((
            format!("{} of {all} {what}", self.rows),
            Some(why.join(", ")),
        ))
    }
}

/// Where the view is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Window,
    /// Over the map's side, no higher than it has to be. It's about the
    /// main window's filters.
    Map,
}

/// What the view asks for, over the map.
pub enum Event {
    /// Show this system there.
    Pick(usize),
    /// Open the menu of this system there, or under the row, which is so
    /// high, by the keyboard.
    Menu(usize, Point<Pixels>, Option<Pixels>),
    /// Put the list away.
    Close,
}

impl EventEmitter<Event> for IntelWindowView {}

/// What's reported, read by the websites and by Threats, and who's a friend.
type From = (Rc<Reported>, Rc<Said>, Rc<Sights>, Rc<Heres>, Rc<Standings>);

pub struct IntelWindowView {
    state: Entity<IntelWindow>,
    shared: Shared,
    place: Place,
    number: u32,
    /// Its number among those who show pilots: the window's, or none.
    viewer: u32,
    tab: Tab,
    only: Option<usize>,
    own: Filters,
    range: Range,
    search: Entity<InputState>,
    near: Choices<Choice<(Near, u32)>>,
    sources: Entity<CheckList>,
    /// Those in its list, in order.
    listed: Vec<Source>,
    /// What the websites read, and what's known with it: what's reported
    /// and what's read are the same while they are.
    sights: Rc<Sights>,
    /// Who's in Local with the player's own characters.
    local: Rc<Heres>,
    /// What was put together last, and what of.
    read: Option<(From, Rc<Reported>)>,
    systems: Rows<Line>,
    column: systems::Column,
    /// The rows changed since the column was fitted to them.
    unfitted: bool,
    messages: Rows<Message>,
    /// Those in the lists, to keep the ones that say the same.
    lines: HashMap<usize, Rc<Line>>,
    said: HashMap<usize, Rc<Message>>,
    counts: Counts,
    /// That zKillboard doesn't answer, if its kills are shown here: over the
    /// list, so it waits for the pointer as the rows do.
    kills_missing: Option<String>,
    /// What wasn't seen since the window opened, whether it was meanwhile.
    unseen: HashSet<u64>,
    /// Over the map, the menu of its `⋮`, and where that was drawn.
    menu: Entity<ContextMenu>,
    menu_at: Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// The system whose row is open.
    open: Option<usize>,
    /// Who flies for what's searched for, and how many corporations and
    /// alliances were known then.
    flying: Flying,
    answered: usize,
    /// The system picked on the map it's over.
    picked: Option<usize>,
    /// The system whose menu is open there.
    menu_of: Option<usize>,
    /// How high the rows were when last in sight, over the map.
    heights: HashMap<usize, Pixels>,
    /// What the keyboard is on inside it.
    focus: FocusHandle,
    /// The ages in sight, as drawn last.
    ages: Vec<String>,
    pointer: Pointer,
    /// While it looks which rows are in sight, for their pictures.
    looking: Option<Task<()>>,
    /// Pixels to a logical one, when last drawn.
    scale: f32,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl IntelWindowView {
    pub fn new(
        state: Entity<IntelWindow>,
        place: Place,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let number = state.read(cx).number;
        let viewer = match place {
            Place::Window => number,
            Place::Map => 0,
        };
        let search = cx.new(|cx| InputState::new(window, cx));
        let (near, pick) = Choices::new(window, cx, |this: &mut Self, near, _, cx| {
            this.set_near(near, cx);
        });
        let sources = cx.new(|cx| CheckList::new("Sources", window, cx));
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let subs = vec![
            pick,
            // The `⋮` is lit while it's open.
            cx.observe(&menu, |_, _, cx| cx.notify()),
            cx.subscribe(&sources, |this, _, ev: &Checked, cx| this.checked(*ev, cx)),
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.go_to_top();
                    this.update(cx);
                }
            }),
            cx.observe(&state, |this, state, cx| {
                let (tab, only) = (state.read(cx).tab, state.read(cx).only);
                if (tab, only) != (this.tab, this.only) {
                    (this.tab, this.only) = (tab, only);
                    this.pointer = Pointer::default();
                    this.column = systems::Column::default();
                    this.update(cx);
                    cx.notify();
                }
            }),
            cx.observe(&shared.intel, |this, _, cx| this.changed(cx)),
            // A website read a system's Local.
            cx.observe(&shared.sources, |this, sources, cx| {
                let sources = sources.read(cx);
                if !Rc::ptr_eq(&this.sights, &sources.sights)
                    || !Rc::ptr_eq(&this.local, &sources.own)
                {
                    this.changed(cx);
                }
            }),
            cx.observe(&shared.happened, |this, _, cx| this.changed(cx)),
            // Who turned out to be a friend goes last. Their flags show at
            // once.
            // How long ago one of mine was held.
            cx.observe(&shared.tackled, |_, _, cx| cx.notify()),
            cx.observe(&shared.standings, |this, _, cx| {
                this.changed(cx);
                cx.notify();
            }),
            // More about the pilots shown, or searched for.
            cx.observe(&shared.pilots, |this, known, cx| {
                let more = known.read(cx).answered() != this.answered;
                if more && !this.term(cx).is_empty() {
                    this.changed(cx);
                }
                if this.own.pictures || this.open.is_some() {
                    cx.notify();
                }
            }),
            // Whose notifications EVE lets be read.
            cx.observe(&shared.logins, |this, _, cx| this.show_sources(cx)),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.configured(window, cx)
            }),
            cx.on_release(move |this, cx| {
                this.shared.pilots.update(cx, |known, _| {
                    known.close(Viewer::Intel(viewer));
                    known.close(Viewer::IntelOpen(viewer));
                    known.close(Viewer::IntelSearch(viewer));
                });
            }),
        ];
        // The window's: no ticking without one.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let there = this.update(cx, |this: &mut Self, cx| this.tick(cx));
            if there.is_err() {
                break;
            }
        });
        let own = filters(shared, number, cx);
        let mut view = IntelWindowView {
            tab: state.read(cx).tab,
            only: state.read(cx).only,
            state,
            shared: shared.clone(),
            place,
            number,
            viewer,
            range: Range::default(),
            search,
            near,
            sources,
            listed: Vec::new(),
            sights: Rc::default(),
            local: Rc::default(),
            read: None,
            systems: Rows::new(false, cx),
            column: systems::Column::default(),
            unfitted: true,
            messages: Rows::new(own.newest_last, cx),
            own,
            lines: HashMap::new(),
            said: HashMap::new(),
            counts: Counts::default(),
            kills_missing: None,
            unseen: HashSet::new(),
            menu,
            menu_at: Rc::default(),
            open: None,
            flying: Flying::default(),
            answered: 0,
            picked: None,
            menu_of: None,
            heights: HashMap::new(),
            focus: cx.focus_handle(),
            ages: Vec::new(),
            pointer: Pointer::default(),
            looking: None,
            scale: window.scale_factor(),
            _tick: tick,
            _subs: subs,
        };
        view.show_near(window, cx);
        view.update(cx);
        view
    }

    /// Put the keyboard on the choice of how near.
    pub fn focus_choice(&self, window: &mut Window, cx: &mut App) {
        let focus = self.near.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// The map shows this system.
    pub fn set_menu_of(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        if self.menu_of != system {
            self.menu_of = system;
            cx.notify();
        }
    }

    pub fn set_picked(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        if self.picked != system {
            self.picked = system;
            cx.notify();
        }
    }

    fn set_near(&mut self, (near, jumps): (Near, u32), cx: &mut Context<Self>) {
        edit(&self.shared, self.number, cx, move |w| {
            w.near = near;
            if near == Near::Jumps {
                w.jumps = jumps;
            }
        });
    }

    fn show_near(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = near_choices(&self.own).into_iter();
        let choices = choices.map(|(near, jumps)| Choice::new((near, jumps), label(near, jumps)));
        let choice = near_choice(&self.own);
        (self.near).set(choices.collect(), Some(&choice), window, cx);
    }

    fn range(&self, cx: &App) -> Range {
        let positions = &self.shared.intel.read(cx).positions;
        let (near, jumps) = (self.own.near, self.own.jumps);
        Range::of(near, jumps, self.shared.config(cx), positions)
    }

    fn configured(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = filters(&self.shared, self.number, cx);
        if own != self.own {
            let order = |w: &Filters| (w.nearest_first, w.near, w.jumps);
            let other_order = order(&own) != order(&self.own);
            self.own = own;
            self.column = systems::Column::default();
            if other_order {
                self.go_to_top();
            }
            self.messages.set_newest_last(self.own.newest_last);
            self.systems.remeasure();
            self.messages.remeasure();
            self.show_near(window, cx);
            self.update(cx);
            cx.notify();
        } else if self.range != self.range(cx) || self.listed != self.all_sources(cx) {
            // Opened on the map, or another channel chosen.
            self.update(cx);
        } else if self.counts.rows == 0 {
            cx.notify();
        }
    }

    fn go_to_top(&mut self) {
        self.column = systems::Column::default();
        self.systems.go_to_top();
        // With the newest last it's the end that's looked at.
        if !self.own.newest_last {
            self.messages.go_to_top();
        }
        self.pointer = Pointer::default();
    }

    /// What's searched for.
    fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// Something came, or a character moved.
    fn changed(&mut self, cx: &mut Context<Self>) {
        if self.counts.rows > 0 && self.pointer.holds(Instant::now()) {
            self.pointer.waiting.get_or_insert_with(Instant::now);
        } else {
            self.update(cx);
        }
    }

    /// Every source there is, whether it's shown or not.
    fn all_sources(&self, cx: &App) -> Vec<Source> {
        let channels = &self.shared.config(cx).intel.channels;
        let channels = channels.iter().map(|c| Source::channel(&c.name));
        let kinds = [
            IntelKind::OtherChats,
            IntelKind::ZKillboard,
            IntelKind::Threats,
            IntelKind::OwnFinds,
            IntelKind::EveNotifications,
            IntelKind::Sovereignty,
            IntelKind::Dopamisk,
        ];
        let websites = (self.shared.config(cx).intel.sources.iter())
            .map(|s| Source::website(&s.name))
            .collect::<Vec<_>>();
        // In the order the list shows them: chats, websites, the others.
        let (chats, others) = kinds.split_at(1);
        (channels.chain(chats.iter().copied().map(Source::Kind)))
            .chain(websites)
            .chain(others.iter().copied().map(Source::Kind))
            .collect()
    }

    /// What's known, with who the websites read in Local, and Threats.
    fn known(&mut self, cx: &App) -> Rc<Reported> {
        let reported = self.shared.intel.read(cx).known.clone();
        let sources = self.shared.sources.read(cx);
        (self.sights, self.local) = (sources.sights.clone(), sources.own.clone());
        if self.sights.is_empty() && self.local.is_empty() {
            self.read = None;
            return reported;
        }
        let who = self.shared.standings.read(cx).known();
        let said = self.shared.intel.read(cx).said.clone();
        let from = (reported, said, self.sights.clone(), self.local.clone(), who);
        if let Some((before, known)) = &self.read {
            let same = Rc::ptr_eq(&before.0, &from.0)
                && Rc::ptr_eq(&before.1, &from.1)
                && Rc::ptr_eq(&before.2, &from.2)
                && Rc::ptr_eq(&before.3, &from.3)
                && Rc::ptr_eq(&before.4, &from.4);
            if same {
                return known.clone();
            }
        }
        let (reported, said, sights, local, who) = &from;
        let known = with_sights(reported, sights, said);
        let known = Rc::new(with_own(&known, local, sights, who, |here| here.read));
        self.read = Some((from, known.clone()));
        known
    }

    /// Show what there is now.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        let kills = Source::Kind(IntelKind::ZKillboard).is_shown(&self.own);
        let missing = self.shared.intel.read(cx).kills_missing();
        let missing = missing.filter(|_| kills);
        if missing != self.kills_missing {
            self.kills_missing = missing;
            cx.notify();
        }
        self.range = self.range(cx);
        self.listed = self.all_sources(cx);
        let term = self.term(cx);
        let known = self.known(cx);
        let intel = self.shared.intel.read(cx);
        let (jumps, heard) = (intel.jumps.clone(), intel.heard.clone());
        // The watchers' too.
        let flown = self.shared.sources.read(cx).flown.clone();
        let who = self.shared.standings.read(cx).known();
        let happened = self.shared.happened.read(cx);
        let (entries, kills) = (happened.kept().to_vec(), happened.kills().clone());
        let is_new = |id: &u64| happened.is_new(*id);
        let there: HashSet<u64> = entries.iter().map(|e| e.id).collect();
        self.unseen.retain(|id| there.contains(id));
        self.unseen.extend(there.iter().copied().filter(is_new));

        // Everyone's name that may be what's searched for.
        let kinds = entries.iter().flat_map(|e| e.pilots().collect::<Vec<_>>());
        let said = heard.iter().rev().flat_map(|h| model::pilots(h));
        let killed = kills.iter().filter_map(|k| Some(k.victim.as_ref()?.id));
        let pilots: Vec<u64> = match term.is_empty() {
            true => Vec::new(),
            false => kinds.chain(said).chain(killed).collect(),
        };
        let viewer = Viewer::IntelSearch(self.viewer);
        self.flying = Flying::find(viewer, &term, pilots, &self.shared, cx);
        self.answered = self.shared.pilots.read(cx).answered();

        let happened = self.shared.happened.read(cx);
        let alerts_for = |system, time| happened.alerts_for(system, time);
        let wormholes = self.shared.intel.read(cx).wormholes_there();
        let wormholes: Vec<(usize, Wormhole)> = wormholes.map(|(s, w)| (s, w.clone())).collect();
        let told = Told {
            known: &known,
            wormholes: &wormholes,
            flown: &flown,
            entries: &entries,
            heard: &heard,
            kills: &kills,
            alerts_for: &alerts_for,
        };
        let asked = Asked {
            window: &self.own,
            term: &term,
            flying: &self.flying,
            jumps: &jumps,
            range: &self.range,
            who: &who,
            now: now(),
            expires: i64::from(self.shared.config(cx).intel.expire_secs),
        };
        let changed = match self.tab {
            Tab::Systems => {
                let listed = model::systems(&told, &asked);
                self.counts = Counts::of(&listed);
                self.list_systems(listed.rows)
            }
            Tab::Messages => {
                let listed = model::messages(&told, self.only, &asked);
                self.counts = Counts::of(&listed);
                self.list_messages(listed.rows)
            }
        };
        self.show_sources(cx);
        // Also for the counts, which are drawn with the rest.
        let _ = changed;
        cx.notify();
    }

    fn list_systems(&mut self, rows: Vec<System>) -> bool {
        self.open
            .take_if(|open| !rows.iter().any(|r| r.system == *open));
        let first = |says: fn(&Says) -> bool| rows.iter().position(|r| says(&r.says));
        // From the last on, so that each is where it was found.
        let titles = [
            (Line::Earlier, first(|s| matches!(s, Says::Earlier(..)))),
            (Line::Wormholes, first(|s| matches!(s, Says::Wormhole(_)))),
        ];
        let mut lines: Vec<Rc<Line>> = rows
            .into_iter()
            .map(|row| match self.lines.get(&row.system) {
                Some(old) if matches!(&**old, Line::System(before) if *before == row) => {
                    old.clone()
                }
                _ => Rc::new(Line::System(row)),
            })
            .collect();
        let key = |line: &Rc<Line>| <Line as intel_rows::Row>::key(line);
        for (title, first) in titles {
            if let Some(first) = first {
                let title = Rc::new(title);
                let title = self.lines.get(&key(&title)).cloned().unwrap_or(title);
                lines.insert(first, title);
            }
        }
        self.lines = lines.iter().map(|l| (key(l), l.clone())).collect();
        self.unfitted = true;
        let height = self.row_height();
        self.systems.set(lines, height, self.pointer.at)
    }

    fn list_messages(&mut self, rows: Vec<Message>) -> bool {
        let mut rows: Vec<Rc<Message>> = rows
            .into_iter()
            .map(|message| match self.said.get(&message.key()) {
                Some(old) if old.is_same(&message) => old.clone(),
                _ => Rc::new(message),
            })
            .collect();
        self.said = rows.iter().map(|m| (m.key(), m.clone())).collect();
        if !self.own.newest_last {
            rows.reverse();
        }
        let height = self.row_height();
        self.messages.set(rows, height, self.pointer.at)
    }

    /// Have the systems' column as wide as they need.
    fn fit_column(&mut self, window: &Window, cx: &App) {
        if !std::mem::take(&mut self.unfitted) {
            return;
        }
        let region = self.own.show_region;
        let places = self.lines.values().filter_map(|line| match &**line {
            Line::System(row) => {
                let width = systems::place_width(row, region, window, cx);
                Some((row.system, width))
            }
            Line::Wormholes | Line::Earlier => None,
        });
        // What's said wraps elsewhere then.
        if self.column.fit(&places.collect::<Vec<_>>()) {
            self.systems.remeasure();
        }
    }

    /// How high the list is with all of its rows in sight. Those out of it
    /// are as high as they were, or guessed.
    fn list_height(&mut self) -> Pixels {
        let guess = self.row_height();
        let heights: Vec<(usize, Option<Pixels>)> = match self.tab {
            Tab::Systems => self.systems.heights().collect(),
            Tab::Messages => self.messages.heights().collect(),
        };
        let before = std::mem::take(&mut self.heights);
        let mut all = Pixels::ZERO;
        for (key, high) in heights {
            let high = high.or_else(|| before.get(&key).copied());
            all += high.unwrap_or(guess);
            self.heights.extend(high.map(|high| (key, high)));
        }
        all
    }

    fn row_height(&self) -> Pixels {
        let side = intel_pictures::side(self.own.pictures, self.own.compact);
        intel_rows::row_height(self.own.compact, intel_pictures::line(side))
    }

    /// The Sources field and its list.
    fn show_sources(&mut self, cx: &mut Context<Self>) {
        let line = |source: &Source, inset| {
            CheckItem::Line(CheckLine {
                label: source.name().to_string().into(),
                icon: Some(source_icon(source)),
                partly: false,
                inset,
                on: source.is_shown(&self.own),
                count: self.counts.of.get(source).copied().unwrap_or_default(),
                ..CheckLine::default()
            })
        };
        let is_chat =
            |s: &&Source| matches!(s, Source::Channel(_) | Source::Kind(IntelKind::OtherChats));
        let chats = Icon::new(icons::REPORTS);
        let mut items = vec![CheckItem::Title("Chat Channels".into(), chats)];
        items.extend(self.listed.iter().filter(is_chat).map(|s| line(s, true)));
        let is_website = |s: &&Source| matches!(s, Source::Website(_));
        let websites: Vec<_> = self.listed.iter().filter(is_website).collect();
        if !websites.is_empty() {
            items.push(CheckItem::Title("Intel Watchers".into(), icons::website()));
            items.extend(websites.into_iter().map(|s| line(s, true)));
        }
        let others = (self.listed.iter()).filter(|s| !is_chat(s) && !is_website(s));
        items.extend(others.map(|s| line(s, false)));
        let on = self.listed.iter().filter(|s| s.is_shown(&self.own)).count();
        let says = match self.listed.len() {
            all if all == on => "All Sources".to_string(),
            all => format!("{on} of {all} Sources"),
        };
        // Nothing to say while they're not asked for.
        let eve = Source::Kind(IntelKind::EveNotifications).is_shown(&self.own);
        let lacks = Lacks::of(&self.shared.logins.read(cx).known).filter(|_| eve);
        let lacks = lacks.map(|lacks| match lacks {
            Lacks::Login => "EVE's notifications need a character logged in with EVE.".into(),
            // What to do about it is where the link leads.
            Lacks::Keyring(Problem::Locked) => {
                "EVE's notifications can't be read: the keyring is locked.".into()
            }
            Lacks::Keyring(_) => "EVE's notifications can't be read without a keyring.".into(),
            lacks => SharedString::from(lacks.says()),
        });
        let also = match self.place {
            Place::Window => "Also for the map's list.",
            Place::Map => "Also for the Intel window.",
        };
        let foot = Foot {
            link: "Change in Intel Settings".into(),
            notes: [also.into()].into_iter().chain(lacks).collect(),
        };
        self.sources
            .update(cx, |list, cx| list.set(says, items, foot, cx));
    }

    fn checked(&mut self, ev: Checked, cx: &mut Context<Self>) {
        let all = self.listed.clone();
        self.pointer = Pointer::default();
        match ev {
            Checked::Open(_) | Checked::Bell(_) => {}
            Checked::Link => cx.defer(|cx| show_screen(SOURCES, cx)),
            Checked::All(true) => self.show_all_sources(cx),
            Checked::All(false) => edit(&self.shared, self.number, cx, move |w| {
                for source in &all {
                    source.show(w, false);
                }
            }),
            Checked::Switch(i, on) => {
                let Some(source) = all.get(i).cloned() else {
                    return;
                };
                edit(&self.shared, self.number, cx, move |w| source.show(w, on));
            }
            Checked::Only(only) => edit(&self.shared, self.number, cx, move |w| {
                for (i, source) in all.iter().enumerate() {
                    source.show(w, i == only);
                }
            }),
        }
    }

    fn show_all_sources(&self, cx: &mut App) {
        edit(&self.shared, self.number, cx, |w| {
            w.left_out.clear();
            w.left_out_channels.clear();
            w.left_out_websites.clear();
        });
    }

    /// Whether something told of a system wasn't seen when the window opened,
    /// or came since.
    fn is_new(&self, system: usize, cx: &App) -> bool {
        let kept = self.shared.happened.read(cx).kept().iter();
        let mut here = kept.filter(|e| e.system == Some(system) && self.unseen.contains(&e.id));
        here.any(|e| self.shows(e))
    }

    fn shows(&self, entry: &Entry) -> bool {
        entry.sources().iter().any(|s| s.is_shown(&self.own))
    }

    /// The player looks at the list: they see what's in sight.
    fn see_in_sight(&self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Systems => {
                let systems = self.systems.in_sight().filter_map(|line| match line {
                    Line::System(row) => Some(row.system),
                    Line::Wormholes | Line::Earlier => None,
                });
                let systems: HashSet<usize> = systems.collect();
                self.see(|e| e.system.is_some_and(|s| systems.contains(&s)), cx);
            }
            Tab::Messages => self.see(|e| self.messages.in_sight().any(|m| m.tells(e)), cx),
        }
    }

    /// The player saw what's shown of these.
    fn see(&self, seen: impl Fn(&Entry) -> bool, cx: &mut Context<Self>) {
        let happened = self.shared.happened.clone();
        let ids: Vec<u64> = {
            let happened = happened.read(cx);
            let new = happened.kept().iter().filter(|e| happened.is_new(e.id));
            new.filter(|e| self.shows(e) && seen(e))
                .map(|e| e.id)
                .collect()
        };
        if !ids.is_empty() {
            happened.update(cx, |happened, cx| happened.see(ids, cx));
        }
    }

    /// A system's row was pressed: open it, or close it. Over the map, the
    /// map shows it, if it has it.
    fn press(&mut self, system: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.see(|e| e.system == Some(system), cx);
        if self.place == Place::Map && eve_data::universe().systems[system].map.is_some() {
            self.open = None;
            cx.emit(Event::Pick(system));
            cx.notify();
            return;
        }
        self.open = (self.open != Some(system)).then_some(system);
        // In sight, all of it, once that's drawn.
        let view = cx.entity();
        window.on_next_frame(move |window, cx| {
            view.update(cx, |_, cx| cx.notify());
            window.on_next_frame(move |_, cx| {
                view.update(cx, |view, cx| {
                    view.systems.reveal(system);
                    cx.notify();
                });
            });
        });
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let plain = !ev.keystroke.modifiers.modified();
        if plain && ev.keystroke.key == "escape" && self.open.take().is_some() {
            cx.stop_propagation();
            cx.notify();
        } else {
            self.see_in_sight(cx);
        }
    }

    /// Once a second: what's over goes, and it's drawn again if an age in
    /// sight says otherwise.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.pointer.waiting.is_some() && !self.pointer.holds(Instant::now()) {
            self.update(cx);
        }
        if self.tab == Tab::Messages {
            return;
        }
        let now = now();
        let times = self.systems.in_sight().filter_map(|line| match line {
            Line::System(row) => Some(row.times()),
            Line::Wormholes | Line::Earlier => None,
        });
        let ages: Vec<String> = times.flatten().map(|time| ago(now - time)).collect();
        if self.ages != ages {
            self.ages = ages;
            // What happened to my characters is over without a word.
            self.changed(cx);
            cx.notify();
        }
    }
}

/// How near, with a jumps of 0 where it doesn't count.
fn near_choices(own: &Filters) -> Vec<(Near, u32)> {
    let mut jumps = JUMPS.to_vec();
    // Set to another by hand, in the file.
    if own.near == Near::Jumps && !jumps.contains(&own.jumps) {
        jumps.push(own.jumps);
        jumps.sort_unstable();
    }
    let jumps = jumps.into_iter().map(|n| (Near::Jumps, n));
    let regions = [Near::Regions, Near::Map, Near::Everywhere].map(|near| (near, 0));
    let first = std::iter::once((Near::Alerts, 0));
    first.chain(jumps).chain(regions).collect()
}

fn near_choice(own: &Filters) -> (Near, u32) {
    match own.near {
        Near::Jumps => (Near::Jumps, own.jumps),
        near => (near, 0),
    }
}

/// What the rows are drawn from.
#[derive(Clone, Copy)]
pub struct Drawing<'a> {
    window: &'a Filters,
    known: &'a Known,
    who: &'a Standings,
    jumps: &'a HashMap<usize, u32>,
    now: i64,
    narrow: bool,
    /// How wide the systems' column is.
    place: Pixels,
    viewer: u32,
    /// The websites that logged the player out, by their sources' IDs.
    out: &'a HashSet<String>,
    t: &'a Tokens,
}

impl Drawing<'_> {
    fn side(&self) -> Option<Pixels> {
        intel_pictures::side(self.window.pictures, self.window.compact)
    }

    /// Whether the sources are named.
    fn names(&self) -> bool {
        self.window.show_sources && !self.narrow
    }

    /// Pilots and ships with their pictures, if they're to have some.
    fn pictures(&self) -> Option<Pictures<'_>> {
        Some(Pictures {
            known: self.known,
            who: self.who,
            viewer: Viewer::Intel(self.viewer),
            side: self.side()?,
            t: self.t,
        })
    }
}

impl Pictured for IntelWindowView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        match self.tab {
            Tab::Systems => self.systems.drawn(),
            Tab::Messages => self.messages.drawn(),
        }
    }

    fn want_pictures(&self, cx: &mut Context<Self>) {
        let side = intel_pictures::side(self.own.pictures, self.own.compact);
        let (viewer, scale, shared) = (Viewer::Intel(self.viewer), self.scale, &self.shared);
        let named = |line: &Line| -> Vec<Picture> {
            match line {
                Line::System(row) => row.named(),
                Line::Wormholes | Line::Earlier => Vec::new(),
            }
        };
        match self.tab {
            Tab::Systems => {
                intel_pictures::want(viewer, &self.systems, named, side, scale, shared, cx)
            }
            Tab::Messages => {
                let rows = &self.messages;
                intel_pictures::want(viewer, rows, Message::named, side, scale, shared, cx)
            }
        }
    }
}

impl Render for IntelWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        intel_pictures::look(self, cx);
        let t = tokens(window, cx);
        if let Some(details) = self.details(cx) {
            details.look_up(&self.shared, window, cx);
        }
        let over_map = self.place == Place::Map;
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let near = Dropdown::new(&self.near).accessibility_label("Which Intel");
        let (search, sources) = (intel_rows::field(search), self.sources.clone());
        // Without room for three beside each other.
        let three = size::FIELD_MIN * 3. + size::S8 * 2. + size::S12 * 2.;
        let toolbar = match over_map || content_size(window).width < three {
            false => intel_rows::toolbar()
                .child(search)
                .child(intel_rows::field(near))
                .child(intel_rows::field(sources)),
            true => {
                // The map's cards follow it, and the longest are cut off.
                let chosen = label(self.own.near, self.own.jumps);
                let tip = match self.shared.config(cx).map.popups {
                    true => format!("Listed here, and opens cards by itself: {chosen}"),
                    false => format!("Listed here: {chosen}"),
                };
                let half = || div().flex_1().min_w_0();
                let near = half()
                    .id("which")
                    .tip(tip)
                    .child(near.menu_width(size::NEAR_LIST));
                let both = div().flex().w_full().gap(size::S8);
                let both = both.child(near).child(half().child(sources));
                intel_rows::toolbar().child(search.w_full()).child(both)
            }
        };
        let head = over_map.then(|| self.head(&t, cx));
        let line = || div().flex_none().h(size::LINE).bg(color(t.divider));
        div()
            .flex()
            .flex_col()
            .map(|d| match over_map {
                true => d.min_h_0().track_focus(&self.focus),
                false => d.size_full(),
            })
            .on_key_down(cx.listener(|this, ev, _, cx| this.key(ev, cx)))
            .children(head)
            .when(!over_map, |d| d.pt(size::S8))
            .child(toolbar)
            .children(self.kills_missing.clone().map(|says| {
                (div().flex_none().px(size::S12).pb(size::S8))
                    .text_size(text::BODY)
                    .child(Note::new(says, Tone::Normal))
            }))
            .children(self.chip(cx))
            .child(line())
            .child(self.body(window, cx))
            .children(self.foot(&t, cx).map(|foot| {
                (div().flex().flex_col().flex_none())
                    .child(line())
                    .child(foot)
            }))
            .when(over_map, |d| d.child(self.menu.clone()))
    }
}

impl IntelWindowView {
    /// Over the map: what it lists, Open Intel for the messages, its `⋮`
    /// and ×.
    fn head(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let title = div()
            .flex_1()
            .min_w_0()
            .text_size(text::BODY)
            .text_color(color(t.text_strong))
            .child("Systems");
        // Alone in its process, the map has no Intel window.
        let alone = self.shared.status.read(cx).one_window;
        let open = (!alone).then(|| {
            Link::to("open-intel", "Open Intel", |_| {
                panel_bridge::request(UiRequest::ShowHistory(None));
            })
            .tip("The Intel window: what each source said, word for word")
        });
        let lit = self.menu.read(cx).is_open();
        let (place, drawn) = (self.menu_at.clone(), self.menu_at.clone());
        let menu = self.menu.clone();
        let (shared, number, nearest) = (self.shared.clone(), self.number, self.own.nearest_first);
        let more = Button::icon_only("list-menu", icons::MENU, "List Menu")
            .bare()
            .selected(lit)
            .on_click(move |ev, window, cx| {
                let by_key = matches!(ev, gpui::ClickEvent::Keyboard(_));
                let order = |label, on: bool, value: bool| {
                    let shared = shared.clone();
                    MenuItem::radio("Order", label, on, move |_, cx| {
                        edit(&shared, number, cx, move |w| w.nearest_first = value);
                    })
                };
                let items = vec![vec![
                    order("Newest First", !nearest, false),
                    order("Nearest First", nearest, true),
                ]];
                let middle = place.get().center();
                menu.update(cx, |menu, cx| {
                    menu.open_for_window(items, middle, by_key, window, cx)
                });
            });
        let measure = gpui::canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
        let more = div()
            .relative()
            .flex_none()
            .child(measure.absolute().inset_0())
            .child(more);
        let close = Button::icon_only("close", icons::REMOVE, "Hide Intel List")
            .bare()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close)));
        (div().flex().flex_none().items_center().gap(size::S8))
            .h(size::CONTROL + size::S8)
            .pl(size::S12)
            .pr(size::S4)
            .pt(size::S4)
            .child(title)
            .children(open)
            .child(more)
            .child(close)
    }

    fn details(&self, cx: &App) -> Option<Details> {
        let open = self.open.filter(|_| self.tab == Tab::Systems)?;
        match &**self.lines.get(&open)? {
            Line::System(row) => Some(Details::of(row, &self.own, self.viewer, &self.shared, cx)),
            Line::Wormholes | Line::Earlier => None,
        }
    }

    /// The system Messages is about alone, which a press takes away.
    fn chip(&self, _: &mut Context<Self>) -> Option<Div> {
        let only = self.only.filter(|_| self.tab == Tab::Messages)?;
        let name = eve_data::universe().systems[only].name.clone();
        let state = self.state.clone();
        let all = Button::new("only", name)
            .icon(icons::REMOVE)
            .small()
            .accessibility_label("Show Messages of Every System")
            .tip("Show Messages of Every System")
            .on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.open(None, cx));
            });
        let chip = div().flex().flex_none().px(size::S12).pb(size::S8);
        Some(chip.child(all))
    }

    /// How many of all there are, and in its tooltip why the others aren't
    /// listed.
    fn foot(&self, t: &Tokens, cx: &App) -> Option<Div> {
        let searched = !self.term(cx).is_empty();
        let left_out = self.listed.iter().any(|s| !s.is_shown(&self.own));
        let (said, why) = self.counts.say(self.tab, &self.own, left_out, searched)?;
        let count = part(color(t.text_secondary), said.clone())
            .id("count")
            .role(gpui::Role::Label)
            .aria_label(match &why {
                Some(why) => format!("{said}: {why}"),
                None => said.clone(),
            })
            .when_some(why, |d, why| d.tip(why));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(size::CHECK_ROW)
                .px(size::S12)
                .text_size(text::DETAIL)
                .child(count),
        )
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.counts.rows == 0 {
            let nothing = self.nothing(cx);
            return match self.place {
                Place::Window => div().flex_1().min_h_0().child(nothing).into_any_element(),
                Place::Map => nothing,
            };
        }
        let view = cx.entity();
        let over_map = self.place == Place::Map;
        let narrow = over_map || content_size(window).width < size::INTEL_NARROW;
        if self.tab == Tab::Systems && !narrow {
            self.fit_column(window, cx);
        }
        let list = match self.tab {
            Tab::Systems => {
                let draw = move |line: &Rc<Line>, window: &mut Window, cx: &mut App| {
                    draw_line(&view, line, narrow, window, cx)
                };
                self.systems.element("systems", draw, window, cx)
            }
            Tab::Messages => {
                let draw = move |message: &Rc<Message>, window: &mut Window, cx: &mut App| {
                    let t = tokens(window, cx);
                    let this = view.read(cx);
                    let shared = &this.shared;
                    let who = shared.standings.read(cx).known();
                    let new = message.entry().is_some_and(|id| this.unseen.contains(&id));
                    let drawing = Drawing {
                        window: &this.own,
                        known: shared.pilots.read(cx),
                        who: &who,
                        jumps: &shared.intel.read(cx).jumps,
                        now: now(),
                        narrow,
                        place: this.column.width,
                        viewer: this.viewer,
                        out: shared.sources.read(cx).out(),
                        t: &t,
                    };
                    drawing.message(message, new)
                };
                self.messages.element("messages", draw, window, cx)
            }
        };
        // Nothing to draw again for either.
        let list = list
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                this.pointer.moved = Some(Instant::now());
                this.pointer.at = Some(ev.position.y);
                this.see_in_sight(cx);
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    (this.pointer.moved, this.pointer.at) = (None, None);
                    if this.pointer.waiting.is_some() {
                        this.update(cx);
                    }
                }
            }));
        if !over_map {
            return list.into_any_element();
        }
        let high = self.list_height();
        // Once more if they were drawn higher, or lower.
        let view = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                if view.list_height() != high {
                    cx.notify();
                }
            });
        });
        (div().flex().flex_col().min_h_0())
            .h(high)
            .child(list)
            .into_any_element()
    }

    /// Why nothing is listed, and one button that helps.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let Counts {
            filtered,
            farther,
            found_farther,
            ..
        } = self.counts;
        let config = self.shared.config(cx);
        let searched = !self.term(cx).is_empty();
        let what = match self.tab {
            Tab::Systems => "system",
            Tab::Messages => "message",
        };
        let left_out = self.listed.iter().any(|s| !s.is_shown(&self.own));
        let view = cx.entity();
        let all_sources = || {
            let view = view.clone();
            Button::new("all-sources", "Show All Sources")
                .on_click(move |_, _, cx| view.update(cx, |v, cx| v.show_all_sources(cx)))
        };
        let everywhere = || {
            let view = view.clone();
            Button::new("everywhere", "Show All of New Eden").on_click(move |_, _, cx| {
                view.update(cx, |v, cx| v.set_near((Near::Everywhere, 0), cx))
            })
        };
        if left_out && !self.listed.iter().any(|s| s.is_shown(&self.own)) {
            return instead("No source is picked.", Some(all_sources()));
        }
        if searched && self.flying.waits {
            return instead(STILL_ASKING, None);
        }
        if searched && found_farther > 0 {
            let note = match self.own.near {
                Near::Alerts => format!("No {what} from your alerts matches."),
                _ => format!("No {what} in this range matches."),
            };
            return instead(note, Some(everywhere()));
        }
        if filtered > 0 || (searched && farther > 0) {
            return match (searched, left_out && filtered > 0) {
                (true, false) => instead(format!("No {what} matches."), None),
                (true, true) => instead(
                    format!("No {what} from the sources you chose matches."),
                    Some(all_sources()),
                ),
                (false, _) => {
                    let s = if filtered == 1 { "" } else { "s" };
                    let note = format!(
                        "Nothing from the sources you chose. The others have {filtered} {what}{s}."
                    );
                    instead(note, Some(all_sources()))
                }
            };
        }
        if self.own.near == Near::Alerts {
            let intel = |r: &Rule| matches!(r.when, When::Intel(_)) && r.when.problem().is_none();
            if self.shared.status.read(cx).one_window {
                return instead("Alerts need Dopamisk running.", Some(everywhere()));
            }
            if !config.alerts.active().any(intel) {
                let open = Button::new("alerts", "Open Alerts")
                    .on_click(|_, _, cx| show_screen("Alerts", cx));
                return instead("No alert for intel is on.", Some(open));
            }
            return instead("Nothing from your alerts yet.", Some(everywhere()));
        }
        if farther > 0 {
            let why = nothing_near(self.own.near, &self.shared, cx);
            let more = match self.tab {
                Tab::Systems => elsewhere(farther),
                Tab::Messages => format!("{farther} came from farther away."),
            };
            return instead(format!("{why} {more}"), Some(everywhere()));
        }
        if config.intel.channels.is_empty() {
            let choose = Button::new("choose", "Choose Intel Channels")
                .on_click(|_, _, cx| show_screen(SOURCES, cx));
            let note = "No intel channel is chosen, so nothing comes from chat or zKillboard.";
            return instead(note, Some(choose));
        }
        match self.shared.intel.read(cx).reading {
            Reading::Done if self.kills_missing.is_some() => {
                instead("Nothing was reported in chat in the last hour.", None)
            }
            Reading::Done => instead("Nothing was reported in the last hour.", None),
            _ => intel_rows::no_intel(&self.shared, cx)
                .unwrap_or_else(|| instead("Reading the chat logs…", None)),
        }
    }
}

/// A row of the first tab, drawn while the list is laid out.
fn draw_line(
    view: &Entity<IntelWindowView>,
    line: &Rc<Line>,
    narrow: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = tokens(window, cx);
    let title = |said: &'static str| {
        div()
            .flex()
            .items_center()
            .h(size::CHECK_ROW)
            .px(size::S12)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(said)
            .into_any_element()
    };
    let row = match &**line {
        Line::Wormholes => return title("Wormholes"),
        Line::Earlier => return title("Earlier"),
        Line::System(row) => row,
    };
    let this = view.read(cx);
    let (own, shared) = (this.own.clone(), this.shared.clone());
    let state = systems::State {
        new: this.is_new(row.system, cx),
        open: this.open == Some(row.system),
        picked: this.picked == Some(row.system),
        watch: watching(row.system, &shared, cx),
        menu_open: this.menu_of == Some(row.system),
        menu: (this.place == Place::Map).then(|| {
            let (view, system) = (view.clone(), row.system);
            Rc::new(move |at, by_key, cx: &mut App| {
                view.update(cx, |_, cx| cx.emit(Event::Menu(system, at, by_key)));
            }) as systems::OpenMenu
        }),
    };
    let who = shared.standings.read(cx).known();
    let jumps = shared.intel.read(cx).jumps.clone();
    let details = state.open.then(|| this.details(cx)).flatten();
    let (place, viewer) = (this.column.width, this.viewer);
    let (view, system) = (view.clone(), row.system);
    let press = move |window: &mut Window, cx: &mut App| {
        view.update(cx, |view, cx| view.press(system, window, cx));
    };
    let out = shared.sources.read(cx).out().clone();
    shared.pilots.clone().update(cx, |known, cx| {
        let drawing = Drawing {
            window: &own,
            known,
            who: &who,
            jumps: &jumps,
            now: now(),
            narrow,
            place,
            viewer,
            out: &out,
            t: &t,
        };
        let id = eve_data::universe().systems[system].id;
        let messages = move |_: &mut App| {
            panel_bridge::request(UiRequest::ShowHistory(Some(id)));
        };
        let below = details.map(|d| d.draw(&drawing, &shared, messages, window, cx));
        systems::row(row, &state, &drawing, press, below, window, cx)
    })
}

/// Who watches `system`, if somebody does.
fn watching(
    system: usize,
    shared: &Shared,
    cx: &App,
) -> Option<crate::panel::screens::intel_card::Watching> {
    let sight = shared.sources.read(cx).sights.get(&system)?;
    let sources = &shared.config(cx).intel.sources;
    let source = sources.iter().find(|s| s.id == sight.source)?;
    Some(crate::panel::screens::intel_card::Watching {
        id: source.id.clone(),
        name: source.name.clone().into(),
        alerts: source.alerts_in(system),
        kind_on: shared.config(cx).alerts.is_kind_on(kind::Kind::Watchers),
        sources: shared.sources.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_set_by_hand_can_be_chosen() {
        let mut own = Filters::default();
        let count = near_choices(&own).len();
        own.jumps = 1;
        let choices = near_choices(&own);
        assert_eq!(choices.len(), count + 1);
        assert_eq!(choices[1], near_choice(&own));
        own.near = Near::Regions;
        assert!(near_choices(&own).contains(&near_choice(&own)));
    }

    #[test]
    fn says_how_many_of_all_are_listed_and_why() {
        let say = |(rows, filtered, farther), near, left_out, searched| {
            let counts = Counts {
                rows,
                filtered,
                farther,
                ..Counts::default()
            };
            let own = Filters {
                near,
                ..Filters::default()
            };
            let said = counts.say(Tab::Messages, &own, left_out, searched);
            said.map(|(count, why)| (count, why.unwrap_or_default()))
        };
        let is = |count: &str, why: &str| Some((count.to_string(), why.to_string()));
        assert_eq!(say((0, 0, 0), Near::Jumps, false, false), None);
        assert_eq!(
            say((37, 0, 0), Near::Jumps, false, false),
            is("37 Messages", "")
        );
        assert_eq!(
            say((1, 26, 10), Near::Jumps, true, true),
            is(
                "1 of 37 Messages",
                "26 hidden by Sources and Search, 10 farther than 9 jumps"
            )
        );
        assert_eq!(
            say((0, 1, 0), Near::Regions, false, true),
            is("0 of 1 Message", "1 hidden by Search")
        );
        assert_eq!(
            say((2, 0, 3), Near::Alerts, true, false),
            is("2 of 5 Messages", "3 not from your alerts")
        );
    }
}
