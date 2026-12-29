//! The Sites tab: every site that's known, whoever told of it. The nearest
//! system comes first, and in it what pays the most a m³. What was copied
//! can be taken out again here.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, img, prelude::*, AnyElement, App, ClipboardItem, Context, Div, Pixels, Point, Role,
    Subscription, WeakEntity, Window,
};
use gpui_component::Icon;

use super::{on_row, that_fit, MiningWindowView, Pictures};
use crate::eve_data::universe;
use crate::map::mining::{capital, state};
use crate::mining::book::{Back, Now, Site, Source};
use crate::mining::full::{amount, each_there, from, source, up_to};
use crate::mining::price::Prices;
use crate::mining::settings::{Filter, WITHINS};
use crate::mining::words::short;
use crate::panel::app::show_screen;
use crate::panel::kit::{
    icons, square, Button, Choice, Choices, Dropdown, MenuItem, Note, Table, TableCell,
    TableColumn, TableScroll, Tip as _, Tone, Truncated, ROW,
};
use crate::panel::mining::in_words;
use crate::panel::screens::intel_card::place;
use crate::panel::screens::site_sources::{self, Mark, Sources};
use crate::panel::theme::{color, size, text, tokens, GONE};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};

/// Where each character in the game is.
type Positions = Rc<Vec<(String, usize)>>;
type Far = (Positions, HashMap<usize, u32>);
/// A system, the site's name, and which of those by that name.
type Key = (usize, String, usize);

/// What the tab keeps between two looks.
pub(super) struct Listing {
    kinds: Choices<Choice<Filter>>,
    within: Choices<Choice<u32>>,
    scroll: TableScroll,
    selected: Option<Key>,
    /// How far each system is from those characters.
    pub far: Far,
}

impl Listing {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<MiningWindowView>,
    ) -> (Listing, [Subscription; 2]) {
        type View = MiningWindowView;
        let (kinds, kind) = Choices::new(window, cx, |v: &mut View, to: Filter, _, cx| {
            v.shared.edit(cx, move |c| c.mining.sites = to)
        });
        let (within, far) = Choices::new(window, cx, |v: &mut View, to: u32, _, cx| {
            v.shared.edit(cx, move |c| c.mining.sites_within = to)
        });
        let listing = Listing {
            kinds,
            within,
            scroll: TableScroll::default(),
            selected: None,
            far: Default::default(),
        };
        (listing, [kind, far])
    }

    /// Work out the distances if somebody moved.
    pub fn look(&mut self, positions: &Positions) {
        if !Rc::ptr_eq(&self.far.0, positions) {
            let from = positions.iter().map(|(_, system)| *system);
            self.far = (positions.clone(), universe().jumps(from, u32::MAX));
        }
    }
}

/// What's asked for.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Asked {
    kind: Filter,
    within: u32,
}

