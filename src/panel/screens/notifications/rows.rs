//! How each line of the list is drawn. In a wide window the timer, who was
//! told and when are at the right; in a narrow one there's less of each.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, AnyElement, Div, ElementId, Entity,
    FontWeight, Pixels, SharedString,
};
use gpui_component::Icon;

use super::model::{day_words, left, since_words, Attack, Line, Similar};
use super::view::NotificationsView;
use crate::config::NotificationSettings;
use crate::eve_data;
use crate::eve_notifications::message::Message;
use crate::panel::kit::{self, icons, Link, Tip as _, Truncated};
use crate::panel::pilots::Known;
use crate::panel::screens::intel_window::messages::clock;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens, ATTACKED};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// How much sooner than the title what it's about is cut.
const CUT_FIRST: f32 = 1000.;
/// Whose portraits there's room for.
const FACES: usize = 3;

/// How big the picture of what it's about is.
pub fn picture(compact: bool) -> Pixels {
    match compact {
        true => size::POPUP_PICTURE,
        false => size::ASSET_PICTURE,
    }
}

/// How high the row of one is.
pub fn height(compact: bool) -> Pixels {
    match compact {
        true => size::CHECK_ROW,
        false => size::ASSET_PICTURE + size::S16,
    }
}

/// What the rows are drawn from.
pub struct Drawing<'a> {
    pub view: &'a Entity<NotificationsView>,
    pub this: &'a NotificationsView,
    pub known: &'a Known,
    pub who: &'a Standings,
    pub own: &'a NotificationSettings,
    pub unseen: &'a HashSet<u64>,
    pub now: i64,
    pub narrow: bool,
    /// Whether there's room to say what the time that's left is until.
    pub timer_words: bool,
    pub t: &'a Tokens,
}

