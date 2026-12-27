//! A site opened from the map, before anybody of mine scanned it: what it
//! holds when it's full. Nothing here is counted.

use std::sync::Arc;

use gpui::{div, prelude::*, AnyElement, Context, Pixels, Window};

use super::{named, number, rock, MiningWindowView, Pictures};
use crate::clock::ago;
use crate::eve_data::contents::Known;
use crate::map::mining::state;
use crate::mining::full::{amount, each_m3, from, source, up_to};
use crate::mining::price::Prices;
use crate::mining::tally::Amount;
use crate::mining::words::{name, short};
use crate::panel::kit::Tip as _;
use crate::panel::kit::{icons, middle, ring, Button, Table, TableCell, TableColumn, Truncated};
use crate::panel::mining::FullSite;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::{self, UiRequest};

const TITLE: &str = "A Full Site, Not Scanned Yet";
const THERE: &str = "Copy a survey scan: it takes the place of this, and the session begins.";

#[derive(Debug, Clone, PartialEq)]
pub struct FullShown {
    /// Its ISK, or its m³ without prices.
    large: String,
    small: String,
    /// What the map calls it, and what it's like there.
    says: String,
    /// Whose word its amounts are, if that matters, and what that means.
    source: Option<String>,
    from: String,
    /// The player's scans say them.
    is_scanned: bool,
    pub ores: Vec<FullOre>,
    place: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullOre {
    pub id: u32,
    isk: f64,
    m3: f64,
}

impl FullShown {
    pub fn new(full: &FullSite, prices: Prices, now: i64) -> Self {
        let all = amount(&full.holds, prices);
        let m3 = format!("{} m³", short(all.m3));
        let (large, small) = match (up_to(&full.holds, &all), each_m3(&all)) {
            (Some(isk), Some(each)) => (format!("{isk} ISK"), format!("{m3}, about {each}")),
            _ => (m3, String::new()),
        };
        let site = &full.site;
        let mut ores: Vec<FullOre> = (full.holds.ores.iter())
            .map(|(id, units)| {
                let amount = Amount::of([(id, units)], prices);
                FullOre {
                    id: *id,
                    isk: amount.isk,
                    m3: amount.m3,
                }
            })
            .collect();
        ores.sort_by(|a, b| b.isk.total_cmp(&a.isk).then(b.m3.total_cmp(&a.m3)));
        let said = ago(now - site.heard);
        FullShown {
            large,
            small,
            says: format!("{}, {}, said {said} ago", site.name, state(site, now)),
            source: source(&full.holds),
            from: from(&full.holds),
            is_scanned: full.holds.known != Known::Table,
            ores,
            place: full.place,
        }
    }
}

impl MiningWindowView {
    pub(super) fn full(
        &self,
        full: &FullShown,
        room: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let narrow = room < size::MINING_NARROW;
        if full.ores.is_empty() {
            return middle(TITLE, [THERE, ""], window, cx).into_any_element();
        }
        let quiet = || {
            div()
                .min_w_0()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
        };
        let site = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(size::S12)
            .child(
                ring(Vec::new(), t)
                    .text_color(color(t.text_strong))
                    .text_size(text::BODY)
                    .child("Full"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(quiet().truncate().child(TITLE))
                    .child(
                        div()
                            .id("full-worth")
                            .tip(full.from.clone())
                            .truncate()
                            .text_size(text::FIGURE)
                            .line_height(size::FIGURE_LINE)
                            .text_color(color(t.text_strong))
                            .child(full.large.clone()),
                    )
                    .children((!full.small.is_empty()).then(|| {
                        let small = quiet().truncate().text_color(color(t.text));
                        small.child(full.small.clone())
                    }))
                    .children(full.source.clone().map(|source| {
                        let source = Truncated::new("full-source", source);
                        quiet().child(source.note(full.from.clone()))
                    }))
                    .child(quiet().child(Truncated::new("full-says", full.says.clone()))),
            );
        let place = full.place;
        let map = Button::new("full-map", "Show on Map")
            .icon(icons::MAP)
            .on_click(move |_, _, _| {
                panel_bridge::request(UiRequest::ShowOnMap(Some(place)));
            });
        let mining = self.shared.mining.clone();
        let forget = full.is_scanned.then(|| {
            Button::new("forget-scanned", "Forget Scanned Amounts")
                .tip("What's known without your scans counts again")
                .on_click(move |_, _, cx| mining.update(cx, |m, cx| m.forget_scanned(cx)))
        });
        let there = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .items_start()
            .gap(size::S4)
            .child(quiet().child("When You're There"))
            .child(quiet().text_color(color(t.text)).child(THERE))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(size::S8)
                    .child(map)
                    .children(forget),
            );
        let edge = color(t.divider);
        let numbers = div()
            .flex()
            .flex_none()
            .gap(size::S12)
            .px(size::S12)
            .py(size::S8)
            .when(narrow, |d| d.flex_col())
            .child(match narrow {
                true => site.flex_none(),
                false => site,
            })
            .child(match narrow {
                true => there
                    .flex_none()
                    .border_t_1()
                    .border_color(edge)
                    .pt(size::S8),
                false => there.border_l_1().border_color(edge).pl(size::S12),
            });
        let pictures = Arc::new(self.pictures(window, cx));
        let table = self.full_ores(narrow, full.ores.len(), pictures, cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(numbers)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(edge)
                    .child(table),
            )
            .into_any_element()
    }

    fn full_ores(
        &self,
        narrow: bool,
        rows: usize,
        pictures: Arc<Pictures>,
        cx: &mut Context<Self>,
    ) -> Table {
        let mut columns = vec![
            TableColumn::new("Ore", size::MINING_NAME).grow(),
            TableColumn::new("ISK", size::MINING_AMOUNT)
                .tip("All of it, at the prices in Settings, under Mining")
                .right(),
        ];
        // In the order of a session's.
        if !narrow {
            columns.push(TableColumn::new("ISK per m³", size::MINING_EACH).right());
        }
        columns.push(TableColumn::new("m³", size::MINING_AMOUNT).right());
        let view = cx.weak_entity();
        Table::new(
            "full-ores",
            columns,
            rows,
            &self.ore_scroll,
            move |row, i, window, cx| {
                let t = tokens(window, cx);
                let there = view.upgrade();
                let there = there.as_ref().and_then(|v| v.read(cx).shown.full.as_ref());
                let Some(ore) = there.and_then(|full| full.ores.get(row)) else {
                    return TableCell::Empty;
                };
                let some = |n: f64| match n > 0. {
                    true => short(n),
                    false => "–".into(),
                };
                let why = |n: f64| (n <= 0.).then_some("EVE has no price for it");
                match if narrow && i == 2 { 3 } else { i } {
                    0 => {
                        let called = name(ore.id);
                        let rock = rock(pictures.ores.get(&ore.id), called, t);
                        TableCell::Element(named(("full-ore", row), rock, called.into()))
                    }
                    1 => number(("full-isk", row), some(ore.isk), why(ore.isk), false, t),
                    2 => number(
                        ("full-each", row),
                        some(ore.isk / ore.m3.max(1.)),
                        why(ore.isk),
                        false,
                        t,
                    ),
                    _ => number(("full-m3", row), some(ore.m3), None, false, t),
                }
            },
        )
        .row_height(size::PICTURE_ROW)
    }
}
