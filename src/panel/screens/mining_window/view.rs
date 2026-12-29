//! Draws the Mining window: the numbers that matter over the two tables.

mod again;
mod full;
mod holds;
mod low;
mod names;
mod sites;
mod which;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, AnyElement, App, Context, Div, Entity, FontWeight, Hsla, IntoElement,
    KeyDownEvent, Pixels, Render, RenderImage, SharedString, Subscription, Task, WeakEntity,
    Window,
};
use gpui_component::Icon;

use self::again::Hint;
use self::full::FullShown;
use self::holds::{caret, clear_mark, Line};
use self::low::{high, least, Low};
use self::sites::{Listing, SitesShown};
use super::MiningWindow;
use crate::intel::positions::now;
use crate::mining::holds::volume;
use crate::mining::price::{Priced, Terms};
use crate::mining::rows::{Column as _, Miner, MinerColumn, Ore, OreColumn};
use crate::mining::sessions::{at, Tab};
use crate::mining::words::{grade, name, scanned, short, soon, Head, Rate, Says};
use crate::panel::crew::Crew;
use crate::panel::kit::ringed_face;
use crate::panel::kit::{
    always_there, content_size, icons, meter, middle, ring, set_text, swatch, Button, ButtonRow,
    Choice, Choices, ContextMenu, InputState, Legend, Link, Note, Page, Part, Table, TableCell,
    TableColumn, TableScroll, Tabs, Tip as _, Tone, Truncated, ROW,
};
use crate::panel::mining::{Mining, COPIES, FULL, SITES};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::ore_prices::{OrePrices, NOT_PAID};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens, GONE};
use crate::panel::tokens::Tokens;
use crate::pilots::pictures::Picture;

/// Of what others mined.
const OTHERS: &str = "What's gone and your characters didn't mine, up to the last scan";
/// What was mined and what's left change by themselves.
const TICK: Duration = Duration::from_secs(1);
const HOW: &str = "For what's left, scan in EVE, expand all ores in the results, click one, \
                   then press Ctrl+A and Ctrl+C.";

/// All that's shown but the pictures: it's drawn again when this changes.
#[derive(Default, PartialEq)]
struct Shown {
    /// The sessions, and which of them this is.
    tabs: Vec<Tab>,
    tab: usize,
    /// What its ore is sold at.
    terms: Terms,
    /// It stays as it is: another began, or nothing happens any more.
    ended: bool,
    /// The holds are here: it's the newest, and wasn't closed.
    holds: bool,
    head: Option<Head>,
    /// Of the scan, and whether that's a warning.
    scan: Option<(String, bool)>,
    rate: Option<Rate>,
    /// "in 3m", until there's one.
    soon: Option<String>,
    /// This session: how much, and when.
    mined: Option<Head>,
    when: Option<String>,
    /// What's left, mine and others', of 1: once it was scanned again.
    parts: Option<[f32; 3]>,
    /// Mined by others: its ISK or m³, and the other.
    others: Option<(String, String)>,
    told: Option<Hint>,
    /// All the sites in place of all that.
    sites: Option<SitesShown>,
    /// Or one from the map.
    full: Option<FullShown>,
    mining: usize,
    /// Those that are gone come last, if it's known what a full site has.
    ores: Vec<Ore>,
    gone: usize,
    miners: Vec<Miner>,
    /// What was just done to a hold, whether it's a problem, and whether
    /// it can be undone.
    said: Option<(String, bool, bool)>,
    /// Who unloaded, and whether it's more than one: it's asked if that was
    /// all.
    unloaded: Option<(String, bool)>,
    /// What there is in a hold whose pilot isn't known.
    asks: Option<String>,
    /// How many sites there are in a scan whose system isn't known.
    which: Option<usize>,
}

pub struct MiningWindowView {
    state: Entity<MiningWindow>,
    shared: Shared,
    shown: Shown,
    ore_scroll: TableScroll,
    miner_scroll: TableScroll,
    low: Low,
    listing: Listing,
    /// The miner picked, and those whose hold is open.
    selected: Option<String>,
    /// The session's prices, once they were opened, and whether they are.
    prices: Option<(u64, Entity<OrePrices>)>,
    prices_open: bool,
    /// The session whose name is typed.
    renaming: Option<names::Renaming>,
    /// Of a tab.
    menu: Entity<ContextMenu>,
    open: HashSet<String>,
    /// The ores that are gone are listed.
    gone_open: bool,
    lines: Vec<Line>,
    /// How much theirs take, to type.
    sizes: HashMap<String, (Entity<InputState>, Subscription)>,
    /// The system of a scan, to type.
    system: Entity<InputState>,
    /// Whose what was copied is.
    whose: Choices<Choice<String>>,
    /// The pointer is over a table: its rows stay in their places.
    held: [bool; 2],
    _subs: Vec<Subscription>,
    _tick: Task<()>,
}

