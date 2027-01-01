//! The Intel screen: which chat channels are intel channels, the region
//! each covers, and how long intel counts. The features with their own
//! windows (Intel and the rest) all read these.
//!
//! The websites that tell who's in Local are in `intel_sources`.
//!
//! [`Intel`] (the state) changes the config, a channel at a time, by
//! name. [`IntelView`] holds a region dropdown per channel, and the two
//! ways to add one: picked from those found in the logs, or typed.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, IntoElement, Render, SharedString,
    Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::intel_sources::SourcesView;
use super::intel_window::messages::clock;
use super::{Screen, Shared};
use crate::config::{Config, IntelChannel};
use crate::eve_data::{self, universe::Space};
use crate::eve_login::{Known, Use};
use crate::intel::follow::ships_secs;
use crate::panel::app::show_screen;
use crate::panel::history::{Arrival, Form, Place};
use crate::panel::intel_sources::{Draft, IntelSources};
use crate::panel::kit::{
    column, icons, section_room, set_text, unsaved_line, Button, Checkbox, Choice, Choices,
    Dropdown, FormRow, HelpIcon, InputEvent, InputState, Link, Note, Section, TextInput, Tone,
    Truncated,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::UiRequest;

/// How long intel counts, in seconds.
const EXPIRES: [(u32, &str); 9] = [
    (60, "1 Minute"),
    (120, "2 Minutes"),
    (300, "5 Minutes"),
    (600, "10 Minutes"),
    (900, "15 Minutes"),
    (1800, "30 Minutes"),
    (3600, "1 Hour"),
    (7200, "2 Hours"),
    (86_400, "1 Day"),
];

/// How long a pilot's last ship is shown, in seconds: 0 for not at all.
const SHIPS: [(u32, &str); 6] = [
    (0, "Off"),
    (900, "15 Minutes"),
    (1800, "30 Minutes"),
    (3600, "1 Hour"),
    (7200, "2 Hours"),
    (86_400, "1 Day"),
];

/// How long a wormhole counts, in seconds: 0 for as long as the rest.
const WORMHOLES: [(u32, &str); 5] = [
    (0, "As Long as Other Intel"),
    (4 * 3600, "4 Hours"),
    (8 * 3600, "8 Hours"),
    (16 * 3600, "16 Hours"),
    (24 * 3600, "1 Day"),
];

pub struct Intel {
    shared: Shared,
    at: At,
    /// The form that was left with changes.
    left: Option<Form<Draft>>,
}

/// Where one is in the screen: all of it, or the form for a source.
#[derive(Clone, PartialEq)]
enum At {
    Intel,
    Form(Form<Draft>),
}

impl At {
    fn now(sources: &IntelSources) -> Self {
        match sources.draft {
            Some(_) => At::Form(sources.forms.open().clone()),
            None => At::Intel,
        }
    }
}

impl Intel {
    /// See where one is now, and what form waits.
    fn look(&mut self, cx: &mut Context<Self>) {
        let sources = self.shared.sources.read(cx);
        let now = (At::now(sources), sources.unsaved(cx));
        if now != (self.at.clone(), self.left.clone()) {
            (self.at, self.left) = now;
            cx.notify();
        }
    }

    fn add(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if !name.is_empty() {
            self.shared.edit(cx, move |c| add_channel(c, &name));
        }
    }

    fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| remove_channel(c, &name));
    }

    fn set_region(&mut self, name: String, region: Option<String>, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            for channel in c.intel.channels.iter_mut().filter(|ch| ch.name == name) {
                channel.region = region.clone();
            }
        });
    }

    fn set_kills(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.intel.kills = on);
    }

    fn set_expiry(&mut self, secs: u32, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.intel.expire_secs = secs);
    }

    fn set_ships(&mut self, secs: u32, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.intel.ships_secs = secs);
    }

    fn set_wormholes(&mut self, secs: u32, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.intel.wormhole_secs = secs);
    }
}

/// Added again, it's a new one, which the Intel window shows.
fn remove_channel(c: &mut Config, name: &str) {
    c.intel.channels.retain(|ch| ch.name != name);
    for window in &mut c.intel.windows {
        window.left_out_channels.retain(|ch| ch != name);
    }
}

