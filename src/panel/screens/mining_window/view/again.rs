//! The line under the tabs when a site was scanned again: that it's the same
//! one, or whether it is. And whether its scan is of a full site.

use gpui::{div, prelude::*, App, Context, Div, Entity, Pixels, Window};

use super::MiningWindowView;
use crate::mining::full::all_of;
use crate::mining::learned::News;
use crate::mining::price::Prices;
use crate::mining::sessions::{at, Told};
use crate::mining::tally::Amount;
use crate::mining::words::short;
use crate::panel::kit::{icons, Button, Note, Tone};
use crate::panel::mining::Mining;
use crate::panel::theme::{color, size, tokens};

#[derive(Debug, Clone, PartialEq)]
pub enum Hint {
    Asks,
    Again(String),
    Split(String),
    /// Whether to keep the scan's amounts for all sites like it.
    Full(String),
    Taught(String),
}

impl Hint {
    /// What else there's to say of the tab `id`, but for `told`.
    pub fn of(mining: &Mining, id: u64, told: Option<Hint>) -> Option<Self> {
        if let Some(taught) = mining.taught.as_ref().filter(|t| t.tab == id) {
            return Some(Hint::Taught(taught.says.clone()));
        }
        told.or_else(|| {
            let (fresh, news) = mining.teaches(id)?;
            let asks = fresh.is_still && !fresh.is_declined && news == News::More;
            let site = fresh.site.filter(|_| asks)?;
            Some(Hint::Full(format!(
                "Nothing mined here yet? Its amounts can be kept for {}.",
                all_of(&site)
            )))
        })
    }

    pub fn new(told: &Told, prices: Prices, now: i64) -> Self {
        match told {
            Told::Asks => Hint::Asks,
            Told::Split { since } => Hint::Split(format!(
                "Split. What was mined since {} is in this new tab.",
                at(*since, now)
            )),
            Told::Again {
                rocks,
                others,
                since,
            } => {
                let by = match rocks {
                    0 => String::new(),
                    1 => ", by its untouched rock".to_string(),
                    n => format!(", by its {n} untouched rocks"),
                };
                let others = Amount::of(others, prices);
                let took = match others {
                    Amount { m3, .. } if m3 < 1. => "Nobody else mined".to_string(),
                    Amount { isk, .. } if isk > 0. => {
                        format!("Others mined about {} ISK", short(isk))
                    }
                    Amount { m3, .. } => format!("Others mined about {} m³", short(m3)),
                };
                let since = at(*since, now);
                Hint::Again(format!(
                    "Same site as before{by}. {took} since your scan at {since}."
                ))
            }
        }
    }
}

impl MiningWindowView {
    pub(super) fn site_line(&self, room: Pixels, window: &Window, cx: &App) -> Option<Div> {
        let t = tokens(window, cx);
        let hint = self.shown.told.as_ref()?;
        let id = self.shown.tabs.get(self.shown.tab)?.id;
        let button =
            |name: &'static str, label, does: fn(&mut Mining, u64, &mut Context<Mining>)| {
                let mining: Entity<Mining> = self.shared.mining.clone();
                Button::new(name, label)
                    .on_click(move |_, _, cx| mining.update(cx, |m, cx| does(m, id, cx)))
            };
        let dismiss = |does: fn(&mut Mining, u64, &mut Context<Mining>)| {
            let mining: Entity<Mining> = self.shared.mining.clone();
            Button::icon_only("dismiss-line", icons::REMOVE, "Dismiss")
                .on_click(move |_, _, cx| mining.update(cx, |m, cx| does(m, id, cx)))
        };
        let narrow = room < size::MINING_ASKS && *hint == Hint::Asks;
        let (says, edge) = match hint {
            Hint::Asks => (
                "Is it the same site? It could be: the same ores, and none has more than \
                 before. But hardly a rock is as it was.",
                t.act_on,
            ),
            Hint::Again(says) | Hint::Split(says) | Hint::Full(says) | Hint::Taught(says) => {
                (says.as_str(), t.primary)
            }
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .when(narrow, |d| d.flex_none().w_full())
            .child(Note::new(says.to_string(), Tone::Normal).dense());
        let line = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .min_h(size::FORM_ROW)
            .px(size::S12)
            .py(size::S4)
            .when(narrow, |d| d.flex_wrap())
            .border_t_1()
            .border_color(color(t.divider))
            .relative()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(size::S2)
                    .bg(color(edge)),
            )
            .child(words);
        Some(match hint {
            Hint::Asks => line
                .child(button(
                    "another-site",
                    "It's Another Site",
                    Mining::split_session,
                ))
                .child(button("same-site", "Same Site", Mining::told_heard)),
            Hint::Split(_) => line.child(button("undo-split", "Undo", Mining::join_session)),
            Hint::Again(_) => line.child(dismiss(Mining::told_heard)),
            Hint::Full(_) => line
                .child(button("keep-full", "Keep Them", |m, id, cx| {
                    m.use_as_full(id, None, cx)
                }))
                .child(dismiss(Mining::decline)),
            Hint::Taught(_) => line
                .child(button("undo-taught", "Undo", Mining::undo_taught))
                .child(dismiss(Mining::taught_heard)),
        })
    }
}