#[derive(PartialEq)]
pub(super) struct SitesShown {
    rows: Vec<Row>,
    /// Sites, and in how many systems: those listed, and all.
    listed: (usize, usize),
    all: usize,
    /// Whose icons there are.
    marks: Vec<Mark>,
    asked: Asked,
    /// What was copied or removed last.
    undo: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Row {
    System {
        at: usize,
        jumps: Option<u32>,
        /// How many characters are there.
        crew: usize,
        /// The player copied something there.
        copied: bool,
    },
    Site(Box<Listed>),
}

#[derive(Debug, Clone, PartialEq)]
struct Listed {
    key: Key,
    site: Site,
    /// "up to 3.02B".
    full: Option<String>,
    /// What "about" or "at least" means there.
    why: Option<String>,
    /// ISK a m³.
    each: f64,
    now: String,
    copied: bool,
}

/// "Not in your scan": the tooltip has since when.
fn now_says(site: &Site, now: i64) -> String {
    match site.now {
        Now::Missing(_) => "Not in your scan".into(),
        _ => capital(&state(site, now)),
    }
}

/// Those to go to first, then those that come back, the next one first.
fn order(site: &Site) -> (u8, i64) {
    match site.now {
        Now::Available | Now::Expected(_) => (0, 0),
        Now::There => (1, 0),
        Now::Mined(Back::At(t) | Back::By(t)) => (2, t),
        Now::Mined(Back::Unknown) => (3, 0),
        Now::Missing(_) => (4, 0),
    }
}

impl SitesShown {
    pub fn new(
        sites: &HashMap<usize, Vec<Site>>,
        copied: &HashSet<u32>,
        (positions, far): &Far,
        asked: Asked,
        undo: Option<String>,
        prices: Prices,
        now: i64,
    ) -> Self {
        // Without a character in the game nobody is near.
        let near = |at: &usize| {
            asked.within == 0
                || positions.is_empty()
                || far.get(at).is_some_and(|jumps| *jumps <= asked.within)
        };
        let takes = |site: &&Site| asked.kind.takes(site.kind);
        let mut systems: Vec<(usize, Vec<&Site>)> = (sites.iter())
            .filter(|(at, _)| near(at))
            .map(|(at, sites)| (*at, sites.iter().filter(takes).collect::<Vec<_>>()))
            .filter(|(_, sites)| !sites.is_empty())
            .collect();
        let named = |at: usize| universe().systems[at].name.as_str();
        systems.sort_by_key(|(at, _)| (far.get(at).copied().unwrap_or(u32::MAX), named(*at)));
        let marks = site_sources::places(systems.iter().flat_map(|(_, s)| s.iter().copied()));
        let listed = systems.iter().map(|(_, sites)| sites.len()).sum();
        let listed = (listed, systems.len());
        let mut rows = Vec::new();
        for (at, sites) in systems {
            rows.push(Row::System {
                at,
                jumps: far.get(&at).copied(),
                crew: positions.iter().filter(|(_, system)| *system == at).count(),
                copied: copied.contains(&universe().systems[at].id),
            });
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let mut all: Vec<Listed> = Vec::new();
            for site in sites {
                let nth = seen.entry(&site.name).or_default();
                let holds = site.holds.as_deref();
                let full = holds.and_then(|full| up_to(full, &amount(full, prices)));
                all.push(Listed {
                    key: (at, site.name.clone(), *nth),
                    // How much of it is left isn't known: no more than all.
                    full: full.filter(|_| site.now.is_available()),
                    why: holds.filter(|full| source(full).is_some()).map(from),
                    each: each_there(site, prices),
                    now: now_says(site, now),
                    copied: site.words.iter().any(|w| w.source.is_copied()),
                    site: site.clone(),
                });
                *nth += 1;
            }
            all.sort_by(|a, b| {
                let by = order(&a.site).cmp(&order(&b.site));
                by.then(b.each.total_cmp(&a.each)).then(a.key.cmp(&b.key))
            });
            rows.extend(all.into_iter().map(|site| Row::Site(Box::new(site))));
        }
        SitesShown {
            rows,
            listed,
            all: sites.values().map(Vec::len).sum(),
            marks,
            asked,
            undo,
        }
    }

    /// The rows stay where they were `before`, if they're the same ones.
    pub fn stay(&mut self, before: &SitesShown) {
        fn place(row: &Row) -> (usize, &str, usize) {
            match row {
                Row::System { at, .. } => (*at, "", 0),
                Row::Site(site) => (site.key.0, &site.key.1, site.key.2),
            }
        }
        let was: HashMap<_, _> = (before.rows.iter().enumerate())
            .map(|(i, row)| (place(row), i))
            .collect();
        let same = self.rows.len() == before.rows.len();
        if same && self.rows.iter().all(|row| was.contains_key(&place(row))) {
            self.rows.sort_by_cached_key(|row| was[&place(row)]);
        }
    }

    pub fn ores(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.iter().filter_map(|row| match row {
            Row::Site(site) => site.site.ores.first().copied(),
            Row::System { .. } => None,
        })
    }

    fn site(&self, row: usize) -> Option<&Listed> {
        match self.rows.get(row)? {
            Row::Site(site) => Some(site),
            Row::System { .. } => None,
        }
    }

