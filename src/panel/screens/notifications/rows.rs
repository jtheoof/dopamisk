//! How each line of the list is drawn. In a wide window the timer, who was
//! told and when are at the right; in a narrow one there's less of each.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, size as area, AnyElement,
    App, Bounds, Context, Div, ElementId, Entity, FontWeight, HighlightStyle, Hsla, MouseButton,
    MouseDownEvent, Pixels, SharedString, Stateful, StyledText, TextLayout, UnderlineStyle, Window,
};
use gpui_component::Icon;

use super::model::{day_words, left, since_words, Attack, Line, Similar};
use super::view::NotificationsView;
use crate::config::NotificationSettings;
use crate::eve_data;
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::message::Message;
use crate::eve_notifications::words::Words;
use crate::mail::load::Reading;
use crate::mail::text::{Goal, Part, Text};
use crate::panel::kit::{
    self, frame, icons, Link, MenuOn, NameLink, NameStop, NamedLine, Tip as _,
};
use crate::panel::lineup::Order;
use crate::panel::pilots::Known;
use crate::panel::screens::intel_window::messages::clock;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens, ATTACKED};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::pilots::Page;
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

/// The ID of the contract it's of, which has a page in the Contracts window.
pub fn contract_of(message: &Message) -> Option<u64> {
    message.about.filter(|_| message.group == Group::Contracts)
}

pub fn show_contract(id: u64) {
    panel_bridge::request(UiRequest::ShowContract(id));
}

/// What the rows are drawn from.
pub struct Drawing<'a> {
    pub view: &'a Entity<NotificationsView>,
    pub this: &'a NotificationsView,
    pub known: &'a Known,
    pub who: &'a Standings,
    pub own: &'a NotificationSettings,
    pub order: &'a Order,
    pub unseen: &'a HashSet<u64>,
    pub now: i64,
    pub narrow: bool,
    /// The pointer is on the window.
    pub here: bool,
    /// The keyboard is on the first of those that were just shown.
    pub landed: bool,
    /// Whether there's room to say what the time that's left is until.
    pub timer_words: bool,
    pub t: &'a Tokens,
    /// The same on a row that's lit, for what isn't words.
    pub marks: &'a Tokens,
}

