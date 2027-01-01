//! Draws the Assets window: the toolbar, one list of places with what's in
//! them (docs/design.md, Places and what's in them), and its totals.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, point, prelude::*, size as area, AnyElement, App, ClickEvent, Context, Div, Entity,
    FocusHandle, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, Render,
    Role, ScrollStrategy, SharedString, Size, Subscription, Task, Window,
};
use gpui_base::{v_virtual_list, VirtualListScrollHandle};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::form;
use super::rows::{count, distance, isk, volume, Key, Opened, Row, Rows};
use super::strip::Strip;
use super::Assets;
use crate::assets::filter::{Filter, Sieve, JOINED};
use crate::assets::load::{Sort, Spot};
use crate::assets::tree::{troubles, Blueprint, Found, Place, Tree};
use crate::clock::ago;
use crate::eve_data;
use crate::eve_login::{Known, Problem};
use crate::intel::positions::now;
use crate::map::colors::{rounded_security, security_color};
use crate::panel::kit::{
    column, content_size, frame, icons, Button, Choice, Choices, ContextMenu, Dropdown, InputEvent,
    InputState, MenuItem, Note, Spinner, TextInput, Tip as _, Tone, Truncated,
};
use crate::panel::pilots::{Drawn, OfAssets, Viewer};
use crate::panel::routes::{self, Goal, Routes, To};
use crate::panel::screens::{intel_rows, logins, Shared};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel::waypoints;
use crate::pilots::pictures::Picture;
use crate::scanner::thousands;
use crate::structures::{self, kinds};
use crate::waypoint::listed;

/// A place as a menu lists it, for a route to it.
fn goal(id: u64, place: &Place) -> Goal {
    let kind = place.kind.and_then(|kind| eve_data::types().get(kind));
    let kind = kind.map_or(structures::UNKNOWN, |kind| kind.name.as_str());
    let kind = match place.spot {
        Spot::System(_) => kinds::SYSTEM,
        Spot::Station(_) => kinds::STATIONS,
        _ => kind,
    };
    Goal::new(id, place.system, place.name.clone(), kind)
}

/// The group of a row: what's faint isn't on one that's lit up.
const ROW: &str = "asset-row";
/// How often it looks where the list is while it scrolls. Pictures are
/// asked for where half of the rows in sight stayed since: not for what
/// flies by.
const SETTLES: Duration = Duration::from_millis(100);
/// Rows beyond those in sight, on either side, that get their pictures.
const AHEAD: usize = 10;

/// Said of a ship or a container that isn't what's looked for.
const AROUND: &str = "Shown for what's in it: its volume and value are those of what was found.";

pub struct AssetsView {
    pub(super) state: Entity<Assets>,
    pub(super) shared: Shared,
    search: Entity<InputState>,
    /// `Assets::asked` when last looked at.
    asked: u32,
    /// Whose to show: everyone's if None. Who was chosen may have nothing
    /// now, or not be read yet.
    owner: Option<String>,
    /// Everyone's are shown, whoever is chosen, for as long as only one
    /// system is.
    everyone: bool,
    owners: Choices<Choice<Option<String>>>,
    /// Who jumps are counted from: the nearest if None.
    from: Option<String>,
    froms: Choices<Choice<Option<String>>>,
    sorts: Choices<Choice<Sort>>,
    shown: Shown,
    /// Found while the pointer was over the list: shown once it's gone.
    waiting: Option<(Arc<Tree>, Found)>,
    /// The order may be another now, for the same reason.
    unsorted: bool,
    /// Looking for what's typed.
    looking: Option<Task<()>>,
    /// What's being looked through, or was last.
    looked: Arc<Tree>,
    opened: Opened,
    selected: Option<Key>,
    over: bool,
    pub(super) strip: Strip,
    /// What the list goes by: the filters that are on, or the one in the
    /// form. Without their names, and what isn't complete yet.
    filters: Vec<Filter>,
    /// What they let through changes as characters move.
    counts_jumps: bool,
    pub(super) menu: Entity<ContextMenu>,
    /// The place the menu is for.
    pub(super) menu_of: Option<u64>,
    scroll: VirtualListScrollHandle,
    /// The rows in sight, and those that were when last looked.
    in_sight: Range<usize>,
    before: Range<usize>,
    /// While it scrolls.
    settling: Option<Task<()>>,
    /// Pixels of the screen in one of ours.
    scale: f32,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

/// What's in the list now.
#[derive(Clone, Default)]
struct Shown {
    tree: Arc<Tree>,
    found: Rc<Found>,
    rows: Rc<Vec<Row>>,
    jumps: Rc<HashMap<usize, u32>>,
    heights: Heights,
    /// The items have pictures.
    pictures: bool,
    /// Which screen the heights are for, as [`AssetsView::scale`].
    scale: f32,
}

/// How high each row is; the width isn't looked at.
#[derive(Clone, Default)]
struct Heights(Rc<Vec<Size<Pixels>>>);

impl Heights {
    /// Where a row begins, from the first one's top.
    fn top_of(&self, at: usize) -> Pixels {
        let before = self.0.iter().take(at);
        before.fold(Pixels::ZERO, |sum, row| sum + row.height)
    }

    /// How many rows, from the first, end before one that `goes_on` doesn't
    /// take the bottom of.
    fn ending(&self, goes_on: impl Fn(Pixels) -> bool) -> usize {
        let mut bottom = Pixels::ZERO;
        let rows = self.0.iter().take_while(|row| {
            bottom += row.height;
            goes_on(bottom)
        });
        rows.count()
    }

    /// The first row that's whole below `y`.
    fn first_below(&self, y: Pixels) -> usize {
        match y > Pixels::ZERO {
            true => self.ending(|bottom| bottom < y) + 1,
            false => 0,
        }
    }

    /// The row a page after `from`: the two are whole in sight together, if
    /// there's room.
    fn page_down(&self, from: usize, page: Pixels) -> usize {
        let end = self.top_of(from) + page;
        let last = self.ending(|bottom| bottom <= end).saturating_sub(1);
        last.max(from + 1)
    }

