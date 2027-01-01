//! The window: the rail, and the shelf or the project picked beside it.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, img, prelude::*, AnyElement, App, Bounds, ClickEvent, Context, Div, Entity,
    FocusHandle, FontWeight, NavigationDirection, Pixels, Point, ScrollHandle, SharedString,
    Subscription, Task, WeakEntity, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::card::{self, Card, Does, Picture as Drawing, Room};
use super::model::{self, Asked, Filters, Listed, Row, Which};
use super::moves::{self, ease, since};
use super::rail::Rail;
use super::{edit, sorts, At, Opportunities, Shelf};
use crate::config::OpportunitySettings;
use crate::eve_data;
use crate::eve_login::Problem;
use crate::panel::app::show_screen;
use crate::panel::history;
use crate::panel::kit::{
    content_size, icons, opportunity_art as art, square, Button, ContextMenu, Groups, InputEvent,
    InputState, Link, MenuItem, Note, TextInput, Tone, Truncated,
};
use crate::panel::motion;
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::projects::{Forgotten, Lacks};
use crate::panel::routes;
use crate::panel::screens::{logins, map, Shared};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel::waypoints;
use crate::pilots::pictures::Picture;
use crate::projects::words::Corporation;
use crate::waypoint::listed;

/// The most cards at first, and how many more each time.
const MOST: usize = 100;
/// How far away the filter asks for.
const WITHIN: [u32; 4] = [0, 5, 10, 20];
/// The times left are drawn again so often.
const TICK: Duration = Duration::from_secs(60);

/// How a shelf was left.
struct Left {
    shelf: (bool, Shelf),
    offset: Point<Pixels>,
    most: usize,
}

/// A row of the list, as high as it is, below the one before it.
struct Block {
    top: Pixels,
    high: Pixels,
    /// The corporation, by its index in `Listed::groups`.
    group: usize,
    /// Which of its projects. None: its name, over them.
    rows: Option<Range<usize>>,
}

