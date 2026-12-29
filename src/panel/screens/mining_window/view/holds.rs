//! What's in the miners' holds: the rows under a miner in their table, and the
//! line that says what was just done to a hold.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, IntoElement, Pixels, Point, Role, SharedString,
    WeakEntity, Window,
};

use super::{clock, named, rock, MiningWindowView, Pictures};
use crate::mining::holds::{volume, Inside, Stacks};
use crate::mining::rows::{Miner, AT_LEAST, UNKNOWN};
use crate::mining::words::{name, short};
use crate::panel::kit::{
    icons, set_text, Button, Dropdown, InputEvent, InputState, Link, MenuItem, Note, TextInput,
    Tip as _, Tone, Truncated, ROW,
};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;
use crate::scanner::thousands;

/// The most m³ a hold can be said to take.
const SIZE_MOST: u64 = 10_000_000;

/// A row of the miners' table.
#[derive(Debug, Clone, Copy)]
pub(super) enum Line {
    Miner(usize),
    /// Under one that's open: where the count is from, a stack, what isn't
    /// known, and what can be done.
    About(usize),
    Stack(usize, usize),
    Other(usize),
    Do(usize),
}

impl MiningWindowView {
    pub(super) fn size_of(&self, who: &str, cx: &App) -> String {
        let size = self.shared.crew.read(cx).hold(who);
        let size = size.and_then(|hold| hold.size);
        size.map_or(String::new(), |m3| thousands(m3.round() as u64))
    }