impl MiningWindowView {
    pub fn new(
        state: Entity<MiningWindow>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (whose, pick) = Choices::new(window, cx, |this: &mut Self, who: String, _, cx| {
            let crew = this.shared.crew.clone();
            crew.update(cx, |o, cx| {
                if let Some(stacks) = o.asking.take() {
                    o.hold_copied(stacks, Some(who), cx);
                }
            });
        });
        let (listing, [kind, within]) = Listing::new(window, cx);
        let (system, typed) = which::field(window, cx);
        let subs = vec![
            typed,
            pick,
            kind,
            within,
            cx.observe_in(&shared.crew, window, |this, _, window, cx| {
                this.look(cx);
                this.sync_fields(window, cx);
            }),
            cx.observe_in(&shared.mining, window, |this, _, window, cx| {
                this.look(cx);
                if let Some((_, form)) = &this.prices {
                    form.update(cx, |form, cx| form.show(window, cx));
                }
            }),
            cx.observe(&state, |this, _, cx| this.look(cx)),
            cx.observe(&shared.store, |this, _, cx| this.look(cx)),
            // The portraits' and the ores' pictures.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        (shared.pilots).update(cx, |p, cx| p.open(Viewer::Mining, cx));
        let pilots = shared.pilots.clone();
        cx.on_release(move |_, cx| pilots.update(cx, |p, _| p.close(Viewer::Mining)))
            .detach();
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |v: &mut Self, cx| v.look(cx)).is_err() {
                break;
            }
        });
        let mut view = MiningWindowView {
            state,
            shared: shared.clone(),
            shown: Shown::default(),
            ore_scroll: TableScroll::default(),
            miner_scroll: TableScroll::default(),
            low: Low::default(),
            listing,
            selected: None,
            prices: None,
            prices_open: false,
            renaming: None,
            menu: cx.new(|cx| ContextMenu::new(window, cx)),
            open: HashSet::new(),
            gone_open: false,
            lines: Vec::new(),
            sizes: HashMap::new(),
            system,
            whose,
            held: [false; 2],
            _subs: subs,
            _tick: tick,
        };
        view.look(cx);
        view.sync_fields(window, cx);
        view
    }

    /// The names to pick from, and the sizes as they are.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut names = self.shared.config(cx).characters.clone();
        for miner in &self.shown.miners {
            if !names.contains(&miner.of.name) {
                names.push(miner.of.name.clone());
            }
        }
        let names = names.into_iter().map(|n| Choice::new(n.clone(), n));
        self.whose.set(names.collect(), None, window, cx);
        for (who, (field, _)) in &self.sizes {
            use gpui::Focusable as _;
            if !field.read(cx).focus_handle(cx).is_focused(window) {
                set_text(field, &self.size_of(who, cx), window, cx);
            }
        }
        cx.notify();
    }

    /// Those of the session that's shown, if they're open. As it's drawn:
    /// nothing in it is told.
    fn sync_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown.tabs.get(self.shown.tab).map(|tab| tab.id);
        let Some(id) = shown.filter(|_| self.prices_open) else {
            self.prices = None;
            return;
        };
        if self.prices.as_ref().is_some_and(|(of, _)| *of == id) {
            return;
        }
        let (kept, edited) = (self.shared.mining.clone(), self.shared.mining.clone());
        let crew = self.shared.crew.clone();
        let form = cx.new(|cx| {
            let get = move |cx: &App| kept.read(cx).sessions.terms(Some(id));
            let set = move |terms: Terms, cx: &mut App| {
                edited.update(cx, |m, cx| m.set_terms(id, terms, cx))
            };
            OrePrices::new(get, set, true, &crew, window, cx)
        });
        self.prices = Some((id, form));
    }

    fn paste(&self, who: Option<String>, cx: &mut Context<Self>) {
        (self.state).update(cx, |s, cx| s.paste(who, cx));
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let now = now();
        if self.shared.mining.read(cx).shown() == SITES {
            return self.look_at_sites(now, cx);
        }
        let crew = self.shared.crew.read(cx);
        let mining = self.shared.mining.read(cx);
        let tabs = mining.tabs(now);
        let id = Some(mining.shown());
        if let Some(full) = mining.shown_full() {
            let terms = self.shared.config(cx).mining.terms();
            let shown = Shown {
                tab: tabs.iter().position(|tab| Some(tab.id) == id).unwrap_or(0),
                tabs,
                full: Some(FullShown::new(full, crew.prices(terms), now)),
                told: Hint::of(mining, FULL, None),
                which: which_of(mining),
                ..Shown::default()
            };
            if shown != self.shown {
                self.selected = None;
                self.open.clear();
                self.sizes.clear();
                self.shown = shown;
                cx.notify();
            }
            // Its prices, also if nobody mines.
            let crew = self.shared.crew.clone();
            cx.defer(move |cx| crew.update(cx, |c, cx| c.look_up(&[], cx)));
            return;
        }
        let terms = mining.sessions.terms(id);
        let prices = crew.prices(terms);
        let holds = id.is_some() && id == mining.sessions.current();
        let kept = id.and_then(|id| mining.sessions.ended(id, now));
        let ended = kept.is_some();
        // Without a session there's nothing in the tally either.
        let mut summary = match &kept {
            Some(kept) => kept.summary(prices),
            None => crew.summary(now, cx),
        };
        if let Some((id, full)) = id.and_then(|id| Some((id, mining.full_of(id)?))) {
            (mining.sessions).count_from(id, &full, &mut summary, prices);
        }
        let session = crate::mining::tally::Summary {
            left: None,
            ..summary.clone()
        };
        let mut ores = Ore::all(&summary, prices);
        let miners = summary.miners.iter().map(|of| Miner {
            ship: crew.ship(&of.name).filter(|_| holds),
            hold: crew.hold(&of.name).filter(|_| holds),
            of: of.clone(),
        });
        let mut miners: Vec<Miner> = miners.collect();
        for who in crew.holders().into_iter().filter(|_| holds) {
            if !miners.iter().any(|m| m.of.name == who) {
                miners.push(Miner {
                    ship: crew.ship(&who),
                    hold: crew.hold(&who),
                    of: Miner::who(who),
                });
            }
        }
        let sorts = &self.shared.config(cx).mining;
        Ore::sort(&mut ores, sorts.ores);
        Miner::sort(&mut miners, sorts.miners);
        let tab = tabs.iter().position(|tab| Some(tab.id) == id);
        let is_same = tab.map(|i| tabs[i].id) == self.shown.tabs.get(self.shown.tab).map(|t| t.id);
        if self.held[0] && is_same {
            let before: Vec<u32> = self.shown.ores.iter().map(|o| o.id).collect();
            stay(&mut ores, |o| before.iter().position(|id| *id == o.id));
        }
        if self.held[1] && is_same {
            let before: Vec<String> = (self.shown.miners.iter())
                .map(|m| m.of.name.clone())
                .collect();
            stay(&mut miners, |m| {
                before.iter().position(|name| *name == m.of.name)
            });
        }
        let is_known = summary.left.as_ref().is_some_and(|l| l.full.is_some());
        let gone = match is_known {
            true => {
                ores.sort_by_key(Ore::is_gone);
                ores.iter().filter(|ore| ore.is_gone()).count()
            }
            false => 0,
        };
        let says = Says::new(&summary, now);
        let scan = match &kept {
            Some(kept) => kept.scan(),
            None => mining.sessions.scan(),
        };
        let by = scan.and_then(|s| s.by.as_ref());
        let by = by.map_or(String::new(), |by| format!(" by {by}"));
        let left = summary.left.as_ref();
        let first = left.filter(|left| left.first < left.scanned);
        let first = first.map_or(String::new(), |left| {
            format!(" · First at {}", at(left.first, now))
        });
        let closed = left.map_or(&[][..], |left| &left.closed);
        let closed = match closed {
            [] => String::new(),
            [ore] => format!(" · {} was closed", name(*ore)),
            _ => format!(" · {} ores were closed", closed.len()),
        };
        let others = left.and_then(|left| left.others.as_ref());
        let parts = left.zip(others).map(|(left, others)| {
            let share = |m3: f64| (m3 / left.at_first.max(f64::MIN_POSITIVE)) as f32;
            let (left, others) = (share(left.left.m3), share(others.m3));
            [left, (1. - left - others).max(0.), others]
        });
        let others = others.map(|others| match (others.isk > 0., others.m3 > 0.) {
            (true, _) => (
                format!("~{} ISK", short(others.isk)),
                format!("~{} m³", short(others.m3)),
            ),
            (_, true) => (format!("~{} m³", short(others.m3)), String::new()),
            _ => ("Nothing".to_string(), String::new()),
        });
        let told = id.and_then(|id| mining.sessions.told(id, now));
        let told = told.map(|told| Hint::new(&told, prices, now));
        let told = id.and_then(|id| Hint::of(mining, id, told));
        let head = says.as_ref().map(|f| f.head.clone());
        let head = head.filter(|_| summary.left.is_some());
        let again = says.as_ref().and_then(|f| f.again.clone());
        let scan = match (&head, scan, again) {
            // The tab has the day.
            (_, Some(scan), _) if ended => {
                let heard = scan.survey.heard;
                let heard = at(heard, summary.since.unwrap_or(heard));
                Some((format!("Scanned at {heard}{by}{first}{closed}"), false))
            }
            (_, _, Some(again)) => Some((again, true)),
            (Some(head), ..) => left.map(|left| {
                let when = capital(&scanned(left, now));
                (format!("{when}{by}{first}{closed}"), head.is_old)
            }),
            _ => None,
        };
        // Until its last ore, if it's over.
        let mined = kept.as_ref().and_then(|kept| kept.mined());
        let until = mined.filter(|_| ended).map(|(_, last)| last);
        let mined = Says::new(&session, until.unwrap_or(now)).map(|f| f.head);
        let long = mined.as_ref().and_then(|m| m.time.clone());
        let long = long.map_or(String::new(), |long| format!(", {long}"));
        let when = summary.since.map(|since| match until {
            // Not one time from here to there.
            _ if summary.breaks > 0 => {
                let long = mined.as_ref().and_then(|m| m.time.clone());
                format!("{} of mining", long.unwrap_or("Under 1m".into()))
            }
            Some(last) if last - since >= 60 => {
                format!("{} to {}{long}", at(since, since), at(last, since))
            }
            Some(_) => format!("At {}", at(since, since)),
            None => format!("Since {}{long}", at(since, now)),
        });
        let shown = Shown {
            tab: tab.unwrap_or(0),
            tabs,
            terms,
            ended,
            holds,
            scan,
            rate: says.and_then(|f| f.rate),
            soon: (summary.miners.iter())
                .filter_map(|m| m.rate_in)
                .min()
                .map(soon),
            head,
            mined,
            when,
            parts,
            others,
            told,
            full: None,
            sites: None,
            mining: summary.miners.iter().filter(|m| m.is_mining).count(),
            ores,
            gone,
            miners,
            said: said_of_hold(crew),
            unloaded: crew.asks_unloaded(),
            asks: asks_whose(crew),
            which: which_of(mining),
        };
        let names: Vec<String> = shown.miners.iter().map(|m| m.of.name.clone()).collect();
        if shown != self.shown {
            if !is_same {
                self.gone_open = false;
                self.low.page.set_offset(Default::default());
                self.selected = None;
                self.open.clear();
                self.sizes.clear();
            }
            self.shown = shown;
            cx.notify();
        }
        let crew = self.shared.crew.clone();
        // It may be what changed.
        cx.defer(move |cx| crew.update(cx, |c, cx| c.look_up(&names, cx)));
    }

    fn look_at_sites(&mut self, now: i64, cx: &mut Context<Self>) {
        let positions = self.shared.intel.read(cx).positions.clone();
        self.listing.look(&positions);
        let crew = self.shared.crew.read(cx);
        let mining = self.shared.mining.read(cx);
        let prices = crew.prices(self.shared.config(cx).mining.terms());
        let undo = mining.taken.as_ref().map(|taken| taken.says.clone());
        let mut sites = SitesShown::new(
            &mining.sites,
            &mining.copied_in(),
            &self.listing.far,
            self.asked(cx),
            undo,
            prices,
            now,
        );
        if let Some(before) = self.shown.sites.as_ref().filter(|_| self.held[0]) {
            sites.stay(before);
        }
        let shown = Shown {
            tabs: mining.tabs(now),
            // None of them.
            tab: usize::MAX,
            sites: Some(sites),
            said: said_of_hold(crew),
            unloaded: crew.asks_unloaded(),
            asks: asks_whose(crew),
            which: which_of(mining),
            ..Shown::default()
        };
        if shown != self.shown {
            if self.shown.sites.is_none() {
                self.low.page.set_offset(Default::default());
                self.selected = None;
                self.open.clear();
                self.sizes.clear();
            }
            self.shown = shown;
            cx.notify();
        }
        // Its prices, also if nobody mines.
        let crew = self.shared.crew.clone();
        cx.defer(move |cx| crew.update(cx, |c, cx| c.look_up(&[], cx)));
    }

    fn hold_still(&mut self, table: usize, over: bool, cx: &mut Context<Self>) {
        self.held[table] = over;
        if !over {
            self.look(cx);
        }
    }

    // ---- the numbers ------------------------------------------------------

    /// The sessions and the buttons.
    fn top(&self, icons_only: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon, label: &'static str| match icons_only {
            true => Button::icon_only(id, icon, label),
            false => Button::new(id, label).icon(icon),
        };
        let who = self.selected.clone();
        let (paste, session) = (self.state.clone(), self.state.clone());
        let named = |label: &str, tip: &str| match icons_only {
            true => format!("{label}\n{tip}"),
            false => tip.to_string(),
        };
        let tabs = &self.shown.tabs;
        let ids: Rc<[u64]> = tabs.iter().map(|tab| tab.id).collect();
        let (pick, close) = (self.shared.mining.clone(), self.shared.mining.clone());
        let closed = ids.clone();
        let (rename, menu) = (cx.weak_entity(), cx.weak_entity());
        // The sites are first, and then the sessions.
        let names = std::iter::once(names::of_sites()).chain(tabs.iter().map(names::on_tab));
        let tabs = Tabs::named("sessions", names.collect())
            .selected(match self.shown.sites {
                Some(_) => 0,
                None => self.shown.tab + 1,
            })
            .closable_from(1)
            .field((self.renaming_field(cx)).map(|(i, field)| (i + 1, field)))
            .on_rename(move |i, window, cx| {
                let Some(i) = i.checked_sub(1) else { return };
                let _ = rename.update(cx, |v, cx| v.rename(i, window, cx));
            })
            .on_menu(move |i, at, by_key, window, cx| {
                let Some(i) = i.checked_sub(1) else { return };
                let _ = menu.update(cx, |v, cx| v.open_menu(i, at, by_key, window, cx));
            })
            .on_select(move |i, _, cx| {
                let id = match i.checked_sub(1) {
                    Some(i) => ids.get(i).copied(),
                    None => Some(SITES),
                };
                if let Some(id) = id {
                    pick.update(cx, |m, cx| m.pick(id, cx));
                }
            })
            .on_close(move |i, _, cx| {
                if let Some(id) = i.checked_sub(1).and_then(|i| closed.get(i)) {
                    close.update(cx, |m, cx| m.close_sessions(&[*id], cx));
                }
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S12)
            .px(size::S12)
            .py(size::S4)
            .child(div().flex_1().min_w_0().child(tabs))
            .child(
                div().flex_none().child(
                    ButtonRow::new()
                        .button(
                            button("paste", icons::PASTE, "Paste")
                                .tip(named("Paste", COPIES))
                                .on_click(move |_, _, cx| {
                                    let who = who.clone();
                                    paste.update(cx, |s, cx| s.paste(who, cx))
                                }),
                        )
                        .button(
                            button("new-session", icons::NEW_SESSION, "New Session")
                                .tip(named(
                                    "New Session",
                                    "Ends this one and opens an empty tab. A session also begins \
                                     by itself, with a survey scan or ore after an hour without, \
                                     or after four if somebody unloaded in a station.",
                                ))
                                .on_click(move |_, _, cx| {
                                    session.update(cx, |s, cx| s.new_session(cx))
                                }),
                        )
                        .button(
                            button("hold-reminder", icons::ALERTS, "Hold Reminder")
                                .tip(named(
                                    "Hold Reminder",
                                    "A sound before a hold is full: in Settings, under Mining",
                                ))
                                .on_click(|_, _, cx| {
                                    crate::panel::app::show_screen("Hold Reminder", cx)
                                }),
                        ),
                ),
            )
    }

    /// What the ISK are counted at, which opens what to change.
    fn prices_link(&self, room: Room, t: Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let others: Vec<&str> = (self.shown.ores.iter())
            .filter(|ore| ore.other_price)
            .map(|ore| ore.name)
            .collect();
        let mark = if others.is_empty() { "" } else { "*" };
        let others = (!others.is_empty()).then(|| {
            let (none, other) = match self.shown.terms.prices {
                Priced::Compressed => ("compressed", "raw"),
                Priced::Raw => ("raw", "compressed"),
            };
            let names = others.join(", ");
            format!("\n* EVE has no {none} price for {names}: it's counted at the {other} one.")
        });
        let says = format!("{}{mark}", self.shown.terms.says());
        let is_plain = says == self.shown.terms.prices.label();
        let label = match room {
            Room::Tight if is_plain => format!("Prices: {says}"),
            Room::Tight | Room::Least => says,
            Room::Enough => format!("Prices: {says}"),
        };
        let from = self.shared.crew.read(cx).prices_from();
        let tip = format!("{from} {NOT_PAID}{}", others.unwrap_or_default());
        let view = cx.weak_entity();
        let toggle = move |cx: &mut App| {
            let _ = view.update(cx, |v, cx| {
                v.prices_open = !v.prices_open;
                cx.notify();
            });
        };
        let link = Link::to("prices", label, toggle)
            .ink(color(t.text_secondary))
            .tip(tip)
            .open(self.prices_open);
        div().flex_none().text_size(text::DETAIL).child(link)
    }

    /// Of when the scan is, and whether another would help.
    fn scan_says(&self, t: Tokens) -> Option<Div> {
        let (says, warns) = self.shown.scan.as_ref()?;
        let ink = match warns {
            true => color(t.act_on),
            false => color(t.text_secondary),
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(size::S4)
                .text_size(text::DETAIL)
                .text_color(ink)
                .when(*warns, |d| {
                    let sign = Icon::new(icons::ALERT).size(size::ICON_SMALL);
                    d.child(sign.flex_none().text_color(ink))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Truncated::new("scan-says", says.clone())),
                ),
        )
    }

    /// What's left, in the ring and by its title.
    fn left_ink(&self, warns: bool, t: Tokens) -> Hsla {
        match warns {
            true => color(t.act_on),
            false => color(t.primary),
        }
    }

    /// What's left, mine and others', each in its colour.
    fn ring_parts(&self, share: u32, warns: bool, t: Tokens) -> Vec<Part> {
        let parts = self.shown.parts;
        let [left, mine, others] = parts.unwrap_or([share as f32 / 100., 0., 0.]);
        let part = |share, ink, thin| Part { share, ink, thin };
        vec![
            part(left, self.left_ink(warns, t), false),
            part(mine, color(t.mine), false),
            part(others, others_ink(t), true),
        ]
    }

    /// Whether the ring has what others mined, and its parts a colour each.
    fn is_parted(&self) -> bool {
        self.shown.others.is_some() && self.shown.head.is_some()
    }

    /// The parts of the whole site as the ring has them, by the square of
    /// each, then what else there is to say.
    fn whole<const N: usize>(&self, warns: bool, t: Tokens, more: [String; N]) -> Legend {
        let shown = &self.shown;
        let site = shown
            .tabs
            .get(shown.tab)
            .and_then(|tab| tab.site.as_deref());
        // Without others' part the ring has none of the player's either.
        let mine = self.is_parted().then(|| color(t.mine));
        let inks = [Some(self.left_ink(warns, t)), mine, Some(others_ink(t))];
        let parts = inks.into_iter().zip(Ore::parts_of_all(&shown.ores));
        let parts = parts.filter_map(|(ink, says)| Some((ink, says?)));
        let is_known = shown.head.as_ref().is_some_and(|head| head.of.is_some());
        let first = (!is_known).then(|| "Since the first scan".to_string());
        let more = first
            .into_iter()
            .chain(more)
            .filter(|line| !line.is_empty());
        let lines = parts.chain(more.map(|line| (None, line)));
        Legend::new(site.unwrap_or("This Site"), lines.collect())
    }

    fn not_scanned(&self) -> &'static str {
        match self.shown.ended {
            true => "No survey scan was copied in this session.",
            false => HOW,
        }
    }

    fn how_many(&self) -> String {
        let shown = &self.shown;
        let mined = shown.miners.iter().filter(|m| m.of.gathered.m3 > 0.);
        match if shown.ended {
            mined.count()
        } else {
            shown.mining
        } {
            1 => "1 miner".to_string(),
            n => format!("{n} miners"),
        }
    }

    /// What's in place of the pace of all, and why.
    fn no_pace(&self) -> (String, &'static str) {
        let shown = &self.shown;
        match &shown.soon {
            Some(soon) => (soon.clone(), "Known after 5 minutes of mining, or sooner"),
            None if shown.ended => ("–".into(), "Nobody mined for long enough"),
            None => ("–".into(), "Nobody is mining"),
        }
    }

    /// Three don't fit beside what's left.
    fn is_under(&self, room: Pixels) -> bool {
        let parted = self.is_parted();
        room < size::MINING_NARROW || (parted && room < size::TAB_LABELS)
    }

    fn numbers(&self, narrow: bool, room: Pixels, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = tokens(window, cx);
        let line = || {
            div()
                .min_w_0()
                .truncate()
                .text_size(text::DETAIL)
                .text_color(color(t.text))
        };
        let label = |says: &'static str| line().text_color(color(t.text_secondary)).child(says);
        let strong = color(t.text_strong);
        // The left one has the prices of all of them.
        let short = room < size::TAB_LABELS;
        let warns = self.shown.scan.as_ref().is_some_and(|(_, warns)| *warns);
        let parted = self.is_parted();
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(size::S8)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(size::S4)
                    .children(parted.then(|| swatch(self.left_ink(warns, t))))
                    .child(label("Ore Left")),
            )
            .child(self.prices_link(
                if short && !narrow {
                    Room::Tight
                } else {
                    Room::Enough
                },
                t,
                cx,
            ));
        let shown = &self.shown;
        let left = match &shown.head {
            Some(head) => {
                let share = head.left.unwrap_or(0);
                let parts = self.ring_parts(share, warns, t);
                // Beside the session's, there's room for one more at most.
                let each = head.each.clone().filter(|_| !short || head.time.is_none());
                let small = std::iter::once(head.small.clone()).chain(each);
                let small: Vec<String> = small.filter(|s| !s.is_empty()).collect();
                let small = std::iter::once(small.join(", ")).chain(head.time.clone());
                let small: Vec<String> = small.filter(|s| !s.is_empty()).collect();
                div()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(
                        ring(parts, t)
                            .id("ring")
                            .legend(self.whole(warns, t, []))
                            .text_color(strong)
                            .text_size(text::BODY)
                            .child(format!("{share}%")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(title)
                            .child(
                                div()
                                    .id("ore-left")
                                    .legend(self.whole(warns, t, []))
                                    .flex()
                                    .items_baseline()
                                    .gap(size::S8)
                                    .text_size(text::FIGURE)
                                    .line_height(size::FIGURE_LINE)
                                    .text_color(strong)
                                    .child(div().flex_none().child(head.large.clone()))
                                    .children(head.of.clone().map(|of| {
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(match room < size::MINING_TIGHT {
                                                true => text::BODY,
                                                false => text::HEADER,
                                            })
                                            .text_color(color(t.text_secondary))
                                            .child(of)
                                    })),
                            )
                            .child(line().child(small.join(" · ")))
                            .children(self.scan_says(t)),
                    )
            }
            None => div().child(title).child(
                div()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text))
                    .child(self.not_scanned()),
            ),
        };
        let block = |title, key: Option<Hsla>, large: String, lines: [String; 2]| {
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(size::S4)
                        .children(
                            // Its colour in the ring.
                            key.map(swatch),
                        )
                        .child(label(title)),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(text::HEADER)
                        .text_color(strong)
                        .child(large),
                )
                .children(lines.map(|says| line().child(says)))
        };
        let none = || "–".to_string();
        let mined = shown.mined.as_ref();
        let when = shown.when.clone().unwrap_or_default();
        let when = match narrow && parted {
            true => when.trim_end_matches(" of mining").to_string(),
            false => when,
        };
        let under = self.is_under(room);
        let session = block(
            "Mined",
            parted.then(|| color(t.mine)),
            mined.map_or_else(none, |m| m.large.clone()),
            [mined.map_or(String::new(), |m| m.small.clone()), when],
        );
        let miners = self.how_many();
        let rate = shown.rate.as_ref();
        let (large, small) = match rate {
            Some(Rate { m3, isk: Some(isk) }) => (isk.clone(), m3.clone()),
            Some(Rate { m3, isk: None }) => (m3.clone(), String::new()),
            None => (self.no_pace().0, String::new()),
        };
        let title = match shown.ended {
            true => "Average Pace",
            false => "Pace",
        };
        let pace = block(title, None, large, [small, miners]);
        let pace = pace.id("pace");
        let pace = match rate {
            Some(_) => pace,
            None => pace.tip(self.no_pace().1),
        };
        let others = shown.others.as_ref().filter(|_| parted);
        let others = others.map(|(large, small)| {
            let lines = [small.clone(), String::new()];
            block("By Others", Some(others_ink(t)), large.clone(), lines)
                .id("by-others")
                .tip(OTHERS)
        });
        let edge = color(t.divider);
        let around = || div().flex().gap(size::S12).px(size::S12).py(size::S8);
        match under {
            true => div()
                .flex_none()
                .child(around().child(left.flex_1().min_w_0()))
                .child(
                    around()
                        .border_t_1()
                        .border_color(edge)
                        .child(session)
                        .children(others)
                        .child(pace),
                ),
            false => around()
                .flex_none()
                .items_center()
                .child(left.flex_1().min_w_0())
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .gap(size::S12)
                        .pl(size::S12)
                        .border_l_1()
                        .border_color(edge)
                        .child(session)
                        .children(others)
                        .child(pace),
                ),
        }
    }

    // ---- the tables -------------------------------------------------------

    /// The rows of the ores' table: those that are gone are in one, and under
    /// it if that's open.
    fn ore_rows(&self) -> usize {
        let shown = &self.shown;
        match shown.gone {
            0 => shown.ores.len(),
            _ if self.gone_open => shown.ores.len() + 1,
            gone => shown.ores.len() - gone + 1,
        }
    }

    /// None for the row that opens those that are gone.
    fn ore(&self, row: usize) -> Option<&Ore> {
        let ores = &self.shown.ores;
        let there = ores.len() - self.shown.gone;
        match row {
            row if row < there => ores.get(row),
            row if row == there => None,
            row => ores.get(row - 1),
        }
    }

    /// The row that opens those that are gone, `others`: with what others
    /// mined of them.
    fn gone_row(
        &self,
        row: usize,
        others: bool,
        view: &WeakEntity<Self>,
        t: Tokens,
    ) -> Option<Div> {
        let there = self.shown.ores.len() - self.shown.gone;
        let gone = self
            .shown
            .ores
            .get(there..)
            .filter(|gone| !gone.is_empty())?;
        if row != there {
            return None;
        }
        let says = match gone.len() {
            1 => "1 ore is gone".to_string(),
            n => format!("{n} ores are gone"),
        };
        let names: Vec<&str> = gone.iter().map(|ore| ore.name).collect();
        let took: f64 = gone.iter().map(|ore| ore.others).sum();
        let view = view.clone();
        let toggle = move |cx: &mut App| {
            let _ = view.update(cx, |v, cx| {
                v.gone_open = !v.gone_open;
                cx.notify();
            });
        };
        let line = toggle.clone();
        let caret = Link::to("gone", says.clone(), toggle)
            .ink(color(t.text_secondary))
            .open(self.gone_open)
            .in_row();
        let names = (!self.gone_open).then(|| Truncated::new("gone-names", names.join(", ")));
        Some(
            div().size_full().child(
                div()
                    .id("gone-row")
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .size_full()
                    .px(size::S8)
                    .group(ROW)
                    .bg(color(t.surface_sunken))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(t.hover)))
                    .active(|s| s.bg(color(t.pressed)))
                    .on_click(move |_, _, cx| line(cx))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_center()
                            .w(size::ROW_PICTURE)
                            .child(caret),
                    )
                    .child(div().flex_none().child(says))
                    .child(
                        on_row(div().id("gone-names-in"), color(t.text_secondary), false, t)
                            .flex_1()
                            .min_w_0()
                            .children(names),
                    )
                    .children((others && took > 0.).then(|| {
                        let says = on_row(div().id("gone-took"), color(t.others), false, t);
                        says.flex_none().child(short(took))
                    })),
            ),
        )
    }

    /// What's looked at, asked for where it isn't there yet.
    fn pictures(&self, window: &Window, cx: &mut Context<Self>) -> Pictures {
        let side = (f32::from(size::ROW_PICTURE) * window.scale_factor()).round() as u32;
        let crew = self.shared.crew.read(cx);
        let known = self.shared.pilots.read(cx);
        let (mut there, mut wanted) = (Pictures::default(), Vec::new());
        let mut picture = |picture| {
            wanted.push((picture, side));
            match known.drawn(picture, side) {
                Drawn::There(drawn) => Some(drawn),
                Drawn::Nothing | Drawn::Waiting => None,
            }
        };
        let full = self.shown.full.iter().flat_map(|full| &full.ores);
        let ores = self.shown.ores.iter().map(|ore| ore.id);
        let sites = self.shown.sites.iter().flat_map(SitesShown::ores);
        let sites: HashSet<u32> = sites.collect();
        for id in ores.chain(full.map(|ore| ore.id)).chain(sites) {
            if let Some(drawn) = picture(Picture::Ore(id)) {
                there.ores.insert(id, drawn);
            }
        }
        for miner in &self.shown.miners {
            let open = self.open.contains(&miner.of.name);
            let hold = miner.hold.iter().filter(|_| open);
            for (id, _) in hold.flat_map(|h| &h.stacks) {
                if let Some(drawn) = picture(Picture::Ore(*id)) {
                    there.ores.insert(*id, drawn);
                }
            }
            let id = crew.id_of(&miner.of.name);
            if let Some(drawn) = id.and_then(|id| picture(Picture::Pilot(id))) {
                there.faces.insert(miner.of.name.clone(), drawn);
            }
        }
        if let Some(missing) = known.missing_pictures(Viewer::Mining, wanted) {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(Viewer::Mining, missing, cx)));
        }
        there
    }

    fn ores(
        &self,
        room: Pixels,
        page: Option<Page>,
        pictures: &Arc<Pictures>,
        cx: &mut Context<Self>,
    ) -> Table {
        let is_full = self
            .shown
            .head
            .as_ref()
            .is_some_and(|head| head.of.is_some());
        let columns = ore_columns(room, self.shown.others.is_some(), is_full);
        let others = columns.iter().any(|(c, _)| *c == OreColumn::Others);
        let sort = self.shared.config(cx).mining.ores;
        let parted = self.is_parted();
        let sorted = columns.iter().position(|(c, _)| *c == sort.by);
        let drawn = columns.iter().map(|&(column, wide)| {
            let title = TableColumn::new(column.title(), wide).tip(column.help());
            match column.is_number() {
                true => title.right(),
                false => title.grow(),
            }
        });
        let (view, bars, inside) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let (shared, still) = (self.shared.clone(), cx.weak_entity());
        let about = cx.weak_entity();
        let pictures = pictures.clone();
        let picked = columns.clone();
        let (starts, scroll) = (starts(&columns, room), self.ore_scroll.clone());
        Table::new(
            "ores",
            drawn.collect(),
            self.ore_rows(),
            &self.ore_scroll,
            move |row, i, window, cx| {
                let t = tokens(window, cx);
                let there = view.upgrade();
                let there = there.as_ref().map(|v| v.read(cx));
                let Some(ore) = there.and_then(|v| v.ore(row)) else {
                    return TableCell::Empty;
                };
                let says = ore.says(columns[i].0);
                // Only in a full site is it said what's gone.
                let gone = is_full && ore.is_gone();
                // Only `text` is read there.
                let [left, mine] = ore.bar(parted);
                let lit = scroll.is_lit(row) || left + mine > starts[i];
                match columns[i].0 {
                    OreColumn::Ore => {
                        let rock = rock(pictures.ores.get(&ore.id), ore.name, gone, t);
                        let named = named(("ore", row), rock, says);
                        TableCell::Element(match gone {
                            true => on_row(
                                div().id(("gone-ore", row)).w_full(),
                                color(t.text_secondary),
                                scroll.is_lit(row),
                                t,
                            )
                            .child(named)
                            .into_any_element(),
                            false => named,
                        })
                    }
                    column @ (OreColumn::Others | OreColumn::Mined) if parted && says != "–" => {
                        let ink = match column {
                            OreColumn::Mined => t.mine,
                            _ => t.others,
                        };
                        let place = div().id((column.title(), row));
                        let says = on_row(place, color(ink), lit, t).child(says);
                        TableCell::Element(says.into_any_element())
                    }
                    _ if gone && says != "–" => TableCell::Secondary(says.into()),
                    column => {
                        let why = (says == "–").then(|| ore.why(column));
                        number((column.title(), row), says, why, lit, t)
                    }
                }
            },
        )
        .row_height(size::PICTURE_ROW)
        .within(page)
        .bar(move |row, cx| {
            let view = bars.upgrade();
            let ore = view.as_ref().and_then(|v| v.read(cx).ore(row));
            ore.map_or([0.; 2], |ore| ore.bar(parted))
        })
        .about(move |row, t, cx| {
            let view = about.upgrade()?;
            let ore = view.read(cx).ore(row)?;
            // Without others' part the bar has none of the player's either.
            let mine = parted.then(|| color(t.mine));
            let inks = [Some(color(t.primary)), mine, Some(others_ink(t))];
            let parts = inks.into_iter().zip(ore.parts());
            let parts: Vec<_> = parts.filter_map(|(ink, says)| Some((ink, says?))).collect();
            (!parts.is_empty()).then(|| Legend::new(ore.name, parts))
        })
        .whole(move |row, window, cx| {
            let t = tokens(window, cx);
            let line = inside.upgrade()?;
            let line = line.read(cx).gone_row(row, others, &inside, t)?;
            Some(line.into_any_element())
        })
        .sorted(sorted.map(|i| (i, sort.largest_first)))
        .on_sort(move |i, _, cx| {
            let by = picked[i].0;
            shared.edit(cx, move |c| c.mining.ores = c.mining.ores.picked(by));
        })
        .on_hover(move |over, _, cx| {
            let _ = still.update(cx, |v, cx| v.hold_still(0, over, cx));
        })
    }

    fn miners(
        &self,
        room: Pixels,
        page: Option<Page>,
        pictures: &Arc<Pictures>,
        cx: &mut Context<Self>,
    ) -> Table {
        let (ended, holds) = (self.shown.ended, self.shown.holds);
        let columns = miner_columns(room, holds);
        let sort = self.shared.config(cx).mining.miners;
        let sorted = columns.iter().position(|(c, _)| *c == sort.by);
        let drawn = columns.iter().map(|&(column, wide)| {
            let help = match column {
                MinerColumn::Pace | MinerColumn::Isk if ended => {
                    "On average, from their first ore of the session to the last"
                }
                _ => column.help(),
            };
            let title = TableColumn::new(column.title(), wide).tip(help);
            match column {
                MinerColumn::Pilot => title.grow(),
                MinerColumn::Ship | MinerColumn::Hold => title,
                _ => title.right(),
            }
        });
        let view = cx.weak_entity();
        let (shared, still) = (self.shared.clone(), cx.weak_entity());
        let (inside, select, open) = (view.clone(), view.clone(), view.clone());
        let (menu, clear) = (view.clone(), view.clone());
        let (rocks, narrow) = (pictures.clone(), room < size::MINING_NARROW);
        let pictures = pictures.clone();
        let picked = columns.clone();
        Table::new(
            "miners",
            drawn.collect(),
            self.lines.len(),
            &self.miner_scroll,
            move |row, i, window, cx| {
                let t = tokens(window, cx);
                let there = view.upgrade();
                let there = there.as_ref().map(|v| v.read(cx));
                let Some(miner) = there.and_then(|v| v.miner(row)) else {
                    return TableCell::Empty;
                };
                let says = miner.says(columns[i].0);
                let chosen = there.is_some_and(|v| v.selected.as_ref() == Some(&miner.of.name));
                match columns[i].0 {
                    MinerColumn::Pilot => {
                        let face = face(pictures.faces.get(&miner.of.name), miner, t);
                        let open = there.is_some_and(|v| v.open.contains(&miner.of.name));
                        // Only the ships' holds as they are now are known.
                        let face = match holds {
                            true => caret(row, &miner.of.name, open, view.clone(), t).child(face),
                            false => face,
                        };
                        TableCell::Element(named(("miner", row), face, says))
                    }
                    MinerColumn::Hold => {
                        let who = &miner.of.name;
                        let clear = clear_mark(row, who, chosen, view.clone(), t);
                        let hold = div()
                            .flex()
                            .items_center()
                            .gap(size::S4)
                            .size_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .child(hold(miner, says, chosen, t)),
                            )
                            .child(clear);
                        TableCell::Element(hold.into_any_element())
                    }
                    column => {
                        let why = miner.why(column, ended);
                        number((column.title(), row), says, why, chosen, t)
                    }
                }
            },
        )
        .row_height(size::PICTURE_ROW)
        .within(page)
        .sorted(sorted.map(|i| (i, sort.largest_first)))
        .on_sort(move |i, _, cx| {
            let by = picked[i].0;
            shared.edit(cx, move |c| c.mining.miners = c.mining.miners.picked(by));
        })
        .whole(move |row, window, cx| {
            let view = inside.upgrade()?;
            let drawn = view
                .read(cx)
                .detail(row, &rocks, &inside, narrow, window, cx);
            drawn
        })
        .selected(self.lines.iter().position(|line| match line {
            Line::Miner(i) => Some(&self.shown.miners[*i].of.name) == self.selected.as_ref(),
            _ => false,
        }))
        .on_select(move |row, _, cx| {
            let _ = select.update(cx, |v, cx| {
                v.selected = v.picked(row);
                cx.notify();
            });
        })
        .on_open(move |row, window, cx| {
            let _ = open.update(cx, |v, cx| {
                let who = v.miner(row).filter(|_| v.shown.holds);
                if let Some(who) = who.map(|m| m.of.name.clone()) {
                    v.toggle(&who, window, cx);
                }
            });
        })
        .corner(self.clear_all(room < size::MINING_CLEARS))
        .on_menu(move |row, at, by_key, window, cx| {
            let _ = menu.update(cx, |v, cx| v.hold_menu(row, at, by_key, window, cx));
        })
        .on_remove(move |row, _, cx| {
            let _ = clear.update(cx, |v, cx| v.clear_row(row, cx));
        })
        .on_hover(move |over, _, cx| {
            let _ = still.update(cx, |v, cx| v.hold_still(1, over, cx));
        })
    }
}