fn add_channel(c: &mut Config, name: &str) {
    if !c.intel.channels.iter().any(|ch| ch.name == name) {
        c.intel.channels.push(IntelChannel {
            name: name.to_string(),
            region: None,
        });
    }
}

impl Screen for Intel {
    const TITLE: &'static str = "Intel Sources";
    const ICON: IconName = icons::INTEL;
    type View = IntelView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        // It notifies for much more than that.
        cx.observe(&shared.sources, |this, _, cx| this.look(cx))
            .detach();
        // A source that's removed takes what was changed of it along.
        cx.observe(&shared.store, |this, _, cx| this.look(cx))
            .detach();
        Intel {
            shared: shared.clone(),
            at: At::Intel,
            left: None,
        }
    }

    fn has_the_tab(&self, _: &App) -> bool {
        self.at != At::Intel
    }

    fn unsaved(&self, _: &App) -> Option<AnyElement> {
        let form = self.left.clone()?;
        let sources = self.shared.sources.clone();
        let is_new = form.left(|d| d.is_new) == Some(true);
        let line = unsaved_line("an intel watcher", is_new, move |cx| {
            sources.update(cx, |s, cx| s.reopen(&form, cx));
        });
        Some(line.into_any_element())
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::LogInAgain(mark) = *request {
            (self.shared.sources).update(cx, |s, cx| s.log_in_again_to(mark, cx));
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::LogInAgain(_))
    }

    fn place(&self, cx: &App) -> Place {
        Place::new(At::now(self.shared.sources.read(cx)))
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        self.shared.sources.update(cx, |s, cx| match to.get() {
            Some(At::Form(form)) if s.reopen(form, cx) => Arrival::There,
            Some(At::Form(_)) => Arrival::Gone,
            _ if s.leave_draft(cx) => Arrival::There,
            _ => Arrival::NotNow,
        })
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<IntelView>,
    ) -> IntelView {
        IntelView::new(state, shared, window, cx)
    }
}

type Region = Choice<Option<String>>;

pub struct IntelView {
    state: Entity<Intel>,
    shared: Shared,
    /// A region dropdown per channel.
    regions: Vec<(Choices<Region>, Subscription)>,
    found: Choices<Choice<String>>,
    typed: Entity<InputState>,
    expires: Choices<Choice<u32>>,
    ships: Choices<Choice<u32>>,
    wormholes: Choices<Choice<u32>>,
    /// The websites, or the form for one, which has the screen for
    /// itself.
    sources: Entity<SourcesView>,
    _subs: Vec<Subscription>,
}