    /// Open what's in `who`'s hold, or fold it again.
    pub(super) fn toggle(&mut self, who: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open.remove(who) {
            self.open.insert(who.to_string());
            let name = who.to_string();
            let field = cx.new(|cx| InputState::new(window, cx));
            let sub = cx.subscribe_in(&field, window, move |this, field, ev, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    let typed = field.read(cx).value().to_string();
                    this.size_typed(&name, &typed, cx);
                    set_text(field, &this.size_of(&name, cx), window, cx);
                }
            });
            set_text(&field, &self.size_of(who, cx), window, cx);
            self.sizes.insert(who.to_string(), (field, sub));
        } else {
            self.sizes.remove(who);
        }
        cx.notify();
    }

    /// Nothing for what's known of the ship.
    fn size_typed(&self, who: &str, typed: &str, cx: &mut Context<Self>) {
        let m3 = match typed.trim() {
            "" => None,
            typed => match crate::mining::survey::units(typed) {
                Some(m3 @ 1..=SIZE_MOST) => Some(m3 as f64),
                _ => return,
            },
        };
        // One that wasn't changed stays as it was: learned, or from the data.
        if m3.is_some() && typed == self.size_of(who, cx) {
            return;
        }
        let crew = self.shared.crew.clone();
        crew.update(cx, |c, cx| c.set_hold_size(who, m3, cx));
    }

    /// Those of the miners' table now.
    pub(super) fn list(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for (i, miner) in self.shown.miners.iter().enumerate() {
            lines.push(Line::Miner(i));
            if !self.open.contains(&miner.of.name) {
                continue;
            }
            lines.push(Line::About(i));
            if let Some(hold) = &miner.hold {
                lines.extend((0..hold.stacks.len()).map(|k| Line::Stack(i, k)));
                lines.extend((hold.other >= 1.).then_some(Line::Other(i)));
            }
            lines.push(Line::Do(i));
        }
        lines
    }

    pub(super) fn miner(&self, row: usize) -> Option<&Miner> {
        match self.lines.get(row)? {
            Line::Miner(i) => self.shown.miners.get(*i),
            _ => None,
        }
    }

    /// Who's picked with this row. From the keyboard it may be one under a
    /// miner: down from them goes on to the next.
    pub(super) fn picked(&self, row: usize) -> Option<String> {
        let name = |line: &Line| Some(self.of(*line)?.of.name.clone());
        let who = name(self.lines.get(row)?)?;
        if self.miner(row).is_some() || self.selected.as_ref() != Some(&who) {
            return Some(who);
        }
        let mut after = self.lines[row..].iter();
        let next = after.find(|line| matches!(line, Line::Miner(_)));
        next.and_then(name).or(Some(who))
    }

    /// Whose a row is. The rows are from the last time it was drawn: there
    /// may be fewer miners by now.
    fn of(&self, line: Line) -> Option<&Miner> {
        let (Line::Miner(i) | Line::About(i) | Line::Stack(i, _) | Line::Other(i) | Line::Do(i)) =
            line;
        self.shown.miners.get(i)
    }

    /// A row under a miner: what's in the hold, or what to do about it.
    pub(super) fn detail(
        &self,
        row: usize,
        pictures: &Pictures,
        view: &WeakEntity<Self>,
        narrow: bool,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let t = tokens(window, cx);
        let line = *self.lines.get(row)?;
        let miner = self.of(line)?;
        let place = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .size_full()
            .pl(size::MINING_INDENT)
            .pr(size::S8)
            .bg(color(t.surface_sunken));
        let number = |says: String, wide| {
            let ink = color(match says.as_str() {
                "–" => t.text_secondary,
                _ => t.text,
            });
            div()
                .flex()
                .flex_none()
                .justify_end()
                .w(wide)
                .text_color(ink)
                .child(says)
        };
        let prices = self.shared.crew.read(cx).prices(self.shown.terms);
        let drawn = match line {
            Line::Miner(_) => return None,
            Line::About(_) => {
                let says = Truncated::new(("about-hold", row), about(miner.hold.as_ref()));
                place.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color(t.text_secondary))
                        .child(says),
                )
            }
            Line::Stack(_, k) => {
                let (id, units) = *miner.hold.as_ref()?.stacks.get(k)?;
                let m3 = volume(&Stacks::from([(id, units)]));
                let isk = prices.worth(id).map(|w| {
                    let other = if w.other { "*" } else { "" };
                    format!("{}{other}", short(w.each_m3 * m3))
                });
                // The picture says that it's compressed, where there's no room.
                let short = name(id).strip_prefix("Compressed ").filter(|_| narrow);
                let rock = rock(pictures.ores.get(&id), short.unwrap_or(name(id)), false, t);
                place
                    .child(div().flex_1().min_w_0().child(named(
                        ("stack", row),
                        rock,
                        short.unwrap_or(name(id)).to_string(),
                    )))
                    .child(number(
                        thousands(units),
                        if narrow {
                            size::MINING_SHARE
                        } else {
                            size::MINING_PACE
                        },
                    ))
                    .child(number(format!("{} m³", tenths(m3)), size::MINING_AMOUNT))
                    .when(!narrow, |d| {
                        let isk = isk.map_or("–".into(), |isk| format!("{isk} ISK"));
                        d.child(number(isk, size::MINING_AMOUNT))
                    })
            }
            Line::Other(_) => {
                let m3 = miner.hold.as_ref()?.other;
                place
                    .text_color(color(t.text_secondary))
                    .child(div().flex_1().child("Not in the logs"))
                    .child(number(format!("{} m³", tenths(m3)), size::MINING_AMOUNT))
                    .when(!narrow, |d| {
                        d.child(number("–".into(), size::MINING_AMOUNT))
                    })
            }
            Line::Do(_) => place.child(self.actions(miner, view, narrow, cx)),
        };
        Some(drawn.into_any_element())
    }

    fn actions(
        &self,
        miner: &Miner,
        view: &WeakEntity<Self>,
        narrow: bool,
        cx: &App,
    ) -> impl IntoElement {
        let who = miner.of.name.clone();
        let id = |what: &str| SharedString::from(format!("{what}-{who}"));
        let button = |what: &str, icon, label: &'static str| match narrow {
            true => Button::icon_only(id(what), icon, label),
            false => Button::new(id(what), label).icon(icon),
        };
        let (paste, name) = (view.clone(), who.clone());
        let set = button("set-hold", icons::PASTE, "Set from Clipboard")
            .tip(
                "Set from Clipboard\nWhat you copied in the mining hold: click in it, then \
                  press Ctrl+A and Ctrl+C",
            )
            .on_click(move |_, _, cx| {
                let _ = paste.update(cx, |v, cx| v.paste(Some(name.clone()), cx));
            });
        let is_known = self.shared.crew.read(cx).ship(&who).is_some();
        let field = self.sizes.get(&who).filter(|_| is_known).map(|(field, _)| {
            div()
                .id(id("hold-size"))
                .flex()
                .items_center()
                .gap(size::S8)
                .child("Hold Size")
                .child(
                    div()
                        .w(size::MINING_SIZE)
                        .child(TextInput::new(field).accessibility_label("Hold size in m³")),
                )
                .child("m³")
                .tip(
                    "What the hold takes, as EVE shows it. Skills change it for some ships. \
                     Empty it to go by the ship and what the logs teach.",
                )
        });
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(size::S8)
            .child(set)
            .child(div().flex_1())
            .children(field)
    }

    /// It was emptied.
    pub(super) fn clear_row(&self, row: usize, cx: &mut Context<Self>) {
        if let Some(miner) = self.miner(row).filter(|_| self.shown.holds) {
            let who = [miner.of.name.clone()];
            (self.shared.crew).update(cx, |c, cx| c.emptied(&who, cx));
        }
    }

    /// All that are listed, at the end of the header.
    pub(super) fn clear_all(&self, narrow: bool) -> Option<AnyElement> {
        if !self.shown.holds {
            return None;
        }
        let miners = self.shown.miners.iter();
        let all: Vec<String> = miners.map(|miner| miner.of.name.clone()).collect();
        let crew = self.shared.crew.clone();
        let clear = Link::to("clear-holds", "Clear All", move |cx| {
            crew.update(cx, |c, cx| c.emptied(&all, cx));
        });
        let tip = "Clear All Holds\nMining holds were emptied";
        let clear = clear.icon(icons::empty_hold(), narrow).tip(tip);
        Some(clear.into_any_element())
    }

    pub(super) fn hold_menu(
        &mut self,
        row: usize,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Also on one of the rows under a miner.
        let miner = self.lines.get(row).and_then(|line| self.of(*line));
        let Some(who) = miner.filter(|_| self.shown.holds) else {
            return;
        };
        let who = who.of.name.clone();
        let (view, crew) = (cx.weak_entity(), self.shared.crew.clone());
        let (name, cleared) = (who.clone(), who.clone());
        let set = MenuItem::new("Set from Clipboard", move |_, cx| {
            let _ = view.update(cx, |v, cx| v.paste(Some(name.clone()), cx));
        });
        let clear = MenuItem::new("Clear Hold", move |_, cx| {
            crew.update(cx, |c, cx| c.emptied(std::slice::from_ref(&cleared), cx));
        });
        self.selected = Some(who);
        cx.notify();
        let items = vec![
            clear
                .icon(icons::empty_hold())
                .more("Mining hold was emptied"),
            set.icon(icons::PASTE),
        ];
        (self.menu).update(cx, |menu, cx| {
            menu.open(vec![items], at, by_key, window, cx)
        });
    }

    /// What was just done to a hold, or whose it is.
    pub(super) fn holds_line(&self, narrow: bool, window: &Window, cx: &App) -> Option<Div> {
        let t = tokens(window, cx);
        let line = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .min_h(size::FORM_ROW)
                .px(size::S12)
                .border_t_1()
                .border_color(color(t.divider))
        };
        let words = |says: &String, tone| {
            div()
                .flex_1()
                .min_w_0()
                .child(Note::new(says.clone(), tone).dense())
        };
        let crew = self.shared.crew.clone();
        if let Some(asks) = &self.shown.asks {
            let drop = Button::new("no-hold", "Not a Hold").on_click(move |_, _, cx| {
                crew.update(cx, |o, cx| {
                    o.asking = None;
                    cx.notify();
                })
            });
            let pick = Dropdown::new(&self.whose)
                .placeholder("Pick a Character")
                .accessibility_label("Whose hold it is");
            return Some(
                line()
                    // The question is over its answers.
                    .when(narrow, |d| d.flex_wrap().py(size::S8))
                    .child(words(asks, Tone::Normal).when(narrow, |d| d.flex_none().w_full()))
                    .child(div().w(size::MAP_SEARCH).child(pick))
                    .child(drop),
            );
        }
        let (says, is_problem, can_undo) = self.shown.said.as_ref()?;
        let tone = match is_problem {
            true => Tone::Negative,
            false => Tone::Normal,
        };
        let undo = can_undo.then(|| {
            Button::new("undo-hold", "Undo")
                .on_click(move |_, _, cx| crew.update(cx, |c, cx| c.undo_hold(cx)))
        });
        Some(line().child(words(says, tone)).children(undo))
    }
}

