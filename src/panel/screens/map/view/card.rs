//! The card of the system picked (docs/design.md, Map): its intel as its
//! popup has it, what else is known of it, and where to go from it. It's
//! beside its system, and goes along when the map moves.

use std::rc::Rc;

use gpui::{
    div, img, prelude::*, px, AnyElement, Context, Div, ElementId, MouseButton, MouseDownEvent,
    Role, Stateful, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::menu::From;
use super::MapView;
use crate::alerts::kind;
use crate::eve_data::{self, types::Types};
use crate::intel::popup::{Most, Popup};
use crate::intel::positions::now;
use crate::intel::state::{Dated, Replaced};
use crate::map::chart::Kind;
use crate::map::colors::{Mode, CONTESTED};
use crate::map::mining;
use crate::map::popup::{contains, make_room, overlaps, place, Area, Room, Side, Spot, XY};
use crate::mining::book::{Now, Site};
use crate::mining::full::{amount, each_m3, each_there, families, from, ores, source, up_to};
use crate::mining::price::{Priced, Prices, Terms};
use crate::mining::time::span;
use crate::mining::words::short;
use crate::panel::kit::{
    frame, icons, square, Button, ButtonRow, HelpIcon, Link, Tip as _, Truncated,
};
use crate::panel::pilots::Drawn;
use crate::panel::screens::intel_card;
use crate::panel::screens::map::canvas::Shown;
use crate::panel::screens::map::own::{self, Own};
use crate::panel::screens::map::popup::{self, rule, RULE};
use crate::panel::screens::map::{canvas, Map, Tab};
use crate::panel::screens::site_sources::{self, Mark, Sources};
use crate::panel::screens::{fight, tackled};
use crate::panel::theme::{color, size, text, GONE};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::scanner::thousands;
use crate::sovereignty::timer::{clock, left, Timer};

/// The most sites to mine in the card: a website could list any number.
const SITES: usize = 40;
const IN_CARD: Most = Most {
    pilots: 20,
    ships: 10,
    lost: 5,
};
/// The most rows of intel to see at once, and the fewest where there's
/// little room: the rest is scrolled to.
const ROWS: usize = 12;
const FEW_ROWS: usize = 3;
/// The same of sites, in pixels.
const FEW_SITES: f32 = 96.0;
/// The room for the caret of a site's row.
const CARET: gpui::Pixels = size::S16;
/// And for the scrollbar over their right end, also without one: nothing
/// moves when it comes.
const ASIDE: gpui::Pixels = size::S16;

/// What's known of a system: words for it, its icon on the map, and what.
type Fact = (&'static str, Option<Own>, String);

/// The facts a filter of the map counts.
const JUMPS: &str = "Jumps, Last Hour";
const SHIPS: &str = "Ships Destroyed";
const PODS: &str = "Pods Destroyed";
const NPCS: &str = "NPC Kills";

/// All the intel of the system picked: what's there now, and what was.
pub(super) struct Details {
    pub now: Popup,
    pub earlier: Option<Earlier>,
    /// Somebody watches the system: its card says who, at the right.
    pub watched: bool,
}

/// What newer reports replaced, or was said to be clear.
pub(super) struct Earlier {
    pub popup: Popup,
    /// When the last of it went, and whether a clear did that.
    pub time: i64,
    pub cleared: bool,
}

impl Details {
    /// As wide as its popup, narrower when no pilot is named nor anybody
    /// watches: also what was there before.
    pub fn width(&self) -> gpui::Pixels {
        let earlier = self.earlier.as_ref().map(|e| popup::width(&e.popup, false));
        popup::width(&self.now, self.watched).max(earlier.unwrap_or_default())
    }

    /// How many rows: what was there before has one more that says so.
    fn rows(&self) -> usize {
        let earlier = self.earlier.as_ref().map_or(0, |e| 1 + e.popup.rows.len());
        self.now.rows.len() + earlier
    }
}

/// What was in a system before what's `found` there now: what newer
/// reports `replaced`, and what was said to be clear. None if nothing.
pub(super) fn earlier<'a>(
    found: &[Dated],
    replaced: &[Replaced],
    types: &Types,
    who: &crate::standings::Standings,
    stats: impl Fn(u64) -> Option<&'a crate::pilots::stats::Stats>,
) -> Option<Earlier> {
    let cleared = found.iter().filter_map(|d| Some((d, d.cleared?, true)));
    let replaced = replaced.iter().map(|r| (&r.dated, r.time, false));
    let all: Vec<(&Dated, i64, bool)> = replaced.chain(cleared).collect();
    let &(_, time, cleared) = all.iter().max_by_key(|(_, time, _)| *time)?;
    // As it was, before it went.
    let was: Vec<Dated> = (all.into_iter())
        .map(|(dated, ..)| Dated {
            cleared: None,
            cleared_by: None,
            ..dated.clone()
        })
        .collect();
    let popup = Popup::new(&was, IN_CARD, types, who, stats);
    Some(Earlier {
        popup,
        time,
        cleared,
    })
}

/// Where the card is, from the map's corner.
#[derive(Clone, Copy)]
pub(super) struct Card {
    pub system: usize,
    pub area: Area,
    /// None in a corner, as there's no room by its system.
    spot: Option<Spot>,
    /// How much higher it is for what's known of the site that's open.
    more: f32,
}

/// What it has to find room in.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct In {
    listing: bool,
    size: XY,
    kind: Kind,
}

fn rows_high(rows: usize) -> f32 {
    rows as f32 * f32::from(size::POPUP_ROW)
}

/// What the ISK per m³ of an ore are, `asked` or the `other` one's.
fn price_help(ore: &str, asked: Priced, other: bool, over: &str) -> String {
    let each = format!("{over}, for each m³ of ore as it's mined");
    match (asked, other) {
        (Priced::Compressed, false) => format!(
            "EVE's average price of Compressed {ore} {each}: raw ore is hardly traded. It isn't \
             what a buyer pays."
        ),
        (Priced::Compressed, true) => {
            format!("EVE has no average price for Compressed {ore}: this is the raw ore's, {each}.")
        }
        (Priced::Raw, false) => {
            format!("EVE's average price of {ore} {each}. It isn't what a buyer pays.")
        }
        (Priced::Raw, true) => {
            format!("EVE has no average price for {ore}: this is Compressed {ore}'s, {each}.")
        }
    }
}

/// How high so many sites are, a row each.
fn sites_high(sites: usize) -> f32 {
    rows_high(sites.min(SITES) + usize::from(sites > SITES))
}

/// And what's known of one, under its row: what a full one holds, all of it,
/// by ore; or else two lines for each ore and one for each mineral. Then how
/// long it takes to come back and the upgrade it's from, if that's known, and
/// a line for each who told of it.
fn site_high(site: &Site) -> f32 {
    let sites = eve_data::sites();
    let named = site.ores.iter();
    let ores: usize = match &site.holds {
        Some(full) => 1 + usize::from(source(full).is_some()) + ores(full).len(),
        None => named
            .map(|id| eve_data::contents().mined_for(*id))
            .map(|id| if sites.is_mineral(id) { 1 } else { 2 })
            .sum(),
    };
    let missing = matches!(site.now, Now::Missing(_));
    let said = site.words.len() + usize::from(missing);
    let known = usize::from(site.respawn.is_some()) + usize::from(site.upgrade.is_some());
    let lines = ores + known + said;
    lines as f32 * f32::from(size::MAP_FACT) + f32::from(size::S4)
}

/// A site of a system: its name, and which of those so called.
pub(super) type SiteKey = (String, usize);