impl IntelView {
    fn new(
        state: Entity<Intel>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let typed = cx.new(|cx| InputState::new(window, cx));
        let (found, pick_found) =
            Choices::searched(window, cx, |this: &mut Self, name: String, _, cx| {
                this.state.update(cx, |s, cx| s.add(&name, cx))
            });
        let (expires, pick_expiry) = Choices::new(window, cx, |this: &mut Self, secs, _, cx| {
            this.state.update(cx, |s, cx| s.set_expiry(secs, cx))
        });
        let (ships, pick_ships) = Choices::new(window, cx, |this: &mut Self, secs, _, cx| {
            this.state.update(cx, |s, cx| s.set_ships(secs, cx))
        });
        let (wormholes, pick_wormholes) =
            Choices::new(window, cx, |this: &mut Self, secs, _, cx| {
                this.state.update(cx, |s, cx| s.set_wormholes(secs, cx))
            });
        let subs = vec![
            pick_found,
            pick_expiry,
            pick_ships,
            pick_wormholes,
            cx.subscribe_in(&typed, window, |this, _, ev: &InputEvent, window, cx| {
                match ev {
                    InputEvent::PressEnter { .. } => this.add_typed(window, cx),
                    // The Add button waits for a name.
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }
            }),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&shared.standings, |_, _, cx| cx.notify()),
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.intel, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
        ];
        let sources = cx.new(|cx| SourcesView::new(shared, window, cx));
        let mut view = IntelView {
            state,
            shared: shared.clone(),
            regions: Vec::new(),
            found,
            typed,
            expires,
            ships,
            wormholes,
            sources,
            _subs: subs,
        };
        view.sync_widgets(window, cx);
        view
    }

    /// Who's a friend, and where that's known from.
    fn friends(&self, cx: &Context<Self>) -> Section {
        let shared = &self.shared;
        let has_channels = !shared.config(cx).intel.channels.is_empty();
        let standings = shared.standings.read(cx);
        let read = (standings.read(), standings.is_incomplete());
        let (says, tone) = contacts(&shared.logins.read(cx).known, read, has_channels);
        let link = Link::to("eve-logins", "Log In on Characters", |cx| {
            show_screen("EVE Logins", cx)
        });
        Section::new("Friends and Hostiles")
            .subtitle("Your corporation, alliance and good contacts are friends.")
            .help(
                "Pilots have the flag EVE shows for them, in the colours of your main \
                 character's overview. A star is your corporation or your alliance, a plus is \
                 good standing, a minus bad standing, and an equals sign none at all. Whoever \
                 has no flag isn't known, and counts as hostile. With several characters, your \
                 main one goes first.",
            )
            .child(Note::new(says, tone))
            .child(div().flex().text_size(text::BODY).child(link))
    }

    fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.typed.read(cx).value().to_string();
        self.state.update(cx, |s, cx| s.add(&name, cx));
        set_text(&self.typed, "", window, cx);
    }

    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let intel = self.shared.config(cx).intel.clone();
        while self.regions.len() < intel.channels.len() {
            let i = self.regions.len();
            let choices = Choices::searched(window, cx, move |this: &mut Self, region, _, cx| {
                let channels = &this.shared.config(cx).intel.channels;
                if let Some(name) = channels.get(i).map(|c| c.name.clone()) {
                    this.state
                        .update(cx, |s, cx| s.set_region(name, region, cx));
                }
            });
            self.regions.push(choices);
        }
        self.regions.truncate(intel.channels.len());
        for ((choices, _), channel) in self.regions.iter_mut().zip(&intel.channels) {
            choices.set(regions(&channel.region), Some(&channel.region), window, cx);
        }
        let channels = self.shared.intel.read(cx).channels.clone();
        let is_new = |name: &&String| {
            !intel.channels.iter().any(|c| c.name == **name) && could_be_intel(name)
        };
        let found = channels.iter().filter(is_new);
        let found = found.map(|name| Choice::new(name.clone(), name.clone()));
        self.found.set(found.collect(), None, window, cx);
        self.expires.set(
            expiries(intel.expire_secs),
            Some(&intel.expire_secs),
            window,
            cx,
        );
        let (ships, shown) = ship_choices(intel.ships_secs, intel.expire_secs);
        self.ships.set(ships, Some(&shown), window, cx);
        let (holes, shown) = wormhole_choices(intel.wormhole_secs, intel.expire_secs);
        self.wormholes.set(holes, Some(&shown), window, cx);
        cx.notify();
    }
}

/// What there is to say of my contacts: who they were read of and when, or
/// why they aren't. `read`: when they were all read, and whether EVE left
/// some out since.
fn contacts(
    known: &Known,
    (read, incomplete): (Option<i64>, bool),
    has_channels: bool,
) -> (String, Tone) {
    let says = match known {
        Known::Unread if has_channels => "Your contacts aren't read yet.".into(),
        Known::Unread => "Your contacts are read once you have an intel channel.".into(),
        Known::Trouble(problem) => {
            let says = format!("{problem} Your contacts don't count meanwhile.");
            return (says, Tone::Negative);
        }
        Known::Read(logins) if logins.is_empty() => {
            "To have your contacts count too, log in with EVE.".into()
        }
        Known::Read(logins) => {
            let able = logins.iter().filter(|l| l.allows(Use::Contacts));
            let able: Vec<&str> = able.map(|l| l.name.as_str()).collect();
            match (able.is_empty(), read) {
                (true, _) => "To have your contacts count too, log in again with EVE.".into(),
                (_, None) if incomplete => {
                    "EVE didn't answer for all your contacts. It's asked again every minute.".into()
                }
                (_, None) => "Your contacts aren't read yet.".into(),
                (_, Some(at)) => format!(
                    "Contacts of {}, read at {} EVE time.",
                    able.join(", "),
                    clock(at)
                ),
            }
        }
    };
    (says, Tone::Secondary)
}