impl MiningWindowView {
    /// Who unloaded in a station, and it isn't known if that was all.
    pub(super) fn unloaded_line(&self, window: &Window, cx: &App) -> Option<Div> {
        let t = tokens(window, cx);
        let (asks, are_more) = self.shown.unloaded.clone()?;
        let crew = self.shared.crew.clone();
        let label = if are_more {
            "Clear Holds"
        } else {
            "Clear Hold"
        };
        let edge = div().absolute().left_0().top_0().bottom_0().w(size::S2);
        let line = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .min_h(size::FORM_ROW)
            .px(size::S12)
            .border_t_1()
            .border_color(color(t.divider))
            .child(edge.bg(color(t.act_on)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Note::new(asks, Tone::Normal).dense()),
            )
            .child(
                Button::new("clear-unloaded", label)
                    .on_click(move |_, _, cx| crew.update(cx, |c, cx| c.clear_unloaded(cx))),
            );
        Some(line)
    }
}

/// Where the count of a hold is from.
fn about(hold: Option<&Inside>) -> String {
    let Some(hold) = hold.filter(|h| h.m3.is_some()) else {
        return UNKNOWN.into();
    };
    if hold.is_at_least {
        return AT_LEAST.into();
    }
    match (hold.said, hold.is_exact) {
        (Some((at, true)), true) if hold.is_unloaded => {
            format!("Unloaded in a station at {}", clock(at))
        }
        (Some((at, true)), false) if hold.is_unloaded => {
            format!(
                "Unloaded in a station at {}, plus what was mined since",
                clock(at)
            )
        }
        (Some((at, true)), true) => format!("Empty since {}", clock(at)),
        (Some((at, false)), true) => format!("As copied at {}", clock(at)),
        (Some((at, true)), false) => format!("Emptied at {}, counted since", clock(at)),
        (Some((at, false)), false) => format!("Copied at {}, counted since", clock(at)),
        (None, _) => "Counted since the last compression or full hold".into(),
    }
}