fn site_key(sites: &[Site], i: usize) -> SiteKey {
    let name = &sites[i].name;
    let before = sites[..i].iter().filter(|s| s.name == *name).count();
    (name.clone(), before)
}

/// The same as [`mining::state`], alone on its line.
pub(super) fn state(site: &Site, now: i64) -> String {
    mining::capital(&mining::state(site, now))
}

/// What was there before, after what's there now: a line that says when
/// it went, and its rows in `text-secondary`, as what's gone in Intel.
/// Whether one of them has the keyboard's focus.
fn earlier_rows(
    earlier: &Earlier,
    system: usize,
    look: &intel_card::Look,
    window: &mut Window,
    cx: &mut gpui::App,
) -> (AnyElement, bool) {
    let t = look.t;
    let gone = Tokens {
        text_strong: t.text_secondary,
        ..*t
    };
    let look = intel_card::Look { t: &gone, ..*look };
    // A pilot there now and before has a row of each.
    let (rows, focused) = window.with_id("earlier", |window| {
        intel_card::rows(&earlier.popup, system, &look, window, cx)
    });
    let how = match earlier.cleared {
        true => "reported clear",
        false => "replaced",
    };
    let when = format!("{how} {} ago", intel_card::age(look.now - earlier.time));
    let said = intel_card::line()
        .justify_between()
        .child("Earlier")
        .child(when);
    let rows = div()
        .id("earlier")
        .flex()
        .flex_col()
        .flex_none()
        .text_color(color(t.text_secondary))
        .child(said)
        .children(rows);
    (rows.into_any_element(), focused.is_some())
}

/// A part of the card, after a line.
fn ruled(part: Div, t: &Tokens) -> [Div; 2] {
    [rule(t), part]
}

impl MapView {
    /// All the intel of the system picked.
    pub(super) fn details(&self, window: &Window, cx: &gpui::App) -> Option<(usize, Rc<Details>)> {
        let map = self.state.read(cx);
        let picked = map.picked?;
        let found = map.known.get(&picked).map_or(&[][..], Vec::as_slice);
        if found.is_empty() && !map.eyes.contains_key(&picked) {
            return None;
        }
        let keys = window.last_input_was_keyboard();
        let held = self.over_card || (keys && self.card_focus.contains_focused(window, cx));
        let before = self.details.as_ref().filter(|(s, _)| held && *s == picked);
        Some(before.cloned().unwrap_or_else(|| {
            let known = map.shared.pilots.read(cx);
            let stats = |id| known.stats(id);
            let types = crate::eve_data::types();
            let who = map.shared.standings.read(cx).known();
            let mut now = Popup::new(found, IN_CARD, types, &who, stats);
            // The watchers' too.
            now.hint(&map.shared.sources.read(cx).flown);
            let intel = map.shared.intel.read(cx);
            // It has a line of its own.
            if intel.wormhole(picked).is_some() {
                now.rows.retain(|row| row.what != popup::WORMHOLE_ROW);
            }
            let replaced = intel.earlier.get(&picked).map_or(&[][..], Vec::as_slice);
            // What's gone isn't told what it flies, as in Intel.
            let earlier = earlier(found, replaced, types, &who, stats);
            let watched = map.eyes.contains_key(&picked);
            let details = Details {
                now,
                earlier,
                watched,
            };
            (picked, Rc::new(details))
        }))
    }

    /// What's known of a system besides its intel: words for it, and what.
    fn facts(&self, system: usize, cx: &gpui::App) -> Vec<Fact> {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let mut facts = Vec::new();
        if let Some(region) = map.data.region(s.region) {
            facts.push(("Region", region.name.clone()));
        }
        if let Some(home) = map.home.filter(|&h| h != system && map.is_on_map(h)) {
            let far = map.data.systems[home].light_years(s);
            facts.push(("Distance", format!("{far:.2} ly")));
        }
        if let Some(activity) = &map.status.activity {
            let a = activity.get(&system).copied().unwrap_or_default();
            let counts = [
                (JUMPS, a.jumps),
                (SHIPS, a.ships),
                (PODS, a.pods),
                (NPCS, a.npc_kills),
            ];
            facts.extend(counts.map(|(label, n)| (label, thousands(n.into()))));
        }
        let mut facts: Vec<Fact> = (facts.into_iter())
            .map(|(label, said)| (label, None, said))
            .collect();
        let places = &map.shared.places.read(cx).known;
        let wanted = own::wanted(&map.settings);
        facts.extend(own::facts(&wanted, system, places.known_in(system)));
        facts
    }

