//! A contract's page: what the game's own window says of it, in its words.

use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Div, FontWeight, NavigationDirection, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::model::{self, ago, isk, left, When};
use super::rows::named;
use super::view::ContractsView;
use super::At;
use crate::contracts::load::{due, system_of, things, Print, Thing};
use crate::contracts::{Bid, Contract, Kind, Status};
use crate::eve_data;
use crate::eve_notifications::message::{clock, grouped};
use crate::eve_notifications::personal::Learned;
use crate::eve_notifications::words::Words;
use crate::intel::positions::now;
use crate::notifications::tidy;
use crate::panel::history;
use crate::panel::kit::{
    content_size, frame, icons, opportunity_art as art, picture, scroll_by_key, Button, Page,
    Table, TableCell, TableColumn, Truncated,
};
use crate::panel::screens::notifications::middle;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::pilots::pictures::Picture;

/// The most that's shown of a name, or of what an issuer wrote.
const LONGEST: usize = 200;

impl ContractsView {
    pub(super) fn page(
        &mut self,
        id: u64,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let all = self.shared.contracts.read(cx).all().clone();
        let learned = self.shared.contracts.read(cx).learned().clone();
        let body = match all.iter().find(|deal| deal.contract.id == id) {
            Some(deal) => {
                let (row, _) = model::row(deal, &self.names, &learned, now());
                let known = self.shared.pilots.read(cx);
                let whole = row.whole_title();
                let (title, below) = match row.wrote {
                    Some(wrote) => (wrote, Some(whole)),
                    None => (whole, None),
                };
                let title = div()
                    .text_size(text::HEADER)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(t.text_strong))
                    .child(Truncated::new("page-title", title));
                let below = below.map(|below| {
                    (div()
                        .text_size(text::BODY)
                        .text_color(color(t.text_secondary)))
                    .child(Truncated::new("page-below", below))
                });
                let head = div()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(self.faces(&row.own, false, known, t))
                    .child(div().flex_1().min_w_0().child(title).children(below));
                let ends = match &row.when {
                    When::In(time, what) => Some(format!("{time} {what}")),
                    When::Since(..) => None,
                };
                let c = &deal.contract;
                let two = content_size(window).width >= size::CONTRACT_COLUMNS;
                let inside = div()
                    .flex()
                    .flex_col()
                    .gap(size::S24)
                    .p(size::S16)
                    .child(head)
                    .child(self.facts(c, &learned, ends, two, t, cx))
                    .children(self.deal(c, &learned, two, t, window, cx));
                self.scrolled(inside, t, window)
            }
            None => self.no_page(t, cx),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.crumb(t, window, cx))
            .child(body)
    }

    fn scrolled(&self, inside: Div, t: &Tokens, window: &Window) -> AnyElement {
        let scroll = self.page_scroll.clone();
        let ring = frame::shows_ring(&self.page_focus, window);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .track_focus(&self.page_focus)
            .on_key_down(move |ev, window, cx| scroll_by_key(&scroll, ev, window, cx))
            .child(
                div()
                    .id("page")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(inside),
            )
            .vertical_scrollbar(&self.page_scroll)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .into_any_element()
    }

    /// It isn't there, or not yet.
    fn no_page(&self, t: &Tokens, cx: &App) -> AnyElement {
        if let Some(says) = self.unable(t, cx) {
            return div().flex_1().min_h_0().child(says).into_any_element();
        }
        let contracts = self.shared.contracts.read(cx);
        let (title, why) = match (contracts.is_silent(), contracts.is_answered()) {
            // It may be of the one who wasn't answered.
            (true, _) => ("EVE Didn't Answer", "Dopamisk asks again in a minute."),
            (false, true) => (
                "Contract Not Found",
                "EVE only has those of the last 30 days.",
            ),
            (false, false) => ("Asking EVE…", ""),
        };
        let nothing = div().into_any_element();
        let says = middle(icons::CONTRACT, title, why, nothing, t);
        div().flex_1().min_h_0().child(says).into_any_element()
    }

    /// « and », as in Opportunities. From a page that Notifications opened,
    /// « leads to the list.
    fn crumb(&self, t: &Tokens, window: &Window, cx: &App) -> Div {
        let (back, forward) = (NavigationDirection::Back, NavigationDirection::Forward);
        let state = self.state.clone();
        let to_back = Button::icon_only("back", art::icon(art::BACK), "Back")
            .bare()
            .small()
            .on_click(
                move |_, window, cx| match history::can_go(back, window, cx) {
                    true => history::go(back, window, cx),
                    false => state.update(cx, |s, cx| s.show(At::List, cx)),
                },
            );
        let to_forward = Button::icon_only("forward", art::icon(art::FORWARD), "Forward")
            .bare()
            .small()
            .disabled(!history::can_go(forward, window, cx))
            .on_click(move |_, window, cx| history::go(forward, window, cx));
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::CRUMB)
            .pl(size::S12)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(to_back)
            .child(to_forward)
            .child(div().pl(size::S8).child("Contract"))
    }

    fn facts(
        &self,
        c: &Contract,
        learned: &Learned,
        ends: Option<String>,
        two: bool,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = now();
        let view = cx.entity();
        let says = |says: String| div().child(says).into_any_element();
        let when = |at: Option<i64>| at.map(|at| says(format!("{}, {}", clock(at), ago(now - at))));
        let who = |place: usize, ids: &[u64]| -> Option<AnyElement> {
            let names = ids.iter().filter_map(|id| learned.names.of(*id));
            let words = Words::join(names, " · ");
            let is_known = !words.is_empty();
            is_known.then(|| named(("who", place), &words, c.id, &view).into_any_element())
        };
        let for_corporation = c.for_corporation.then_some(c.issuer_corporation);
        let availability = match (c.assignee, learned.names.of(c.assignee)) {
            (0, _) => Some("Public".into()),
            (_, None) => Some("Private".into()),
            (_, Some(name)) => Some(Words::join(["Private".into(), name], " · ")),
        };
        let availability =
            availability.map(|words| named(("to", 0), &words, c.id, &view).into_any_element());
        let is_courier = c.kind == Kind::Courier;
        let place = |id: Option<u64>, key| self.place(id?, c.id, key, learned, t, cx);
        let is_open = matches!(c.status, Status::Outstanding | Status::InProgress);
        let expires = c.expires().map(|at| match &ends {
            Some(ends) if c.status == Status::Outstanding => says(format!("{}, {ends}", clock(at))),
            _ if at <= now => says(format!("{}, {}", clock(at), ago(now - at))),
            _ => says(clock(at)),
        });
        let days = c.days_to_complete.filter(|_| is_courier);
        let days = days.map(|days| {
            let s = if days == 1 { "" } else { "s" };
            says(format!("{days} day{s}"))
        });
        let due = due(c).filter(|_| c.status == Status::InProgress);
        let due = due.map(|at| {
            let much = match at > now {
                true => format!("{} left", left(at - now)),
                false => ago(now - at),
            };
            says(format!("{}, {much}", clock(at)))
        });
        let volume = c.volume.filter(|volume| *volume > 0.);
        let volume = volume.map(|volume| match volume < 10. {
            true => says(format!("{volume:.2} m³")),
            false => says(format!("{} m³", grouped(volume))),
        });
        // What it is and where, then when and how much.
        let what = [
            ("Type", Some(says(c.kind.name().into()))),
            ("Issued By", who(0, &[c.issuer, c.issuer_corporation])),
            (
                "On Behalf Of",
                for_corporation.and_then(|corporation| who(2, &[corporation])),
            ),
            ("Availability", availability),
            ("Accepted By", who(1, &[c.acceptor])),
            ("Contract Status", Some(says(model::status(c, now).into()))),
            ("Location", place(c.start, "location")),
            (
                "Destination",
                place(c.end.filter(|_| is_courier), "destination"),
            ),
        ];
        let when = [
            ("Volume", volume),
            ("Issued Date", when(c.issued())),
            ("Expiration Date", expires.filter(|_| is_open)),
            ("Accepted", when(c.accepted())),
            ("Complete In", days),
            ("Complete By", due),
            ("Completed", when(c.completed())),
        ];
        let rows = |of: Vec<(&'static str, Option<AnyElement>)>| {
            let rows = of.into_iter();
            let rows = rows.filter_map(|(label, inside)| Some(fact(label, inside?, t)));
            div().flex().flex_col().flex_1().min_w_0().children(rows)
        };
        let both = div()
            .flex()
            .child(rows(what.into()))
            .child(rows(when.into()));
        match two {
            true => both.gap(size::S24),
            false => both.flex_col(),
        }
    }

    /// A station or a structure, and its system, which leads to the map.
    fn place(
        &self,
        id: u64,
        of: u64,
        key: &'static str,
        learned: &Learned,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let system = system_of(id, learned);
        let station = eve_data::universe().station_name(id);
        let name = station.or(learned.names.structures.get(&id).map(String::as_str));
        let name = match (name, system) {
            // Most start with the system, which is there already.
            (Some(name), Some(system)) => {
                let of = model::name_of(system);
                let rest = name.strip_prefix(of).filter(|rest| rest.starts_with(' '));
                Some(tidy(rest.unwrap_or(name).trim_start(), LONGEST))
            }
            (Some(name), None) => Some(tidy(name, LONGEST)),
            (None, Some(_)) => None,
            (None, None) => Some("Unknown Structure".into()),
        };
        let universe = eve_data::universe();
        let region = system_of(id, learned)
            .and_then(|system| universe.region(universe.systems[system].region))
            .map(|region| region.name.clone());
        let name = Words::join(name.into_iter().chain(region), " · ");
        let name = (!name.is_empty()).then(|| name.to_string());
        let system = system.map(|system| self.system(&cx.entity(), of, system, key, t));
        Some(
            div()
                .flex()
                .gap(size::S4)
                .children(system)
                .children(name.map(|name| div().min_w_0().child(name)))
                .into_any_element(),
        )
    }

    /// What each side gives.
    fn deal(
        &self,
        c: &Contract,
        learned: &Learned,
        two: bool,
        t: &Tokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let some = |isk: Option<f64>| isk.filter(|isk| *isk > 0.);
        let line = |says: String| div().child(says);
        if c.kind == Kind::Courier {
            let of = |title, pays| Some(part(title, vec![line(isk(some(pays)?))], t));
            let both = [of("Reward", c.reward), of("Collateral", c.collateral)];
            let mut parts: Vec<_> = both.into_iter().flatten().collect();
            if two && parts.len() == 2 {
                let halves = parts.drain(..).map(|part| part.flex_1().min_w_0());
                let both = div().flex().gap(size::S24).children(halves);
                parts = vec![both];
            }
            let quiet = div().text_color(color(t.text_secondary));
            let sealed = quiet.child("EVE doesn't list what's in a courier contract.");
            parts.push(part("Contents", vec![sealed], t));
            return parts;
        }
        if c.kind == Kind::Unknown {
            return Vec::new();
        }
        let (mut pays, mut gets) = (Vec::new(), Vec::new());
        let price = some(c.price);
        match c.kind {
            Kind::Auction => {
                pays.extend(price.map(|price| line(format!("Starting bid {}", isk(price)))));
                let buyout = some(c.buyout);
                pays.extend(buyout.map(|buyout| line(format!("Buyout price {}", isk(buyout)))));
            }
            _ => pays.extend(price.map(|price| line(isk(price)))),
        }
        gets.extend(some(c.reward).map(|reward| line(isk(reward))));
        match learned.contents.get(&c.id) {
            Some(Some(items)) => {
                pays.extend(self.items(0, things(items, false, learned), window, cx));
                gets.extend(self.items(1, things(items, true, learned), window, cx));
            }
            unknown => {
                let says = match unknown {
                    Some(_) => "EVE doesn't say what's in it.",
                    None if self.shared.contracts.read(cx).is_stuck() => {
                        "EVE didn't answer. Dopamisk asks again in a minute."
                    }
                    None => "Asking EVE…",
                };
                let quiet = div().text_color(color(t.text_secondary));
                gets.push(quiet.child(says));
            }
        }
        for side in [&mut pays, &mut gets] {
            if side.is_empty() {
                side.push(line("Nothing".into()));
            }
        }
        let bids = (c.kind == Kind::Auction).then(|| part("Bids", self.bids(c, learned, t, cx), t));
        let both = [
            part("Buyer Will Pay", pays, t),
            part("Buyer Will Get", gets, t),
        ];
        both.into_iter().chain(bids).collect()
    }

    /// A table of what one side gives: `side` is which of the two on the
    /// page. None: it gives no items.
    fn items(
        &self,
        side: usize,
        mut all: Vec<Thing>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if all.is_empty() {
            return None;
        }
        // What was searched for is first.
        let term = self.term(cx);
        all.sort_by_key(|thing| !thing.name.to_lowercase().contains(&term));
        let prints = all.iter().any(|thing| thing.print.is_some());
        let narrow = content_size(window).width < size::CONTRACTS_NARROW;
        let mut columns = vec![
            TableColumn::new("Name", size::CONTRACT_NAME).grow(),
            TableColumn::new("Qty", size::CONTRACT_COUNT).right(),
        ];
        // The group of a blueprint says no more than its name.
        let groups = !(narrow && prints);
        let group = match narrow {
            true => size::CONTRACT_GROUP_NARROW,
            false => size::CONTRACT_GROUP,
        };
        if groups {
            columns.push(TableColumn::new("Type", group));
        }
        if prints {
            columns.push(TableColumn::new("Blueprint", size::CONTRACT_PRINT));
        }
        let columns = columns.into_iter().map(TableColumn::unsortable).collect();
        let (scroll, top) = &self.item_tables[side];
        let page = Page {
            scroll: self.page_scroll.clone(),
            top: top.get(),
        };
        let (view, all) = (cx.weak_entity(), Rc::new(all));
        let said = all.clone();
        let table = Table::new(
            ["buyer-pays", "buyer-gets"][side],
            columns,
            all.len(),
            scroll,
            move |row, i, window, cx| {
                let (t, thing) = (tokens(window, cx), &all[row]);
                match i {
                    0 => {
                        let there = view.upgrade().and_then(|view| {
                            let view = view.read(cx);
                            let known = view.shared.pilots.read(cx);
                            view.picture(thing.picture?, size::ROW_PICTURE, known)
                        });
                        let ink = color(t.text_secondary);
                        let picture = picture(there, size::ROW_PICTURE, icons::ASSETS, ink);
                        let name = Truncated::new(("item", row), thing.name.clone());
                        let named = (div().flex().items_center().w_full().min_w_0())
                            .gap(size::S8)
                            .child(picture)
                            .child(div().flex_1().min_w_0().child(name));
                        TableCell::Element(named.into_any_element())
                    }
                    1 => TableCell::Text(grouped(thing.count as f64).into()),
                    2 if groups => TableCell::Secondary(thing.group.into()),
                    _ => match thing.print {
                        Some(print) => TableCell::Text(print.name().into()),
                        None => TableCell::Empty,
                    },
                }
            },
        )
        .labels(move |row, _| {
            let thing = &said[row];
            let print = thing.print.map_or("", Print::name);
            Some(format!("{} {} {print}", grouped(thing.count as f64), thing.name).into())
        })
        .row_height(size::PICTURE_ROW)
        .within(Some(page));
        // Where it begins is only known once it's drawn, and so is how far the
        // page is scrolled, if that was past its end.
        let scrolled = self.page_scroll.offset().y;
        let (top, page) = (top.clone(), self.page_scroll.clone());
        let begins = canvas(
            move |bounds, window, _| {
                let now = bounds.origin.y - page.bounds().origin.y - page.offset().y;
                let moved = page.offset().y - scrolled;
                if (now - top.replace(now)).abs() >= size::LINE || moved.abs() >= size::LINE {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        );
        let begins = begins.absolute().top_0().left_0().size(size::LINE);
        Some(
            // Its cells begin where the page's other words do.
            div().relative().mx(-size::S8).child(begins).child(table),
        )
    }

    /// The pictures on the page of the contract that's open.
    pub(super) fn item_pictures(&self, cx: &App) -> Vec<Picture> {
        let At::Page(id) = self.at else {
            return Vec::new();
        };
        let learned = self.shared.contracts.read(cx).learned();
        let Some(Some(items)) = learned.contents.get(&id) else {
            return Vec::new();
        };
        let both = things(items, true, learned)
            .into_iter()
            .chain(things(items, false, learned));
        both.filter_map(|thing| thing.picture).collect()
    }

    /// The bids in an auction, the highest first.
    fn bids(
        &self,
        c: &Contract,
        learned: &Learned,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let (view, now) = (cx.entity(), now());
        let quiet = || div().text_color(color(t.text_secondary));
        let contracts = self.shared.contracts.read(cx);
        let bids = match contracts.bids(c.id) {
            Some([]) => return vec![quiet().child("None")],
            Some(bids) => bids,
            None if contracts.is_stuck() => {
                return vec![quiet().child("EVE didn't answer. Dopamisk asks again in a minute.")]
            }
            None => return vec![quiet().child("Asking EVE…")],
        };
        let line = |(i, bid): (usize, &Bid)| {
            let ago = bid.at().map(|at| Words::from(ago(now - at)));
            let by = learned.names.of(bid.bidder).into_iter().chain(ago);
            let by = Words::join(by, " · ");
            (div().flex().gap(size::S12))
                .child(div().flex_none().child(isk(bid.amount)))
                .child(quiet().min_w_0().child(named(("bid", i), &by, c.id, &view)))
        };
        bids.iter().enumerate().map(line).collect()
    }
}

/// What it is, and what's known of it.
fn fact(label: &'static str, inside: AnyElement, t: &Tokens) -> Div {
    div()
        .flex()
        .gap(size::S12)
        .py(size::S4)
        .border_b_1()
        .border_color(color(t.divider))
        .text_size(text::BODY)
        .child(
            div()
                .flex_none()
                .w(size::CONTRACT_LABEL)
                .text_color(color(t.text_secondary))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(color(t.text))
                .child(inside),
        )
}

/// A part of the page, under its title.
fn part(title: &'static str, lines: Vec<Div>, t: &Tokens) -> Div {
    let title = div()
        .text_size(text::PART)
        .text_color(color(t.text))
        .child(title);
    let lines = div()
        .flex()
        .flex_col()
        .gap(size::S4)
        .text_size(text::BODY)
        .text_color(color(t.text_strong))
        .children(lines);
    div()
        .flex()
        .flex_col()
        .gap(size::S8)
        .child(title)
        .child(lines)
}
