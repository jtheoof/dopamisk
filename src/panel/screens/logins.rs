//! "EVE Login", on the Characters tab: what a character's login with EVE is
//! used for, and logging in and out. More Details has all that EVE is asked
//! to allow, and where it goes. What's going on is in `panel::logins`.

use gpui::{div, prelude::*, relative, AnyElement, App, Entity, IntoElement, Window};

use super::Shared;
use crate::config::Config;
use crate::eve_login::{Known, Login, Problem, Reach, Use};
use crate::mining::reminder::When;
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, row, Button, ButtonRow, Link, Note, Section, Spinner, Tip as _, Tone,
};
use crate::panel::logins::{Doing, Logins, ALLOWED};
use crate::panel::theme::{color, size, text, tokens};

const HELP: &str = "Some things only a character can see, so EVE tells them to Dopamisk once \
     you log in as that character. You do it on EVE's own page, in your browser, and choose the \
     character there: Dopamisk never sees your password, and can only do what that page lists. \
     It changes one thing in the game, the route of your autopilot, and only when you click to \
     set a destination. Log Out removes the login from this computer, and tells EVE that it \
     doesn't count any more.";

const SUMMARY: &str =
    "Reads your location, ship, contacts, notifications, contracts, mail, assets, fleet role and \
     corporation projects, and sets destinations.";

const STAYS: &str = "Your login stays on this computer, in your system's keyring. What EVE sends \
     back is used only here: Dopamisk has no server, and sends none of it to us or anyone else. \
     Every permission only reads, except setting destinations.";

/// What EVE is asked to allow, as More Details lists it.
struct Permission {
    what: &'static str,
    /// The features it's for, after "For:".
    used_by: &'static str,
    /// EVE's names for it, in short.
    short: &'static str,
    uses: &'static [Use],
}

const PERMISSIONS: [Permission; 11] = [
    Permission {
        what: "Where you are, and whether you're docked",
        used_by: "Alerts, Overview Threats, Map",
        short: "location",
        uses: &[Use::Docked],
    },
    Permission {
        what: "Your contacts, your corporation's and your alliance's",
        used_by: "Telling friends from hostiles in Alerts, Intel, Intel Scanner and Map",
        short: "contacts (3)",
        uses: &[Use::Contacts],
    },
    Permission {
        what: "EVE's notifications",
        used_by: "Notifications, Alerts, Intel",
        short: "notifications",
        uses: &[Use::Notifications],
    },
    Permission {
        what: "Your contracts",
        used_by: "Contracts, Notifications, Alerts",
        short: "contracts",
        uses: &[Use::Contracts],
    },
    Permission {
        what: "Your mail",
        used_by: "Notifications, Alerts",
        short: "mail",
        uses: &[Use::Mail],
    },
    Permission {
        what: "Your assets, home station and jump clones",
        used_by: "Assets, Map, Drone Groups",
        short: "assets, clones",
        uses: &[Use::Assets, Use::Clones],
    },
    Permission {
        what: "Names of structures, which ones a system has, and where Ansiblexes lead",
        used_by: "Assets, Map and its Ansiblex Routes, Notifications, Alerts, Intel, \
                  Opportunities, Contracts",
        short: "structures, structure search",
        uses: &[Use::Structures, Use::Search],
    },
    Permission {
        what: "Your role in your fleet",
        used_by: "Marking fleet commanders on previews and in the client list",
        short: "fleet",
        uses: &[Use::Fleet],
    },
    Permission {
        what: "Which ship you fly",
        used_by: "Tackled Alert, holds in Mining, Hold Reminder",
        short: "ship type",
        uses: &[Use::Ship],
    },
    Permission {
        what: "Your corporation's projects, and what you contributed to them",
        used_by: "Opportunities",
        short: "projects",
        uses: &[Use::Projects],
    },
    Permission {
        what: "Set destinations and waypoints",
        used_by: "Set Destination in the menu of a system or a place, only when you click it",
        short: "waypoints",
        uses: &[Use::Waypoints],
    },
];

