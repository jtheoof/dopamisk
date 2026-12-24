//! "EVE Logins", on the Characters tab: who is logged in with EVE, what
//! for, and logging in and out. What it shows is `panel::logins`.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, IntoElement, Render, Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::eve_login::{Known, Login, Problem, Use};
use crate::panel::kit::{
    column, icons, row, Button, ButtonRow, Link, Note, Section, Spinner, Tone,
};
use crate::panel::logins::{Doing, Logins, ALLOWED};
use crate::panel::theme::{color, size, text, tokens};

const HELP: &str = "Some things only a character can see, so EVE tells them to Dopamisk once \
     you log in as that character. You do it on EVE's own page, in your browser, and choose the \
     character there: Dopamisk never sees your password, and can only do what that page lists. \
     It changes one thing in the game, the route of your autopilot, and only when you click to \
     set a destination. The login is kept in your system's keyring, and nowhere else. Log Out removes it, \
     and tells EVE that it doesn't count any more. You can also take it back on EVE's site, \
     under Authorized Apps.";

/// Do `act` on the logins when clicked.
fn on(
    logins: &Entity<Logins>,
    act: impl Fn(&mut Logins, &mut gpui::Context<Logins>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let logins = logins.clone();
    move |_, _, cx| logins.update(cx, |l, cx| act(l, cx))
}

pub struct EveLogins {
    shared: Shared,
}

impl Screen for EveLogins {
    const TITLE: &'static str = "EVE Logins";
    const ICON: IconName = icons::CHARACTERS;
    type View = EveLoginsView;

    fn new(shared: &Shared, _: &mut Context<Self>) -> Self {
        EveLogins {
            shared: shared.clone(),
        }
    }

    fn view(
        _: Entity<Self>,
        shared: &Shared,
        _: &mut Window,
        cx: &mut Context<EveLoginsView>,
    ) -> EveLoginsView {
        EveLoginsView {
            _sub: cx.observe(&shared.logins, |_, _, cx| cx.notify()),
            shared: shared.clone(),
        }
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible {
            self.shared.logins.update(cx, |l, cx| l.look(cx));
        }
    }
}

pub struct EveLoginsView {
    shared: Shared,
    _sub: Subscription,
}

impl Render for EveLoginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        section(&self.shared, window, cx).into_any_element()
    }
}

fn section(shared: &Shared, window: &Window, cx: &App) -> impl IntoElement {
    let entity = &shared.logins;
    let logins = entity.read(cx);
    let busy = logins.busy_shown;
    let section = Section::new("EVE Logins")
        .subtitle("For what only the character can see or do, such as its assets.")
        .help(HELP)
        .action(
            Button::new("log-in", "Log In with EVE")
                .disabled(busy)
                .on_click(on(entity, Logins::log_in)),
        )
        // Next to the button, wherever the list ends.
        .children(doing(entity, cx));
    match &logins.known {
        Known::Unread => section,
        Known::Trouble(problem) => {
            let locked = *problem == Problem::Locked;
            section
                .child(Note::new(problem.to_string(), Tone::Negative))
                .when(locked, |s| {
                    let unlock = Button::new("unlock", "Unlock Keyring")
                        .disabled(busy)
                        .on_click(on(entity, Logins::unlock));
                    s.child(row().child(unlock))
                })
        }
        Known::Read(logins) if logins.is_empty() => {
            section.child(Note::new("Nobody is logged in.", Tone::Secondary))
        }
        Known::Read(logins) => {
            let t = tokens(window, cx);
            let rows = logins
                .iter()
                .map(|login| one(login, entity, busy, window, cx));
            let list = div()
                .flex()
                .flex_col()
                .px(size::S8)
                .py(size::S4)
                .border_1()
                .border_color(color(t.border_field))
                .bg(color(t.surface_sunken))
                .children(rows);
            let without = without(&logins_of(&logins[..]), &shared.config(cx).characters);
            section.child(list).when(!without.is_empty(), |s| {
                let says = format!("Not logged in: {}.", without.join(", "));
                s.child(Note::new(says, Tone::Secondary))
            })
        }
    }
}

fn logins_of(logins: &[Login]) -> Vec<&str> {
    logins.iter().map(|l| l.name.as_str()).collect()
}

/// Those of `characters` who aren't among `logins`.
pub fn without(logins: &[&str], characters: &[String]) -> Vec<String> {
    let has = |name: &&String| !logins.iter().any(|l| l.eq_ignore_ascii_case(name));
    characters.iter().filter(has).cloned().collect()
}