/// What was just done to a hold, whether it's a problem, and can be undone.
fn said_of_hold(crew: &Crew) -> Option<(String, bool, bool)> {
    let (said, undo) = crew.hold_said()?;
    Some((said.says.clone(), said.is_problem, undo))
}

fn which_of(mining: &Mining) -> Option<usize> {
    mining.asking.as_ref().map(|scan| scan.sites.len())
}

fn asks_whose(crew: &Crew) -> Option<String> {
    let m3 = short(volume(crew.asking.as_ref()?));
    Some(format!("Whose {m3} m³ of ore is this?"))
}

/// Those there were stay where they were, and new ones come after them.
fn stay<T>(all: &mut [T], place: impl Fn(&T) -> Option<usize>) {
    all.sort_by_key(|one| place(one).unwrap_or(usize::MAX));
}

/// "18:04", EVE time.
fn clock(at: i64) -> String {
    let minutes = at.rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn capital(says: &str) -> String {
    let mut letters = says.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// The most important first: those there's room for, in their places.
fn that_fit<C: Copy + PartialEq>(
    room: Pixels,
    order: &[C],
    all: &[(C, Pixels)],
) -> Vec<(C, Pixels)> {
    let mut left = room - size::SCROLLBAR;
    let mut fit = Vec::new();
    for column in order {
        let wide = all.iter().find(|(c, _)| c == column).map(|(_, w)| *w);
        let Some(wide) = wide.filter(|w| *w <= left) else {
            break;
        };
        left -= wide;
        fit.push(*column);
    }
    all.iter()
        .filter(|(c, _)| fit.contains(c))
        .copied()
        .collect()
}

/// Where each column begins in a row, as a share of it.
fn starts<C>(columns: &[(C, Pixels)], room: Pixels) -> Vec<f32> {
    let all = columns.iter().fold(size::SCROLLBAR, |sum, (_, w)| sum + *w);
    let room = room.max(all);
    let mut end = room - size::SCROLLBAR;
    let from_right = columns.iter().rev().map(|(_, wide)| {
        end -= *wide;
        end / room
    });
    let mut starts: Vec<f32> = from_right.collect();
    starts.reverse();
    starts
}

/// `others`: whether it's known what they mined, `full`: and what a full site
/// has. Then an ore's share says the most.
fn ore_columns(room: Pixels, others: bool, full: bool) -> Vec<(OreColumn, Pixels)> {
    use OreColumn::*;
    let order: &[OreColumn] = match others {
        true if full => &[Ore, Isk, Each, Left, Share, Mined, Others],
        true => &[Ore, Isk, Each, Left, Others, Mined, Share],
        false => &[Ore, Isk, Each, Left, Mined, Share],
    };
    that_fit(
        room,
        order,
        &[
            (Ore, size::MINING_NAME),
            (Isk, size::MINING_AMOUNT),
            (Each, size::MINING_EACH),
            (Left, size::MINING_AMOUNT),
            (Share, size::MINING_SHARE),
            (Mined, size::MINING_AMOUNT),
            (Others, size::MINING_AMOUNT),
        ],
    )
}

/// Without `holds`, what the ships are now isn't in it.
fn miner_columns(room: Pixels, holds: bool) -> Vec<(MinerColumn, Pixels)> {
    use MinerColumn::*;
    if !holds {
        let all = [
            (Pilot, size::MINING_NAME),
            (Isk, size::MINING_PACE),
            (Pace, size::MINING_PACE),
            (Mined, size::MINING_PACE),
        ];
        return that_fit(room, &[Pilot, Mined, Isk, Pace], &all);
    }
    let hold = match room < size::MINING_CLEARS {
        true => size::MINING_HOLD_NARROW,
        false => size::MINING_HOLD,
    };
    that_fit(
        room,
        &[Pilot, Hold, Pace, Room, Isk, Mined, Ship],
        &[
            (Pilot, size::MINING_NAME),
            (Ship, size::MINING_SHIP),
            (Isk, size::MINING_PACE),
            (Pace, size::MINING_PACE),
            (Mined, size::MINING_PACE),
            (Room, size::MINING_ROOM),
            (Hold, hold),
        ],
    )
}

/// Those that are there.
#[derive(Default)]
struct Pictures {
    ores: HashMap<u32, Arc<RenderImage>>,
    faces: HashMap<String, Arc<RenderImage>>,
}

/// `ink` is too faint to read on a row that's lit up, as chosen or under the
/// pointer: it's as the rest of the row there.
/// Only what has an ID is told of the pointer before its text is laid out.
fn on_row<E: StatefulInteractiveElement + Styled>(d: E, ink: Hsla, chosen: bool, t: Tokens) -> E {
    match chosen {
        true => d.text_color(color(t.text)),
        false => (d.text_color(ink)).group_hover(ROW, |s| s.text_color(color(t.text))),
    }
}

/// How much there is for the link to the prices.
#[derive(Clone, Copy)]
enum Room {
    Enough,
    /// Beside a title: "Prices: Compressed", if there's nothing more to it.
    Tight,
    /// Beside two numbers: "Compressed".
    Least,
}

/// A number, and in a tooltip `why` it's none or not sure.
fn number(
    id: (&'static str, usize),
    says: String,
    why: Option<&'static str>,
    chosen: bool,
    t: Tokens,
) -> TableCell {
    let Some(why) = why else {
        return TableCell::Text(says.into());
    };
    let is_none = says == "–" || says.starts_with("in ");
    let says = div()
        .id(id)
        .when(is_none, |d| on_row(d, color(t.text_secondary), chosen, t))
        .child(says)
        .tip(why);
    TableCell::Element(says.into_any_element())
}

/// What others mined is gone: quieter in the ring than its number.
fn others_ink(t: Tokens) -> Hsla {
    color(t.others).opacity(0.5)
}

/// A name after its picture.
fn named(id: (&'static str, usize), picture: Div, says: String) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(size::S8)
        .w_full()
        .min_w_0()
        .child(picture)
        .child(div().flex_1().min_w_0().child(Truncated::new(id, says)))
        .into_any_element()
}

/// An ore's picture, with its grade in the corner. Dimmed if it's `gone`.
fn rock(picture: Option<&Arc<RenderImage>>, name: &str, gone: bool, t: Tokens) -> Div {
    let side = size::ROW_PICTURE;
    let badge = grade(name).map(|grade| {
        div()
            .absolute()
            .right(-size::S2)
            .bottom(-size::S2)
            .px(size::S2)
            .border_1()
            .border_color(color(t.text_secondary))
            .bg(color(t.surface))
            .text_size(text::BADGE)
            .line_height(size::BADGE_LINE)
            .font_weight(FontWeight::BOLD)
            .text_color(color(t.text_strong))
            .child(grade)
    });
    div()
        .relative()
        .flex_none()
        .size(side)
        .children(picture.map(|p| {
            let picture = img(p.clone()).size(side).grayscale(gone);
            picture.when(gone, |d| d.opacity(GONE))
        }))
        .children(badge)
}

/// How a miner does, by the colour it's in.
fn ink(miner: &Miner, t: Tokens) -> Hsla {
    let of = &miner.of;
    match () {
        () if of.full || of.nearly_full => color(t.act_on),
        () if of.is_mining => color(t.positive),
        () => color(t.border_field),
    }
}

/// A round portrait in a ring that says how they do.
fn face(picture: Option<&Arc<RenderImage>>, miner: &Miner, t: Tokens) -> Div {
    ringed_face(picture.cloned(), ink(miner, t), t)
}

/// How full a hold is: a bar and how much, or the one thing to act on.
fn hold(miner: &Miner, says: String, chosen: bool, t: Tokens) -> AnyElement {
    if miner.of.full {
        return div()
            .px(size::S4)
            .bg(color(t.act_on))
            .text_color(color(t.act_on_ink))
            .child(says)
            .into_any_element();
    }
    let near = miner.of.nearly_full;
    let Some(share) = miner.share() else {
        let dash = div()
            .id(SharedString::from(format!("hold-{}", miner.of.name)))
            .child(says);
        let dash = on_row(dash, color(t.text_secondary), chosen, t);
        let why = miner.why(MinerColumn::Hold, false);
        return dash.tip(why.unwrap_or_default()).into_any_element();
    };
    let ink = match near {
        true => color(t.act_on),
        false => color(t.primary),
    };
    div()
        .id(SharedString::from(format!("hold-{}", miner.of.name)))
        .flex()
        .items_center()
        .gap(size::S8)
        .size_full()
        .child(meter(share as f32, ink, t))
        .child(
            div()
                .id(SharedString::from(format!("hold-says-{}", miner.of.name)))
                .flex_none()
                .w(size::MINING_HOLD_SAYS)
                .when(near, |d| on_row(d, ink, chosen, t))
                .child(says),
        )
        .map(|d| match miner.why(MinerColumn::Hold, false) {
            Some(why) => d.tip(why),
            None if near => d.tip(format!("{}% full", (share * 100.).round() as u32)),
            None => d,
        })
        .into_any_element()
}

impl Render for MiningWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.lines = self.list();
        // Only a window makes its fields.
        self.sync_prices(window, cx);
        let t = tokens(window, cx);
        let room = content_size(window);
        let narrow = room.width < size::MINING_NARROW;
        let problem = self.state.read(cx).problem;
        let shown = &self.shown;
        let nothing = shown.ores.is_empty() && shown.miners.is_empty();
        let edge = color(t.divider);
        let full = self.shown.full.clone();
        // What's to say or to ask goes with the numbers where all scrolls.
        let lines = div()
            .relative()
            .flex_none()
            .children(self.holds_line(narrow, window, cx))
            .children(self.unloaded_line(window, cx))
            .children(self.which_line(room.width < size::TAB_LABELS, window, cx))
            .children(self.site_line(room.width, window, cx))
            .children(problem.map(|says| {
                div()
                    .px(size::S12)
                    .pb(size::S4)
                    .child(Note::new(says, Tone::Negative))
            }))
            .child(self.low.lines(cx));
        let line = || div().flex_none().h(size::LINE).bg(edge);
        let mut as_one = false;
        let body = if self.shown.sites.is_some() {
            let sites = self.sites(room.width, room.height, window, cx);
            let sites = div().flex_1().min_h_0().child(sites);
            let page = div().flex().flex_col().h_full();
            page.child(lines).child(line()).child(sites)
        } else if let Some(full) = full {
            let full = self.full(&full, room.width, window, cx);
            let full = div().flex_1().min_h_0().child(full);
            let page = div().flex().flex_col().h_full();
            page.child(lines).child(line()).child(full)
        } else if nothing {
            let waits = "It begins by itself, when one of your characters mines or you copy a \
                         survey scan.";
            let empty = div().flex_1().min_h_0();
            let empty = empty.child(middle("Nobody Is Mining", [waits, HOW], window, cx));
            let page = div().flex().flex_col().h_full();
            page.child(lines).child(line()).child(empty)
        } else {
            let wide = room.width >= size::MINING_WIDE;
            let halves = wide && !self.shown.ores.is_empty();
            // Beside the line between them, there's as much room as at the edges.
            let each = match halves {
                true => room.width / 2. - size::S12,
                false => room.width,
            };
            let (ores, miners) = (self.ore_rows(), self.lines.len().max(1));
            let rows = match ores {
                0 => vec![miners],
                _ => vec![ores, miners],
            };
            let under = self.is_under(room.width);
            let fit = (self.low).fit(room.height, under, narrow, &rows, halves);
            as_one = fit.as_one;
            let page = |over: Pixels| {
                let (scroll, top) = (self.low.page.clone(), self.low.tables_at(narrow) + over);
                as_one.then_some(Page { scroll, top })
            };
            let above = match halves || ores == 0 {
                true => Pixels::ZERO,
                false => high(ores),
            };
            let pictures = Arc::new(self.pictures(window, cx));
            let ores = self.ores(each, page(Pixels::ZERO), &pictures, cx);
            let miners = match self.shown.miners.is_empty() {
                true => div()
                    .p(size::S12)
                    .child(Note::new("Nobody is mining yet.", Tone::Secondary))
                    .into_any_element(),
                false => self
                    .miners(each, page(above), &pictures, cx)
                    .into_any_element(),
            };
            // As high as its rows where all scrolls, and otherwise between
            // that and a few.
            let part = |table: AnyElement, rows: usize| {
                let part = div().w_full().child(table);
                match as_one {
                    true => part.flex_none(),
                    false => part
                        .flex_shrink(1.)
                        .flex_basis(high(rows))
                        .min_h(least(rows)),
                }
            };
            let tables = match wide {
                // The holds alone, in one that just began.
                _ if self.shown.ores.is_empty() => {
                    let miners = part(miners, rows[0]).flex_grow(1.);
                    div().flex().flex_col().child(miners)
                }
                true => div()
                    .flex()
                    // Halves, whatever is beside the line.
                    .child(div().w_1_2().min_w_0().pr(size::S12).child(ores))
                    .child(
                        div()
                            .w_1_2()
                            .min_w_0()
                            // Its cells have the rest of the room in them.
                            .pl(size::S4)
                            .border_l_1()
                            .border_color(edge)
                            .child(miners),
                    ),
                // They share the room by what they need.
                false => div()
                    .flex()
                    .flex_col()
                    .child(part(ores.into_any_element(), rows[0]))
                    .child(
                        part(miners, rows[1])
                            .flex_grow(1.)
                            .border_t_1()
                            .border_color(edge),
                    ),
            };
            let numbers = match fit.low {
                true => self.low_numbers(narrow, window, cx),
                false => (self.numbers(narrow, room.width, window, cx)).into_any_element(),
            };
            // An old scan is still said.
            let warns = self.shown.scan.as_ref().is_some_and(|(_, warns)| *warns);
            let scan = self.scan_says(t).filter(|_| fit.low && warns);
            let scan = scan.map(|says| {
                let line = div().flex_none().px(size::S12).pb(size::S4);
                line.h(size::MINING_SCAN).child(says)
            });
            let prices = self.prices.as_ref().map(|(_, form)| {
                div()
                    .flex_none()
                    .px(size::S12)
                    .py(size::S4)
                    .border_t_1()
                    .border_color(edge)
                    .child(form.clone())
            });
            let over = div()
                .relative()
                .flex_none()
                .children(prices)
                .children(scan)
                .child(self.low.prices(cx));
            div()
                .flex()
                .flex_col()
                .when(!as_one, |d| d.h_full())
                .child(lines.when(as_one, |d| d.pr(size::SCROLLBAR)))
                .child(line())
                .child(
                    // Beside the page's bar.
                    div()
                        .flex_none()
                        .when(as_one, |d| d.pr(size::SCROLLBAR))
                        .child(numbers),
                )
                .child(over)
                .child(
                    tables
                        .border_t_1()
                        .border_color(edge)
                        .map(|d| match as_one {
                            true => d.flex_none(),
                            false => d.flex_1().min_h_0(),
                        }),
                )
        };
        let page = div()
            .id("mining-page")
            .size_full()
            .track_scroll(&self.low.page)
            .map(|d| match as_one {
                true => d.overflow_y_scroll(),
                false => d.overflow_hidden(),
            })
            .child(body);
        let bar = as_one.then(|| always_there("mining-down", &self.low.page));
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let keys = &ev.keystroke;
                let typing = window.context_stack().iter().any(|c| c.contains("Input"));
                if keys.modifiers.secondary(cx) && keys.key == "v" && !typing {
                    cx.stop_propagation();
                    this.paste(this.selected.clone(), cx);
                }
            }))
            .child(self.top(room.width < size::TAB_LABELS, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(page)
                    .children(bar)
                    .child(self.low.body(cx)),
            )
            .child(self.menu.clone())
    }
}