/// Do `act` on the logins when clicked.
fn on(
    logins: &Entity<Logins>,
    act: impl Fn(&mut Logins, &mut gpui::Context<Logins>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let logins = logins.clone();
    move |_, _, cx| logins.update(cx, |l, cx| act(l, cx))
}

/// The login of the character `name`, and logging in or out. `open`: with
/// what it's for, which `toggle` shows and hides.
pub fn section(
    name: &str,
    open: bool,
    toggle: impl Fn(&mut App) + 'static,
    shared: &Shared,
    window: &Window,
    cx: &App,
) -> Section {
    let entity = &shared.logins;
    let logins = entity.read(cx);
    let busy = logins.busy_shown;
    let section = Section::new("EVE Login").help(HELP);
    let line = |says: String, tone: Tone, buttons: ButtonRow| {
        div()
            .flex()
            .items_center()
            .gap(size::S16)
            .min_h(size::FORM_ROW)
            .child(div().flex_1().min_w_0().child(Note::new(says, tone)))
            .child(div().flex_none().child(buttons))
    };
    let log_in = || {
        Button::new("log-in", "Log In with EVE")
            .disabled(busy)
            .on_click(on(entity, Logins::log_in))
    };
    let section = match &logins.known {
        Known::Unread => section,
        Known::Trouble(problem) => {
            let unlock = (*problem == Problem::Locked).then(|| {
                Button::new("unlock", "Unlock Keyring")
                    .disabled(busy)
                    .on_click(on(entity, Logins::unlock))
            });
            let buttons = ButtonRow::new().buttons(unlock);
            section.child(line(problem.to_string(), Tone::Negative, buttons))
        }
        Known::Read(all) => match all.iter().find(|l| l.name.eq_ignore_ascii_case(name)) {
            None => section.child(line(
                "Not logged in: Dopamisk can't see its assets, or set its destination.".into(),
                Tone::Secondary,
                ButtonRow::new().button(log_in()),
            )),
            Some(login) => {
                let (says, tone) = says(login, |_| true);
                let (id, name) = (login.id, login.name.clone());
                let out = Button::new(("log-out", id), "Log Out")
                    .accessibility_label(format!("Log Out {name}"))
                    .disabled(busy)
                    .on_click(on(entity, move |l, cx| l.log_out(id, name.clone(), cx)));
                let again = Use::ALL.iter().any(|u| !login.allows(*u));
                let buttons = ButtonRow::new().buttons(again.then(log_in)).button(out);
                section.child(line(says, tone, buttons))
            }
        },
    };
    let label = match open {
        true => "Hide Details",
        false => "More Details",
    };
    let more = Link::to("login-details", label, toggle).open(open);
    section
        .children(doing(entity, cx))
        .children(open.then(|| details(window, cx)))
        .child(div().flex().py(size::S4).text_size(text::BODY).child(more))
}

/// All that EVE is asked to allow, and where what it says goes.
fn details(window: &Window, cx: &App) -> impl IntoElement {
    let t = tokens(window, cx);
    let intro = "What you allow on EVE's page, for each character you log in:";
    let rows = PERMISSIONS.iter().enumerate().map(|(i, p)| {
        let scopes: Vec<_> = p.uses.iter().flat_map(|u| u.scopes()).copied().collect();
        div()
            .flex()
            .items_center()
            .gap(size::S16)
            .px(size::S12)
            .py(size::S4)
            .when(i % 2 == 0, |d| d.bg(color(t.surface_raised)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text::BODY)
                            .text_color(color(t.text))
                            .child(p.what),
                    )
                    .child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_secondary))
                            .child(format!("For: {}", p.used_by)),
                    ),
            )
            .child(
                div()
                    .id(("permission", i))
                    .flex_none()
                    .max_w(relative(0.45))
                    .text_right()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(p.short)
                    .tip(scopes.join("\n")),
            )
    });
    let stays = div()
        .pl(size::S12)
        .border_l(size::CARD_EDGE)
        .border_color(color(t.positive))
        .child(
            div()
                .text_size(text::BODY)
                .text_color(color(t.text_strong))
                .child("Your data stays with you"),
        )
        .child(Note::new(STAYS, Tone::Secondary).dense());
    let revoke = div()
        .flex()
        .flex_wrap()
        .gap_x(size::S4)
        .text_size(text::BODY)
        .text_color(color(t.text_secondary))
        .child("Take access back at any time on EVE's site:")
        .child(
            Link::new("allowed", ALLOWED)
                .label("Authorized Apps ↗")
                .tip(ALLOWED),
        );
    column(size::S12)
        .pb(size::S8)
        .child(
            div()
                .child(Note::new(intro, Tone::Secondary))
                .children(rows),
        )
        .child(stays)
        .child(revoke)
}

/// Which logins something lacks, and the way to them. `what` tells it from
/// others on the page.
pub fn lacks(what: &'static str, reach: &Reach) -> Option<impl IntoElement> {
    let label = match reach {
        Reach::Trouble(Problem::Locked) => "Unlock on Characters",
        Reach::Trouble(_) => "Open Characters",
        _ => "Log In on Characters",
    };
    let link = Link::to((what, 0usize), label, |cx| show_screen("EVE Logins", cx));
    let says = div()
        .id((what, 1usize))
        .child(Note::new(reach.says()?, Tone::Secondary));
    let says = match reach {
        Reach::Without(who, _) => says.tip(who.join("\n")),
        _ => says,
    };
    Some(
        column(size::S2)
            .child(says)
            .child(div().flex().text_size(text::BODY).child(link)),
    )
}