/// Not one that's the same for everybody, nor a private conversation.
fn could_be_intel(channel: &str) -> bool {
    channel != "Local" && !channel.starts_with("Private Chat")
}

/// All regions, then each one a system can be told by, the one in the
/// config kept even if it isn't there any more.
fn regions(configured: &Option<String>) -> Vec<Region> {
    let universe = eve_data::universe();
    let known = (universe.regions.iter()).filter(|r| r.space() == Space::Known);
    let mut regions = vec![Choice::new(None, "All Regions")];
    regions.extend(known.map(|r| Choice::new(Some(r.name.clone()), r.name.clone())));
    if !regions.iter().any(|r| r.value == *configured) {
        let label = configured.clone().unwrap_or_default();
        regions.push(Choice::new(configured.clone(), label));
    }
    regions
}

fn expiries(configured: u32) -> Vec<Choice<u32>> {
    let mut all: Vec<Choice<u32>> = (EXPIRES.iter())
        .map(|&(secs, label)| Choice::new(secs, label))
        .collect();
    if !all.iter().any(|c| c.value == configured) {
        all.push(Choice::new(configured, format!("{configured} Seconds")));
    }
    all
}

/// A dropdown, then its `?`, or room for one, so that those of a section
/// line up.
fn with_help(choices: &Choices<Choice<u32>>, help: Option<HelpIcon>) -> Div {
    let room = div().flex_none().w(size::ICON);
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(size::S8)
        .child(div().flex_1().min_w_0().child(Dropdown::new(choices)))
        .map(|d| match help {
            Some(help) => d.child(help),
            None => d.child(room),
        })
}

/// Off, and those no shorter than intel counts, as it's never shorter
/// than that; and what that makes of the one set.
fn ship_choices(set: u32, expire_secs: u32) -> (Vec<Choice<u32>>, u32) {
    let shown = ships_secs(set, expire_secs);
    let offered = |&&(secs, _): &&(u32, &str)| secs == 0 || secs >= expire_secs;
    let mut all: Vec<Choice<u32>> = (SHIPS.iter().filter(offered))
        .map(|&(secs, label)| Choice::new(secs, label))
        .collect();
    if !all.iter().any(|c| c.value == shown) {
        let label = expiries(shown).into_iter().find(|c| c.value == shown);
        let label = label.map_or(format!("{shown} Seconds"), |c| c.label.to_string());
        let at = all
            .iter()
            .position(|c| c.value > shown)
            .unwrap_or(all.len());
        all.insert(at, Choice::new(shown, label));
    }
    (all, shown)
}

/// As long as the rest, and those longer than that; and what that makes of
/// the one set.
fn wormhole_choices(set: u32, expire_secs: u32) -> (Vec<Choice<u32>>, u32) {
    let shown = if set > expire_secs { set } else { 0 };
    let offered = |&&(secs, _): &&(u32, &str)| secs == 0 || secs > expire_secs;
    let mut all: Vec<Choice<u32>> = (WORMHOLES.iter().filter(offered))
        .map(|&(secs, label)| Choice::new(secs, label))
        .collect();
    if !all.iter().any(|c| c.value == shown) {
        let at = all.iter().position(|c| c.value > shown);
        let label = format!("{shown} Seconds");
        all.insert(at.unwrap_or(all.len()), Choice::new(shown, label));
    }
    (all, shown)
}