    /// The sites to mine in a system, while that's what the map is about.
    fn sites_of<'a>(&self, system: usize, cx: &'a gpui::App) -> Option<&'a Vec<Site>> {
        let map = self.state.read(cx);
        let sites = map.sites.get(&system).filter(|s| !s.is_empty());
        sites.filter(|_| map.mode == Mode::Mining)
    }

    /// How high the intel's rows and the sites are, and all of the card;
    /// and that at least.
    fn heights(&self, system: usize, cx: &gpui::App) -> (f32, f32, f32, f32) {
        let rows = self.details.as_ref().map_or(0, |(_, d)| d.rows());
        let sites = self
            .sites_of(system, cx)
            .map_or(0.0, |s| sites_high(s.len()));
        let sites = sites.min(size::PREVIEW_MAX.into());
        let shown = rows_high(rows.min(ROWS));
        let fact = f32::from(size::MAP_FACT);
        let facts = self.facts(system, cx).len() as f32 * fact;
        let alone = self.state.read(cx).shared.status.read(cx).one_window;
        let lines = self
            .ways_of(system, cx)
            .len()
            .div_ceil(self.ways_in_a_row(system, cx));
        let buttons = lines as f32
            + if alone {
                0.0
            } else {
                self.intel_lines(system, cx) as f32
            };
        let held = self.held_high(system, cx);
        let contest = self.contest_high(system, cx);
        let ruled = [contest > 0.0, held > 0.0, shown > 0.0, sites > 0.0, true];
        let rules = ruled.iter().filter(|r| **r).count() as f32;
        // A line more where somebody watches.
        let watched = self.state.read(cx).eyes.contains_key(&system);
        // And one where an Ansiblex is.
        let bridged = self.state.read(cx).bridge_of(system).is_some();
        let hole = self.state.read(cx).shared.intel.read(cx).wormhole(system);
        let rest = f32::from(size::S4 * 3. + size::LINE * 2.)
            + rows_high(2 + [watched, bridged, hole.is_some()].iter().filter(|l| **l).count())
            + rules * RULE
            // Off the line below.
            + if sites > 0.0 { f32::from(size::S4) } else { 0.0 }
            + facts
            + contest
            + held
            + buttons * f32::from(size::FORM_ROW);
        let least = rest + shown.min(rows_high(FEW_ROWS)) + sites.min(FEW_SITES);
        (shown, sites, rest + shown + sites, least)
    }

    /// Its sovereignty timer, while the map has them.
    fn contest_of<'a>(&self, system: usize, cx: &'a gpui::App) -> Option<&'a Timer> {
        let timers = &self.state.read(cx).timers;
        timers.iter().find(|timer| timer.system == system)
    }

    fn contest_high(&self, system: usize, cx: &gpui::App) -> f32 {
        let Some(timer) = self.contest_of(system, cx) else {
            return 0.0;
        };
        let stands = match timer.score_at(now()) {
            Some(_) => fight::high(),
            None => 0.0,
        };
        // What it is, and who defends.
        stands + f32::from(size::MAP_FACT * 2.)
    }

    /// How the fight over its Sovereignty Hub stands, or when it starts.
    fn contest(&self, system: usize, t: &Tokens, cx: &gpui::App) -> Option<Div> {
        let timer = self.contest_of(system, cx)?;
        let now = now();
        let row = || {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(size::S8)
                .h(size::MAP_FACT)
        };
        let clock = clock(timer.start, now);
        let when = match timer.is_running(now) {
            true => format!("Running since {clock}"),
            false => format!("In {}, {clock}", left(timer.start - now)),
        };
        let flag = gpui_component::Icon::new(icons::CONTESTED).size(size::ICON);
        let what = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S4)
            .text_color(color(t.text_strong))
            .child(flag.text_color(color(Rgb(CONTESTED))))
            .child("Sovereignty Hub");
        let names = &self.state.read(cx).defenders;
        let name = timer.defender.and_then(|id| names.get(&id)).cloned();
        let name = name.unwrap_or_else(|| "Unknown".into());
        let quiet = color(t.text_secondary);
        let part = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(size::S8)
            .child(
                row()
                    .child(what)
                    .child(div().min_w_0().child(Truncated::new("contest", when))),
            )
            .children(fight::stands(timer, now, t))
            .child(
                row()
                    .child(div().flex_none().text_color(quiet).child("Defender"))
                    .child(div().min_w_0().child(Truncated::new("defender", name))),
            );
        Some(part)
    }

    /// The room for those of mine who are held there, or were lately.
    fn held_high(&self, system: usize, cx: &gpui::App) -> f32 {
        let shared = &self.state.read(cx).shared;
        let held = shared.tackled.read(cx).lately(system);
        let held = held.iter().take(tackled::MOST);
        held.map(|h| tackled::HIGH + tackled::others_high(h, shared, cx))
            .sum()
    }

    /// Where the card goes, with a site open: it gets longer at its bottom,
    /// so that its rows stay where they are, and the map stays in any case.
    /// The sites scroll in what room there is, once that's enough for the
    /// one that's open.
    pub(super) fn put_card(&mut self, cx: &gpui::App) -> Option<Card> {
        if self.state.read(cx).is_away() {
            return None;
        }
        // Another system may have one of the same name.
        if self.state.read(cx).picked != self.sites_of {
            self.site_open = None;
        }
        let card = self.place_card(cx)?;
        let (more, least) = self.open_high(card.system, cx);
        if more <= 0.0 {
            return Some(card);
        }
        let map = self.state.read(cx);
        let (size, at, gap) = {
            let lens = map.lens.borrow();
            let (w, h) = lens.size;
            let on_chart = map.goes_to(card.system)?;
            let camera = lens.settled(&map.chart);
            let at = camera.to_screen(on_chart, w, h);
            (lens.size, at, camera.gap(&map.chart))
        };
        let ships = map.settings.ships_around
            && (map.intel.get(&card.system)).is_some_and(|i| !i.ships.is_empty());
        let r = map.radius_of(card.system, gap);
        let around = canvas::clearance(r, gap, ships);
        let system = (
            (at.0 - around, at.1 - around),
            (at.0 + around, at.1 + around),
        );
        let taken = self.covered(size, cx).into_iter();
        let taken = taken
            .chain(self.buttons_at.get())
            .chain(self.timers_cover(cx));
        let taken: Vec<Area> = taken.chain([self.feed_area(cx), system]).collect();
        let (area, more) = grown(card.area, more, least, size.1, &taken);
        Some(Card { area, more, ..card })
    }

    /// How much more room the sites take for the one that's open, and how
    /// much it needs to be all in sight.
    fn open_high(&self, system: usize, cx: &gpui::App) -> (f32, f32) {
        let Some(sites) = self.sites_of(system, cx) else {
            return (0.0, 0.0);
        };
        let Some(open) = self.open_site(sites) else {
            return (0.0, 0.0);
        };
        let open = site_high(&sites[open]);
        let (closed, most) = (sites_high(sites.len()), f32::from(size::PREVIEW_MAX));
        let more = (closed + open).min(most) - closed.min(most);
        let least = open + rows_high(1) - closed.min(most);
        (more, least.clamp(0.0, more))
    }

    /// Whether what's mined somewhere is being read: the pointer is on a
    /// system with sites or on the icon of one, or one is open in the card.
    pub(super) fn reads_sites(&self, cx: &gpui::App) -> bool {
        let pointed = self.hovered.and_then(|system| self.sites_of(system, cx));
        let on_icon = matches!(self.own, Some((_, Shown::Site(_), _)));
        let picked = self.state.read(cx).picked;
        let card = (self.card).filter(|c| Some(c.system) == picked && picked == self.sites_of);
        let open = card
            .and_then(|c| self.sites_of(c.system, cx))
            .and_then(|sites| self.open_site(sites));
        pointed.is_some() || on_icon || open.is_some()
    }

    /// Which of the sites shown is open.
    fn open_site(&self, sites: &[Site]) -> Option<usize> {
        let key = self.site_open.as_ref()?;
        (0..sites.len().min(SITES)).find(|i| site_key(sites, *i) == *key)
    }

    /// As wide as the system's popup, narrower when no pilot is named; not
    /// with sites, whose names take room.
    fn card_wide(&self, system: usize, cx: &gpui::App) -> gpui::Pixels {
        let details = self.details.as_ref();
        let wide = details.map_or(size::MAP_CARD, |(_, d)| d.width());
        // Nor with the two buttons of one who's held.
        let has_wide = self.sites_of(system, cx).is_some() || self.held_high(system, cx) > 0.0;
        if has_wide {
            wide.max(size::MAP_CARD)
        } else {
            wide
        }
    }

    /// Where it goes without a site open: beside its system, over neither the list nor
    /// the buttons, and where it was if it still can. The map moves for it
    /// when it's picked, or if what there is of the map is another; not when
    /// the map is dragged, which takes the card along.
    fn place_card(&mut self, cx: &gpui::App) -> Option<Card> {
        let map = self.state.read(cx);
        let listing = map.listing;
        let picked = map.picked?;
        // What they read of the lens, before it's taken to move.
        let (beside, feed) = (self.beside(cx), self.feed_area(cx));
        let (list, timers) = (
            self.covered(map.lens.borrow().size, cx),
            self.timers_cover(cx),
        );
        let mut lens = map.lens.borrow_mut();
        lens.go(&map.chart, map.rows.as_deref());
        let (w, h) = lens.size;
        if w <= 0.0 {
            return None;
        }
        let kind = map.chart.kind;
        let size = (w, h);
        let last = self.card_in.replace(In {
            listing,
            size,
            kind,
        });
        // The list going leaves more of it.
        let other =
            last.is_some_and(|l| (listing && !l.listing) || l.size != size || l.kind != kind);
        let asked = lens.settle.take();
        let mut camera = lens.settled(&map.chart);
        let glides = camera != lens.camera(&map.chart);
        let gap = camera.gap(&map.chart);
        let on_chart = map.goes_to(picked)?;
        let at = camera.to_screen(on_chart, w, h);
        let seen = contains(((0.0, 0.0), (w, h)), at);
        let settle = asked.unwrap_or(other && seen);
        let ships = map.settings.ships_around
            && (map.intel.get(&picked)).is_some_and(|i| !i.ships.is_empty());
        let r = map.radius_of(picked, gap);
        let aside = canvas::aside(r, gap, ships);
        let wide = self.card_wide(picked, cx);
        // One with a pilot's ship is no wider than what the list leaves,
        // nor narrower than any other.
        let room = beside.map_or(w, |(beside, _)| w - beside);
        let room = room.max(f32::from(size::MAP_CARD));
        let wide = f32::from(wide).min(room).min(w);
        let (_, _, natural, least) = self.heights(picked, cx);
        let (natural, least) = (natural.min(h), least.min(h));
        let step = f32::from(size::POPUP_ROW);
        let steps = ((natural - least) / step).ceil().max(0.0) as usize;
        let heights = (0..=steps).map(|i| (natural - i as f32 * step).max(least));

        // All of the list's side, as it gets longer; else what it has now.
        let side = beside.map(|(wide, on_left)| match on_left {
            true => ((0.0, 0.0), (wide, h)),
            false => ((w - wide, 0.0), (w, h)),
        });
        let buttons = (self.buttons_at.get().into_iter())
            .chain([feed])
            .chain(timers.iter().copied());
        let buttons: Vec<Area> = buttons.collect();
        let off: Vec<Area> = side.into_iter().chain(buttons.iter().copied()).collect();
        let near: Vec<Area> = list.into_iter().chain(buttons).collect();
        let only_list: Vec<Area> = list.into_iter().chain(timers).collect();
        // What it had better not cover either.
        let soft = self.popups.iter().filter(|p| p.system != picked);
        let soft = soft.map(|p| p.area).chain(self.legend_at.get());
        let clear: Vec<Area> = off.iter().copied().chain(soft).collect();
        let mine = map.shared.intel.read(cx);
        let matter = (map.intel.keys()).chain(mine.positions.iter().map(|(_, s)| s));
        let matter = matter.filter(|s| **s != picked).filter_map(|&s| {
            let at = map.goes_to(s)?;
            Some(camera.to_screen(at, w, h))
        });
        let others = self.popups.iter().map(|p| p.system);
        let ways = map.way_places(others.chain([picked]));
        let ways = ways.into_iter().map(|at| camera.to_screen(at, w, h));
        let matter: Vec<XY> = matter.chain(ways).collect();
        let room = |taken| Room {
            size,
            taken,
            systems: &matter,
            under: map.rows.is_some(),
        };
        let card = |(spot, area)| Card {
            system: picked,
            area,
            spot: Some(spot),
            more: 0.0,
        };

        // Where it was, or its popup.
        let popup = self.popups.iter().find(|p| p.system == picked);
        // After a jump there may be a better place.
        let old = (self.card).filter(|c| c.system == picked && !self.anew);
        let before = match old {
            Some(card) => card.spot,
            None => popup.map(|p| p.spot),
        };
        let covers = |at| only_list.iter().any(|&area| contains(area, at));
        let there = seen && !covers(at);
        let as_it_is = |high: f32| {
            let tries = [&clear, &off, &near, &only_list];
            // Once there it stays, whatever that covers.
            let tries = tries.into_iter().skip(old.is_some().into());
            let mut tries = tries.map(|taken| place(at, aside, (wide, high), before, &room(taken)));
            tries.find_map(|found| found)
        };
        // Out of its popup: its first lines where the popup's were, the rows
        // going on below, so nothing of what it said moves. Over the legend
        // if need be, but off the other cards. Above its system, it would
        // have to grow over it.
        let from_popup = popup.filter(|p| old.is_none() && there && p.spot.0 != Side::Above);
        if let Some(p) = from_popup {
            let ((left, top), (right, _)) = p.area;
            let x = if p.spot.0 == Side::Left {
                right - wide
            } else {
                left
            };
            let others = self.popups.iter().filter(|o| o.system != picked);
            let taken: Vec<Area> = off.iter().copied().chain(others.map(|o| o.area)).collect();
            let fits = |high: f32| {
                let area = ((x, top), (x + wide, top + high));
                let inside = x >= 0.0 && top >= 0.0 && x + wide <= w && top + high <= h;
                let free = inside && !taken.iter().any(|&t| overlaps(area, t));
                free.then_some(area)
            };
            if let Some(area) = heights.clone().find_map(fits) {
                let spot = Some(p.spot);
                return Some(Card {
                    system: picked,
                    area,
                    spot,
                    more: 0.0,
                });
            }
        }
        if let Some(found) = as_it_is(natural).filter(|_| there) {
            return Some(card(found));
        }
        if settle && !glides {
            let reach = canvas::clearance(r, gap, ships);
            let go = |high: f32| make_room(at, aside, (wide, high), reach, &room(&off));
            if let Some((to, found)) = heights.clone().find_map(go) {
                camera.centre.0 += (at.0 - to.0) / camera.scale;
                camera.centre.1 += (at.1 - to.1) / camera.scale;
                // Rows don't go past their edges.
                if camera.held(&map.chart) == camera {
                    lens.cameras.insert(kind, camera);
                    return Some(card(found));
                }
            }
        }
        if !there {
            return None;
        }
        if let Some(found) = heights.skip(1).find_map(as_it_is) {
            return Some(card(found));
        }
        // No room by its system: in the corner furthest from it, beside the
        // list if it can.
        let (beside, on_left) = beside.unwrap_or_default();
        let (from, free) = match w - beside >= wide {
            true if on_left => (beside, w - beside),
            true => (0.0, w - beside),
            false => (0.0, w),
        };
        let x = from
            + if at.0 - from > free / 2.0 {
                0.0
            } else {
                free - wide
            };
        let y = if at.1 > h / 2.0 { 0.0 } else { h - natural };
        Some(Card {
            system: picked,
            area: ((x, y), (x + wide, y + natural)),
            spot: None,
            more: 0.0,
        })
    }

    /// The first lines, and the rows of the intel.
    fn heard(
        &mut self,
        system: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Div, Vec<AnyElement>) {
        let details = self.details.as_ref().map(|(_, details)| details.clone());
        let (title, summary, rows, row) = self.state.update(cx, |map, cx| {
            let mut head = map.head(system, cx);
            if let (false, Some(details)) = (head.heard, &details) {
                // All there was is over.
                (head.heard, head.clear, head.time) = (true, true, details.now.time);
            }
            map.with_look(t, true, cx, |look, cx| {
                let pilots = details.as_ref().map_or(&[][..], |d| &d.now.pilots);
                let title = popup::title(&head, look, window, cx);
                let summary = popup::summary(&head, pilots, look);
                let watch = (head.watch.as_ref()).map(|w| {
                    let name = &map.data.systems[system].name;
                    let watching = w.id.clone().map(|id| intel_card::Watching {
                        id,
                        name: w.source.clone(),
                        alerts: w.alerts,
                        kind_on: map
                            .shared
                            .config(cx)
                            .alerts
                            .is_kind_on(kind::Kind::Watchers),
                        sources: map.shared.sources.clone(),
                    });
                    popup::watch_line(w, look).children(watching.map(|w| w.bell(system, name)))
                });
                let summary = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .child(summary)
                    .children(watch)
                    .children((head.bridge.clone()).map(|said| popup::bridge_line(said, t)))
                    .children(
                        (head.wormhole.as_ref()).map(|hole| popup::wormhole_line(hole, now(), t)),
                    );
                let rows =
                    (details.as_ref()).map(|d| intel_card::rows(&d.now, system, look, window, cx));
                let (mut rows, mut row) = rows.unwrap_or_default();
                let earlier = details.as_ref().and_then(|d| d.earlier.as_ref());
                if let Some(earlier) = earlier {
                    let (earlier, focused) = earlier_rows(earlier, system, look, window, cx);
                    // They're one item, after those of now.
                    row = row.or(focused.then_some(rows.len()));
                    rows.push(earlier);
                }
                (title, summary, rows, row)
            })
        });
        if let Some(row) = row.filter(|_| row != self.row) {
            self.rows.scroll_to_item(row);
        }
        self.row = row;
        (title, summary, rows)
    }

    /// What's known of the system picked, and where to go from it.
    pub(super) fn card(
        &mut self,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let Card {
            system, area, more, ..
        } = self.card?;
        if self.sites_of.replace(system) != Some(system) {
            self.sites_scroll.set_offset(gpui::Point::default());
            self.rows.set_offset(gpui::Point::default());
        }
        let (rows_high, sites_high, ..) = self.heights(system, cx);
        let (title, summary, rows) = self.heard(system, t, window, cx);
        // Only these scroll: what's around them is always there.
        let rows = (!rows.is_empty()).then(|| {
            let rows = div()
                .id("details-rows")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.rows)
                .children(rows);
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .h(px(rows_high))
                .child(rows)
                .vertical_scrollbar(&self.rows)
        });
        // Alone in its process, the map has no Assets.
        let alone = self.state.read(cx).shared.status.read(cx).one_window;
        let id = self.state.read(cx).data.systems[system].id;
        // What the map's filter counts.
        let counted = match self.state.read(cx).mode {
            Mode::Jumps => Some(JUMPS),
            Mode::Kills => Some(SHIPS),
            Mode::Pods => Some(PODS),
            Mode::NpcKills => Some(NPCS),
            _ => None,
        };
        let facts = self
            .facts(system, cx)
            .into_iter()
            .map(|(label, own, value)| {
                let chosen = Some(label) == counted;
                let value = match chosen {
                    true if !label.ends_with("Last Hour") => format!("{value} in the last hour"),
                    _ => value,
                };
                div()
                    // The fill goes past the text, which stays in line.
                    .mx(-size::S4)
                    .px(size::S4)
                    .when(chosen, |row| row.bg(color(t.selected)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(size::S8)
                    .h(size::MAP_FACT)
                    .child(
                        div()
                            .flex_none()
                            .text_color(color(if chosen { t.text } else { t.text_secondary }))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(size::S4)
                            .min_w_0()
                            .children(own.map(|own| own.drawn(t).flex_none().size(size::ICON)))
                            .child(match own {
                                Some(Own::Assets) if !alone => {
                                    let show = move |_: &mut gpui::App| {
                                        panel_bridge::request(UiRequest::ShowAssets(id));
                                    };
                                    let link = Link::to("show-assets", value, show);
                                    div().min_w_0().child(link.tip("Show Assets"))
                                }
                                _ => div().min_w_0().child(Truncated::new(label, value)),
                            }),
                    )
            });
        let facts: Vec<Div> = facts.collect();
        let sites = self.sites_of(system, cx).cloned();
        let sites = sites.map(|sites| {
            let high = sites_high + more;
            let sites = self.sites(&sites, high, t, window, cx);
            sites.h(px(high)).mb(size::S4)
        });
        let contest = self.contest(system, t, cx);
        let held = tackled::lately(system, &self.state.read(cx).shared, t, cx);
        let held = (!held.is_empty()).then(|| div().flex().flex_col().flex_none().children(held));
        let name = self.state.read(cx).data.systems[system].name.clone();
        let close = Button::icon_only("unpick", icons::REMOVE, format!("Close {name}"))
            .bare()
            .small()
            .tip("Close (Esc)")
            .on_click(cx.listener(|view, _, window, cx| view.unpick(window, cx)));
        let menu_open = self.menu_of == Some((system, From::Card));
        let menu = Button::icon_only("system-menu", icons::MENU, format!("Menu of {name}"))
            .bare()
            .small()
            .selected(menu_open)
            .tip("System Menu")
            .on_click(cx.listener(move |view, ev: &gpui::ClickEvent, window, cx| {
                let by_key = matches!(ev, gpui::ClickEvent::Keyboard(_));
                let by_key = by_key.then_some(size::POPUP_ROW);
                view.open_menu(system, From::Card, ev.position(), by_key, window, cx);
            }));
        let title = title.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                view.open_menu(system, From::Card, ev.position, None, window, cx);
            }),
        );
        let dragged = self.drag.as_ref().is_some_and(|d| !d.is_click());
        let ((x, y), (right, bottom)) = self.state.read(cx).along(system, area);
        let card = div()
            .id(("card", system))
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                view.over_card = *over;
                cx.notify();
            }))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(right - x))
            .h(px(bottom - y))
            .flex()
            .flex_col()
            .overflow_hidden()
            .py(size::S4)
            .track_focus(&self.card_focus)
            // The map is dragged under the pointer, whatever comes by.
            .when(!dragged, |d| d.occlude())
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_popup))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .child(title.flex_1().min_w_0())
                    // Their focus rings have room.
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .mr(size::S4)
                            .child(menu)
                            .child(close),
                    ),
            )
            .child(summary)
            .children(contest.map(|c| ruled(c, t)).into_iter().flatten())
            .children(held.map(|held| ruled(held, t)).into_iter().flatten())
            .children(rows.map(|rows| ruled(rows, t)).into_iter().flatten())
            .children(sites.map(|sites| ruled(sites, t)).into_iter().flatten())
            .child(rule(t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px(size::S8)
                    .children(facts),
            )
            .child(self.ways(system, cx));
        Some(card)
    }

    /// How many of the ways to go fit in a row: two in a narrow card.
    fn ways_in_a_row(&self, system: usize, cx: &gpui::App) -> usize {
        match self.card_wide(system, cx) < size::MAP_CARD {
            true => 2,
            false => 3,
        }
    }

    /// The lines of Show Messages and New Alert: one, or one each on a
    /// narrow card, which hasn't room for both.
    fn intel_lines(&self, system: usize, cx: &gpui::App) -> usize {
        match self.ways_in_a_row(system, cx) {
            2 => 2,
            _ => 1,
        }
    }

    /// Where to go from a system, a button each.
    fn ways_of(&self, system: usize, cx: &gpui::App) -> Vec<Button> {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let go = |f: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| f(map, system, cx))
            }
        };
        let mut buttons = Vec::new();
        if map.tab != Tab::Region(s.region) {
            buttons.push(
                Button::new("region", "Region").on_click(go(|map, system, cx| {
                    let region = map.region_of(system);
                    map.open(Tab::Region(region), cx);
                    map.show(system, cx);
                })),
            );
        }
        if map.chart.kind != map.around(system) {
            buttons.push(
                Button::new("nearby", "Nearby").on_click(go(|map, system, cx| {
                    map.open(Tab::Nearby, cx);
                    map.set_around(Some(system), cx);
                })),
            );
        }
        buttons.push(
            Button::new("range", "Jump Range").on_click(go(|map, system, cx| {
                map.set_from(Some(system), cx);
                map.set_mode(Mode::JumpRange, cx);
            })),
        );
        buttons
    }

    /// Where to go from a system: so many buttons a row, as `heights`
    /// counts them, and Show Messages and New Alert on a line of their own,
    /// or a line each.
    fn ways(&self, system: usize, cx: &gpui::App) -> Div {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let mut rows = Vec::new();
        let mut row = ButtonRow::new();
        for (i, button) in self.ways_of(system, cx).into_iter().enumerate() {
            if i > 0 && i % self.ways_in_a_row(system, cx) == 0 {
                rows.push(std::mem::replace(&mut row, ButtonRow::new()));
            }
            row = row.button(button);
        }
        rows.push(row);
        // Alone in its process, the map has no alerts, nor an Intel window.
        let alone = map.shared.status.read(cx).one_window;
        let system_id = s.id;
        let messages = Button::new("messages", "Show Messages")
            .icon(icons::REPORTS)
            .tip("What each source said of this system, in the Intel window")
            .on_click(move |_, _, _| {
                panel_bridge::request(UiRequest::ShowHistory(Some(system_id)));
            });
        let alerted = map.shared.happened.read(cx).alerted(system).map(|e| e.id);
        let alert = match alerted {
            Some(entry) => Button::new("notify", "Edit Alert")
                .icon(icons::EDIT)
                .tip("The alert that asked for what's reported here")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::EditAlertOf(entry));
                }),
            None => Button::new("notify", "New Alert")
                .icon(icons::ALERTS)
                .tip("Start an alert for hostiles reported in this system")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::NewAlertFor(system_id));
                }),
        };
        let intel = match self.intel_lines(system, cx) {
            1 => vec![ButtonRow::new().button(messages).button(alert)],
            _ => vec![
                ButtonRow::new().button(messages),
                ButtonRow::new().button(alert),
            ],
        };
        let intel = intel.into_iter().filter(|_| !alone);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(size::S4)
            .px(size::S8)
            .children(rows)
            .children(intel)
    }

    /// All the sites of a system, a row each that opens to what's known of
    /// it, in room so `high`.
    fn sites(
        &mut self,
        sites: &[Site],
        high: f32,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let more = sites.len().saturating_sub(SITES);
        let more = (more > 0).then(|| {
            let said = intel_card::line().text_color(color(t.text_secondary));
            said.child(format!("+{more} more"))
        });
        if let Some(open) = self.site_shown.take().filter(|i| *i < sites.len()) {
            let mut at = self.sites_scroll.offset();
            // Only one is open: those before it are a row each.
            let from = rows_high(open);
            let to = from + rows_high(1) + site_high(&sites[open]);
            let down = in_sight(-f32::from(at.y), from, to, high);
            at.y = -px(down);
            self.sites_scroll.set_offset(at);
        }
        let marks = site_sources::places(sites);
        let mut focused = None;
        let mut rows = Vec::new();
        for i in 0..sites.len().min(SITES) {
            let (row, has_focus) = self.site(sites, i, &marks, t, window, cx);
            focused = focused.or(has_focus.then_some(i));
            rows.push(row);
        }
        if let Some(row) = focused.filter(|_| focused != self.site_focused) {
            self.sites_scroll.scroll_to_item(row);
        }
        self.site_focused = focused;
        let list = div()
            .id("sites")
            // From one of its rows: what's known of one may be longer than
            // what's in sight.
            .on_key_down({
                let scroll = self.sites_scroll.clone();
                move |ev: &gpui::KeyDownEvent, window, cx| {
                    let page = scroll.bounds().size.height;
                    let mut at = scroll.offset();
                    match ev.keystroke.key.as_str() {
                        _ if ev.keystroke.modifiers.modified() => return,
                        "down" => at.y -= size::FORM_ROW,
                        "up" => at.y += size::FORM_ROW,
                        "pagedown" => at.y -= page,
                        "pageup" => at.y += page,
                        _ => return,
                    }
                    let end = scroll.max_offset().y;
                    at.y = at.y.clamp(-end, gpui::Pixels::ZERO);
                    scroll.set_offset(at);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.sites_scroll)
            .children(rows)
            .children(more);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.sites_scroll)
    }

    /// How `site` is, at the right of its row.
    fn said_of(&self, site: &Site, cx: &gpui::App) -> String {
        let map = self.state.read(cx);
        let prices = Prices {
            each: &map.prices.each,
            terms: map.shared.config(cx).mining.terms(),
        };
        // How much of it is left isn't known: no more than all.
        let holds = site.holds.as_ref().filter(|_| site.now == Now::Available);
        let worth = holds.and_then(|full| up_to(full, &amount(full, prices)));
        // Without that, at least whether it's worth the trip.
        let each = each_there(site, prices);
        let is_there = site.now == Now::Available && site.holds.is_none();
        let each = (is_there && each > 0.).then(|| format!("about {} ISK per m³", short(each)));
        worth.or(each).unwrap_or_else(|| state(site, now()))
    }

    /// The row of the site at `i`, with what's known of it if it's open, and
    /// whether the keyboard is on it. At its right it has `marks`, those that
    /// know of it.
    fn site(
        &self,
        sites: &[Site],
        i: usize,
        marks: &[Mark],
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, bool) {
        let (site, key, now) = (&sites[i], site_key(sites, i), now());
        let open = self.site_open.as_ref() == Some(&key);
        let holds = site.holds.as_deref();
        let map = self.state.read(cx);
        // As a new session's.
        let terms = map.shared.config(cx).mining.terms();
        let prices = Prices {
            each: &map.prices.each,
            terms,
        };
        let state = self.said_of(site, cx);
        let gone = matches!(site.now, Now::Mined(_) | Now::Missing(_));
        let settings = &map.shared.config(cx).mining;
        let told = site_sources::says(site, settings, now);
        let sources = (!marks.is_empty())
            .then(|| Sources::new(("site-sources", i), site, marks, told.clone()));
        // Its place is there without a picture: the names are in line.
        let picture = |ore: Option<&u32>, gone: bool| {
            let side = f32::from(size::POPUP_PICTURE) * window.scale_factor();
            let pilots = map.shared.pilots.read(cx);
            let there = ore.map(|ore| pilots.drawn(Picture::Ore(*ore), side.round() as u32));
            let there = there.and_then(|drawn| match drawn {
                Drawn::There(picture) => Some(picture),
                _ => None,
            });
            square(size::POPUP_PICTURE).children(there.map(|there| {
                let picture = img(there).size(size::POPUP_PICTURE).grayscale(gone);
                picture.when(gone, |d| d.opacity(GONE))
            }))
        };
        let pictures = map.settings.pictures;
        let known = open.then(|| {
            let line = || {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap(size::S8)
                    .h(size::MAP_FACT)
            };
            let label = |said: &'static str| {
                let label = div().flex_none().text_color(color(t.text_secondary));
                label.child(said)
            };
            let several = site.ores.len() > 1;
            let picture_wide = size::POPUP_PICTURE + size::S4;
            let inset = size::S8 + CARET + size::S4;
            let inset = if pictures {
                inset + picture_wide
            } else {
                inset
            };
            let full = holds.map(|full| {
                let all = amount(full, prices);
                let m3 = format!("{} m³", short(all.m3));
                let says = match each_m3(&all) {
                    Some(each) => format!("{m3}, {each}"),
                    None => m3,
                };
                let help = format!(
                    "What it holds when nobody mined there yet, at EVE's average prices of {} \
                     ore {}{}. How much is left isn't known. {}",
                    terms.prices.label().to_lowercase(),
                    map.prices.over(now),
                    match terms.pays() {
                        100 => String::new(),
                        pays => format!(", {pays}% of them as in the settings"),
                    },
                    from(full),
                );
                let label = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(size::S4)
                    .child(label("Full Site"))
                    .child(HelpIcon::new("full-help", help));
                let strong = || div().flex_none().text_color(color(t.text_strong));
                let ores = families(full, prices).into_iter().map(|family| {
                    let isk = match family.amount.isk > 0. {
                        true => short(family.amount.isk),
                        false => "–".into(),
                    };
                    let name = div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .min_w_0()
                        .gap(size::S4)
                        .children(pictures.then(|| picture(Some(&family.ore), false)))
                        .child(div().min_w_0().truncate().child(family.name))
                        .text_color(color(t.text_strong));
                    // What each m³ is worth, as in the line over them.
                    let m3 = format!("{} m³", short(family.amount.m3));
                    let m3 = match family.amount.isk > 0. {
                        true => {
                            let each = family.amount.isk / family.amount.m3.max(1.);
                            format!("{m3} · {}", short(each))
                        }
                        false => m3,
                    };
                    line()
                        .child(name)
                        .child(
                            div()
                                .flex_none()
                                .text_color(color(t.text_secondary))
                                .child(m3),
                        )
                        .child(strong().flex().justify_end().w(size::SITE_ISK).child(isk))
                });
                let mut lines = vec![line().child(label).child(strong().child(says))];
                lines.extend(source(full).map(|said| {
                    let said = Truncated::new("full-source", said);
                    let quiet = div().min_w_0().text_color(color(t.text_secondary));
                    line().child(quiet.child(said))
                }));
                lines.extend(ores);
                lines
            });
            // Its ores are said already.
            // For one ore it's what EVE says, whatever a buyer pays.
            let prices = Prices {
                terms: Terms {
                    prices: map.ore_prices(cx),
                    ..Terms::default()
                },
                ..prices
            };
            let over = map.prices.over(now);
            let named: &[u32] = if full.is_some() { &[] } else { &site.ores };
            // An array is called after a mineral: that says nothing of what
            // to mine there.
            let named = named.iter().map(|id| eve_data::contents().mined_for(*id));
            let ores = named.flat_map(|ore| {
                let ore = &ore;
                let name = eve_data::types().get(*ore).map_or("", |t| t.name.as_str());
                // Nobody mines a mineral, and by its m³ it'd be worth far
                // more than any ore.
                let mineral = eve_data::sites().is_mineral(*ore);
                let called = match mineral {
                    true => format!("For {name}"),
                    false => name.to_string(),
                };
                let worth = prices.worth(*ore);
                let help = price_help(
                    name,
                    prices.terms.prices,
                    worth.is_some_and(|w| w.other),
                    &over,
                );
                let said = match worth {
                    Some(worth) => worth.said(),
                    None if map.prices_next.is_none() => "Asking EVE…".into(),
                    None => "Unknown".into(),
                };
                let named = div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(size::S4)
                    .children((several && pictures).then(|| picture(Some(ore), false)))
                    .child(div().min_w_0().truncate().child(called));
                // A mineral's m³ say nothing of the ore's.
                let volume = mining::volume(*ore).filter(|_| !mineral);
                let volume = volume.unwrap_or_default();
                let price = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(size::S4)
                    .child(label("Average Price"))
                    .child(HelpIcon::new(("price-help", *ore as usize), help));
                let price = line().child(price).child(said);
                // Whose it is.
                let price = price.when(several && pictures, |d| d.pl(picture_wide));
                let what = line()
                    .text_color(color(t.text_strong))
                    .child(named)
                    .child(div().flex_none().text_color(color(t.text)).child(volume));
                std::iter::once(what).chain((!mineral).then_some(price))
            });
            let respawn = site.respawn.map(|secs| {
                let after = line().child(label("Back After"));
                after.child(span(secs))
            });
            let from = site.upgrade.clone().map(|upgrade| {
                let name = Truncated::new("site-from", upgrade);
                line()
                    .child(label("From"))
                    .child(div().min_w_0().child(name))
            });
            let said = site_sources::lines(site, settings, now);
            let said = said.into_iter().enumerate().map(|(n, (who, says))| {
                let who = Truncated::new(("site-source", n), who);
                let quiet = div().min_w_0().text_color(color(t.text_secondary));
                let says = div().flex_none().child(says);
                line().child(quiet.child(who)).child(says)
            });
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h(px(site_high(site)))
                // In line with its name.
                .pl(inset)
                .pr(ASIDE)
                .children(full.into_iter().flatten())
                .children(ores)
                .children(respawn)
                .children(from)
                .children(said)
        });
        let icon = pictures.then(|| picture(site.ores.first(), gone));
        // Alone in its process, the map has no Mining window.
        let alone = map.shared.status.read(cx).one_window;
        let place = (self.sites_of).map(|i| eve_data::universe().systems[i].id);
        let mining = map.shared.mining.clone();
        let mines = place.filter(|_| open && !alone).and_then(|place| {
            let session = mining.read(cx).session_of(site, place).is_some();
            let tip = match session {
                true => "Show your session there",
                false => "See what it holds in the Mining window",
            };
            (session || holds.is_some()).then(|| {
                let site = site.clone();
                Button::icon_only("open-mining", icons::MINING, "Open in Mining")
                    .small()
                    .tip(format!("Open in Mining\n{tip}"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        mining.update(cx, |m, cx| m.open_site(site.clone(), place, cx));
                        panel_bridge::request(UiRequest::ShowMining);
                    })
            })
        });

        let id = ElementId::from(("site", i));
        let focus =
            window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        let keys = frame::KeyPress::new(&id, &focus, window, cx);
        let ring = frame::shows_ring(&focus, window);
        let caret = match open {
            true => icons::caret_down(),
            false => icons::caret_right(),
        };
        let row = keys.listen(intel_card::line().id(id).track_focus(&focus));
        let row = row
            .group(intel_card::ROW)
            .relative()
            .role(Role::Button)
            .aria_label(format!("{}, {state}", site.name))
            .aria_expanded(open)
            .cursor_pointer()
            .pr(ASIDE)
            .hover(|s| s.bg(color(t.hover)))
            .active(|s| s.bg(color(t.pressed)))
            .when(keys.down, |d| d.bg(color(t.pressed)))
            .on_click(cx.listener(move |view, _, _, cx| {
                cx.stop_propagation();
                view.site_open = match view.site_open.as_ref() == Some(&key) {
                    true => None,
                    false => {
                        view.site_shown = Some(i);
                        Some(key.clone())
                    }
                };
                cx.notify();
            }))
            .child(
                square(CARET)
                    .text_color(color(t.text_secondary))
                    .child(caret.size(size::ICON_SMALL)),
            )
            .children(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(match site.now {
                        Now::Missing(_) => t.text_secondary,
                        _ => t.text_strong,
                    }))
                    .child(Truncated::new(("site-name", i), site.name.clone()).note(told)),
            )
            .children(mines)
            .child({
                let ink = if gone { t.text_secondary } else { t.text };
                let why = holds.filter(|full| site.now == Now::Available && source(full).is_some());
                let said = div().id(("site-said", i)).child(state);
                let said = match why {
                    Some(full) => said.tip(from(full)),
                    None => said,
                };
                let said = div().flex_none().ml(size::S4).child(said);
                intel_card::inked(said, ink, t)
            })
            .children(sources)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
        let drawn = div().flex().flex_col().flex_none().child(row);
        (drawn.children(known), ring)
    }
}