impl Drawing<'_> {
    /// `over` keeps whether the pointer is on a row that opens, and
    /// `pointed` is that now.
    pub fn line(&self, line: &Rc<Line>, over: Entity<bool>, pointed: bool) -> AnyElement {
        let (row, opens) = match &**line {
            Line::Attack(attack) => (attack.first.id, !attack.others.is_empty()),
            Line::Similar(similar) => (similar.first.id, true),
            Line::One(message) => (
                message.id,
                matches!(message.group, Group::Contracts | Group::Mail),
            ),
            Line::Of { message, .. } => (!message.id, contract_of(message).is_some()),
            _ => (0, false),
        };
        let lit = self.this.has_menu(row) || (opens && pointed);
        let ink = if lit { self.t.on_fill() } else { *self.t };
        Drawing { t: &ink, ..*self }.drawn(line, over)
    }

    fn drawn(&self, line: &Rc<Line>, over: Entity<bool>) -> AnyElement {
        match &**line {
            Line::UnderAttack => self.band("Under Attack", Some("until it's over")),
            Line::Day(day) => self.band(day_words(*day, self.now), None),
            Line::Attack(attack) => self.attack(attack, over),
            Line::One(message) => self.one(message, over),
            Line::Text(message, reading) => self.text(message, reading),
            Line::Similar(similar) => self.similar(similar, over),
            Line::Of {
                message,
                titled,
                says,
            } => self.of(message, *titled, says.clone(), over),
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
    fn row(&self, key: u64, new: bool) -> Div {
        let t = self.t;
        let dot = new.then(|| {
            div()
                .absolute()
                .left(size::S4)
                .top((height(self.own.compact) - size::NEWS_DOT) / 2.)
                .size(size::NEWS_DOT)
                .rounded_full()
                .bg(color(self.marks.primary))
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
            .when(self.this.has_menu(key), |d| d.bg(color(t.hover)))
            .when(!self.own.compact, |d| {
                d.border_b_1().border_color(color(t.divider))
            })
            .children(dot)
    }

    fn one(&self, message: &Rc<Message>, over: Entity<bool>) -> AnyElement {
        let details = Words::join(message.details(self.who), " · ");
        let is_mail = message.group == Group::Mail;
        let caret = is_mail.then(|| self.mail_caret(message.id));
        let row = self
            .row(message.id, self.unseen.contains(&message.id))
            .children(self.about(message.picture, message.group))
            .child(self.words(message, message.is_bad(), false, caret, details))
            .children(self.timer(message, false))
            .child(self.faces(message.id, &message.to))
            .child(self.time(message.time));
        let id = message.id;
        match contract_of(message) {
            _ if is_mail => self.pressed(row, id, over, move |view, cx| view.read_mail(id, cx)),
            Some(contract) => self.pressed(row, id, over, move |_, _| show_contract(contract)),
            None => row.into_any_element(),
        }
    }

    /// The caret of a mail, which opens under its row.
    fn mail_caret(&self, id: u64) -> AnyElement {
        let view = self.view.clone();
        let open = self.this.reads(id);
        let says = if open { "Close" } else { "Read" };
        let link = Link::to(("caret", id as usize), says, move |cx| {
            view.update(cx, |view, cx| view.read_mail(id, cx))
        });
        let link = link.open(open).tip(says).only_caret();
        link.ink(color(self.t.text_secondary)).into_any_element()
    }

    /// What a mail says, under its row: as long as it is, for the list to
    /// scroll as ever.
    fn text(&self, message: &Rc<Message>, reading: &Reading) -> AnyElement {
        let t = self.t;
        let about = match self.own.pictures {
            true => picture(self.own.compact) + size::S12,
            false => Pixels::ZERO,
        };
        let says = |says: &'static str| {
            let says = div().text_color(color(t.text_secondary)).child(says);
            says.into_any_element()
        };
        let inside = match reading {
            Reading::There(text) if text.lines.is_empty() => says("No text."),
            Reading::There(text) => self.said(message.id, text),
            Reading::Asking => says("Asking EVE…"),
            Reading::Gone => says("It isn't in EVE any more."),
            Reading::NoAnswer => says("EVE didn't answer. Close it and try again."),
        };
        div()
            .w_full()
            .pl(size::S16 + about)
            .pr(size::S16)
            .py(size::S12)
            .bg(color(t.surface_sunken))
            .border_b_1()
            .border_color(color(t.divider))
            .text_size(text::BODY)
            .text_color(color(t.text))
            .child(inside)
            .into_any_element()
    }

    fn said(&self, id: u64, text: &Rc<Text>) -> AnyElement {
        let view = self.view.clone();
        let whole = text.clone();
        let ink = color(self.t.primary);
        let strong = color(self.t.text_strong);
        let lines = text.lines.iter().enumerate().map(|(i, line)| {
            if line.is_empty() {
                return div().h(size::S8).into_any_element();
            }
            mail_line((id, i), line, (ink, strong), &view, text)
        });
        let lines: Vec<AnyElement> = lines.collect();
        // The links are for the mouse: the keyboard has them in the menu.
        NameStop::new(
            ("mail", id as usize),
            text.plain(),
            div().flex().flex_col().flex_1().min_w_0().children(lines),
            move |at, by_key, window, cx| {
                let text = whole.clone();
                view.update(cx, |v, cx| {
                    v.open_mail_menu(id, &text, None, at, by_key, window, cx)
                });
            },
        )
        .into_any_element()
    }

    /// On top while it goes on, with what else was told of it.
    fn attack(&self, attack: &Attack, over: Entity<bool>) -> AnyElement {
        let t = self.t;
        let (first, key) = (&attack.first, attack.key);
        let mut told = attack.others.iter().chain([first]);
        let new = told.any(|m| self.unseen.contains(&m.id));
        let others = !attack.others.is_empty();
        let details = {
            let known = first.details(self.who).into_iter();
            Words::join(known.chain(attack.before().map(Words::from)), " · ")
        };
        let edge = div().absolute().left_0().top_0().bottom_0();
        let row = self
            .row(first.id, new)
            .when(!self.this.has_menu(first.id), |d| {
                d.bg(linear_gradient(
                    90.,
                    linear_color_stop(color(t.alarmed(ATTACKED.0)), 0.),
                    linear_color_stop(color(t.alarmed(ATTACKED.1)), 1.),
                ))
            })
            .child(edge.w(size::HELD_EDGE).bg(color(self.marks.negative)));
        let caret = others.then(|| self.caret(key, attack.open, None));
        let row = row
            .children(self.about(first.picture, first.group))
            .child(self.words(first, true, true, caret, details))
            .children(self.timer(first, true))
            .child(self.faces(first.id, &first.to))
            .child(self.time(first.time));
        match others {
            true => self.pressed(row, key, over, move |view, cx| view.press(key, false, cx)),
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
            None => link.only_caret().ink(color(self.t.primary)),
            Some(_) => link.ink(color(self.t.text_secondary)),
        }
        .into_any_element()
    }

    /// A press anywhere on the row opens it, or closes it.
    fn pressed(
        &self,
        row: Div,
        key: u64,
        over: Entity<bool>,
        press: impl Fn(&mut NotificationsView, &mut Context<NotificationsView>) + 'static,
    ) -> AnyElement {
        let view = self.view.clone();
        row.id(("row", key as usize))
            .cursor_pointer()
            .hover(|s| match self.here {
                true => s.bg(color(self.t.hover)),
                false => s,
            })
            .active(|s| s.bg(color(self.t.pressed)))
            .on_hover(move |on, _, cx| {
                over.update(cx, |over, cx| {
                    *over = *on;
                    cx.notify();
                })
            })
            .on_click(move |_, _, cx| view.update(cx, |view, cx| press(view, cx)))
            .into_any_element()
    }

    fn similar(&self, similar: &Similar, over: Entity<bool>) -> AnyElement {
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
                let name = first.name.clone().map(Words::from);
                let details = [what, name, Some(since.into()), says];
                let details = Words::join(details.into_iter().flatten(), " · ");
                self.words(first, first.is_bad(), false, Some(caret), details)
            }
        };
        let row = self
            .row(first.id, new)
            .children(self.about(similar.picture, first.group))
            .child(words)
            .child(self.faces(similar.key, &similar.to))
            .child(self.time(first.time));
        let key = similar.key;
        self.pressed(row, key, over, move |view, cx| view.press(key, false, cx))
    }

    /// Under the row it's in.
    fn below(&self, key: Option<u64>) -> Div {
        let lit = key.is_some_and(|key| self.this.has_menu(key));
        let ground = if lit {
            self.t.hover
        } else {
            self.t.surface_sunken
        };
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
            .bg(color(ground))
            .text_size(text::DETAIL)
            .text_color(color(self.t.text))
    }

    fn of(
        &self,
        message: &Rc<Message>,
        titled: bool,
        says: Option<Words>,
        over: Entity<bool>,
    ) -> AnyElement {
        let day = day_words(message.time.div_euclid(86_400), self.now);
        let at = format!("{day}, {}", clock(message.time));
        let timer = message.timer.as_ref().filter(|timer| timer.at > self.now);
        let timer = timer.map(|timer| format!("{} {}", left(timer.at - self.now), timer.until()));
        let title = titled.then(|| Words::from(message.short.clone()));
        let details = title
            .into_iter()
            .chain(says.map_or_else(|| message.details(self.who), |says| vec![says]))
            .chain(timer.map(Words::from));
        let details = Words::join(details, " · ");
        // The newest is in the row above as well.
        let of = !message.id;
        let line = self.named(("details", of as usize), &details, of);
        let row = self
            .below(Some(of))
            .when_some(self.this.landing(message.id), |d, focus| {
                let ring = self
                    .landed
                    .then(|| frame::edge_ring(color(self.t.border_primary)));
                d.track_focus(focus).children(ring)
            })
            .child(div().flex_none().child(at))
            .child(
                (div().flex_1().min_w_0())
                    .text_color(color(self.t.text_secondary))
                    .child(self.stop(of, contract_of(message), &[&details], line)),
            )
            .child(self.faces(message.id, &message.to));
        match contract_of(message) {
            Some(contract) => self.pressed(row, of, over, move |_, _| show_contract(contract)),
            None => row.into_any_element(),
        }
    }

    fn more(&self, group: u64, count: usize) -> AnyElement {
        let view = self.view.clone();
        let id: ElementId = ("more", group as usize).into();
        let link = Link::to(id, format!("Show {count} More"), move |cx| {
            view.update(cx, |view, cx| view.press(group, true, cx))
        });
        self.below(None).child(link).into_any_element()
    }

    /// The picture of what it's about, or an icon.
    fn about(&self, there: Option<Picture>, group: Group) -> Option<Div> {
        let side = picture(self.own.compact);
        let ink = color(self.t.text_secondary);
        let instead = match there {
            Some(picture) if picture.is_pilot() => icons::portrait(),
            _ => Icon::new(match group {
                Group::Contracts => icons::CONTRACT,
                Group::Mail => icons::MAIL,
                _ => icons::EVE,
            }),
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
        details: Words,
    ) -> Div {
        let t = self.t;
        let ink = match (attack, red) {
            (true, _) => t.attacked_ink(),
            (false, true) => t.negative,
            (false, false) => t.text_strong,
        };
        let id = message.id as usize;
        // A press on one that has others in it does something else.
        let contract = contract_of(message).filter(|_| caret.is_none());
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
                    let link = Link::to(("system", id), name, show).tip("Show on Map");
                    // Or the row would look pressed.
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(self.with_menu(eve_id, message.id, link.ink(color(ink))))
                        .into_any_element()
                }
            };
            (div().flex().flex_none().gap(size::S4))
                .when(message.what.is_some(), |d| {
                    d.child(div().text_color(color(aside)).child(message.toward()))
                })
                .child(name)
        });
        // In a narrow window the picture says it, and its name is below.
        let is_group = caret.is_some() && !attack;
        let is_below = self.narrow && (is_group || self.is_pictured(message));
        let what = message.what.clone().filter(|_| !is_below);
        let what = what.map(|what| {
            // It's cut before what happened is.
            (div().id("contents").min_w_0().flex_shrink(CUT_FIRST))
                .text_color(color(t.text))
                .when(!message.contents.is_empty(), |d| {
                    d.tip(message.contents.join("\n"))
                })
                .child(
                    self.named(("what", id), &what, message.id)
                        .ink(color(t.primary)),
                )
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
        let names: Vec<&Words> = message.what.iter().chain([&details]).collect();
        let over = self.over(message.id, first, &details, aside);
        self.stop(message.id, contract, &names, over)
    }

    /// Structures that a corporation was handed, whichever they are.
    fn given(&self, given: &Message, to: &Words, caret: AnyElement, says: Option<Words>) -> Div {
        let t = self.t;
        let id = given.id as usize;
        let title = format!("{} to {to}", given.short);
        let below = self.narrow.then(|| to.clone().after("To"));
        let below = Words::join(below.into_iter().chain(says), " · ");
        let beside = self.named(("what", id), to, given.id).ink(color(t.primary));
        let first = (div().flex().min_w_0().items_center().gap(size::S8))
            .child(
                (div().id(("title", id)).min_w_0().truncate())
                    .text_color(color(t.text_strong))
                    .tip(title)
                    .child(given.short.clone()),
            )
            .children((!self.narrow).then(|| {
                (div().flex().min_w_0().flex_shrink(CUT_FIRST).gap(size::S4))
                    .child(div().text_color(color(t.text_secondary)).child("to"))
                    .child(beside)
            }))
            .child(div().flex_none().child(caret));
        let over = self.over(given.id, first, &below, t.text_secondary);
        self.stop(given.id, None, &[to, &below], over)
    }

    /// The first line over the details, or beside them in a compact list.
    fn over(&self, id: u64, first: Div, details: &Words, aside: Rgb) -> Div {
        let below = (!details.is_empty()).then(|| {
            (div().min_w_0().text_size(text::DETAIL))
                .text_color(color(aside))
                .child(self.named(("details", id as usize), details, id))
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

    /// `words` with their names as links, in the row `of`: a message's ID, or
    /// its opposite in one that's opened.
    fn named(&self, id: (&'static str, usize), words: &Words, of: u64) -> NamedLine {
        let view = self.view.clone();
        let parts = words.parts().into_iter();
        let parts = parts.map(|(text, page)| (text, page.map(|page| (page, text.to_string()))));
        NamedLine::new(id, parts, &move |id,
                                         (page, name): &(Page, String),
                                         drawn| {
            let link = match (*page, page.about()) {
                (Page::System(system), _) => NameLink::to(id, "Show on Map", drawn, move |_| {
                    panel_bridge::request(UiRequest::ShowOnMap(Some(system)));
                }),
                (_, Some((site, url))) => {
                    NameLink::new(id, url, format!("{name} on {site}"), drawn)
                }
                (page, None) => NameLink::new(id, page.url(), name.clone(), drawn),
            };
            let (view, named) = (view.clone(), (name.clone(), *page));
            link.on_menu(move |at, window, cx| {
                let named = vec![named.clone()];
                view.update(cx, |v, cx| v.open_menu(of, named, at, None, window, cx));
            })
        })
    }

    /// `link`, with the menu of the system it leads to.
    fn with_menu(&self, system: u32, of: u64, link: Link) -> MenuOn {
        let view = self.view.clone();
        MenuOn::new(
            ("system-menu", of as usize),
            link,
            move |at, by_key, window, cx| {
                let named = vec![(String::new(), Page::System(system))];
                view.update(cx, |v, cx| v.open_menu(of, named, at, by_key, window, cx));
            },
        )
    }

    /// Around the names of a row: they're one stop for the keyboard, which
    /// also leads to the `contract` it's about.
    fn stop(&self, of: u64, contract: Option<u64>, all: &[&Words], child: impl IntoElement) -> Div {
        let mut named: Vec<(String, Page)> = Vec::new();
        for (name, page) in all.iter().flat_map(|words| words.names()) {
            if !named.iter().any(|(_, there)| *there == page) {
                named.push((name.to_string(), page));
            }
        }
        let place = div().flex().flex_1().min_w_0();
        if named.is_empty() && contract.is_none() {
            return place.child(child);
        }
        let names: Vec<&str> = named.iter().map(|(name, _)| name.as_str()).collect();
        let said = match names.is_empty() {
            true => "Open Contract".to_string(),
            false => format!("More on {}", names.join(", ")),
        };
        let view = self.view.clone();
        let id = ("names", of as usize);
        place.child(NameStop::new(
            id,
            said,
            child,
            move |at, by_key, window, cx| {
                let named = named.clone();
                view.update(cx, |v, cx| v.open_menu(of, named, at, by_key, window, cx));
            },
        ))
    }

    /// How long until what's next, unless that's over.
    fn timer(&self, message: &Message, attack: bool) -> Option<Stateful<Div>> {
        let t = self.t;
        let timer = message.timer.as_ref().filter(|timer| timer.at > self.now)?;
        let aside = if attack { t.text } else { t.text_secondary };
        let time = left(timer.at - self.now);
        let tip = (!self.timer_words).then(|| format!("{time} {}", timer.until()));
        let until = self.timer_words.then(|| {
            (div().text_color(color(aside)))
                .text_size(text::DETAIL)
                .child(timer.until())
        });
        Some(
            (div().id(("timer", message.id as usize)))
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S4)
                .whitespace_nowrap()
                .child(
                    (div().font_weight(FontWeight::BOLD))
                        .text_color(color(t.text_strong))
                        .child(time),
                )
                .children(until)
                .when_some(tip, |d, tip| d.tip(tip)),
        )
    }

    /// Who was told: their portraits, or a person for each. All their names
    /// are the tooltip.
    fn faces(&self, id: u64, to: &[(u64, String)]) -> impl IntoElement {
        let t = self.t;
        let mut to: Vec<&(u64, String)> = to.iter().collect();
        self.order.sort(&mut to, |(_, name)| name);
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

/// What the pointer says of a link in a mail: a website's whole address, for
/// what the mail calls it may be a lie.
fn tip_of(goal: &Goal, called: &str) -> String {
    match goal {
        Goal::Website(url) => url.clone(),
        Goal::Page(Page::System(_)) => "Show on Map".into(),
        Goal::Page(page) => match page.about() {
            Some((site, _)) => format!("{} on {site}", called.trim()),
            None => page.url(),
        },
    }
}

/// Where these letters of a text were drawn: a box in each line they're in.
fn boxes(layout: &TextLayout, said: &str, range: Range<usize>) -> Vec<Bounds<Pixels>> {
    let (left, height) = (layout.bounds().left(), layout.line_height());
    let mut all: Vec<Bounds<Pixels>> = Vec::new();
    let Some(mut from) = layout.position_for_index(range.start) else {
        return all;
    };
    let ends = said[range.clone()].char_indices();
    let ends = ends.map(|(at, one)| range.start + at + one.len_utf8());
    let mut to = from;
    for end in ends {
        let Some(at) = layout.position_for_index(end) else {
            break;
        };
        if at.y != to.y {
            all.push(Bounds::new(from, area(to.x - from.x, height)));
            from = point(left, at.y);
        }
        to = at;
    }
    all.push(Bounds::new(from, area(to.x - from.x, height)));
    all.retain(|part| part.size.width > Pixels::ZERO);
    all
}

fn follow(goal: &Goal, cx: &mut App) {
    match goal {
        Goal::Website(url) => cx.open_url(url),
        Goal::Page(Page::System(id)) => {
            panel_bridge::request(UiRequest::ShowOnMap(Some(*id)));
        }
        Goal::Page(page) => {
            cx.open_url(&page.about().map_or_else(|| page.url(), |(_, url)| url));
        }
    }
}

/// A line of a mail, in as many as it needs, with its links.
fn mail_line(
    (id, i): (u64, usize),
    line: &[Part],
    (ink, strong): (Hsla, Hsla),
    view: &Entity<NotificationsView>,
    whole: &Rc<Text>,
) -> AnyElement {
    let (mut said, mut looks, mut links) = (String::new(), Vec::new(), Vec::new());
    for part in line {
        let at = said.len()..said.len() + part.text.len();
        said.push_str(&part.text);
        let mut look = HighlightStyle::default();
        if part.bold {
            look.font_weight = Some(FontWeight::BOLD);
            look.color = Some(strong);
        }
        if let Some(goal) = &part.goal {
            look.color = Some(ink);
            look.underline = Some(UnderlineStyle {
                thickness: size::LINE,
                color: Some(ink),
                wavy: false,
            });
            links.push((at.clone(), goal.clone(), part.text.trim().to_string()));
        }
        if part.bold || part.goal.is_some() {
            looks.push((at, look));
        }
    }
    let said = SharedString::from(said);
    let text = StyledText::new(said.clone()).with_highlights(looks);
    let layout = text.layout().clone();
    let menu = {
        let (view, whole) = (view.clone(), whole.clone());
        move |on: Option<(String, Goal)>, at, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            view.update(cx, |v, cx| {
                v.open_mail_menu(id, &whole, on, at, None, window, cx)
            });
        }
    };
    let of_link = menu.clone();
    // A text has one tooltip for all of it, which stays from one link to the
    // next: each link has an element of its own over it.
    let over = move |window: &mut Window, cx: &mut App| {
        let mut all = Vec::new();
        for (n, (range, goal, called)) in links.iter().enumerate() {
            for (part, at) in boxes(&layout, &said, range.clone()).into_iter().enumerate() {
                let (to, menu) = (goal.clone(), of_link.clone());
                let on = (called.clone(), goal.clone());
                let mut link = div()
                    .id(SharedString::from(format!("link-{i}-{n}-{part}")))
                    .w(at.size.width)
                    .h(at.size.height)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| follow(&to, cx))
                    .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                        menu(Some(on.clone()), ev.position, window, cx)
                    })
                    .tip(tip_of(goal, called))
                    .into_any_element();
                link.prepaint_as_root(at.origin, at.size.into(), window, cx);
                all.push(link);
            }
        }
        all
    };
    let over = canvas(
        move |_, window, cx| over(window, cx),
        |_, links, window, cx| {
            for mut link in links {
                link.paint(window, cx);
            }
        },
    );
    div()
        .relative()
        .on_mouse_down(
            MouseButton::Right,
            move |ev: &MouseDownEvent, window, cx| menu(None, ev.position, window, cx),
        )
        .child(text)
        .child(over.absolute().inset_0())
        .into_any_element()
}