impl Render for IntelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sources = self.shared.sources.read(cx);
        if sources.draft.is_some() {
            return self.sources.clone().into_any_element();
        }
        let t = tokens(window, cx);
        let channels = self.shared.config(cx).intel.channels.clone();
        let list = Section::new("Intel Channels")
            .subtitle("The chat channels where systems and pilots are reported.")
            .help(
                "Dopamisk reads them from EVE's chat logs, so a character has to have the \
                 channel open, with \"Log Chat to File\" on in the game's settings. A region \
                 settles which system a short name means, when the channel covers only one. \
                 To tell pilots from other words, Dopamisk asks EVE's public API about the \
                 names in these channels.",
            );
        // A frame of its own, so that the channels there are can't be taken
        // for the fields that add one.
        let mut rows = div()
            .flex()
            .flex_col()
            .px(size::S8)
            .py(size::S4)
            .border_1()
            .border_color(color(t.border_field))
            .bg(color(t.surface_sunken));
        let name_column = || {
            div()
                .flex_none()
                .w(size::CHANNEL_NAME)
                .text_size(text::DETAIL)
        };
        if channels.is_empty() {
            rows = rows.child(Note::new("No intel channels yet.", Tone::Secondary));
        } else {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .h(size::TABLE_ROW)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(name_column().child("Channel"))
                    .child("Region"),
            );
        }
        for (i, (channel, (region, _))) in channels.iter().zip(&self.regions).enumerate() {
            let (state, name) = (self.state.clone(), channel.name.clone());
            let label = SharedString::from(format!("Region of {name}"));
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .h(size::FORM_ROW)
                    .child(
                        name_column()
                            .text_color(color(t.text_strong))
                            .child(Truncated::new(("channel", i), name.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Dropdown::new(region).accessibility_label(label)),
                    )
                    .child(
                        Button::icon_only(("remove", i), icons::REMOVE, format!("Remove {name}"))
                            .on_click(move |_, _, cx| {
                                let name = name.clone();
                                state.update(cx, |s, cx| s.remove(name, cx));
                            }),
                    ),
            );
        }
        let view = cx.entity();
        // With no room for the field beside its label and the button.
        let room = section_room(window);
        let narrow = room < size::LABEL_COLUMN + size::FIELD_MIN + size::ADD_CHANNEL + size::S8;
        let nothing_typed = self.typed.read(cx).value().trim().is_empty();
        let none_found = self.found.items().next().is_none();
        let add =
            Section::new("Add a Channel")
                .subtitle("Pick one your characters have had open, or type its name.")
                .child(
                    FormRow::new("From the Logs").child(
                        Dropdown::new(&self.found)
                            .placeholder(if none_found {
                                "No other channels found"
                            } else {
                                "Pick a channel"
                            })
                            .disabled(none_found),
                    ),
                )
                .child(
                    FormRow::new("By Name")
                        .map(|row| if narrow { row.stacked() } else { row })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(size::S8)
                                .w_full()
                                .child(div().flex_1().min_w(size::FIELD_MIN).child(
                                    TextInput::new(&self.typed).placeholder("As on its tab"),
                                ))
                                .child(
                                    Button::new("add", "Add Channel")
                                        .disabled(nothing_typed)
                                        .on_click(move |_, window, cx| {
                                            view.update(cx, |v, cx| v.add_typed(window, cx))
                                        }),
                                ),
                        ),
                );
        let state = self.state.clone();
        let more = Section::new("What Counts")
            .subtitle("How long reports, ships and wormholes count, and whether kills are reports.")
            .child(
                Checkbox::new("kills")
                    .label("Kills from zKillboard")
                    .checked(self.shared.config(cx).intel.kills)
                    .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_kills(on, cx))),
            )
            .children(
                (self.shared.intel.read(cx).kills_missing())
                    .map(|says| div().pl(size::S24).child(Note::new(says, Tone::Normal))),
            )
            .child(FormRow::new("Intel Counts For").child(with_help(&self.expires, None)))
            .child(FormRow::new("Remember Ships For").child(with_help(
                &self.ships,
                Some(HelpIcon::new(
                    "ships-help",
                    "When a pilot is reported without a ship, the last one they were seen in \
                     is shown if it's this recent, dimmed and with a \"?\": on the map and in \
                     its list of systems. At least as long as Intel Counts For. Messages show only \
                     what was said.",
                )),
            )))
            .child(FormRow::new("Keep Wormholes For").child(with_help(
                &self.wormholes,
                Some(HelpIcon::new(
                    "wormholes-help",
                    "A reported wormhole stays on the map this long after the last report, also \
                     when Dopamisk is started again. It goes early when somebody says it's closed \
                     (\"wh closed\", \"wh rolled\", \"no wh\").\n\
                     The ones your characters find are kept as long. They find one by jumping \
                     between known space and wormhole space, or when you copy a d-scan or the \
                     Probe Scanner's results in the game (click one, then Ctrl+A and Ctrl+C), \
                     which count for the system the character is in. It goes early when a later \
                     copy of the Probe Scanner's results doesn't have it any more. This stays on \
                     this computer.",
                )),
            )));
        column(size::SECTION_GAP)
            .child(list.child(rows))
            .child(add)
            .child(self.sources.clone())
            .child(more)
            .child(self.friends(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_added_once() {
        let mut c = Config::build_default(1920, 1080);
        add_channel(&mut c, "some intel");
        c.intel.channels[0].region = Some("Catch".into());
        add_channel(&mut c, "some intel");
        assert_eq!(c.intel.channels.len(), 1);
        assert!(c.intel.channels[0].region.is_some());
        // Left out of the window, then removed and added again: it's shown.
        c.intel.windows[0].left_out_channels = vec!["some intel".into()];
        remove_channel(&mut c, "some intel");
        assert!(c.intel.windows[0].left_out_channels.is_empty());
    }

    #[test]
    fn says_whose_contacts_count() {
        use crate::eve_login::{Login, Problem};
        let ana = |uses: &[Use]| Known::Read(vec![Login::made_up(7, "Ana Prime", uses)]);
        let at = Some(1_797_600_000);
        let able = ana(&[Use::Contacts]);
        let says = |known: &Known, at| contacts(known, (at, false), true).0;
        assert_eq!(
            says(&able, at),
            "Contacts of Ana Prime, read at 13:20 EVE time."
        );
        assert_eq!(says(&able, None), "Your contacts aren't read yet.");
        let some = contacts(&able, (None, true), true).0;
        assert!(some.starts_with("EVE didn't answer"));
        assert!(says(&ana(&[Use::Docked]), at).contains("log in again"));
        assert!(says(&Known::Read(vec![]), at).ends_with("log in with EVE."));
        assert!(contacts(&Known::Unread, (None, false), false)
            .0
            .contains("intel channel"));
        let locked = contacts(&Known::Trouble(Problem::Locked), (at, false), true);
        assert!(locked.1 == Tone::Negative);
    }

    #[test]
    fn choices_keep_what_is_configured() {
        let all = regions(&None);
        assert_eq!(all[0].value, None);
        assert!(all.len() > 60 && all.iter().all(|r| !r.label.starts_with("A-R")));
        assert_eq!(regions(&Some("Gone".into())).last().unwrap().label, "Gone");
        assert!(expiries(300).len() == EXPIRES.len());
        assert_eq!(expiries(42).last().unwrap().value, 42);
    }

    #[test]
    fn wormholes_are_kept_longer_than_intel_counts_or_as_long() {
        let values = |(all, shown): (Vec<Choice<u32>>, u32)| {
            (all.iter().map(|c| c.value).collect::<Vec<_>>(), shown)
        };
        let all = vec![0, 14_400, 28_800, 57_600, 86_400];
        assert_eq!(values(wormhole_choices(86_400, 300)), (all, 86_400));
        assert_eq!(values(wormhole_choices(300, 300)).1, 0);
        assert_eq!(values(wormhole_choices(86_400, 86_400)), (vec![0], 0));
        let (all, shown) = wormhole_choices(7200, 300);
        assert_eq!((shown, all[1].label.as_ref()), (7200, "7200 Seconds"));
    }

    #[test]
    fn ships_are_remembered_no_shorter_than_intel_counts() {
        let values = |(all, shown): (Vec<Choice<u32>>, u32)| {
            (all.iter().map(|c| c.value).collect::<Vec<_>>(), shown)
        };
        let all = vec![0, 900, 1800, 3600, 7200, 86_400];
        assert_eq!(values(ship_choices(3600, 300)), (all, 3600));
        assert_eq!(values(ship_choices(0, 300)).1, 0);
        assert_eq!(
            values(ship_choices(900, 3600)),
            (vec![0, 3600, 7200, 86_400], 3600)
        );
        // Shown as long as it is.
        let (all, shown) = ship_choices(900, 600);
        assert_eq!(shown, 900);
        assert_eq!(all[1].label, "15 Minutes");
        let (all, shown) = ship_choices(900, 1200);
        assert_eq!((shown, all[1].label.as_ref()), (1200, "1200 Seconds"));
    }
}