/// How far down to scroll what's so `high` in sight, from `at`, to see all
/// from `from` to `to`, or its start: no further than it takes.
fn in_sight(at: f32, from: f32, to: f32, high: f32) -> f32 {
    at.max(to - high).min(from)
}

/// `area` with `more` room at its bottom, as far as there's any in a map so
/// high and off what's `taken`, and at its top only to have the `least` it
/// needs: and how much more it has.
fn grown(area: Area, more: f32, least: f32, high: f32, taken: &[Area]) -> (Area, f32) {
    let ((left, top), (right, bottom)) = area;
    let beside = taken.iter().filter(|(a, b)| a.0 < right && b.0 > left);
    let below = beside.clone().map(|(a, _)| a.1).filter(|y| *y >= bottom);
    let above = beside.map(|(_, b)| b.1).filter(|y| *y <= top);
    let down = below.fold(high, f32::min) - bottom;
    let down = down.clamp(0.0, more);
    let up = (top - above.fold(0.0, f32::max)).clamp(0.0, (least - down).max(0.0));
    (((left, top - up), (right, bottom + down)), down + up)
}

#[cfg(test)]
mod tests {
    use super::super::IN_POPUP;
    use super::IN_CARD;
    use crate::eve_data::types;
    use crate::intel::popup::{Popup, What};
    use crate::intel::state::{Dated, Found};
    use crate::pilots::stats::Stats;
    use crate::standings::tests::{ana_and, FRIEND};

