//! The details of an alert for what EVE notifies of: which groups of it, and
//! the last ones there were, to see that they come. Those are real.

use gpui::{div, prelude::*, AnyElement, App, Context, Div, Pixels, Window};
use gpui_component::Icon;

use super::super::draft::{Draft, Kind};
use super::Editor;
use crate::clock::ago;
use crate::eve_login::Problem;
use crate::eve_notifications::book::LATEST;
use crate::eve_notifications::kinds::{Group, Pick};
use crate::eve_notifications::message::Message;
use crate::intel::positions::now;
use crate::panel::app::show_screen;
use crate::panel::eve_notifications::{lacks_personal, Lacks, SILENT};
use crate::panel::kit::{
    column, icons, row, Button, ButtonRow, Checkbox, Link, Note, Section, Spinner, Tone, Truncated,
};
use crate::panel::screens::logins;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use std::rc::Rc;

const HELP: &str =
    "What EVE lists in the game under Notifications, for your characters that are logged in with \
     EVE here.\n\n\
     Structures Attacked: yours or your corporation's are attacked, reinforced or destroyed, \
     customs offices, skyhooks, mercenary dens and starbases too.\n\
     Structures Running Low: fuel, Magmatic Gas, low power or services offline.\n\
     Other Structure News: anchored, online, ownership transferred or items delivered.\n\
     Sovereignty: entosis links, command nodes, claims and bills.\n\
     Moon Mining: an extraction starts, finishes or breaks up.\n\
     Wars: declared, ended, allies and surrenders.\n\
     Corporation: applications, members, votes, taxes and bills.\n\
     Contracts: accepted, finished, failed, rejected, expired or assigned to you.\n\
     Mail: new mail, with who it's from and its subject.\n\
     Anything Else: insurance, kill rights, bounties, projects and what's new in EVE.";

impl Editor {
    pub(super) fn eve(&self, d: &Draft, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let groups = Group::ALL.map(|group| self.group(group, d, cx));
        let what = Section::new("What EVE Notifies You Of")
            .subtitle("Any one of these sets it off, up to ten minutes after it happened.")
            .help(HELP)
            .children(self.rows_start(d))
            .child(column(Pixels::ZERO).children(groups));
        let lacks = Lacks::of(&self.shared.logins.read(cx).known);
        let all = lacks.as_ref().is_some_and(Lacks::is_all);
        let some = lacks.filter(|l| !l.is_all()).map(|l| lacks_some(&l));
        let latest = (!all).then(|| self.latest(d, window, cx).into_any_element());
        let personal = d
            .eve
            .groups()
            .any(|g| matches!(g, Group::Contracts | Group::Mail));
        let personal = lacks_personal(&self.shared.logins.read(cx).known).filter(|_| personal);
        let personal = personal.map(|says| linked(says, "Log In on Characters", Tone::Secondary));
        // Below the boxes: they don't move when it goes.
        let parts = [
            Some(what.into_any_element()),
            self.logged_in(cx),
            latest,
            some.or(personal),
        ];
        parts.into_iter().flatten().collect()
    }

    /// A group's checkbox, and those of its kinds once they're listed.
    fn group(&self, group: Group, d: &Draft, cx: &Context<Self>) -> Div {
        let open = self.eve_open.contains(&group);
        let label = match open {
            true => format!("Hide what's in {}", group.label()),
            false => format!("Show what's in {}", group.label()),
        };
        let form = cx.entity();
        let toggle = move |cx: &mut App| {
            form.update(cx, |form, cx| {
                if !form.eve_open.remove(&group) {
                    form.eve_open.insert(group);
                }
                cx.notify();
            })
        };
        let caret = Link::to(("eve-group", group as usize), label.clone(), toggle)
            .open(open)
            .only_caret()
            .tip(label);
        let kinds = open.then(|| {
            let kinds = Pick::within(group).into_iter();
            let kinds = kinds.map(|pick| div().w(size::CHECK_LIST).child(self.pick(pick, d)));
            (div().flex().flex_wrap())
                .pl(size::CHECKBOX + size::S8)
                .pb(size::S4)
                .children(kinds)
        });
        div()
            .child(row().child(self.pick(Pick::Group(group), d)).child(caret))
            .children(kinds)
    }

    fn pick(&self, pick: Pick, d: &Draft) -> Checkbox {
        let state = self.state.clone();
        let there = d.eve.how_much(pick);
        let id = (pick.label(), pick.group() as usize);
        Checkbox::new(id)
            .label(pick.label())
            .truncate_told(None)
            .checked(there == Some(true))
            .some(there.is_none())
            .on_change(move |on, _, cx| {
                state.update(cx, |s, cx| s.change(|d| d.eve.put(pick, on), cx))
            })
    }