    /// "11 sites in 3 systems", or how many of all.
    fn count(&self) -> String {
        let (sites, systems) = self.listed;
        let there = match systems {
            1 => "1 system".to_string(),
            n => format!("{n} systems"),
        };
        match sites == self.all {
            true => format!("{} in {there}", in_words(sites)),
            false => format!("{sites} of {} in {there}", in_words(self.all)),
        }
    }

    /// The row to select from the keyboard, going from the one that is to
    /// `to`: a system's name isn't one.
    fn next(&self, from: Option<usize>, to: usize) -> Option<usize> {
        if self.site(to).is_some() {
            return Some(to);
        }
        let up = from.is_some_and(|from| to < from);
        let before = to.checked_sub(1).filter(|_| up);
        before
            .or(Some(to + 1))
            .filter(|row| self.site(*row).is_some())
    }
}

/// What of a site there's a column for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Column {
    Site,
    Id,
    Full,
    Each,
    Now,
    Source,
    Remove,
}

fn columns(room: Pixels, marks: bool) -> Vec<(Column, Pixels)> {
    use Column::*;
    let mut all = vec![
        (Site, size::SITES_NAME),
        (Id, size::SITES_ID),
        (Full, size::SITES_FULL),
        (Each, size::SITES_EACH),
        (Now, size::SITES_NOW),
        (Source, size::SITES_SOURCE),
        (Remove, size::SITES_REMOVE),
    ];
    all.retain(|(column, _)| marks || *column != Source);
    let order = [Site, Now, Source, Remove, Full, Each, Id];
    let order = order.into_iter().filter(|c| marks || *c != Source);
    that_fit(room, &order.collect::<Vec<_>>(), &all)
}

impl Column {
    fn title(self) -> &'static str {
        match self {
            Column::Site => "Site",
            Column::Id => "ID",
            Column::Full => "Full Site",
            Column::Each => "ISK per m³",
            Column::Now => "Now",
            Column::Source => "Source",
            Column::Remove => "",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Column::Site => "The nearest system first, and in it what pays the most a m³",
            Column::Id => "What the Probe Scanner calls it",
            Column::Full => {
                "What it holds when nobody mined there yet: how much is left isn't known"
            }
            Column::Each => "What a m³ of its ore is worth on average",
            Column::Now => "Whether it's there, or when it's back",
            Column::Source => {
                "Who knows of it: circles are your scan, the globe is a website or a copied \
                 table. If they disagree, the bright one counts."
            }
            Column::Remove => "",
        }
    }
}

/// How far is it, and is somebody there.
fn way(jumps: Option<u32>, crew: usize, narrow: bool) -> Option<String> {
    match (jumps, crew) {
        (_, 1) if narrow => Some("1 character".into()),
        (_, 1) => Some("1 of your characters is here".into()),
        (_, 2..) if narrow => Some(format!("{crew} characters")),
        (_, 2..) => Some(format!("{crew} of your characters are here")),
        (Some(1), _) => Some("1 jump".into()),
        (Some(jumps), _) => Some(format!("{jumps} jumps")),
        (None, _) => None,
    }
}

impl MiningWindowView {
    pub(super) fn asked(&self, cx: &App) -> Asked {
        let settings = &self.shared.config(cx).mining;
        Asked {
            kind: settings.sites,
            within: settings.sites_within,
        }
    }