    /// A system with more of everything than a popup has room for.
    fn busy() -> Vec<Dated> {
        let ship = |name| types().ship(name).unwrap().id;
        let pilot = |id: u64| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let mut found: Vec<Dated> = (1..=8).map(|id| Dated::new(id as i64, pilot(id))).collect();
        found.push(Dated::new(9, pilot(FRIEND)));
        found.push(Dated::new(10, Found::Others(8)));
        found.push(Dated::new(11, Found::GateCamp));
        found.push(Dated::new(12, Found::NoVisual));
        for (i, name) in ["Sabre", "Loki", "Stiletto", "Rifter", "Stabber"]
            .iter()
            .enumerate()
        {
            let ship = ship(name);
            found.push(Dated::new(20 + i as i64, Found::Ship { ship, count: 1 }));
        }
        for id in [70, 71, 72] {
            let lost = ship("Rifter");
            let kill = Found::Kill {
                id,
                lost,
                victim: None,
            };
            found.push(Dated::new(id as i64, kill));
        }
        found
    }

    #[test]
    fn a_card_grows_down_and_up_only_if_it_must() {
        use super::grown;
        let card = ((100.0, 100.0), (400.0, 300.0));
        let grown = |more, least, taken: &[_]| grown(card, more, least, 500.0, taken);
        let down = ((100.0, 100.0), (400.0, 380.0));
        assert_eq!(grown(80.0, 50.0, &[]), (down, 80.0));
        // As far as the map goes, if that's enough: its rows stay.
        let all = ((100.0, 100.0), (400.0, 500.0));
        assert_eq!(grown(250.0, 200.0, &[]), (all, 200.0));
        let both = ((100.0, 80.0), (400.0, 500.0));
        assert_eq!(grown(250.0, 220.0, &[]), (both, 220.0));
        // Over neither its system nor the buttons; those beside it are in
        // nobody's way.
        let system = ((200.0, 310.0), (220.0, 330.0));
        let aside = ((0.0, 0.0), (90.0, 500.0));
        let off = ((100.0, 60.0), (400.0, 310.0));
        assert_eq!(grown(80.0, 50.0, &[system, aside]), (off, 50.0));
        let list = ((300.0, 0.0), (500.0, 90.0));
        let little = ((100.0, 90.0), (400.0, 310.0));
        assert_eq!(grown(80.0, 50.0, &[system, list]), (little, 20.0));
    }