    /// What keeps all of it from being read, with what helps, and how that
    /// goes.
    fn logged_in(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let entity = &self.shared.logins;
        let lacks = Lacks::of(&entity.read(cx).known).filter(Lacks::is_all);
        let says = lacks.map(|lacks| {
            let unlock = match &lacks {
                Lacks::Keyring(Problem::Locked) => Some(true),
                Lacks::Keyring(_) => None,
                _ => Some(false),
            };
            let button = unlock.map(|unlock| {
                let label = match unlock {
                    true => "Unlock Keyring",
                    false => "Log In with EVE",
                };
                let logins = entity.clone();
                Button::new("log-in", label)
                    .disabled(entity.read(cx).busy_shown)
                    .on_click(move |_, _, cx| {
                        logins.update(cx, |l, cx| match unlock {
                            true => l.unlock(cx),
                            false => l.log_in(cx),
                        })
                    })
            });
            column(size::S8)
                .items_start()
                .child(Note::new(lacks.says(), Tone::Negative))
                .children(button.map(|b| ButtonRow::new().button(b)))
        });
        // That it went well shows below: what EVE told is there.
        let shown = says.is_some() && !matches!(entity.read(cx).said, Some((_, Tone::Positive)));
        let doing = (shown || entity.read(cx).busy_shown).then(|| logins::doing(entity, cx));
        let doing = doing.flatten();
        (says.is_some() || doing.is_some()).then(|| {
            let all = column(size::S8).children(says).children(doing);
            all.into_any_element()
        })
    }

    /// The same where an alert does what it does, with the way to put it
    /// right.
    pub(super) fn eve_cant_go_off(&self, d: &Draft, cx: &Context<Self>) -> Option<AnyElement> {
        if !d.is_new() || d.kind() != Some(Kind::Eve) {
            return None;
        }
        let lacks = Lacks::of(&self.shared.logins.read(cx).known).filter(Lacks::is_all)?;
        Some(with_link(&lacks, Tone::Negative))
    }

    /// The last ones EVE has told. As high with none as with all, for what's
    /// above not to move.
    fn latest(&self, d: &Draft, window: &Window, cx: &Context<Self>) -> Section {
        let t = tokens(window, cx);
        let eve = self.shared.eve.read(cx);
        let (latest, asked) = eve.latest(|m| d.eve.asks(m.group, &m.kind));
        let says = |words: &'static str, tone| Note::new(words, tone).into_any_element();
        let head = if !latest.is_empty() {
            let other = match d.eve.is_empty() {
                true => "The last one:",
                false => "None of these lately. The last one was something else:",
            };
            (!asked).then(|| says(other, Tone::Secondary))
        } else if eve.has_answers() {
            Some(says("EVE has none for your characters.", Tone::Secondary))
        } else if eve.busy_shown {
            let asking = row().child(Spinner::new());
            let asking = asking.child(Note::new("Asking EVE", Tone::Normal));
            Some(asking.into_any_element())
        } else if eve.is_silent() {
            Some(says(SILENT, Tone::Secondary))
        } else {
            None
        };
        let any = !latest.is_empty();
        let does = d.does();
        let nothing = !(does.popup || does.desktop || does.sound.is_some());
        let rows = latest.iter().enumerate();
        let rows = rows.map(|(i, message)| self.one_of_latest(i, message, nothing, &t, cx));
        Section::new("Latest from EVE")
            .when(any, |s| s.subtitle("Real ones. Try It shows one again."))
            .child(
                column(size::S4)
                    .min_h(size::LATEST_ROW * LATEST as f32 + size::S4 * (LATEST - 1) as f32)
                    .children(head)
                    .children(rows),
            )
    }

    /// What happened, and below it when and to what. `nothing`: the alert
    /// does nothing yet.
    fn one_of_latest(
        &self,
        i: usize,
        message: &Rc<Message>,
        nothing: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> Div {
        let who = self.shared.standings.read(cx).known();
        let below = format!("{} ago, {}", ago(now() - message.time), message.line(&who));
        let state = self.state.clone();
        let again = message.clone();
        let try_it = Button::icon_only(
            ("again", i),
            icons::TRY,
            format!("Try It: {}", message.title()),
        )
        .tip("Try It")
        .disabled(nothing)
        .on_click(move |_, _, cx| state.update(cx, |s, cx| s.show_again(&again, cx)));
        let icon = match message.danger {
            true => Icon::new(icons::ALERT).text_color(color(t.warning)),
            false => Icon::new(icons::EVE).text_color(color(t.text_secondary)),
        };
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .h(size::LATEST_ROW)
            .child(icon.flex_none().size(size::ICON))
            .child(
                column(size::S2)
                    .flex_1()
                    .min_w_0()
                    .line_height(size::LIST_ROW)
                    .child(
                        div()
                            .text_size(text::BODY)
                            .text_color(color(t.text_strong))
                            .child(Truncated::new(("latest", i), message.short.clone())),
                    )
                    .child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_secondary))
                            .child(Truncated::new(("latest-of", i), below)),
                    ),
            )
            .child(div().flex_none().child(try_it))
    }
}

/// For some characters it can't be read: that's no trouble for the others.
fn lacks_some(lacks: &Lacks) -> AnyElement {
    with_link(lacks, Tone::Secondary)
}

fn with_link(lacks: &Lacks, tone: Tone) -> AnyElement {
    linked(lacks.says(), lacks.link(), tone)
}

fn linked(says: String, link: &'static str, tone: Tone) -> AnyElement {
    let link = Link::to("eve-notifications-login", link, |cx| {
        show_screen("EVE Logins", cx)
    });
    column(size::S4)
        .child(Note::new(says, tone))
        .child(div().flex().text_size(text::BODY).child(link))
        .into_any_element()
}