    fn page_up(&self, from: usize, page: Pixels) -> usize {
        let first = self.first_below(self.top_of(from + 1) - page);
        first.min(from.saturating_sub(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Quantity,
    Group,
    Slot,
    Owner,
    Volume,
    Value,
}

impl Column {
    /// In the order they're shown.
    const ALL: [Column; 7] = [
        Column::Name,
        Column::Quantity,
        Column::Group,
        Column::Slot,
        Column::Owner,
        Column::Volume,
        Column::Value,
    ];
    /// Those that go first when the window is narrow are last.
    const MATTER: [Column; 6] = [
        Column::Quantity,
        Column::Value,
        Column::Volume,
        Column::Owner,
        Column::Group,
        Column::Slot,
    ];

    fn title(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Quantity => "Quantity",
            Column::Group => "Group",
            Column::Slot => "Slot",
            Column::Owner => "Character",
            Column::Volume => "Volume",
            Column::Value => "Est. Value",
        }
    }

    /// The narrowest for the name, which takes what's left.
    fn width(self) -> Pixels {
        match self {
            Column::Name => size::ASSET_NAME,
            Column::Quantity => size::ASSET_QUANTITY,
            Column::Group => size::ASSET_GROUP,
            Column::Slot => size::ASSET_SLOT,
            Column::Owner => size::ASSET_OWNER,
            Column::Volume => size::ASSET_VOLUME,
            Column::Value => size::ASSET_VALUE,
        }
    }

    fn is_number(self) -> bool {
        matches!(self, Column::Quantity | Column::Volume | Column::Value)
    }

    /// Those with room in `width`.
    fn fitting(width: Pixels, several_owners: bool) -> Vec<Column> {
        let mut left = width - Column::Name.width() - size::ROW_MENU - size::SCROLLBAR;
        let mut fit = vec![Column::Name];
        for column in Column::MATTER {
            if column == Column::Owner && !several_owners {
                continue;
            }
            if column.width() > left {
                break;
            }
            left -= column.width();
            fit.push(column);
        }
        Column::ALL
            .into_iter()
            .filter(|c| fit.contains(c))
            .collect()
    }
}

impl AssetsView {
    pub fn new(
        state: Entity<Assets>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let (owners, pick_owner) = Choices::searched(
            window,
            cx,
            |this: &mut Self, owner: Option<String>, _, cx| {
                this.owner = owner.clone();
                this.everyone = false;
                (this.state).update(cx, |s, cx| s.choose(|c| c.owner = owner, cx));
                this.look(true, cx);
            },
        );
        let (froms, pick_from) = Choices::searched(
            window,
            cx,
            |this: &mut Self, from: Option<String>, _, cx| {
                this.from = from.clone();
                (this.state).update(cx, |s, cx| s.choose(|c| c.from = from, cx));
                this.sort(cx);
            },
        );
        let (sorts, pick_sort) = Choices::new(window, cx, |this: &mut Self, sort, _, cx| {
            this.state
                .update(cx, |s, cx| s.choose(|c| c.sort = sort, cx));
            this.sort(cx);
            this.look_anew();
            this.scroll.scroll_to_item(0, ScrollStrategy::Top);
        });
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let subs = vec![
            pick_owner,
            pick_from,
            pick_sort,
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.opened.forget_closed();
                    this.look(true, cx);
                }
            }),
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.fill_dropdowns(window, cx);
                this.follow_form(window, cx);
                this.follow_filters(cx);
                this.follow_only(window, cx);
                let tree = this.state.read(cx).tree.clone();
                if !Arc::ptr_eq(&tree, &this.looked) {
                    this.look(false, cx);
                }
                cx.notify();
            }),
            cx.observe_in(&shared.lineup, window, |this, _, window, cx| {
                this.fill_dropdowns(window, cx);
                cx.notify();
            }),
            cx.observe_in(&shared.intel, window, |this, _, window, cx| {
                this.fill_dropdowns(window, cx);
                this.move_characters(cx);
            }),
            cx.observe(&shared.waypoints, |_, _, cx| cx.notify()),
            routes::keep_up(&menu, shared, cx),
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
            cx.subscribe(&shared.pilots, |_, _, _: &OfAssets, cx| cx.notify()),
            // Pictures may be switched off, and filters be others.
            cx.observe(&shared.store, |this, _, cx| {
                this.follow_filters(cx);
                cx.notify();
            }),
            cx.observe(&menu, |this, menu, cx| {
                if !menu.read(cx).is_open() {
                    this.menu_of = None;
                    this.strip.menu_closed();
                    this.settle(cx);
                }
                cx.notify();
            }),
        ];
        let mut view = AssetsView {
            state,
            shared: shared.clone(),
            search,
            asked: 0,
            owner: None,
            everyone: false,
            owners,
            from: None,
            froms,
            sorts,
            shown: Shown::default(),
            waiting: None,
            unsorted: false,
            looking: None,
            looked: Arc::default(),
            opened: Opened::default(),
            selected: None,
            over: false,
            strip: Strip::new(cx),
            filters: Vec::new(),
            counts_jumps: false,
            menu,
            menu_of: None,
            scroll: VirtualListScrollHandle::new(),
            in_sight: 0..0,
            before: 0..0,
            settling: None,
            scale: window.scale_factor(),
            focus: cx.focus_handle().tab_stop(true),
            _subs: subs,
        };
        view.fill_dropdowns(window, cx);
        // One that was being made when the window was closed.
        view.follow_form(window, cx);
        view.filters = view.active(cx);
        view.shown.jumps = view.jumps(cx);
        view.look(true, cx);
        view
    }

    fn fill_dropdowns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let sort = state.choices.sort;
        let mut owners = state.tree.owners.clone();
        self.shared.lineup.read(cx).order.sort(&mut owners, |n| n);
        let places = self.shared.intel.read(cx).last_places.clone();
        let owner = state.choices.owner.clone();
        self.owner = owner.filter(|o| owners.contains(o) && !self.everyone);
        let from = state.choices.from.clone();
        self.from = from.filter(|from| places.iter().any(|(name, _)| name == from));
        let named = |first: &'static str, before: &str, names: Vec<String>| {
            let mut choices = vec![Choice::new(None, first)];
            let name = |n: String| Choice::new(Some(n.clone()), format!("{before}{n}"));
            choices.extend(names.into_iter().map(name));
            choices
        };
        let owners = named("All Characters", "", owners);
        self.owners.set(owners, Some(&self.owner), window, cx);
        let names = places.iter().map(|(name, _)| name.clone()).collect();
        let froms = named("From the Nearest", "From ", names);
        self.froms.set(froms, Some(&self.from), window, cx);
        let sorts = vec![
            Choice::new(Sort::Distance, "Nearest First"),
            Choice::new(Sort::Name, "By Name"),
            Choice::new(Sort::Items, "Most Items First"),
            Choice::new(Sort::Value, "Most Valuable First"),
        ];
        self.sorts.set(sorts, Some(&sort), window, cx);
    }

    /// How far each system is from where the user counts. Characters who
    /// logged out count too: their things are as far from them.
    fn jumps(&self, cx: &App) -> Rc<HashMap<usize, u32>> {
        let intel = self.shared.intel.read(cx);
        let Some(from) = &self.from else {
            return intel.last_jumps.clone();
        };
        let at = intel.last_places.iter().find(|(name, _)| name == from);
        let at = at.map(|(_, system)| *system);
        Rc::new(eve_data::universe().jumps(at, u32::MAX))
    }

    fn move_characters(&mut self, cx: &mut Context<Self>) {
        let jumps = self.jumps(cx);
        if *jumps == *self.shown.jumps {
            return;
        }
        // The numbers are right at once, the order once it's no bother.
        self.shown.jumps = jumps;
        if self.counts_jumps {
            self.look(false, cx);
        }
        self.unsorted = true;
        self.settle(cx);
        cx.notify();
    }

    /// What the list should go by, as in [`AssetsView::filters`].
    fn active(&self, cx: &App) -> Vec<Filter> {
        let filters = self.state.read(cx).active(cx).into_iter();
        let filters = filters.map(Filter::complete);
        filters.filter(|f| !f.conditions.is_empty()).collect()
    }

    fn follow_filters(&mut self, cx: &mut Context<Self>) {
        let filters = self.active(cx);
        if filters != self.filters {
            self.filters = filters;
            self.opened.forget_closed();
            self.look(true, cx);
        }
    }

    /// A system's assets were asked for, or everything again: what was
    /// searched for would hide some of them, and so may whose are shown.
    fn follow_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        // Who is chosen, and what they have, is on disk at first.
        if state.asked == self.asked || !state.read {
            return;
        }
        self.asked = state.asked;
        let (only, tree) = (state.only, state.tree.clone());
        // Back to who is chosen, unless they have nothing there.
        self.everyone = false;
        self.fill_dropdowns(window, cx);
        if let Some(only) = only {
            let owner = tree
                .owners
                .iter()
                .position(|o| Some(o) == self.owner.as_ref());
            let there = tree.places.iter().filter(|p| p.system == Some(only));
            let mut things = there.flat_map(|p| &p.inside);
            let theirs = things.any(|&t| Some(tree.things[t].owner) == owner);
            if self.owner.is_some() && !theirs {
                self.everyone = true;
                self.fill_dropdowns(window, cx);
            }
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
        }
        self.opened.forget_closed();
        self.look(true, cx);
    }

    /// The system it's about alone, which a press takes away.
    fn chip(&self, cx: &App) -> Option<Div> {
        let only = self.state.read(cx).only?;
        let name = eve_data::universe().systems[only].name.clone();
        let (state, list) = (self.state.clone(), self.focus.clone());
        let all = Button::new("only", name)
            .icon(icons::REMOVE)
            .small()
            .accessibility_label("Show Assets in Every System")
            .tip("Show Assets in Every System")
            .on_click(move |_, window, cx| {
                state.update(cx, |s, cx| s.show_only(None, cx));
                // The chip goes, and the list stays.
                list.focus(window, cx);
            });
        let chip = div().flex().flex_none().px(size::S12).pb(size::S8);
        Some(chip.child(all))
    }

    /// The pointer is about to pick a row: they stay in their places.
    fn held(&self, cx: &App) -> bool {
        self.over || self.menu.read(cx).is_open()
    }

    /// Show what waited for the pointer to leave.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.held(cx) {
            return;
        }
        if let Some((tree, found)) = self.waiting.take() {
            self.show(tree, found, cx);
        } else if self.unsorted {
            self.sort(cx);
        }
    }

    /// Look for what's typed, not on this thread. `asked`: the user wants to
    /// see it now.
    fn look(&mut self, asked: bool, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let tree = state.tree.clone();
        self.looked = tree.clone();
        let term = self.search.read(cx).value().to_string();
        let owner = self.owner.as_ref();
        let owner = owner.and_then(|o| tree.owners.iter().position(|name| name == o));
        let sieve = Sieve::new(&self.filters, || (*self.jumps(cx)).clone());
        let sieve = sieve.within(self.state.read(cx).only);
        self.counts_jumps = sieve.counts_jumps();
        let found = cx.background_spawn(async move {
            let found = tree.find(&term, owner, &sieve);
            (tree, found)
        });
        // Another search drops this one.
        self.looking = Some(cx.spawn(async move |this, cx| {
            let (tree, found) = found.await;
            let _ = this.update(cx, |view, cx| {
                if asked || view.shown.rows.is_empty() || !view.held(cx) {
                    view.show(tree, found, cx);
                    if asked {
                        view.look_anew();
                        view.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                } else {
                    view.waiting = Some((tree, found));
                }
            });
        }));
    }

    fn show(&mut self, tree: Arc<Tree>, found: Found, cx: &mut Context<Self>) {
        self.waiting = None;
        self.shown.tree = tree;
        self.shown.found = Rc::new(found);
        self.sort(cx);
    }

    /// Put the rows in order again.
    fn sort(&mut self, cx: &mut Context<Self>) {
        self.unsorted = false;
        self.shown.jumps = self.jumps(cx);
        self.shown.rows = Rc::new(self.rows(cx).all());
        self.measure(cx);
        // Without rows nothing says that the pointer leaves them.
        self.over &= !self.shown.rows.is_empty();
        cx.notify();
    }

    /// Rows with a picture are higher.
    fn measure(&mut self, cx: &App) {
        self.shown.pictures = self.shared.config(cx).map.pictures;
        let item = if self.shown.pictures {
            size::ASSET_ROW
        } else {
            size::TABLE_ROW
        };
        self.shown.scale = self.scale;
        // Over thousands of rows it adds up.
        let (item, band) = (whole(item, self.scale), whole(size::TABLE_ROW, self.scale));
        let height = |row: &Row| match row {
            Row::Thing { .. } => item,
            _ => band,
        };
        let sizes = self.shown.rows.iter();
        let sizes = sizes.map(|row| area(Pixels::ZERO, height(row)));
        self.shown.heights = Heights(Rc::new(sizes.collect()));
    }

    /// What's in sight next is where the user wants to be: its pictures
    /// needn't wait for the list to settle.
    fn look_anew(&mut self) {
        self.in_sight = 0..0;
    }

    /// The list shows these rows now.
    fn saw(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        // The first one alone is only drawn to measure it.
        let alone = rows == (0..1) && self.shown.rows.len() > 1;
        if alone || rows == self.in_sight {
            return;
        }
        let first = self.in_sight.is_empty();
        self.in_sight = rows;
        if first {
            self.before = self.in_sight.clone();
            return self.want_pictures(cx);
        }
        if self.settling.is_some() {
            return;
        }
        self.settling = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(SETTLES).await;
            let rests = this.update(cx, |view, cx| {
                if stayed(&view.before, &view.in_sight) {
                    view.want_pictures(cx);
                }
                let rests = view.before == view.in_sight;
                view.before = view.in_sight.clone();
                if rests {
                    view.settling = None;
                }
                rests
            });
            if rests.unwrap_or(true) {
                break;
            }
        }));
    }

    /// How many pixels a side a picture has on this screen.
    fn side(&self, of: Pixels) -> u32 {
        (f32::from(of) * self.scale).round() as u32
    }

    /// Have the pictures of the rows in sight, then of those around them.
    fn want_pictures(&self, cx: &mut Context<Self>) {
        let mut pictures = Vec::new();
        if self.shown.pictures {
            let Range { start, end } = self.in_sight;
            let rows = (start..end)
                .chain(end..end + AHEAD)
                .chain((start.saturating_sub(AHEAD)..start).rev());
            let (big, small) = (
                self.side(size::ASSET_PICTURE),
                self.side(size::POPUP_PICTURE),
            );
            for row in rows.filter_map(|i| self.shown.rows.get(i)) {
                let Row::Thing { thing, .. } = *row else {
                    continue;
                };
                let item = self.shown.tree.things[thing].picture.map(|p| (p, big));
                let pilot = self.pilot_of(thing).map(|p| (p, small));
                for picture in item.into_iter().chain(pilot) {
                    if !pictures.contains(&picture) {
                        pictures.push(picture);
                    }
                }
            }
        }
        let pilots = self.shared.pilots.clone();
        let missing = pilots.read(cx).missing_pictures(Viewer::Assets, pictures);
        if let Some(missing) = missing {
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(Viewer::Assets, missing, cx)));
        }
    }

    /// The portrait on a ship, of whose it is, if it may be another's.
    fn pilot_of(&self, thing: usize) -> Option<Picture> {
        let tree = &self.shown.tree;
        let thing = &tree.things[thing];
        let one_of_several = tree.owners.len() > 1 && self.owner.is_none();
        let shown = thing.is_ship && one_of_several;
        shown.then(|| Picture::Pilot(tree.owner_ids[thing.owner]))
    }

    /// A picture, the room for it, or a plain icon if there's none: nothing
    /// moves when it comes.
    fn picture(
        &self,
        what: Option<Picture>,
        of: Pixels,
        instead: IconName,
        lit: bool,
        t: &Tokens,
        cx: &App,
    ) -> Div {
        let side = self.side(of);
        let drawn = what.map(|p| self.shared.pilots.read(cx).drawn(p, side));
        let room = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(of);
        match drawn {
            Some(Drawn::There(picture)) => room.child(img(picture).size(of)),
            Some(Drawn::Waiting) => room,
            Some(Drawn::Nothing) | None => {
                let icon = if of < size::ASSET_PICTURE {
                    size::ICON
                } else {
                    size::ICON_BARE
                };
                // Hard to see on a row that's lit up.
                let plain = color(t.text);
                let faint = !lit;
                room.child(Icon::new(instead).size(icon)).when(faint, |d| {
                    d.text_color(color(t.text_secondary))
                        .group_hover(ROW, move |s| s.text_color(plain))
                })
            }
        }
    }

    fn rows<'a>(&'a self, cx: &'a App) -> Rows<'a> {
        Rows {
            tree: &self.shown.tree,
            found: &self.shown.found,
            choices: &self.state.read(cx).choices,
            opened: &self.opened,
            jumps: &self.shown.jumps,
        }
    }

    /// Whether a row is open. None if there's nothing to open.
    fn is_open(&self, row: Row, cx: &App) -> Option<bool> {
        let rows = self.rows(cx);
        match row {
            Row::Place(i) => {
                let place = &self.shown.tree.places[self.shown.found.places[i].0];
                Some(rows.place_is_open(place))
            }
            Row::Thing { thing, .. } => rows.thing_is_open(thing),
            Row::Hidden(_) => Some(self.opened.is(Key::Hidden, false)),
        }
    }

    fn set_open(&mut self, key: Key, open: bool, cx: &mut Context<Self>) {
        self.opened.set(key, open);
        self.sort(cx);
    }

    fn click(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(&row) = self.shown.rows.get(at) else {
            return;
        };
        let key = self.rows(cx).key(row);
        self.selected = Some(key);
        if let Some(open) = self.is_open(row, cx) {
            self.set_open(key, !open, cx);
        }
        cx.notify();
    }

    fn close_all(&mut self, cx: &mut Context<Self>) {
        let places = self.shown.tree.places.iter().map(|p| Key::Place(p.id()));
        let things = self.shown.tree.things.iter().map(|t| Key::Thing(t.id));
        self.opened.close_all(places.chain(things));
        self.sort(cx);
        self.look_anew();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn selected_row(&self, cx: &App) -> Option<usize> {
        let selected = self.selected?;
        let rows = self.rows(cx);
        (self.shown.rows.iter()).position(|row| rows.key(*row) == selected)
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &ev.keystroke;
        let menu = keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift);
        if self.shown.rows.is_empty() || (keys.modifiers.modified() && !menu) {
            return;
        }
        let last = self.shown.rows.len() - 1;
        let at = self.selected_row(cx);
        let heights = self.shown.heights.clone();
        let top = heights.first_below(-self.scroll.offset().y);
        let page = self.scroll.bounds().size.height;
        let step = |to: &dyn Fn(usize) -> usize| at.map_or(top, to).min(last);
        let row = at.map(|i| self.shown.rows[i]);
        let open = row.and_then(|row| self.is_open(row, cx));
        let to = match keys.key.as_str() {
            _ if menu => {
                if let Some(at) = at {
                    self.open_menu_by_key(at, window, cx);
                }
                cx.stop_propagation();
                return;
            }
            "down" => step(&|i| i + 1),
            "up" => step(&|i| i.saturating_sub(1)),
            "pagedown" => step(&|i| heights.page_down(i, page)),
            "pageup" => step(&|i| heights.page_up(i, page)),
            "home" => 0,
            "end" => last,
            key @ ("enter" | "space" | "right" | "left") => {
                let Some(row) = row else { return };
                let want = match key {
                    "right" => true,
                    "left" => false,
                    _ => open == Some(false),
                };
                cx.stop_propagation();
                if open == Some(!want) {
                    return self.set_open(self.rows(cx).key(row), want, cx);
                }
                // Out of what it's in, when there's nothing to close.
                match (key, at.and_then(|at| self.around(at))) {
                    ("left", Some(around)) => around,
                    _ => return,
                }
            }
            _ => return,
        };
        cx.stop_propagation();
        self.selected = Some(self.rows(cx).key(self.shown.rows[to]));
        // Holding a key down is like scrolling, pressing it is an arrival.
        if !ev.is_held {
            self.look_anew();
        }
        // Only as far as it takes.
        self.scroll.scroll_to_item(to, ScrollStrategy::Top);
        cx.notify();
    }

    /// The row of what the one at `at` is in.
    fn around(&self, at: usize) -> Option<usize> {
        let deep = |row: &Row| match row {
            Row::Thing { depth, .. } => depth + 1,
            _ => 0,
        };
        let rows = &self.shown.rows;
        let depth = deep(&rows[at]);
        (0..at).rev().find(|i| deep(&rows[*i]) < depth)
    }

    /// Beside the row, as it's drawn.
    fn open_menu_by_key(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let place = {
            let bounds = self.scroll.bounds();
            let y = bounds.top() + self.scroll.offset().y + self.shown.heights.top_of(at + 1);
            point(
                bounds.left() + size::S24,
                y.clamp(bounds.top(), bounds.bottom()),
            )
        };
        let row = self.shown.heights.0[at].height;
        self.open_menu(at, place, Some(row), window, cx);
    }

    /// What can be done with a place.
    fn open_menu(
        &mut self,
        at: usize,
        position: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&row @ Row::Place(i)) = self.shown.rows.get(at) else {
            return;
        };
        let place = &self.shown.tree.places[self.shown.found.places[i].0];
        let id = place.id();
        let to = place.destination().map(|id| goal(id, place));
        let choices = &self.state.read(cx).choices;
        let (pinned, hidden) = (choices.pinned.contains(&id), choices.hidden.contains(&id));
        let is_open = self.is_open(row, cx) == Some(true);

        let routes = Routes::open(&self.shared, window, cx);
        let view = cx.weak_entity();
        let toggle = view.clone();
        let toggle = move |_: &mut Window, cx: &mut App| {
            let _ = toggle.update(cx, |v, cx| v.set_open(Key::Place(id), !is_open, cx));
        };
        let toggle_says = if is_open { "Collapse" } else { "Expand" };
        let toggle = MenuItem::new(toggle_says, toggle);
        let change = |pin: bool, on: bool| {
            let view = view.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |v, cx| v.put(id, pin, on, cx));
            }
        };
        let pin_says = if pinned { "Unpin" } else { "Pin" };
        let hide_says = if hidden { "Unhide" } else { "Hide" };
        let pin = MenuItem::new(pin_says, change(true, !pinned)).icon(icons::PIN);
        let hide = MenuItem::new(hide_says, change(false, !hidden)).icon(icons::HIDE);
        let to = to.map_or(To::Nowhere, To::one);
        let make = move |cx: &App| {
            vec![
                routes.items(&to, cx),
                vec![toggle.clone()],
                vec![pin.clone(), hide.clone()],
            ]
        };
        self.menu_of = Some(id);
        self.selected = Some(Key::Place(id));
        self.menu
            .update(cx, |m, cx| m.open_live(make, position, by_key, window, cx));
        cx.notify();
    }

    fn put(&mut self, place: u64, pin: bool, on: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.choose(
                |c| {
                    let (these, others) = if pin {
                        (&mut c.pinned, &mut c.hidden)
                    } else {
                        (&mut c.hidden, &mut c.pinned)
                    };
                    if on {
                        these.insert(place);
                        // One at the top isn't hidden, nor the other way.
                        others.remove(&place);
                    } else {
                        these.remove(&place);
                    }
                },
                cx,
            )
        });
        self.sort(cx);
    }

    fn toolbar(&self, nobody: bool, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let search = TextInput::new(&self.search)
            .placeholder("Search items and places")
            .search();
        let reload = self.state.clone();
        let tip = if state.can_reload() {
            "Ask EVE again".to_string()
        } else {
            let new = state.kept.holdings.iter().map(|h| h.until).min();
            let left = new.map(|at| at - now()).filter(|left| *left > 0);
            match left {
                Some(left) => format!("EVE has a new list every hour: the next in {}", ago(left)),
                None => "EVE has a new list every hour".into(),
            }
        };
        intel_rows::toolbar()
            .child(intel_rows::field(search))
            .child(
                div()
                    .id("whose")
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .tip("Whose assets to show")
                    .child(Dropdown::new(&self.owners).accessibility_label("Whose")),
            )
            .child(intel_rows::field(
                Dropdown::new(&self.sorts).accessibility_label("Sort By"),
            ))
            .child(
                div()
                    .id("jumps-from")
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .tip("Who jumps are counted from")
                    .child(Dropdown::new(&self.froms).accessibility_label("Jumps Counted From")),
            )
            .child(self.filters_button(nobody, t, cx))
            .child(
                Button::icon_only("reload", icons::RELOAD, "Reload")
                    .tip(tip)
                    .disabled(!state.can_reload())
                    .on_click(move |_, _, cx| reload.update(cx, |s, cx| s.reload(cx))),
            )
    }

    /// Who EVE gave nothing new of, and what to do.
    fn trouble(&self, cx: &App) -> Option<Div> {
        let known = &self.shared.logins.read(cx).known;
        let kept = &self.state.read(cx).kept;
        if let Known::Trouble(problem) = known {
            let locked = *problem == Problem::Locked;
            return Some(self.says(problem.to_string(), Some(locked), cx));
        }
        // Being logged in again is what helps with most of it.
        let mut again: Vec<String> = Vec::new();
        let mut others: Vec<String> = Vec::new();
        for (problem, names) in troubles(kept) {
            match problem {
                Problem::Lacks(_) | Problem::TakenBack | Problem::NotLoggedIn => {
                    again.extend(names)
                }
                // Nothing to do about it: the footer says so, where nothing
                // moves when it comes and goes.
                Problem::NoAnswer => {}
                problem => others.push(format!("{}: {problem}", names.join(", "))),
            }
        }
        (self.shared.lineup.read(cx).order).sort(&mut again, |n| n);
        let names: Vec<&str> = again.iter().map(String::as_str).collect();
        let again = (!again.is_empty()).then(|| {
            format!(
                "Log in with EVE again to see what {} has.",
                listed_or(&names)
            )
        });
        if again.is_none() && others.is_empty() && !self.logging_in(cx) {
            return None;
        }
        let button = again.is_some().then_some(false);
        let says: Vec<String> = again.into_iter().chain(others).collect();
        Some(self.says(says.join(" "), button, cx))
    }

    /// Whether there's something to say of a login. Not that one went well:
    /// what that character has shows it, and the list would move for a line.
    fn logging_in(&self, cx: &App) -> bool {
        let logins = self.shared.logins.read(cx);
        let failed = matches!(logins.said, Some((_, Tone::Negative)));
        logins.busy_shown || failed
    }

    /// Words with a button: to log in, or with `Some(true)` to unlock the
    /// keyring. And how that goes.
    fn says(&self, words: String, button: Option<bool>, cx: &App) -> Div {
        let logins = &self.shared.logins;
        let busy = logins.read(cx).busy_shown;
        let entity = logins.clone();
        let button = button.map(|unlock| {
            let label = if unlock {
                "Unlock Keyring"
            } else {
                "Log In with EVE"
            };
            Button::new("log-in", label)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |l, cx| match unlock {
                        true => l.unlock(cx),
                        false => l.log_in(cx),
                    })
                })
        });
        let words = (!words.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(size::S12)
                .child(Note::new(words, Tone::Normal))
                .children(button)
        });
        let doing = self.logging_in(cx).then(|| logins::doing(logins, cx));
        column(size::S4)
            .flex_none()
            .px(size::S12)
            .pb(size::S8)
            .children(words)
            .children(doing.flatten())
    }

    fn header(&self, columns: &[Column], t: &Tokens, cx: &mut Context<Self>) -> Div {
        let nothing = self.shown.rows.is_empty();
        let close = Button::icon_only("close-all", icons::CLOSE_ALL, "Collapse All")
            .bare()
            .small()
            .disabled(nothing)
            .on_click(cx.listener(|this, _, _, cx| this.close_all(cx)));
        let titles = columns.iter().map(|&column| {
            place_of(column)
                .when(column == Column::Name, |d| d.pl_0())
                .child(column.title())
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::TABLE_ROW)
            .pr(size::ROW_MENU + size::SCROLLBAR)
            .border_b_1()
            .border_color(color(t.divider))
            .text_color(color(t.text_secondary))
            .child(close)
            .children(titles)
    }

    fn list(
        &self,
        columns: Vec<Column>,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ring = frame::shows_ring(&self.focus, window);
        let view = cx.entity();
        let sizes = self.shown.heights.0.clone();
        let rows = v_virtual_list(view, "assets", sizes, move |view, range, window, cx| {
            let t = tokens(window, cx);
            view.saw(range.clone(), cx);
            range
                .map(|i| view.row(i, &columns, &t, cx))
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .size_full();
        let bar = gpui_base::Scrollbar::vertical(&self.scroll)
            .id("assets-down")
            .mode(gpui_base::ScrollbarMode::Always)
            .viewport_from_layout();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("assets-body")
                    .role(Role::Tree)
                    .size_full()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key))
                    .on_hover(cx.listener(|this, over, _, cx| {
                        this.over = *over;
                        this.settle(cx);
                    }))
                    .child(rows),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(size::SCROLLBAR)
                    .child(bar),
            )
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }

    fn row(&self, at: usize, columns: &[Column], t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.shown.rows.get(at) else {
            return div().into_any_element();
        };
        let key = self.rows(cx).key(row);
        let open = self.is_open(row, cx);
        let lit = self.selected == Some(key);
        let caret = open.map(|open| {
            let icon = if open {
                icons::caret_down()
            } else {
                icons::caret_right()
            };
            icon.size(size::ICON_SMALL)
        });
        let caret = div()
            .flex()
            .flex_none()
            .justify_center()
            .w(size::S16)
            .children(caret);
        let is_band = !matches!(row, Row::Thing { .. });
        let drawn = div()
            .id(("asset", at))
            .group(ROW)
            .role(Role::TreeItem)
            .aria_selected(lit)
            .when_some(open, |d, open| d.aria_expanded(open))
            .flex()
            .items_center()
            .w_full()
            .h(self.shown.heights.0[at].height)
            .pr(size::SCROLLBAR)
            .when(is_band, |d| d.bg(color(t.control_fill_neutral)))
            .hover(|s| s.bg(color(t.hover)))
            .when(lit, |d| d.bg(color(t.selected)))
            .active(|s| s.bg(color(t.pressed)))
            .when(open.is_some(), |d| d.cursor_pointer())
            .on_click(cx.listener(move |this, _, _, cx| this.click(at, cx)));
        match row {
            Row::Place(i) => {
                let (name, rest) = self.place_words(i);
                drawn
                    .aria_label(format!("{name} {rest}"))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.open_menu(at, ev.position, None, window, cx);
                        }),
                    )
                    .child(div().w(size::S8))
                    .child(caret)
                    .children(self.place(at, i, lit, columns, t, cx))
                    .into_any_element()
            }
            Row::Thing { thing, depth } => drawn
                .aria_label(self.spoken(thing))
                .children(self.thing(thing, depth, caret, lit, columns, t, cx))
                .child(div().flex_none().w(size::ROW_MENU))
                .into_any_element(),
            Row::Hidden(n) => {
                let says = format!("Hidden - {}", count(n, "Place"));
                drawn
                    .aria_label(says.clone())
                    .child(div().w(size::S8))
                    .child(caret)
                    .child(div().pl(size::S4).child(says))
                    .into_any_element()
            }
        }
    }

    /// "Jita IV - Moon 4", and "- 3 Items - Route: 5 Jumps".
    fn place_words(&self, i: usize) -> (String, String) {
        let (index, sum) = &self.shown.found.places[i];
        let place = &self.shown.tree.places[*index];
        let mut rest = format!("- {}", count(sum.items, "Item"));
        if let Some(jumps) = distance(place, &self.shown.jumps) {
            rest.push_str(&format!(" - Route: {}", count(jumps as usize, "Jump")));
        }
        (place.name.clone(), rest)
    }

    fn place(
        &self,
        at: usize,
        i: usize,
        lit: bool,
        columns: &[Column],
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (index, sum) = &self.shown.found.places[i];
        let place = &self.shown.tree.places[*index];
        let pinned = (self.state.read(cx).choices.pinned).contains(&place.id());
        let security = place.system.map(|s| {
            let security = eve_data::universe().systems[s].security;
            let plain = color(t.text);
            div()
                .flex_none()
                .pl(size::S4)
                // Hard to read on a row that's lit up.
                .when(!lit, |d| {
                    d.text_color(color(Rgb(security_color(security))))
                        .group_hover(ROW, move |s| s.text_color(plain))
                })
                .child(format!("{:.1}", rounded_security(security)))
        });
        // A long name gives way to what's counted.
        let (words, rest) = self.place_words(i);
        let words = Truncated::new(("place", at), words);
        let pin = pinned.then(|| {
            div()
                .id(("pinned", at))
                .flex_none()
                .px(size::S4)
                .tip("Pinned")
                .child(Icon::new(icons::PIN).size(size::ICON))
        });
        // What's counted goes in its column.
        let numbers = columns.iter().filter_map(|column| {
            let says = match column {
                Column::Volume => volume(sum.volume),
                Column::Value => isk(sum.value),
                _ => return None,
            };
            let id = SharedString::from(format!("{}-of-{at}", column.title()));
            let says = div().min_w_0().child(Truncated::new(id, says));
            Some(place_of(*column).child(says).into_any_element())
        });
        let shown = self.menu_of == Some(place.id());
        let menu_color = if shown || lit { t.text_strong } else { t.text };
        let menu = div()
            .id(("menu-of", at))
            .role(Role::Button)
            .aria_label(format!("Menu of {}", place.name))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(size::ROW_MENU)
            .h_full()
            .text_color(color(menu_color))
            // The row isn't what's pressed.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .hover(|s| s.bg(color(t.selected)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.open_menu(at, ev.position(), None, window, cx);
            }))
            .child(Icon::new(icons::MENU).size(size::ICON));
        let name = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .children(security)
            .child(div().min_w_0().pl(size::S4).child(words))
            .child(div().flex_none().px(size::S4).child(rest))
            .children(pin);
        let mut all = vec![name.into_any_element()];
        all.extend(numbers);
        all.push(menu.into_any_element());
        all
    }

    /// An item in words: whose it is as well, if there are several.
    fn spoken(&self, thing: usize) -> String {
        let tree = &self.shown.tree;
        let around = self.shown.found.around[thing];
        let thing = &tree.things[thing];
        let mut says = thing.name.clone();
        if tree.owners.len() > 1 {
            says.push_str(&format!(", {}", tree.owners[thing.owner]));
        }
        if around {
            says.push_str(&format!(". {AROUND}"));
        }
        says
    }

    #[allow(clippy::too_many_arguments)]
    fn thing(
        &self,
        index: usize,
        depth: usize,
        caret: Div,
        lit: bool,
        columns: &[Column],
        t: &Tokens,
        cx: &App,
    ) -> Vec<AnyElement> {
        let tree = &self.shown.tree;
        let thing = &tree.things[index];
        let kind = match thing.blueprint {
            Some(Blueprint::Copy) => format!("{} (Copy)", thing.name),
            Some(Blueprint::Original) => format!("{} (Original)", thing.name),
            None => thing.name.clone(),
        };
        let name = match &thing.given {
            Some(given) => format!("{given} ({kind})"),
            None => kind,
        };
        let mut caret = Some(caret);
        let on = self.shown.pictures;
        let gap = if on { size::S8 } else { size::S4 };
        let mut picture = on.then(|| {
            let (what, of) = (thing.picture, size::ASSET_PICTURE);
            self.picture(what, of, icons::ITEM, lit, t, cx)
        });
        let pilot = self.pilot_of(index).filter(|_| on);
        let mut pilot = pilot.map(|p| {
            let of = size::POPUP_PICTURE;
            let portrait = self.picture(Some(p), of, icons::PILOT, lit, t, cx);
            portrait
                .ml(size::S8)
                .id(("pilot", thing.id as usize))
                .tip(tree.owners[thing.owner].clone())
        });
        let around = self.shown.found.around[index];
        let grey = |d: Div| {
            d.text_color(color(t.text_secondary))
                .group_hover(ROW, |s| s.text_color(color(t.text)))
        };
        let cell = |column: &Column| {
            let says: String = match column {
                Column::Name => {
                    let id = ("thing", thing.id as usize);
                    let named = Truncated::new(id, name.clone());
                    let named = match around {
                        true => named.note(AROUND),
                        false => named,
                    };
                    return place_of(*column)
                        .when(around && !lit, grey)
                        .pl(size::S8 + size::S16 * (depth + 1) as f32)
                        .children(caret.take())
                        .children(picture.take())
                        .children(pilot.take())
                        .child(div().flex_1().min_w_0().pl(gap).child(named))
                        .into_any_element();
                }
                Column::Quantity => thousands(thing.quantity),
                Column::Group => thing.group.into(),
                Column::Slot => thing.slot.clone(),
                Column::Owner => tree.owners[thing.owner].clone(),
                Column::Volume => volume(self.shown.found.volume[index]),
                Column::Value => self.shown.found.worth[index].map_or(String::new(), isk),
            };
            let of_it = around && *column == Column::Quantity;
            let faint = !lit && (of_it || !column.is_number());
            let id = SharedString::from(format!("{}-{}", column.title(), thing.id));
            let says = Truncated::new(id, says);
            place_of(*column)
                .when(faint, grey)
                .child(
                    div()
                        .min_w_0()
                        .when(!column.is_number(), |d| d.w_full())
                        .child(says),
                )
                .into_any_element()
        };
        columns.iter().map(cell).collect()
    }

    /// How much of it there is, and how old that is.
    fn footer(&self, t: &Tokens, window: &Window, cx: &App) -> Div {
        let state = self.state.read(cx);
        let found = &self.shown.found;
        let all = &found.all;
        let items = if found.left_out > 0 {
            let left_out = thousands(found.left_out as u64);
            let items = if all.items == 1 { "Item" } else { "Items" };
            let shown = thousands(all.items as u64);
            div()
                .text_color(color(t.positive))
                .child(format!("{shown} ({left_out} filtered) {items}"))
        } else {
            div().child(count(all.items, "Item"))
        };
        let names = state.names_on(cx);
        let why = match (&state.draft, names.is_empty()) {
            (Some(_), _) => "What the filter in the form lets through. ".into(),
            (None, false) => format!("On: {}. ", names.join(JOINED)),
            (None, true) => String::new(),
        };
        let why = format!("{why}A ship or a container counts as one, with what's in it");
        let items = div().id("count").tip(why).child(items);
        // With the form over the list, only what it comes to.
        let alone = state.draft.is_some() && form::alone(window);
        let totals = [
            count(found.places.len(), "Place"),
            volume(all.volume),
            format!("{} Est. Value", isk(all.value)),
        ];
        let mut holdings: Vec<_> = state.kept.holdings.iter().collect();
        self.shared
            .lineup
            .read(cx)
            .order
            .sort(&mut holdings, |h| &h.name);
        let oldest = holdings.iter().map(|h| h.modified).min();
        let each = holdings.iter();
        let each = each.map(|h| format!("{}: {} ago", h.name, ago(now() - h.modified)));
        let each = each.collect::<Vec<_>>().join("\n");
        let age = oldest.map(|at| {
            div()
                .id("age")
                .flex_none()
                .tip(each)
                .child(format!("As of {} ago", ago(now() - at)))
        });
        let loading = state.busy_shown.then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .child(Spinner::new())
                .child("Asking EVE")
        });
        let silent = troubles(&state.kept).into_iter();
        let mut silent = silent.filter(|(problem, _)| *problem == Problem::NoAnswer);
        let silent = silent
            .next()
            .filter(|_| !state.busy_shown)
            .map(|(_, names)| {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                div()
                    .id("no-answer")
                    .text_color(color(t.text))
                    .tip("It's asked again in a few minutes")
                    .child(format!("EVE didn't answer for {}", listed(&names)))
            });
        let known = !holdings.is_empty();
        let value = "From EVE's average prices over all regions. Blueprint copies have none";
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(size::S16)
            .min_h(size::CONTROL)
            .px(size::S12)
            .border_t_1()
            .border_color(color(t.divider))
            .text_color(color(t.text_secondary))
            .when(known, |d| {
                d.child(items)
                    .children(
                        totals
                            .into_iter()
                            .enumerate()
                            .filter(|_| !alone)
                            .map(|(i, says)| {
                                div()
                                    .id(("total", i))
                                    .when(i == 2, |d| d.tip(value))
                                    .child(says)
                            }),
                    )
            })
            .child(div().flex_1())
            .children(silent)
            .children(loading.filter(|_| known))
            .children(age.filter(|_| !alone))
    }

    /// What's shown when there's nothing in the list.
    fn instead(&self, cx: &App) -> AnyElement {
        let state = self.state.read(cx);
        let known = &self.shared.logins.read(cx).known;
        let nobody = matches!(known, Known::Read(logins) if logins.is_empty());
        if nobody {
            let words = "Only EVE knows what your characters have. Log in to see it here: each \
                         character once.";
            return self
                .says(words.into(), Some(false), cx)
                .pt(size::S12)
                .into_any_element();
        }
        let says = if !self.shown.tree.places.is_empty() {
            let searched = !self.search.read(cx).value().trim().is_empty();
            let only = state.only.filter(|_| !searched && self.filters.is_empty());
            if let Some(only) = only {
                let name = &eve_data::universe().systems[only].name;
                let says = format!("Your characters have nothing in {name}.");
                return intel_rows::instead(says, None);
            }
            let says = match (state.draft.is_some(), self.filters.is_empty(), searched) {
                (true, false, true) => "Nothing matches the search and this filter.",
                (true, false, false) => "Nothing matches this filter.",
                (false, false, true) => "Nothing matches the search and the filters that are on.",
                (false, false, false) => "Nothing matches the filters that are on.",
                (_, true, _) => "Nothing matches.",
            };
            let switches = state.draft.is_none() && !self.filters.is_empty();
            let (off, list) = (self.state.clone(), self.focus.clone());
            let off =
                Button::new("filters-off", "Switch Filters Off").on_click(move |_, window, cx| {
                    off.update(cx, |s, cx| s.switch_all_off(cx));
                    // The button goes, and the list comes.
                    list.focus(window, cx);
                });
            return intel_rows::instead(says, switches.then_some(off));
        } else if !state.kept.holdings.is_empty() {
            "Your characters have nothing."
        } else if state.busy_shown {
            return div()
                .flex()
                .items_center()
                .gap(size::S8)
                .p(size::S12)
                .child(Spinner::new())
                .child(Note::new(
                    "Asking EVE what your characters have",
                    Tone::Normal,
                ))
                .into_any_element();
        } else {
            // The line above says why, or the one at the bottom.
            return div().into_any_element();
        };
        intel_rows::instead(says, None)
    }
}