    #[test]
    fn the_list_scrolls_no_further_than_it_takes() {
        use super::in_sight;
        // In sight already: it stays.
        assert_eq!(in_sight(0.0, 24.0, 132.0, 144.0), 0.0);
        assert_eq!(in_sight(20.0, 24.0, 132.0, 144.0), 20.0);
        // Its end is below, or its start above.
        assert_eq!(in_sight(0.0, 96.0, 204.0, 144.0), 60.0);
        assert_eq!(in_sight(50.0, 24.0, 132.0, 144.0), 24.0);
        // Too long: from its start.
        assert_eq!(in_sight(0.0, 48.0, 300.0, 144.0), 48.0);
    }

    #[test]
    fn a_site_is_known_by_its_name_and_which_of_them() {
        use super::{site_high, site_key, Site};
        use crate::eve_data::sites::Kind;
        use crate::mining::book::{Now, Source};
        let site = |name: &str, ores: Vec<u32>, respawn| Site {
            name: name.into(),
            kind: Kind::Ore,
            ores,
            holds: None,
            now: Now::Available,
            respawn,
            source: Source::Copied,
            heard: 0,
            upgrade: None,
            words: Vec::new(),
        };
        let sites = [
            site("Omber Deposit", vec![1], None),
            site("Small Asteroid Cluster", vec![], Some(60)),
            site("Omber Deposit", vec![1, 2], Some(60)),
        ];
        let keys: Vec<_> = (0..3).map(|i| site_key(&sites, i)).collect();
        assert_eq!(keys[0], ("Omber Deposit".into(), 0));
        assert_eq!(keys[2], ("Omber Deposit".into(), 1));
        // Its ore's two lines, and when it's back; then its sources.
        assert_eq!(sites.map(|s| site_high(&s)), [44.0, 24.0, 104.0]);
    }