pub struct OpportunitiesView {
    pub(super) state: Entity<Opportunities>,
    pub(super) shared: Shared,
    pub(super) rail: Rail,
    search: Entity<InputState>,
    /// The field is there, though the window is narrow.
    searching: bool,
    filters: Filters,
    own: OpportunitySettings,
    /// The names of the player's characters, by ID.
    pub(super) names: HashMap<u64, String>,
    /// Where the characters are, or logged out: to choose what to do next
    /// nobody has to be in the game.
    places: Rc<Vec<(String, usize)>>,
    /// By corporation: how far the systems are from its characters.
    jumps: HashMap<u64, HashMap<usize, u32>>,
    pub(super) listed: Listed,
    /// What's listed, in order, while it is.
    order: Vec<Which>,
    /// The pointer is over the list: nothing changes places there.
    over: bool,
    /// Another order waits for it to leave.
    waits: bool,
    /// The keyboard's place on each card, by its project's ID.
    focuses: HashMap<String, FocusHandle>,
    most: usize,
    /// The shelves one has been on.
    left: Vec<Left>,
    /// Where one was at the last look.
    at: (bool, At),
    /// The last shelf: another begins at its top.
    shelf: (bool, Shelf),
    /// When one came here, for what moves then. None if nothing does.
    pub(super) arrived: Option<Instant>,
    pub(super) menu: Entity<ContextMenu>,
    list_scroll: ScrollHandle,
    /// How far below the top of what scrolls the cards begin.
    list_top: Rc<Cell<Pixels>>,
    pub(super) page_scroll: ScrollHandle,
    pub(super) page_focus: FocusHandle,
    pub(super) narrow: bool,
    scale: f32,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl OpportunitiesView {
    pub fn new(
        state: Entity<Opportunities>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let subs = vec![
            cx.observe(&state, |this, _, cx| this.moved(cx)),
            cx.observe(&shared.projects, |this, _, cx| this.came(cx)),
            cx.subscribe_in(
                &shared.projects,
                window,
                |this, _, _: &Forgotten, window, cx| {
                    // It may have a project's places in it.
                    this.menu.update(cx, |menu, cx| menu.close(window, cx));
                    (this.order, this.left) = (Vec::new(), Vec::new());
                    this.back_to_top();
                    this.update(cx);
                },
            ),
            cx.observe(&shared.logins, |this, _, cx| this.came(cx)),
            cx.observe(&shared.store, |this, _, cx| {
                let own = this.shared.config(cx).opportunities.clone();
                if own != this.own {
                    this.own = own;
                    let left_out = std::mem::take(&mut this.filters.left_out);
                    this.filters = Filters {
                        left_out,
                        ..Filters::new(&this.own)
                    };
                    this.update(cx);
                }
            }),
            cx.observe(&shared.intel, |this, intel, cx| {
                if intel.read(cx).last_places != this.places {
                    this.came(cx);
                }
            }),
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
            cx.observe(&shared.waypoints, |_, _, cx| cx.notify()),
            cx.observe(&shared.lineup, |_, _, cx| cx.notify()),
            cx.observe(&menu, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.start_over(cx);
                }
            }),
            routes::keep_up(&menu, shared, cx),
            cx.on_release(|this, cx| {
                let pilots = this.shared.pilots.clone();
                pilots.update(cx, |known, _| known.close(Viewer::Opportunities));
            }),
        ];
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        let (active, at) = {
            let state = state.read(cx);
            (state.active, state.at.clone())
        };
        let shelf = match at {
            At::Browse(shelf) => shelf,
            At::Project(..) => Shelf::Projects,
        };
        let mut view = OpportunitiesView {
            state,
            shared: shared.clone(),
            rail: Rail::new(cx),
            search,
            searching: false,
            filters: Filters::new(&shared.config(cx).opportunities),
            own: shared.config(cx).opportunities.clone(),
            names: HashMap::new(),
            places: Rc::default(),
            jumps: HashMap::new(),
            listed: Listed::default(),
            order: Vec::new(),
            over: false,
            waits: false,
            focuses: HashMap::new(),
            most: MOST,
            left: Vec::new(),
            at: (active, at),
            shelf: (active, shelf),
            // Opening the window isn't going anywhere.
            arrived: None,
            menu,
            list_scroll: ScrollHandle::new(),
            list_top: Rc::default(),
            page_scroll: ScrollHandle::new(),
            page_focus: cx.focus_handle().tab_stop(true),
            narrow: false,
            scale: window.scale_factor(),
            _tick: tick,
            _subs: subs,
        };
        view.update(cx);
        if let At::Project(..) = view.at.1 {
            view.look_who_plays(cx);
        }
        view
    }

    /// A project's page may show whose route its button sets.
    fn look_who_plays(&self, cx: &mut Context<Self>) {
        (self.shared.waypoints).update(cx, |w, cx| w.look(cx).detach());
    }

    fn back_to_top(&mut self) {
        self.most = MOST;
        self.list_scroll.set_offset(Default::default());
    }

    /// Something else is looked for: where one was in the lists is no more.
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.left.clear();
        self.back_to_top();
        self.update(cx);
    }

    /// Go to a shelf, to where it was left.
    fn turn_to(&mut self, shelf: (bool, Shelf)) {
        let now = Left {
            shelf: self.shelf,
            offset: self.list_scroll.offset(),
            most: self.most,
        };
        self.left.retain(|left| left.shelf != now.shelf);
        self.left.push(now);
        self.shelf = shelf;
        self.back_to_top();
        if let Some(left) = self.left.iter().find(|left| left.shelf == shelf) {
            self.most = left.most;
            self.list_scroll.set_offset(left.offset);
        }
    }

    /// The state changed: one may be somewhere else.
    fn moved(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let at = (state.active, state.at.clone());
        if at == self.at {
            return;
        }
        match at.1 {
            At::Browse(shelf) => {
                let shelf = (at.0, shelf);
                if shelf != self.shelf {
                    self.turn_to(shelf);
                }
            }
            At::Project(..) => {
                self.page_scroll.set_offset(Default::default());
                self.look_who_plays(cx);
            }
        }
        self.at = at;
        self.arrived = (!motion::is_less(cx)).then(Instant::now);
        self.update(cx);
    }

    /// What the player did shows at once.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.waits = false;
        self.list(cx);
        self.order = self.listed.order(self.shared.projects.read(cx).all());
        cx.notify();
    }

    /// Something came by itself: no card moves away from under the pointer.
    fn came(&mut self, cx: &mut Context<Self>) {
        if !self.over && !self.menu.read(cx).is_open() {
            return self.update(cx);
        }
        self.list(cx);
        let all = self.shared.projects.read(cx).all().clone();
        self.waits |= self.listed.keep_order(&self.order, &all);
        self.order = self.listed.order(&all);
        cx.notify();
    }

    fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        let logins = self.shared.logins.read(cx).known.logins();
        self.names = logins.iter().map(|l| (l.id, l.name.clone())).collect();
        self.places = self.shared.intel.read(cx).last_places.clone();
        let all = self.shared.projects.read(cx).all().clone();
        let universe = eve_data::universe();
        let of = |corporation: &Corporation| {
            let names = corporation
                .members
                .iter()
                .filter_map(|id| self.names.get(id));
            let at = names.filter_map(|name| {
                let there = |p: &&(String, usize)| p.0.eq_ignore_ascii_case(name);
                self.places.iter().find(there).map(|(_, system)| *system)
            });
            let at: Vec<usize> = at.collect();
            (corporation.id, universe.jumps(at, u32::MAX - 1))
        };
        self.jumps = all.iter().map(of).collect();
        let term = self.term(cx);
        self.listed = model::list(
            &all,
            &Asked {
                active: self.shelf.0,
                shelf: self.shelf.1,
                term: &term,
                filters: &self.filters,
                sort: self.own.sort,
                jumps: &self.jumps,
            },
        );
        self.want_pictures(&all, cx);
        let ids = all.iter().flat_map(|c| &c.projects).map(|p| p.id.clone());
        let mut before = std::mem::take(&mut self.focuses);
        self.focuses = ids
            .map(|id| {
                let kept = before.remove(&id);
                (id, kept.unwrap_or_else(|| cx.focus_handle().tab_stop(true)))
            })
            .collect();
    }

    fn pixels(&self, side: Pixels) -> u32 {
        (f32::from(side) * self.scale).round() as u32
    }

    /// The player's own characters and corporations, and nothing else: see
    /// [`Viewer::Opportunities`].
    fn want_pictures(&self, all: &[Corporation], cx: &mut Context<Self>) {
        let (face, logo) = (
            self.pixels(size::ROW_PICTURE),
            self.pixels(size::CORPORATION_LOGO),
        );
        // Also those in no corporation here: a route may be theirs.
        let faces = self.names.keys();
        let logos = all.iter().map(|c| (Picture::Corporation(c.id), logo));
        let mut wanted: Vec<(Picture, u32)> = logos.collect();
        for id in faces {
            wanted.push((Picture::Pilot(*id), face));
        }
        self.shared.pilots.update(cx, |known, cx| {
            if let Some(missing) = known.missing_pictures(Viewer::Opportunities, wanted) {
                known.open(Viewer::Opportunities, cx);
                known.want(Viewer::Opportunities, missing, cx);
            }
        });
    }

    fn picture(&self, picture: Picture, side: Pixels, cx: &App) -> Drawing {
        match self
            .shared
            .pilots
            .read(cx)
            .drawn(picture, self.pixels(side))
        {
            Drawn::There(there) => Some(there),
            _ => None,
        }
    }

    pub(super) fn logo(&self, id: u64, side: Pixels, t: &Tokens, cx: &App) -> Div {
        let there = self.picture(Picture::Corporation(id), size::CORPORATION_LOGO, cx);
        match there {
            Some(there) => square(side).child(img(there).size(side)),
            None => square(side).child(
                art::icon(art::PROJECTS)
                    .size(size::CARD_MARK)
                    .text_color(color(t.text_secondary)),
            ),
        }
    }

    pub(super) fn does(&self) -> Does {
        let (state, shared, menu) = (self.state.clone(), self.shared.clone(), self.menu.clone());
        let page = self.page_focus.clone();
        Does {
            open: Rc::new(move |corporation, id, window, cx| {
                let at = At::Project(corporation, id.to_string());
                state.update(cx, |s, cx| s.show(at, cx));
                // Once the history knows which card had the keyboard.
                let page = page.clone();
                window.defer(cx, move |window, cx| page.focus(window, cx));
            }),
            menu: Rc::new(move |system, at, by_key, window, cx| {
                let make = map::system_menu_unasked(&shared, system, Vec::new(), window, cx);
                menu.update(cx, |menu, cx| menu.open_live(make, at, by_key, window, cx));
            }),
            scroll: self.list_scroll.clone(),
        }
    }

    /// « and », and where one is.
    fn crumb(&self, says: &'static str, t: &Tokens, window: &mut Window, cx: &App) -> Div {
        let step = |id, icon, label, way, window: &Window, cx: &App| {
            Button::icon_only(id, art::icon(icon), label)
                .bare()
                .small()
                .disabled(!history::can_go(way, window, cx))
                .on_click(move |_, window, cx| history::go(way, window, cx))
        };
        let (back, forward) = (NavigationDirection::Back, NavigationDirection::Forward);
        let far = since(self.arrived, moves::CRUMB, Instant::now());
        let typed = (says.chars().count() as f32 * far).round() as usize;
        let typed: String = says.chars().take(typed).collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::CRUMB)
            .pl(size::S12)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(step("back", art::BACK, "Back", back, window, cx))
            .child(step(
                "forward",
                art::FORWARD,
                "Forward",
                forward,
                window,
                cx,
            ))
            .child(div().pl(size::S8).whitespace_nowrap().child(typed))
    }

    fn title(&self, t: &Tokens) -> Div {
        let shelf = self.shelf.1;
        let icon = shelf
            .icon()
            .map(|drawing| art::icon(drawing).size(size::CHECKBOX));
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .pt(size::S24)
            .text_size(text::TITLE)
            .font_weight(FontWeight::BOLD)
            .text_color(color(t.text_strong))
            .whitespace_nowrap()
            .children(icon)
            .child(shelf.name())
    }

    fn corporation(&self, of: &Corporation, t: &Tokens, cx: &App) -> Div {
        let name = of.name.clone().unwrap_or_else(|| "Corporation".into());
        let id = SharedString::from(format!("corporation-{}", of.id));
        div()
            .flex()
            .items_center()
            .h(size::CORPORATION_LOGO)
            .gap(size::S16)
            .child(self.logo(of.id, size::CORPORATION_LOGO, t, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text::CARD_TITLE)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(t.text))
                    .child(Truncated::new(id, name)),
            )
    }

    /// The menu keeps this while it's open, and is the view's own: they may
    /// not hold each other, or neither ever goes.
    fn filter_groups(view: &WeakEntity<Self>, cx: &App) -> Groups {
        let Some(this) = view.upgrade() else {
            return Groups::new();
        };
        let this = this.read(cx);
        let set = |set: fn(&mut Filters, bool)| {
            let view = view.clone();
            move |on, _: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.filter(|f| set(f, on), cx));
            }
        };
        let now = &this.filters;
        let kinds = vec![
            MenuItem::check("Pays ISK", now.pays, set(|f, on| f.pays = on)),
            MenuItem::check("With a Contribution", now.given, set(|f, on| f.given = on)),
            MenuItem::check("Limit Not Reached", now.open, set(|f, on| f.open = on)),
        ];
        let far = |label: String, within: Option<u32>| {
            let view = view.clone();
            MenuItem::radio("Distance", label, now.within == within, move |_, cx| {
                let _ = view.update(cx, |this, cx| this.filter(|f| f.within = within, cx));
            })
        };
        let within = WITHIN.map(|jumps| match jumps {
            0 => far("In the Current System".into(), Some(0)),
            jumps => far(format!("Within {jumps} Jumps"), Some(jumps)),
        });
        let anywhere = far("Anywhere".into(), None);
        let all = this.shared.projects.read(cx).all().clone();
        let corporations = all.iter().filter(|_| all.len() > 1).map(|c| {
            let (view, id) = (view.clone(), c.id);
            let on = !now.left_out.contains(&id);
            let name = c.name.clone().unwrap_or_else(|| "Corporation".into());
            MenuItem::check(name, on, move |on, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    let set = |f: &mut Filters| {
                        f.left_out.retain(|other| *other != id);
                        if !on {
                            f.left_out.push(id);
                        }
                    };
                    this.filter(set, cx)
                });
            })
        });
        let clear = view.clone();
        let clear = MenuItem::new("Switch Filters Off", move |_, cx| {
            let _ = clear.update(cx, |this, cx| this.filter(|f| *f = Filters::default(), cx));
        });
        let mut groups = vec![
            kinds,
            std::iter::once(anywhere).chain(within).collect(),
            corporations.collect(),
            vec![clear.disabled(now.count() == 0)],
        ];
        if this.narrow {
            let sorts = MenuItem::submenu("Sort By", sorts(&this.shared, cx));
            let shared = this.shared.clone();
            let list = MenuItem::check("Show as a List", this.own.list, move |on, _, cx| {
                edit(&shared, cx, move |o| o.list = on)
            });
            groups.insert(3, vec![sorts, list]);
        }
        groups
    }

    fn filter(&mut self, set: impl FnOnce(&mut Filters), cx: &mut Context<Self>) {
        set(&mut self.filters);
        let filters = self.filters.clone();
        filters.keep_in(&mut self.own);
        edit(&self.shared, cx, move |o| filters.keep_in(o));
        self.start_over(cx);
    }

    /// How many there are, the search, the filters and the order.
    fn tools(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let count = self.listed.shown;
        let s = if count == 1 { "y" } else { "ies" };
        let on = self.filters.count();
        let filters = match on {
            0 => "Filters".to_string(),
            on => format!("Filters ({on})"),
        };
        let view = cx.weak_entity();
        let filters = Button::new("filters", filters)
            .icon(icons::caret_down())
            .selected(on > 0);
        let filters = self.opens(filters, move |cx| Self::filter_groups(&view, cx));
        let shared = self.shared.clone();
        let sort = Button::new("sort", "Sort By").icon(art::icon(art::SORT));
        let sort = self.opens(sort, move |cx| vec![sorts(&shared, cx)]);
        let (shared, list) = (self.shared.clone(), self.own.list);
        let rows = Button::icon_only("list", art::icon(art::ROWS), "Show as a List")
            .bare()
            .pressed(list)
            .on_click(move |_, _, cx| edit(&shared, cx, move |o| o.list = !list));
        let typed = !self.search.read(cx).value().is_empty();
        let field = !self.narrow || self.searching || typed;
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let search = match (field, self.narrow) {
            (true, false) => {
                let field = div().w(size::FIELD_MIN).min_w(size::OPPORTUNITIES_SEARCH);
                field.child(search).into_any_element()
            }
            (true, true) => div().w_full().child(search).into_any_element(),
            (false, _) => Button::icon_only("search", icons::search(), "Search")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.searching = true;
                    this.search.update(cx, |s, cx| s.focus(window, cx));
                    cx.notify();
                }))
                .into_any_element(),
        };
        div()
            .flex()
            .when(self.narrow, |d| d.flex_wrap())
            .items_center()
            .gap(size::S8)
            .child(
                div()
                    .flex_1()
                    .text_size(text::PART)
                    .text_color(color(t.text))
                    .whitespace_nowrap()
                    .child(format!("{count} Opportunit{s}")),
            )
            .child(search)
            .child(filters)
            .when(!self.narrow, |d| d.child(sort).child(rows))
    }

    /// A button with a menu under it.
    fn opens(&self, button: Button, make: impl Fn(&App) -> Groups + Clone + 'static) -> Div {
        let place = Rc::new(Cell::new(Bounds::default()));
        let (drawn, menu) = (place.clone(), self.menu.clone());
        let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
        let button = button.on_click(move |ev, window, cx| {
            let by_key = matches!(ev, ClickEvent::Keyboard(_));
            let make = make.clone();
            menu.update(cx, |menu, cx| {
                menu.open_under(make, place.get(), by_key, window, cx)
            });
        });
        let around = div().relative().flex_none();
        around.child(measure.absolute().inset_0()).child(button)
    }

    fn browse(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let all = self.shared.projects.read(cx).all().clone();
        let mut page = div().flex().flex_col().gap(size::S16).child(self.title(t));
        let nothing = self.nothing(&all, t, cx);
        page = match nothing {
            Some(nothing) => page.child(nothing),
            None => {
                let page = page.children(self.lacks(&all, cx));
                let single = match &all[..] {
                    [one] => Some(self.corporation(one, t, cx)),
                    _ => None,
                };
                let several = single.is_none();
                let page = page.children(single).child(self.tools(t, cx));
                match self.listed.shown {
                    0 => page.child(self.none(&all, t, cx)),
                    _ => self.shelves(page, &all, several, t, window, cx),
                }
            }
        };
        let scroll = self.list_scroll.clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("list")
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        this.over = *over;
                        if !over && this.waits {
                            this.update(cx);
                        }
                    }))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .px(size::S16)
                    .pb(size::S16)
                    .child(page),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    /// The rows of the list, each at its place, and how high all of them are.
    fn blocks(&self, several: bool, columns: usize) -> (Vec<Block>, Pixels) {
        let (high, gap) = match self.own.list {
            true => (size::PROJECT_ROW, size::S4),
            false => (size::CARD_H, size::S16),
        };
        let mut blocks = Vec::new();
        let (mut top, mut rest) = (Pixels::ZERO, self.most);
        for (group, (_, rows)) in self.listed.groups.iter().enumerate() {
            let count = rows.len().min(rest);
            if count == 0 {
                break;
            }
            rest -= count;
            if several {
                blocks.push(Block {
                    top,
                    high: size::CORPORATION_LOGO,
                    group,
                    rows: None,
                });
                top += size::CORPORATION_LOGO + size::S16;
            }
            for first in (0..count).step_by(columns) {
                blocks.push(Block {
                    top,
                    high,
                    group,
                    rows: Some(first..count.min(first + columns)),
                });
                top += high + gap;
            }
            top += size::S16 - gap;
        }
        (blocks, (top - size::S16).max(Pixels::ZERO))
    }

    /// The projects, by corporation. There may be hundreds: only those in
    /// sight are built, those near them, and the one that has the keyboard.
    fn shelves(
        &self,
        page: Div,
        all: &[Corporation],
        several: bool,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let wide = content_size(window);
        let room = wide.width - size::RAIL - size::S16 * 2.;
        let columns = (room + size::S16) / (size::CARD_MIN + size::S16);
        let columns = match self.own.list {
            true => 1,
            false => (columns.floor() as usize).max(1),
        };
        let (blocks, high) = self.blocks(several, columns);
        // So far down it's scrolled. The wheel can turn it past its end, and
        // it's only put right once it's laid out.
        let most = self.list_scroll.max_offset().y;
        let scrolled = (-self.list_scroll.offset().y).min(most).max(Pixels::ZERO);
        let top = scrolled - self.list_top.get();
        let from = top;
        let ahead = size::CARD_H + size::S16 * 2.;
        let sight = (top - ahead)..(top + wide.height + ahead);
        let does = self.does();
        let mut shown = Vec::new();
        for Block {
            top,
            high,
            group,
            rows,
        } in blocks
        {
            let (of, listed) = &self.listed.groups[group];
            let of = &all[*of];
            let in_sight = top < sight.end && top + high > sight.start;
            let has_focus = |row: &Row| {
                let focus = self.focuses.get(&of.projects[row.project].id);
                focus.is_some_and(|focus| focus.is_focused(window))
            };
            let on_it = || {
                rows.clone()
                    .is_some_and(|r| listed[r].iter().any(has_focus))
            };
            if !in_sight && !on_it() {
                continue;
            }
            let inside = match rows {
                None => self.corporation(of, t, cx).into_any_element(),
                Some(rows) => {
                    let cards = listed[rows].iter().map(|row| self.card(of, row, cx));
                    let cards: Vec<Card> = cards.collect();
                    let room = Room {
                        places: wide.width >= size::OPPORTUNITIES_PLACES,
                        pays: !self.narrow,
                        faces: wide.width >= size::OPPORTUNITIES_FACES,
                    };
                    let line = |one| card::line(one, &does, room, window, cx);
                    match self.own.list {
                        true => div()
                            .children(cards.into_iter().map(line))
                            .into_any_element(),
                        false => beside(cards, columns, &does, window, cx).into_any_element(),
                    }
                }
            };
            let block = div().absolute().left_0().right_0().top(top).h(high);
            shown.push(block.child(inside));
        }
        let (scroll, list_top) = (self.list_scroll.clone(), self.list_top.clone());
        let measure = canvas(
            move |b, window, _| {
                let at = b.top() - scroll.bounds().top();
                list_top.set(at - scroll.offset().y);
                // These rows were chosen for another place.
                if (from + at).abs() > size::LINE {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        );
        let list = div().relative().h(high).children(shown);
        let page = page.child(list.child(measure.absolute().inset_0()));
        let more = self.listed.shown.saturating_sub(self.most).min(MOST);
        let more = (more > 0).then(|| {
            let more = Button::new("more", format!("Show {more} More"));
            more.on_click(cx.listener(|this, _, window, cx| {
                // The keyboard goes on with the first of them.
                let first = this.order.get(this.most);
                let first = first.and_then(|(_, id)| this.focuses.get(id));
                if let Some(first) = first {
                    first.focus(window, cx);
                }
                this.most += MOST;
                cx.notify();
            }))
        });
        page.children(more.map(|more| div().flex().child(more)))
    }

    fn card<'a>(&self, of: &'a Corporation, row: &Row, cx: &App) -> Card<'a> {
        let one = &of.projects[row.project];
        let at_limit = !of.members.is_empty() && of.members.iter().all(|id| one.is_at_limit(*id));
        let note = match () {
            _ if one.is_completed() => Some("Completed"),
            _ if at_limit => Some("Limit Reached"),
            _ => None,
        };
        let faces = one.givers().map(|id| {
            let name = self.names.get(&id).cloned().unwrap_or_default();
            (self.face_of(id, cx), name)
        });
        let mut faces: Vec<_> = faces.collect();
        self.shared
            .lineup
            .read(cx)
            .order
            .sort(&mut faces, |(_, name)| name);
        // One for each project there is: see `list`.
        let focus = self.focuses.get(&one.id).cloned();
        let place = model::nearest(&one.spots, self.jumps.get(&of.id));
        Card {
            corporation: of.id,
            one,
            place,
            faces,
            note,
            focus: focus.unwrap_or_else(|| cx.focus_handle()),
        }
    }

    pub(super) fn face_of(&self, id: u64, cx: &App) -> Drawing {
        self.picture(Picture::Pilot(id), size::ROW_PICTURE, cx)
    }

    /// Of how many projects EVE hasn't told all yet.
    fn waiting(all: &[Corporation]) -> usize {
        let of = |c: &Corporation| c.projects.iter().filter(|p| !p.is_read(&c.members)).count();
        all.iter().map(of).sum()
    }

    /// Whose projects can't be read, while others' are, and what EVE didn't
    /// tell.
    fn lacks(&self, all: &[Corporation], cx: &App) -> Vec<Div> {
        let line = |says: String| {
            let line = div().flex().flex_wrap().items_center().gap(size::S8);
            line.text_size(text::BODY)
                .child(Note::new(says, Tone::Normal))
        };
        let projects = self.shared.projects.read(cx);
        let logins = self.shared.logins.clone();
        let mut lines = Vec::new();
        let mut up_to_date = true;
        match Lacks::of(&logins.read(cx).known) {
            Some(Lacks::LeaveOf(names)) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let says = format!("Log in again to see the projects of {}.", listed(&names));
                let link = Link::to("lacks", "Log In on Characters", |cx| {
                    show_screen("EVE Logins", cx)
                });
                lines.push(line(says).child(link));
            }
            Some(Lacks::Keyring(problem)) => {
                let locked = problem == Problem::Locked;
                let link = match locked {
                    true => Link::to("lacks", "Unlock Keyring", move |cx| {
                        logins.update(cx, |l, cx| l.unlock(cx))
                    }),
                    false => Link::to("lacks", "Open Characters", |cx| {
                        show_screen("EVE Logins", cx)
                    }),
                };
                let why = match locked {
                    true => "The keyring is locked",
                    false => "The keyring can't be read",
                };
                lines.push(line(format!("{why}: these aren't up to date.")).child(link));
                up_to_date = false;
            }
            _ => {}
        }
        if up_to_date && projects.is_silent() {
            let says = "EVE didn't answer: these may not be up to date.";
            lines.push(line(says.into()));
            up_to_date = false;
        }
        let refused = projects.refused();
        if !refused.is_empty() {
            let names: Vec<&str> = refused.iter().map(String::as_str).collect();
            let names = listed(&names);
            let says = format!("EVE won't show your characters the projects of {names}.");
            lines.push(line(says));
        }
        let waiting = Self::waiting(all);
        if up_to_date && waiting > 0 && projects.is_slow() {
            let s = if waiting == 1 { "" } else { "s" };
            lines.push(line(format!(
                "EVE hasn't told all about {waiting} project{s} yet. Dopamisk goes on asking."
            )));
        }
        lines
    }

    /// Why there's no list at all, and what helps.
    fn nothing(&self, all: &[Corporation], t: &Tokens, cx: &App) -> Option<Div> {
        // A corporation without projects may have some that EVE didn't tell of.
        let silent = self.shared.projects.read(cx).is_silent();
        let listed = all.iter().any(|c| !c.projects.is_empty());
        if listed || (!all.is_empty() && !silent) {
            return None;
        }
        let logins = self.shared.logins.clone();
        let doing = || logins::doing(&logins, cx);
        let log_in = || {
            let logins = logins.clone();
            let button = Button::new("log-in", "Log In with EVE").primary();
            let button = button.on_click(move |_, _, cx| logins.update(cx, |l, cx| l.log_in(cx)));
            Some(doing().unwrap_or_else(|| button.into_any_element()))
        };
        let projects = self.shared.projects.read(cx);
        Some(match Lacks::of(&logins.read(cx).known) {
            Some(Lacks::Login) => empty(
                "No Character Is Logged In",
                "Log in, and the projects of your corporations show here.",
                log_in(),
                t,
            ),
            Some(Lacks::Leave) => empty(
                "EVE Needs a New Login",
                "Log in once, and the projects of your corporations show here.",
                log_in(),
                t,
            ),
            Some(Lacks::Keyring(problem)) => {
                let locked = problem == Problem::Locked;
                let unlock = logins.clone();
                let button = match locked {
                    true => Button::new("unlock", "Unlock Keyring")
                        .primary()
                        .on_click(move |_, _, cx| unlock.update(cx, |l, cx| l.unlock(cx))),
                    false => Button::new("characters", "Open Characters")
                        .on_click(|_, _, cx| show_screen("EVE Logins", cx)),
                };
                let button = doing()
                    .filter(|_| locked)
                    .unwrap_or(button.into_any_element());
                let why = "Without it, the projects can't be read.";
                empty(problem.to_string(), why, Some(button), t)
            }
            _ if !projects.is_answered() => empty("Asking EVE…", "", None, t),
            _ if projects.is_silent() => empty(
                "EVE Didn't Answer",
                "Dopamisk asks again in a minute.",
                None,
                t,
            ),
            _ if projects.is_refused() => empty(
                "EVE Doesn't Show the Projects",
                "EVE won't show your characters the projects of their corporation.",
                None,
                t,
            ),
            _ => empty(
                "No Player Corporation",
                "Your characters are in NPC corporations. Those have no projects.",
                None,
                t,
            ),
        })
    }

    /// Why nothing of what there is is listed.
    fn none(&self, all: &[Corporation], t: &Tokens, cx: &mut Context<Self>) -> Div {
        const NONE: &str = "No Opportunities Found";
        let on_shelf = self.listed.on(self.shelf.1);
        let (filtered, searched) = (self.filters.count() > 0, !self.term(cx).is_empty());
        if on_shelf > 0 {
            let why = match (filtered, searched) {
                (true, true) => "Nothing matches the search and the filters that are on.",
                (true, false) => "Nothing matches the filters that are on.",
                (false, _) => "Nothing matches the search.",
            };
            let off = Button::new("filters-off", "Switch Filters Off").on_click(
                cx.listener(|this, _, _, cx| this.filter(|f| *f = Filters::default(), cx)),
            );
            let off = filtered.then(|| off.into_any_element());
            return empty(NONE, why, off, t);
        }
        if self.shelf.0 {
            // They may be among those.
            let waiting = Self::waiting(all);
            if waiting > 0 {
                let s = if waiting == 1 { "" } else { "s" };
                let why = format!(
                    "What your characters contributed isn't known yet for {waiting} project{s}."
                );
                return empty("Asking EVE…", why, None, t);
            }
            let why = "Projects that your characters contributed to, and still can, show here.";
            return empty("Nothing Active", why, None, t);
        }
        if self.listed.on(Shelf::All) > 0 {
            return empty(NONE, "There are none of this kind now.", None, t);
        }
        let why = match all {
            [one] => match &one.name {
                Some(name) => format!("{name} has no active projects."),
                None => "Your corporation has no active projects.".into(),
            },
            _ => "Your corporations have no active projects.".into(),
        };
        empty(NONE, why, None, t)
    }
}