/// "a, b and c", however many: it's what the player allows.
fn all_of(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What a login is used for, or why it isn't.
fn says(login: &Login) -> (String, Tone) {
    if login.taken_back {
        let says = "EVE doesn't accept this login any more: log in again.";
        return (says.into(), Tone::Negative);
    }
    let words = |allowed: bool| {
        let uses = Use::ALL.iter().filter(|u| login.allows(**u) == allowed);
        all_of(&uses.map(|u| u.words()).collect::<Vec<_>>())
    };
    match (words(true), words(false)) {
        (used, lacks) if lacks.is_empty() => (format!("Used for {used}."), Tone::Secondary),
        (used, lacks) if used.is_empty() => (format!("Log in again for {lacks}."), Tone::Normal),
        (used, lacks) => (
            format!("Used for {used}. Log in again for {lacks}."),
            Tone::Normal,
        ),
    }
}

fn one(
    login: &Login,
    entity: &Entity<Logins>,
    busy: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let t = tokens(window, cx);
    let (says, tone) = says(login);
    let (id, name) = (login.id, login.name.clone());
    let out = Button::new(("log-out", id), "Log Out")
        .accessibility_label(format!("Log Out {name}"))
        .disabled(busy)
        .on_click(on(entity, move |l, cx| l.log_out(id, name.clone(), cx)));
    div()
        .flex()
        .items_center()
        .gap(size::S8)
        .py(size::S4)
        .min_h(size::FORM_ROW)
        .child(
            column(size::S2)
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text::DETAIL)
                        .text_color(color(t.text_strong))
                        .child(login.name.clone()),
                )
                .child(Note::new(says, tone).dense()),
        )
        .child(out)
        .into_any_element()
}

/// What's going on, or what came of it.
pub fn doing(entity: &Entity<Logins>, cx: &App) -> Option<AnyElement> {
    let logins = entity.read(cx);
    let spinning = |says: &'static str| {
        row()
            .flex_1()
            .flex_nowrap()
            .min_w(size::FIELD_MIN)
            .child(Spinner::new())
            .child(Note::new(says, Tone::Normal))
    };
    match &logins.doing {
        Doing::Busy(says) if logins.busy_shown => Some(spinning(says).into_any_element()),
        Doing::Waiting { .. } => {
            let buttons = ButtonRow::new()
                .button(
                    Button::new("open-again", "Open the Page Again")
                        .on_click(on(entity, |l, cx| l.open_again(cx))),
                )
                .button(Button::new("cancel", "Cancel").on_click(on(entity, Logins::cancel)));
            let says = "Choose the character on EVE's page, in your browser.";
            let waiting = row().py(size::S4).child(spinning(says)).child(buttons);
            Some(waiting.into_any_element())
        }
        // What it replaces stays until it's shown, or done.
        Doing::Busy(_) | Doing::Nothing => {
            let (says, tone) = logins.said.clone()?;
            let link = logins.untold.then(|| Link::new("authorized-apps", ALLOWED));
            let said = column(size::S2)
                .child(Note::new(says, tone))
                .children(link.map(|l| div().flex().text_size(text::BODY).child(l)));
            Some(said.into_any_element())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_login_is_for() {
        let (used, tone) = says(&Login::made_up(7, "Ana Prime", &Use::ALL));
        assert_eq!(
            used,
            "Used for alerts and Overview Threats (whether it's docked), EVE's notifications, assets, \
             home station and jump clones, names of structures, structures of a system, \
             setting destinations and telling friends from hostiles."
        );
        assert!(tone == Tone::Secondary);
        // From before there was more to allow: it goes on working.
        let mut login = Login::made_up(7, "Ana Prime", &[Use::Docked]);
        let (used, tone) = says(&login);
        assert_eq!(
            used,
            "Used for alerts and Overview Threats (whether it's docked). Log in again for EVE's \
             notifications, assets, home station and jump clones, names of structures, structures of \
             a system, setting destinations and telling friends from hostiles."
        );
        assert!(tone == Tone::Normal);
        login.taken_back = true;
        assert!(says(&login).0.contains("log in again"));
        let characters = ["ana prime".to_string(), "Ben".to_string()];
        assert_eq!(without(&["Ana Prime"], &characters), ["Ben"]);
    }
}