/// In whole pixels of a screen, as the list draws its rows: like
/// `Window::pixel_snap`, which takes a half down.
fn whole(height: Pixels, scale: f32) -> Pixels {
    Pixels::from((f32::from(height) * scale - 0.5).ceil() / scale)
}

/// Whether at least half of the rows that are in sight were before.
fn stayed(before: &Range<usize>, now: &Range<usize>) -> bool {
    let both = before
        .end
        .min(now.end)
        .saturating_sub(before.start.max(now.start));
    both * 2 >= now.len()
}

/// A column's place in a row, or over them.
fn place_of(column: Column) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(column.width())
        .px(size::S8)
        .when(column == Column::Name, |d| d.flex_1().min_w_0())
        .when(column.is_number(), |d| d.justify_end())
}

/// "Ana or Ben": what one of them has.
fn listed_or(names: &[&str]) -> String {
    listed(names).replace(" and ", " or ")
}

impl Render for AssetsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        self.scale = window.scale_factor();
        let pictures = self.shared.config(cx).map.pictures;
        if (self.shown.pictures, self.shown.scale) != (pictures, self.scale) {
            let first = self.in_sight.start;
            self.measure(cx);
            // The same rows stay in sight.
            let offset = point(Pixels::ZERO, -self.shown.heights.top_of(first));
            self.scroll.set_offset(offset);
        }
        // What's in sight may be something else now. If that's not known,
        // the list says it once it's drawn.
        if self.settling.is_none() && !self.in_sight.is_empty() {
            self.want_pictures(cx);
        }
        let said = waypoints::said(&self.shared.waypoints, &t, cx);
        let several = self.shown.tree.owners.len() > 1;
        let columns = Column::fitting(content_size(window).width, several);
        let nobody = matches!(
            &self.shared.logins.read(cx).known,
            Known::Read(logins) if logins.is_empty()
        );
        let trouble = if nobody { None } else { self.trouble(cx) };
        let body = if self.shown.rows.is_empty() {
            div().flex_1().min_h_0().child(self.instead(cx))
        } else {
            self.list(columns.clone(), &t, window, cx)
        };
        let form = self.strip.form.clone().filter(|_| !nobody);
        if let Some(form) = form.filter(|_| form::alone(window)) {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .text_size(text::DETAIL)
                .child(div().flex().flex_col().flex_1().min_h_0().child(form))
                .child(self.footer(&t, window, cx));
        }
        let filters = match nobody {
            true => None,
            false => self.filters(window, cx),
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .text_size(text::DETAIL)
            .child(self.toolbar(nobody, &t, cx))
            .children(self.chip(cx).filter(|_| !nobody))
            .children(filters)
            .children(trouble)
            .when(!nobody, |d| d.child(self.header(&columns, &t, cx)))
            .child(body.relative().children(said.map(|said| {
                (div().absolute().bottom(size::S8))
                    .left(size::S12)
                    .right(size::S24)
                    .flex()
                    .child(said)
            })))
            .when(!nobody, |d| d.child(self.footer(&t, window, cx)))
            .child(self.menu.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_as_high_as_the_list_draws_them() {
        for (scale, high) in [(1., 42.), (1.25, 41.6), (1.5, 42.), (2., 42.)] {
            let row = f32::from(whole(size::ASSET_ROW, scale));
            assert!((row - high).abs() < 0.001, "{row} at {scale}");
        }
    }

    #[test]
    fn pages_cut_no_row() {
        let rows = [24., 42., 42., 42., 24., 42., 42., 42.];
        let rows = rows.map(|h| area(Pixels::ZERO, Pixels::from(h)));
        let heights = Heights(Rc::new(rows.to_vec()));
        let px = |y: f32| Pixels::from(y);
        assert_eq!(heights.top_of(4), px(150.));
        assert_eq!(heights.first_below(px(0.)), 0);
        assert_eq!(heights.first_below(px(24.)), 1);
        assert_eq!(heights.first_below(px(25.)), 2);
        // 24 to 144 has rows 1 and 2 whole, and some of the next.
        assert_eq!(heights.page_down(1, px(120.)), 2);
        assert_eq!(heights.page_down(1, px(126.)), 3);
        // 72 to 192 has 3 and 4 whole before the 5th.
        assert_eq!(heights.page_up(5, px(120.)), 3);
        // It always gets somewhere.
        assert_eq!(heights.page_down(1, px(10.)), 2);
        assert_eq!(heights.page_up(5, px(10.)), 4);
        assert_eq!(heights.page_up(0, px(120.)), 0);
    }

    #[test]
    fn what_flies_by_gets_no_pictures() {
        assert!(stayed(&(10..30), &(10..30)) && stayed(&(10..30), &(20..40)));
        assert!(!stayed(&(10..30), &(25..45)) && !stayed(&(10..30), &(500..520)));
        assert!(!stayed(&(500..520), &(10..30)));
    }

    #[test]
    fn a_narrow_window_keeps_the_columns_that_matter() {
        use Column::*;
        let wide = size::ASSET_NAME * 10.;
        assert_eq!(Column::fitting(wide, true), Column::ALL);
        let alone = [Name, Quantity, Group, Slot, Volume, Value];
        assert_eq!(Column::fitting(wide, false), alone);
        assert_eq!(Column::fitting(size::FEATURE_MIN_W, true), [Name]);
        let some = size::ASSET_NAME + size::ASSET_QUANTITY + size::ASSET_VALUE + size::S24 * 3.;
        assert_eq!(Column::fitting(some, true), [Name, Quantity, Value]);
    }
}