/// Said in the place of a list.
pub(super) fn empty(
    title: impl Into<SharedString>,
    why: impl Into<SharedString>,
    below: Option<AnyElement>,
    t: &Tokens,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(size::S8)
        .pt(size::SECTION_GAP * 2.)
        .px(size::S16)
        .text_center()
        .child(
            div()
                .text_size(text::CARD_TITLE)
                .font_weight(FontWeight::BOLD)
                .text_color(color(t.text_strong))
                .child(title.into()),
        )
        .child(
            div()
                .max_w(size::OPPORTUNITIES_WORDS)
                .text_size(text::BODY)
                .text_color(color(t.text_secondary))
                .child(why.into()),
        )
        .children(below.map(|below| div().pt(size::S8).child(below)))
}

/// Cards beside each other, all as wide, with room for `columns` of them.
fn beside(cards: Vec<Card>, columns: usize, does: &Does, window: &mut Window, cx: &mut App) -> Div {
    let free = columns - cards.len();
    let cards = cards
        .into_iter()
        .map(|one| card::card(one, does, window, cx));
    let row = div().flex().gap(size::S16).children(cards);
    row.children((0..free).map(|_| div().flex_1().min_w_0()))
}

impl Render for OpportunitiesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        self.narrow = content_size(window).width < size::OPPORTUNITIES_NARROW;
        if self.scale != window.scale_factor() {
            self.scale = window.scale_factor();
            let all = self.shared.projects.read(cx).all().clone();
            self.want_pictures(&all, cx);
        }
        let far = since(self.arrived, moves::PAGE, Instant::now());
        if far < 1. {
            window.request_animation_frame();
        }
        let (crumb, page) = match self.at.1.clone() {
            At::Browse(_) => (
                "Browse Available Opportunities",
                self.browse(&t, window, cx),
            ),
            At::Project(corporation, id) => {
                let page = self.page(corporation, &id, &t, window, cx);
                ("Opportunity Details", page)
            }
        };
        let crumb = self.crumb(crumb, &t, window, cx);
        let said = waypoints::said(&self.shared.waypoints, &t, cx);
        div()
            .relative()
            .size_full()
            .text_color(color(t.text))
            .child(
                div()
                    // The rail is drawn over it, but comes first for Tab.
                    .tab_group()
                    .tab_index(1)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .left(size::RAIL)
                    .flex()
                    .flex_col()
                    .child(crumb)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .opacity(ease(far))
                            .child(page),
                    ),
            )
            .child(self.rail(&t, window, cx))
            .children(said.map(|said| {
                let line = div().absolute().bottom(size::S12).flex();
                line.left(size::RAIL + size::S12)
                    .right(size::S12)
                    .child(said)
            }))
            .child(self.menu.clone())
    }
}