    #[test]
    fn earlier_has_what_was_replaced_and_cleared() {
        use crate::intel::source::Source;
        use crate::intel::state::Replaced;
        use crate::standings::Standings;
        let pilot = |id: u64| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let who = Standings::default();
        let now = [Dated::new(60, Found::Others(8))];
        // Nothing went: no Earlier.
        assert!(super::earlier(&now, &[], types(), &who, |_| None).is_none());
        let replaced: Vec<Replaced> = [1, 2]
            .map(|id| Replaced {
                dated: Dated::new(10 * id as i64, pilot(id)),
                time: 60,
                by: Source::channel("north.intel"),
            })
            .into();
        let earlier = super::earlier(&now, &replaced, types(), &who, |_| None).unwrap();
        assert_eq!((earlier.time, earlier.cleared), (60, false));
        assert_eq!(earlier.popup.shown().collect::<Vec<_>>(), [2, 1]);
        // Each row with its own time.
        let times: Vec<i64> = earlier.popup.rows.iter().map(|r| r.time).collect();
        assert_eq!(times, [20, 10]);
        // Said to be clear since: as it was, with the rest.
        let mut gone = Dated::new(70, Found::GateCamp);
        gone.cleared = Some(90);
        let found = [now[0].clone(), gone];
        let earlier = super::earlier(&found, &replaced, types(), &who, |_| None).unwrap();
        assert_eq!((earlier.time, earlier.cleared), (90, true));
        assert_eq!(earlier.popup.rows[0].what, What::Alert(vec!["Gate camp"]));
        assert_eq!(earlier.popup.rows.len(), 3);
        // What's there now is all the card counts.
        let card = Popup::new(&found, IN_CARD, types(), &who, |_| None);
        assert_eq!((card.crowd.hostiles, card.rows.len()), (8, 1));
    }