/// "4,372.1", as EVE shows it.
fn tenths(m3: f64) -> String {
    let tenths = (m3 * 10.).round() as u64;
    match tenths % 10 {
        0 => thousands(tenths / 10),
        part => format!("{}.{part}", thousands(tenths / 10)),
    }
}

/// The sign that empties a hold, after it: only there on a row that's lit up.
pub(super) fn clear_mark(
    row: usize,
    who: &str,
    chosen: bool,
    view: WeakEntity<MiningWindowView>,
    t: Tokens,
) -> impl IntoElement {
    div()
        .id(("clear-hold", row))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size::TAB_CLOSE)
        .text_color(color(t.text))
        .when(!chosen, |d| d.invisible().group_hover(ROW, |s| s.visible()))
        .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
        .active(|s| s.bg(color(t.pressed)))
        .role(Role::Button)
        .aria_label(format!("Clear {who}'s Hold"))
        .tip("Clear Hold (Delete)\nMining hold was emptied")
        .on_click(move |ev, _, cx| {
            cx.stop_propagation();
            // The first click may have moved another miner's row here.
            if ev.click_count() < 2 {
                let _ = view.update(cx, |v, cx| v.clear_row(row, cx));
            }
        })
        .child(icons::empty_hold().size(size::ICON))
}

/// Opens what's in a hold.
pub(super) fn caret(
    row: usize,
    who: &str,
    open: bool,
    view: WeakEntity<MiningWindowView>,
    t: Tokens,
) -> Div {
    let who = who.to_string();
    let icon = match open {
        true => icons::caret_down(),
        false => icons::caret_right(),
    };
    let caret = div()
        .id(("hold-caret", row))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(size::S16)
        .h(size::ROW_PICTURE)
        .cursor_pointer()
        .text_color(color(t.text_secondary))
        .hover(|s| s.text_color(color(t.text_strong)))
        .tip(if open {
            "Fold the Hold"
        } else {
            "What's in the Hold"
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            let _ = view.update(cx, |v, cx| v.toggle(&who, window, cx));
        })
        .child(icon.size(size::ICON_SMALL));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .child(caret)
}