/// Those of `characters` who aren't among `logins`.
pub fn without(logins: &[&str], characters: &[String]) -> Vec<String> {
    let has = |name: &&String| !logins.iter().any(|l| l.eq_ignore_ascii_case(name));
    characters.iter().filter(has).cloned().collect()
}

/// Why the character `name` has to log in again, if it's logged in and does,
/// for what `is_used`.
pub fn renew(name: &str, known: &Known, is_used: impl Fn(Use) -> bool) -> Option<String> {
    let mut all = known.logins().iter();
    let login = all.find(|l| l.name.eq_ignore_ascii_case(name))?;
    let (why, tone) = says(login, is_used);
    (tone != Tone::Secondary).then_some(why)
}

/// Whether something that needs this permission is on. Most is always there.
pub fn is_used(what: Use, config: &Config) -> bool {
    match what {
        Use::Ship => {
            let reminder = &config.mining.hold_reminder;
            config.alerts.tackled.on || reminder.when == When::NearlyFull
        }
        Use::Fleet => config.mark_fleet_commanders,
        _ => true,
    }
}

/// "a, b and c", however many: it's what the player allows.
fn all_of(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What a login is for, or what of what `is_used` it doesn't allow yet.
fn says(login: &Login, is_used: impl Fn(Use) -> bool) -> (String, Tone) {
    if login.taken_back {
        let says = "EVE doesn't accept this login any more: log in again.";
        return (says.into(), Tone::Negative);
    }
    let lacks = Use::ALL
        .iter()
        .filter(|u| !login.allows(**u) && is_used(**u));
    let lacks: Vec<_> = lacks.map(|u| u.words()).collect();
    match lacks.is_empty() {
        true => (SUMMARY.into(), Tone::Secondary),
        false => (
            format!("Log in again for {}.", all_of(&lacks)),
            Tone::Normal,
        ),
    }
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
        let (used, tone) = says(&Login::made_up(7, "Ana Prime", &Use::ALL), |_| true);
        assert_eq!(used, SUMMARY);
        assert!(tone == Tone::Secondary);
        // From before there was more to allow: it goes on working.
        let mut login = Login::made_up(7, "Ana Prime", &[Use::Docked]);
        let (used, tone) = says(&login, |_| true);
        assert_eq!(
            used,
            "Log in again for EVE's notifications, contracts, mail, assets, home station and jump clones, names of structures, structures of \
             a system, setting destinations, telling friends from hostiles, marking fleet commanders, the ship you fly (Tackled Alert, holds in Mining, Hold Reminder) and corporation projects."
        );
        assert!(tone == Tone::Normal);
        login.taken_back = true;
        assert!(says(&login, |_| true).0.contains("log in again"));
        let ben = Login::made_up(8, "Ben Sample", &Use::ALL);
        let known = Known::Read(vec![login, ben]);
        assert!(renew("ana prime", &known, |_| true).is_some());
        assert_eq!(renew("Ben Sample", &known, |_| true), None);
        assert_eq!(renew("Cid Solace", &known, |_| true), None);
        let characters = ["ana prime".to_string(), "Ben".to_string()];
        assert_eq!(without(&["Ana Prime"], &characters), ["Ben"]);
    }

    #[test]
    fn asks_for_no_login_for_what_is_off() {
        let old: Vec<Use> = Use::ALL.into_iter().filter(|u| *u != Use::Ship).collect();
        let known = Known::Read(vec![Login::made_up(7, "Ana Prime", &old)]);
        let mut config = Config::build_default(1920, 1080);
        let why = |config: &Config| renew("Ana Prime", &known, |u| is_used(u, config));
        config.alerts.tackled.on = false;
        assert_eq!(why(&config), None);
        config.alerts.tackled.on = true;
        assert_eq!(
            why(&config).as_deref(),
            Some("Log in again for the ship you fly (Tackled Alert, holds in Mining, Hold Reminder).")
        );
    }

    #[test]
    fn lists_all_that_eve_is_asked_to_allow() {
        for what in Use::ALL {
            let listed = PERMISSIONS.iter().filter(|p| p.uses.contains(&what));
            assert_eq!(listed.count(), 1, "{what:?}");
        }
    }
}