    #[test]
    fn the_card_has_all_its_popup_had() {
        let found = busy();
        let who = ana_and();
        let worst = Stats {
            danger: Some(90),
            ..Default::default()
        };
        let stats = |id| (id == 6).then_some(&worst);
        let popup = Popup::new(&found, IN_POPUP, types(), &who, stats);
        let card = Popup::new(&found, IN_CARD, types(), &who, stats);
        // What the title and the summary are made of.
        assert_eq!(
            (
                popup.time,
                popup.clear,
                popup.crowd,
                &popup.pilots,
                &popup.friends
            ),
            (
                card.time,
                card.clear,
                card.crowd,
                &card.pilots,
                &card.friends
            )
        );
        // Each of the popup's rows, in the same order; but "5 more", which
        // the card has rows for.
        let more = |what: &What| {
            matches!(
                what,
                What::MorePilots(..) | What::MoreShips(_) | What::MoreLost(..) | What::More(_)
            )
        };
        let mut rows = card.rows.iter();
        for row in popup.rows.iter().filter(|r| !more(&r.what)) {
            assert!(rows.any(|r| r == row), "the card has no {row:?}");
        }
        assert!(popup.rows.iter().any(|r| more(&r.what)));
        assert!(card.rows.len() > popup.rows.len());
    }
}