    /// The dropdowns show what's asked for.
    pub(super) fn sync_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.asked(cx);
        let kinds = Filter::ALL.map(|(filter, label)| Choice::new(filter, label));
        (self.listing.kinds).set(kinds.into(), Some(&asked.kind), window, cx);
        let mut withins = WITHINS.to_vec();
        if !withins.contains(&asked.within) {
            withins.push(asked.within);
            withins.sort_unstable();
        }
        let withins = withins.into_iter().map(|jumps| {
            let label = match jumps {
                0 => "Any Distance".to_string(),
                1 => "Within 1 Jump".to_string(),
                n => format!("Within {n} Jumps"),
            };
            Choice::new(jumps, label)
        });
        (self.listing.within).set(withins.collect(), Some(&asked.within), window, cx);
    }

    fn open_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(site) = self.shown.sites.as_ref().and_then(|s| s.site(row)) else {
            return;
        };
        let (site, place) = (site.site.clone(), universe().systems[site.key.0].id);
        self.select_row(row, cx);
        (self.shared.mining).update(cx, |m, cx| m.open_site(site, place, cx));
    }

    fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown.sites else {
            return;
        };
        let from = self.selected_row();
        let to = shown.next(from, row).and_then(|row| shown.site(row));
        if let Some(site) = to {
            self.listing.selected = Some(site.key.clone());
            cx.notify();
        }
    }

    fn selected_row(&self) -> Option<usize> {
        let (rows, selected) = (&self.shown.sites.as_ref()?.rows, &self.listing.selected);
        let selected = selected.as_ref()?;
        let is_it = |row: &Row| matches!(row, Row::Site(site) if site.key == *selected);
        rows.iter().position(is_it)
    }

    fn remove_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let site = self.shown.sites.as_ref().and_then(|s| s.site(row));
        let Some(site) = site.filter(|site| site.copied) else {
            return;
        };
        let (site, place) = (site.site.clone(), universe().systems[site.key.0].id);
        (self.shared.mining).update(cx, |m, cx| m.remove_site(&site, place, None, cx));
    }

    fn row_menu(
        &mut self,
        row: usize,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = &self.shown.sites else {
            return;
        };
        let (system, copied) = match shown.rows.get(row) {
            Some(Row::System { at, copied, .. }) => (*at, *copied),
            Some(Row::Site(site)) => {
                let rows = shown.rows[..row].iter().rev();
                let mut head = rows.filter_map(|row| match row {
                    Row::System { copied, .. } => Some(*copied),
                    Row::Site(_) => None,
                });
                (site.key.0, head.next().unwrap_or(false))
            }
            None => return,
        };
        let there = &universe().systems[system];
        let place = there.id;
        let site = shown.site(row).cloned();
        let mining = &self.shared.mining;
        let mut ways = Vec::new();
        if let Some(site) = &site {
            let session = mining.read(cx).session_of(&site.site, place).is_some();
            let (mining, of) = (mining.clone(), site.site.clone());
            let open = MenuItem::new("Open in Mining", move |_, cx| {
                mining.update(cx, |m, cx| m.open_site(of.clone(), place, cx));
            });
            let why = (!session && site.site.holds.is_none()).then_some("Contents unknown");
            ways.push(open.icon(icons::MINING).blocked(why));
        }
        if there.map.is_some() {
            let map = MenuItem::new("Show on Map", move |_, _| {
                panel_bridge::request(UiRequest::ShowOnMap(Some(place)));
            });
            ways.push(map.icon(icons::MAP));
        }
        let id = site.iter().flat_map(|site| &site.site.words);
        if let Some(id) = id.filter_map(|w| w.id.clone()).next() {
            let copy = MenuItem::new("Copy ID", move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
            });
            ways.push(copy.icon(icons::COPY));
        }
        let mut removals = Vec::new();
        for (source, label) in [
            (Source::Scan, "Remove from Your Scan"),
            (Source::Hub, "Remove from Hub Upgrades"),
            (Source::Copied, "Remove from Copied Table"),
        ] {
            let of = site.as_ref().filter(|site| {
                let mut words = site.site.words.iter();
                words.any(|word| word.source == source)
            });
            let Some(of) = of.map(|site| site.site.clone()) else {
                continue;
            };
            let mining = mining.clone();
            removals.push(MenuItem::new(label, move |_, cx| {
                mining.update(cx, |m, cx| m.remove_site(&of, place, Some(&source), cx));
            }));
        }
        if copied {
            let mining = mining.clone();
            let label = format!("Remove Data Copied in {}", there.name);
            removals.push(MenuItem::new(label, move |_, cx| {
                mining.update(cx, |m, cx| m.remove_in(place, cx));
            }));
        }
        let mut groups = vec![ways];
        groups.extend((!removals.is_empty()).then_some(removals));
        groups.retain(|group| !group.is_empty());
        if site.is_some() {
            self.select_row(row, cx);
        }
        (self.menu).update(cx, |menu, cx| menu.open(groups, at, by_key, window, cx));
    }

    /// The tab, in so much `room`.
    pub(super) fn sites(
        &mut self,
        room: Pixels,
        high: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.sync_asked(window, cx);
        let t = tokens(window, cx);
        let page = div().flex().flex_col().h_full();
        let Some(shown) = &self.shown.sites else {
            return page;
        };
        let undo = shown.undo.clone().map(|says| self.undo_line(says, t));
        if shown.all == 0 {
            let empty = div().flex_1().min_h_0().child(self.no_sites(t));
            return page.child(empty).children(undo);
        }
        let field = |wide| div().flex_none().w(wide);
        let kinds = Dropdown::new(&self.listing.kinds);
        let within = Dropdown::new(&self.listing.within);
        let count = (room >= size::MINING_NARROW).then(|| shown.count());
        let asks = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .px(size::S12)
            .py(size::S8)
            .child(field(size::SITES_KIND).child(kinds.accessibility_label("Kind of site")))
            .child(field(size::SITES_WITHIN).child(within.accessibility_label("How far away")))
            .children(count.map(|count| {
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(Truncated::new("sites-count", count))
            }));
        let list = match shown.rows.is_empty() {
            true => self.none_of_them(shown.asked, t),
            false => {
                let pictures = Arc::new(self.pictures(window, cx));
                self.sites_table(room, high, pictures, cx)
                    .into_any_element()
            }
        };
        let list = div()
            .flex_1()
            .min_h_0()
            .border_t_1()
            .border_color(color(t.divider))
            .child(list);
        page.child(asks).child(list).children(undo)
    }

    fn undo_line(&self, says: String, t: Tokens) -> Div {
        let (undo, keep) = (self.shared.mining.clone(), self.shared.mining.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .px(size::S12)
            .py(size::S4)
            .border_t_1()
            .border_color(color(t.divider))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text))
                    .child(Truncated::new("undo-says", says)),
            )
            .child(
                Button::new("undo-sites", "Undo")
                    .on_click(move |_, _, cx| undo.update(cx, |m, cx| m.undo(cx))),
            )
            .child(
                Button::icon_only("keep-sites", icons::REMOVE, "Dismiss")
                    .on_click(move |_, _, cx| keep.update(cx, |m, cx| m.keep(cx))),
            )
    }

    /// Nobody told of any.
    fn no_sites(&self, t: Tokens) -> AnyElement {
        let mining = self.shared.mining.clone();
        let new = Button::new("new-website", "New Website").on_click(move |_, _, cx| {
            mining.update(cx, |m, cx| m.set_up(None, cx));
            show_screen("Mining", cx);
        });
        let line = |says: &'static str| Note::new(says, Tone::Normal);
        div()
            .id("no-sites")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .items_start()
            .gap(size::S8)
            .p(size::S16)
            .child(
                div()
                    .text_size(text::HEADER)
                    .text_color(color(t.text_strong))
                    .child("No Sites Yet"),
            )
            .child(line(
                "In EVE, click a result in the Probe Scanner, then press Ctrl+A and Ctrl+C. A \
                 sovereignty hub's upgrades work too.",
            ))
            .child(line(
                "Or let a website tell of them, with the time each is back.",
            ))
            .child(new)
            .child(Note::new(
                "A click on a site then shows what's in it, before anybody is there.",
                Tone::Secondary,
            ))
            .into_any_element()
    }

    /// There are some, but none like that.
    fn none_of_them(&self, asked: Asked, t: Tokens) -> AnyElement {
        let shared = self.shared.clone();
        let all = Button::new("all-sites", "Show All Sites").on_click(move |_, _, cx| {
            shared.edit(cx, |c| {
                (c.mining.sites, c.mining.sites_within) = (Filter::All, 0);
            })
        });
        let says = match asked.within {
            0 => "No Site of This Kind",
            _ => "No Such Site This Near",
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(size::S8)
            .child(
                div()
                    .text_size(text::HEADER)
                    .text_color(color(t.text_strong))
                    .child(says),
            )
            .child(all)
            .into_any_element()
    }

    fn sites_table(
        &self,
        room: Pixels,
        high: Pixels,
        pictures: Arc<Pictures>,
        cx: &mut Context<Self>,
    ) -> Table {
        let shown = self.shown.sites.as_ref();
        let rows = shown.map_or(0, |s| s.rows.len());
        let marks = shown.is_some_and(|s| !s.marks.is_empty());
        let columns = columns(room, marks);
        let valued = !columns.iter().any(|(c, _)| *c == Column::Full);
        let narrow = room < size::MINING_NARROW;
        let titles = columns.iter().map(|&(column, wide)| {
            let title = TableColumn::new(column.title(), wide).unsortable();
            let title = match column.help() {
                "" => title,
                help => title.tip(help),
            };
            match column {
                Column::Site => title.grow(),
                Column::Full | Column::Each | Column::Now => title.right(),
                _ => title,
            }
        });
        let view = cx.weak_entity();
        let (heads, names) = (view.clone(), view.clone());
        let (select, open, menu) = (view.clone(), view.clone(), view.clone());
        let (remove, still) = (view.clone(), view.clone());
        Table::new(
            "sites",
            titles.collect(),
            rows,
            &self.listing.scroll,
            move |row, i, window, cx| {
                let t = tokens(window, cx);
                let there = view.upgrade();
                let there = there.as_ref().map(|v| v.read(cx));
                let Some((v, shown)) = there.and_then(|v| Some((v, v.shown.sites.as_ref()?)))
                else {
                    return TableCell::Empty;
                };
                let Some(site) = shown.site(row) else {
                    return TableCell::Empty;
                };
                v.site_cell(site, row, columns[i].0, valued, &pictures, &view, t, cx)
            },
        )
        .row_height(size::PICTURE_ROW)
        // Only as many as there's room for: rows are worth more than titles.
        .headless(narrow || high < size::SITES_LOW)
        .whole(move |row, window, cx| {
            let t = tokens(window, cx);
            let view = heads.upgrade()?;
            let row = view.read(cx).shown.sites.as_ref()?.rows.get(row)?;
            match row {
                Row::System {
                    at, jumps, crew, ..
                } => Some(system_row(*at, way(*jumps, *crew, narrow), *crew > 0, t)),
                Row::Site(_) => None,
            }
        })
        .labels(move |row, cx| {
            let view = names.upgrade()?;
            let site = view.read(cx).shown.sites.as_ref()?.site(row)?;
            let system = &universe().systems[site.key.0].name;
            Some(format!("{}, {}, {system}", site.site.name, site.now).into())
        })
        .selected(self.selected_row())
        .opens_at_once()
        .on_select(move |row, _, cx| {
            let _ = select.update(cx, |v, cx| v.select_row(row, cx));
        })
        .on_open(move |row, _, cx| {
            let _ = open.update(cx, |v, cx| v.open_row(row, cx));
        })
        .on_menu(move |row, at, by_key, window, cx| {
            let _ = menu.update(cx, |v, cx| v.row_menu(row, at, by_key, window, cx));
        })
        .on_remove(move |row, _, cx| {
            let _ = remove.update(cx, |v, cx| v.remove_row(row, cx));
        })
        .on_hover(move |over, _, cx| {
            let _ = still.update(cx, |v, cx| v.hold_still(0, over, cx));
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn site_cell(
        &self,
        listed: &Listed,
        row: usize,
        column: Column,
        // The value is where it's said what it's like now.
        valued: bool,
        pictures: &Pictures,
        view: &WeakEntity<Self>,
        t: Tokens,
        cx: &App,
    ) -> TableCell {
        let site = &listed.site;
        let gone = matches!(site.now, Now::Mined(_) | Now::Missing(_));
        let missing = matches!(site.now, Now::Missing(_));
        let chosen = self.listing.selected.as_ref() == Some(&listed.key);
        let number = |says: String| match gone {
            true => TableCell::Secondary(says.into()),
            false => TableCell::Text(says.into()),
        };
        let worth = |says: String| match listed.why.clone() {
            Some(why) => {
                let says = div().id(("site-full", row)).child(says).tip(why);
                TableCell::Element(says.into_any_element())
            }
            None => TableCell::Text(says.into()),
        };
        let told = || {
            let settings = &self.shared.config(cx).mining;
            site_sources::says(site, settings, crate::intel::positions::now())
        };
        match column {
            Column::Site => {
                let ore = site.ores.first().and_then(|ore| pictures.ores.get(ore));
                let picture = square(size::ROW_PICTURE).children(ore.map(|there| {
                    let picture = img(there.clone()).size(size::ROW_PICTURE).grayscale(gone);
                    picture.when(gone, |d| d.opacity(GONE))
                }));
                let mut tip = told();
                if let Some(full) = &listed.full {
                    tip += &format!("\nFull: {full} ISK");
                }
                if listed.each > 0. {
                    tip += &format!("\n{} ISK per m³", short(listed.each));
                }
                let name = Truncated::new(("site", row), site.name.clone()).note(tip);
                let ink = if missing {
                    t.text_secondary
                } else {
                    t.text_strong
                };
                let place = div().id(("site-name", row)).flex_1().min_w_0();
                let name = on_row(place, color(ink), chosen, t).child(name);
                let cell = div().flex().items_center().gap(size::S8).w_full().min_w_0();
                TableCell::Element(cell.child(picture).child(name).into_any_element())
            }
            Column::Id => {
                let id = site.words.iter().find_map(|w| w.id.clone());
                id.map_or(TableCell::Empty, |id| TableCell::Secondary(id.into()))
            }
            Column::Full => (listed.full.clone()).map_or(TableCell::Empty, worth),
            Column::Each if listed.each > 0. => number(short(listed.each)),
            Column::Now => {
                let value = listed.full.clone().filter(|_| valued);
                value.map_or_else(|| number(listed.now.clone()), worth)
            }
            Column::Source => {
                let marks = self.shown.sites.as_ref().map_or(&[][..], |s| &s.marks);
                let sources = Sources::new(("sources", row), site, marks, told());
                TableCell::Element(sources.into_any_element())
            }
            Column::Remove if listed.copied => {
                let view = view.clone();
                let remove = div()
                    .id(("remove-site", row))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size(size::TAB_CLOSE)
                    // It's only there on a row that's lit up.
                    .text_color(color(t.text))
                    .when(!chosen, |d| d.invisible().group_hover(ROW, |s| s.visible()))
                    .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
                    .active(|s| s.bg(color(t.pressed)))
                    .role(Role::Button)
                    .aria_label(format!("Remove {}", site.name))
                    .tip("Remove Copied Data (Delete)")
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = view.update(cx, |v, cx| v.remove_row(row, cx));
                    })
                    .child(Icon::new(icons::REMOVE).size(size::ICON_SMALL));
                TableCell::Element(remove.into_any_element())
            }
            _ => TableCell::Empty,
        }
    }
}

/// A system over its sites.
fn system_row(at: usize, way: Option<String>, is_here: bool, t: Tokens) -> AnyElement {
    let ink = if is_here { t.primary } else { t.text_secondary };
    div()
        .flex()
        .items_center()
        .gap(size::S8)
        .size_full()
        .px(size::S8)
        .relative()
        .child(
            // Also under the scrollbar.
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right(-size::SCROLLBAR)
                .bg(color(t.surface_raised)),
        )
        .child(place(at, &t))
        .children(way.map(|way| {
            let way = Truncated::new(("way", at), way);
            div().flex_1().min_w_0().text_color(color(ink)).child(way)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;
    use crate::mining::price::Terms;

    fn site(name: &str, ore: u32, now: Now) -> Site {
        Site {
            name: name.into(),
            upgrade: None,
            kind: Kind::Ore,
            ores: vec![ore],
            holds: None,
            now,
            respawn: None,
            source: Source::Scan,
            heard: 0,
            words: Vec::new(),
        }
    }

    fn named(shown: &SitesShown) -> Vec<&str> {
        let name = |row: &'_ Row| match row {
            Row::System { at, .. } => universe().systems[*at].name.as_str(),
            Row::Site(_) => "",
        };
        let rows = shown.rows.iter().map(|row| match row {
            Row::Site(site) => site.key.1.as_str(),
            row => name(row),
        });
        rows.collect()
    }

    /// Of two in Jita and one in Perimeter, a jump away, and one in Amarr.
    fn shown(within: u32, crew: &[&str]) -> SitesShown {
        let at = |name: &str| universe().find(name).unwrap();
        let back = |t| Now::Mined(Back::At(t));
        let sites = HashMap::from([
            (
                at("Jita"),
                vec![
                    site("Back Later", 1230, back(900)),
                    site("Back Soon", 1230, back(300)),
                    site("Not There", 1230, Now::Missing(1)),
                    site("Cheap", 1230, Now::Available),
                    site("Dear", 1228, Now::Available),
                ],
            ),
            (at("Perimeter"), vec![site("Near", 1230, Now::Available)]),
            (at("Amarr"), vec![site("Far", 1230, Now::Available)]),
        ]);
        let positions = crew.iter().map(|name| ("Ana Prime".to_string(), at(name)));
        let far: Positions = Rc::new(positions.collect());
        let from = far.iter().map(|(_, at)| *at);
        let far = (far.clone(), universe().jumps(from, u32::MAX));
        let each = HashMap::from([(1230, 1.), (1228, 100.)]);
        let prices = Prices {
            each: &each,
            terms: Terms::default(),
        };
        let asked = Asked {
            kind: Filter::All,
            within,
        };
        SitesShown::new(&sites, &HashSet::new(), &far, asked, None, prices, 0)
    }

    #[test]
    fn the_nearest_first_and_in_it_the_best() {
        let near = shown(5, &["Jita"]);
        let jita = [
            "Jita",
            "Dear",
            "Cheap",
            "Back Soon",
            "Back Later",
            "Not There",
        ];
        assert_eq!(named(&near), [&jita[..], &["Perimeter", "Near"]].concat());
        assert_eq!(near.count(), "6 of 7 sites in 2 systems");
        assert_eq!(named(&shown(0, &["Perimeter"]))[..2], ["Perimeter", "Near"]);
        // By name, and all of them, with nobody in the game.
        let all = shown(5, &[]);
        assert_eq!(named(&all)[..2], ["Amarr", "Far"]);
        assert_eq!(all.count(), "7 sites in 3 systems");
    }

    #[test]
    fn the_keyboard_skips_the_systems() {
        let shown = shown(5, &["Jita"]);
        assert_eq!(shown.next(None, 0), Some(1));
        assert_eq!(shown.next(Some(5), 6), Some(7));
        assert_eq!(shown.next(Some(7), 6), Some(5));
        assert_eq!(shown.next(Some(1), 0), Some(1));
    }

    #[test]
    fn rows_stay_under_the_pointer() {
        let before = shown(5, &["Jita"]);
        let mut now = shown(5, &["Jita"]);
        now.rows[1..].reverse();
        now.stay(&before);
        assert_eq!(named(&now), named(&before));
        // Not once there's another.
        let mut other = shown(0, &["Perimeter"]);
        other.stay(&before);
        assert_eq!(named(&other)[0], "Perimeter");
    }

    #[test]
    fn what_there_is_no_room_for() {
        use Column::*;
        let there = |room: f32, marks| -> Vec<Column> {
            let fit = columns(gpui::px(room), marks).into_iter();
            fit.map(|(column, _)| column).collect()
        };
        assert_eq!(there(400., true), [Site, Now, Source]);
        assert_eq!(there(620., true), [Site, Full, Each, Now, Source, Remove]);
        assert_eq!(there(800., true).len(), 7);
        assert_eq!(there(400., false), [Site, Now, Remove]);
    }

    #[test]
    fn who_is_there() {
        assert_eq!(
            way(Some(0), 4, false).unwrap(),
            "4 of your characters are here"
        );
        assert_eq!(way(Some(0), 1, true).unwrap(), "1 character");
        assert_eq!(way(Some(1), 0, true).unwrap(), "1 jump");
        assert_eq!(way(None, 0, false), None);
    }
}