impl Drawing<'_> {
    pub fn line(&self, line: &Rc<Line>) -> AnyElement {
        match &**line {
            Line::UnderAttack => self.band("Under Attack", Some("until it's over")),
            Line::Day(day) => self.band(day_words(*day, self.now), None),
            Line::Attack(attack) => self.attack(attack),
            Line::One(message) => self.one(message),
            Line::Similar(similar) => self.similar(similar),
            Line::Of {
                message,
                titled,
                says,
            } => self.of(message, *titled, says.clone()),
            Line::More { group, count } => self.more(*group, *count),
        }
    }

    fn band(&self, title: impl Into<SharedString>, more: Option<&'static str>) -> AnyElement {
        let t = self.t;
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(size::S8)
            .h(size::TABLE_ROW)
            .px(size::S12)
            .bg(color(t.surface_header))
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(
                (div().font_weight(FontWeight::BOLD))
                    .text_color(color(t.text))
                    .child(title.into()),
            )
            .children(more)
            .into_any_element()
    }

    /// A row, with the dot if it's new.
    fn row(&self, new: bool) -> Div {
        let t = self.t;
        let dot = new.then(|| {
            div()
                .absolute()
                .left(size::S4)
                .top((height(self.own.compact) - size::NEWS_DOT) / 2.)
                .size(size::NEWS_DOT)
                .rounded_full()
                .bg(color(t.primary))
        });
        div()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .gap(size::S12)
            .h(height(self.own.compact))
            .pl(size::S16)
            // The scrollbar lies over them.
            .pr(size::S16)
            .text_size(text::BODY)
            .when(!self.own.compact, |d| {
                d.border_b_1().border_color(color(t.divider))
            })
            .children(dot)
    }

    fn one(&self, message: &Rc<Message>) -> AnyElement {
        let details = message.details(self.who).join(" · ");
        self.row(self.unseen.contains(&message.id))
            .children(self.about(message.picture))
            .child(self.words(message, message.danger, false, None, details))
            .children(self.timer(message, false))
            .child(self.faces(message.id, &message.to))
            .child(self.time(message.time))
            .into_any_element()
    }

    /// On top while it goes on, with what else was told of it.
    fn attack(&self, attack: &Attack) -> AnyElement {
        let t = self.t;
        let (first, key) = (&attack.first, attack.key);
        let mut told = attack.others.iter().chain([first]);
        let new = told.any(|m| self.unseen.contains(&m.id));
        let others = !attack.others.is_empty();
        let details = {
            let known = first.details(self.who).into_iter();
            known.chain(attack.before()).collect::<Vec<_>>().join(" · ")
        };
        let edge = div().absolute().left_0().top_0().bottom_0();
        let row = self
            .row(new)
            .bg(linear_gradient(
                90.,
                linear_color_stop(color(t.alarmed(ATTACKED.0)), 0.),
                linear_color_stop(color(t.alarmed(ATTACKED.1)), 1.),
            ))
            .child(edge.w(size::HELD_EDGE).bg(color(t.negative)));
        let caret = others.then(|| self.caret(key, attack.open, None));
        let row = row
            .children(self.about(first.picture))
            .child(self.words(first, true, true, caret, details))
            .children(self.timer(first, true))
            .child(self.faces(first.id, &first.to))
            .child(self.time(first.time));
        match others {
            true => self.pressed(row, key),
            false => row.into_any_element(),
        }
    }

    /// The caret of a row that has others in it, after how many there are.
    fn caret(&self, key: u64, open: bool, count: Option<String>) -> AnyElement {
        let view = self.view.clone();
        let says = match open {
            true => "Show as one",
            false => "Show each of them",
        };
        let label = count.clone().unwrap_or_else(|| says.to_string());
        let link = Link::to(("caret", key as usize), label, move |cx| {
            view.update(cx, |view, cx| view.press(key, false, cx))
        });
        let link = link.open(open).tip(says);
        match count {
            None => link.only_caret(),
            Some(_) => link.ink(color(self.t.text_secondary)),
        }
        .into_any_element()
    }

    /// A press anywhere on the row opens it, or closes it.
    fn pressed(&self, row: Div, key: u64) -> AnyElement {
        let view = self.view.clone();
        row.id(("row", key as usize))
            .cursor_pointer()
            .hover(|s| s.bg(color(self.t.hover)))
            .on_click(move |_, _, cx| view.update(cx, |view, cx| view.press(key, false, cx)))
            .into_any_element()
    }

    fn similar(&self, similar: &Similar) -> AnyElement {
        let first = &similar.first;
        let new = similar.ids.iter().any(|id| self.unseen.contains(id));
        let (count, says) = (similar.count, similar.says.clone());
        let count = match similar.given_to {
            // There's no room for more beside what happened.
            _ if self.narrow => count.to_string(),
            Some(_) => format!("{count} structures"),
            None => format!("{count} times"),
        };
        let caret = self.caret(similar.key, similar.open, Some(count));
        let words = match &similar.given_to {
            Some(to) => self.given(first, to, caret, says),
            None => {
                let since = since_words(similar.since, self.now);
                let is_below = self.narrow && !self.is_pictured(first);
                let what = first.what.clone().filter(|_| is_below);
                let details = [what, first.name.clone(), Some(since), says];
                let details = details.into_iter().flatten().collect::<Vec<_>>();
                self.words(first, first.danger, false, Some(caret), details.join(" · "))
            }
        };
        let row = self
            .row(new)
            .children(self.about(similar.picture))
            .child(words)
            .child(self.faces(similar.key, &similar.to))
            .child(self.time(first.time));
        self.pressed(row, similar.key)
    }

    /// Under the row it's in.
    fn below(&self) -> Div {
        let about = match self.own.pictures {
            true => picture(self.own.compact) + size::S12,
            false => Pixels::ZERO,
        };
        div()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .gap(size::S12)
            .h(size::TABLE_ROW)
            .pl(size::S16 + about)
            .pr(size::S16)
            .bg(color(self.t.surface_sunken))
            .text_size(text::DETAIL)
            .text_color(color(self.t.text))
    }

    fn of(&self, message: &Rc<Message>, titled: bool, says: Option<String>) -> AnyElement {
        let day = day_words(message.time.div_euclid(86_400), self.now);
        let at = format!("{day}, {}", clock(message.time));
        let timer = message.timer.as_ref().filter(|timer| timer.at > self.now);
        let timer = timer.map(|timer| format!("{} {}", left(timer.at - self.now), timer.until()));
        let title = titled.then(|| message.short.clone());
        let details = title
            .into_iter()
            .chain(says.map_or_else(|| message.details(self.who), |says| vec![says]))
            .chain(timer);
        let details = details.collect::<Vec<_>>().join(" · ");
        self.below()
            .child(div().flex_none().child(at))
            .child(
                (div().flex_1().min_w_0())
                    .text_color(color(self.t.text_secondary))
                    .child(Truncated::new(("details", message.id as usize), details)),
            )
            .child(self.faces(message.id, &message.to))
            .into_any_element()
    }

    fn more(&self, group: u64, count: usize) -> AnyElement {
        let view = self.view.clone();
        let id: ElementId = ("more", group as usize).into();
        let link = Link::to(id, format!("Show {count} More"), move |cx| {
            view.update(cx, |view, cx| view.press(group, true, cx))
        });
        self.below().child(link).into_any_element()
    }

    /// The picture of what it's about, or the envelope.
    fn about(&self, there: Option<Picture>) -> Option<Div> {
        let side = picture(self.own.compact);
        let ink = color(self.t.text_secondary);
        let instead = match there {
            Some(Picture::Pilot(_)) => icons::portrait(),
            _ => Icon::new(icons::EVE),
        };
        let there = there.and_then(|p| self.this.picture(p, side, self.known));
        (self.own.pictures).then(|| kit::picture(there, side, instead, ink).flex_none())
    }

    /// Its picture and its name say what it is.
    fn is_pictured(&self, message: &Message) -> bool {
        self.own.pictures && message.name.is_some() && message.system.is_some()
    }

    /// What happened, to what and where, over what else is known of it. In a
    /// compact list it's all on one line.
    fn words(
        &self,
        message: &Message,
        red: bool,
        attack: bool,
        caret: Option<AnyElement>,
        details: String,
    ) -> Div {
        let t = self.t;
        let ink = match (attack, red) {
            (true, _) => t.attacked_ink(),
            (false, true) => t.negative,
            (false, false) => t.text_strong,
        };
        let id = message.id as usize;
        let aside = if attack { t.text } else { t.text_secondary };
        let system = message.system.map(|system| {
            let system = &eve_data::universe().systems[system];
            let name = SharedString::from(system.name.clone());
            let name = match system.map.is_some() {
                false => name.into_any_element(),
                true => {
                    let eve_id = system.id;
                    let show = move |_: &mut gpui::App| {
                        panel_bridge::request(UiRequest::ShowOnMap(Some(eve_id)));
                    };
                    let ink = if attack { t.text_strong } else { t.primary };
                    (Link::to(("system", id), name, show).tip("Show on Map"))
                        .ink(color(ink))
                        .into_any_element()
                }
            };
            (div().flex().flex_none().gap(size::S4))
                .when(message.what.is_some(), |d| {
                    d.child(div().text_color(color(aside)).child("in"))
                })
                .child(name)
        });
        // In a narrow window the picture says it, and its name is below.
        let is_group = caret.is_some() && !attack;
        let is_below = self.narrow && (is_group || self.is_pictured(message));
        let what = message.what.clone().filter(|_| !is_below);
        let what = what.map(|what| {
            // It's cut before what happened is.
            (div().min_w_0().flex_shrink(CUT_FIRST))
                .truncate()
                .text_color(color(t.text))
                .child(what)
        });
        // All of it for whoever has no room for that.
        let short = div()
            .id(("title", id))
            .min_w_0()
            .truncate()
            .text_color(color(ink))
            .tip(message.title())
            .child(message.short.clone());
        let first = (div().flex().min_w_0().items_center().gap(size::S8))
            .children(red.then(|| {
                Icon::new(icons::ALERT)
                    .size(size::ICON)
                    .flex_none()
                    .text_color(color(t.negative))
            }))
            .child(short)
            .children(what)
            .children(system)
            .children(caret.map(|caret| div().flex_none().child(caret)));
        self.over(id, first, details, aside)
    }

    /// Structures that a corporation was handed, whichever they are.
    fn given(&self, first: &Message, to: &str, caret: AnyElement, says: Option<String>) -> Div {
        let t = self.t;
        let id = first.id as usize;
        let title = format!("{} to {to}", first.short);
        let below = self.narrow.then(|| format!("To {to}"));
        let below: Vec<String> = below.into_iter().chain(says).collect();
        let to = div().text_color(color(t.text)).child(to.to_string());
        let first = (div().flex().min_w_0().items_center().gap(size::S8))
            .child(
                (div().id(("title", id)).min_w_0().truncate())
                    .text_color(color(t.text_strong))
                    .tip(title)
                    .child(first.short.clone()),
            )
            .children((!self.narrow).then(|| {
                (div().flex().min_w_0().flex_shrink(CUT_FIRST).gap(size::S4))
                    .child(div().text_color(color(t.text_secondary)).child("to"))
                    .child(to.min_w_0().truncate())
            }))
            .child(div().flex_none().child(caret));
        self.over(id, first, below.join(" · "), t.text_secondary)
    }

    /// The first line over the details, or beside them in a compact list.
    fn over(&self, id: usize, first: Div, details: String, aside: Rgb) -> Div {
        let below = (!details.is_empty()).then(|| {
            (div().min_w_0().text_size(text::DETAIL))
                .text_color(color(aside))
                .child(Truncated::new(("details", id), details))
        });
        let all = div().flex().flex_1().min_w_0();
        match self.own.compact {
            false => all.flex_col().child(first).children(below),
            true => all
                .items_center()
                .gap(size::S12)
                .child(first)
                .children(below.map(|d| d.flex_1())),
        }
    }

    /// How long until what's next, unless that's over.
    fn timer(&self, message: &Message, attack: bool) -> Option<Div> {
        let t = self.t;
        let timer = message.timer.as_ref().filter(|timer| timer.at > self.now)?;
        let aside = if attack { t.text } else { t.text_secondary };
        let until = self.timer_words.then(|| {
            (div().text_color(color(aside)))
                .text_size(text::DETAIL)
                .child(timer.until())
        });
        Some(
            (div().flex().flex_none().items_center().gap(size::S4))
                .whitespace_nowrap()
                .child(
                    (div().font_weight(FontWeight::BOLD))
                        .text_color(color(t.text_strong))
                        .child(left(timer.at - self.now)),
                )
                .children(until),
        )
    }

    /// Who was told: their portraits, or a person for each. All their names
    /// are the tooltip.
    fn faces(&self, id: u64, to: &[(u64, String)]) -> impl IntoElement {
        let t = self.t;
        let room = if self.narrow { 1 } else { FACES };
        // The last place is no wider with one more than with how many.
        let shown = if to.len() == room + 1 { room + 1 } else { room };
        let faces = to.iter().take(shown).map(|(id, _)| {
            let side = size::POPUP_PICTURE;
            let there = self.this.picture(Picture::Pilot(*id), side, self.known);
            kit::picture(there, side, icons::portrait(), color(t.text_secondary))
        });
        let more = to.len().saturating_sub(shown);
        let names: Vec<&str> = to.iter().map(|(_, name)| name.as_str()).collect();
        div()
            .id(("told", id as usize))
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S2)
            .tip(format!("Told {}", names.join(", ")))
            .children(faces)
            .when(more > 0, |d| {
                d.child(
                    (div().text_size(text::DETAIL))
                        .text_color(color(t.text_secondary))
                        .child(format!("+{more}")),
                )
            })
    }

    /// When, in EVE time.
    fn time(&self, time: i64) -> Div {
        div()
            .flex_none()
            .text_size(text::DETAIL)
            .text_color(color(self.t.text_secondary))
            .child(clock(time))
    }
}
