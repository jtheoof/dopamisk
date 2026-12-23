//! The Intel Watchers part of the Intel Sources screen: the websites that
//! tell who is in Local where somebody watches, and setting one up.
//!
//! What it shows and does is [`IntelSources`]'s (`panel::intel_sources`),
//! which goes on without a window. [`SourcesView`] holds the fields.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{
    div, prelude::*, App, ClickEvent, Context, Div, Entity, IntoElement, Render, ScrollHandle,
    Subscription, Task, Window,
};
use reqwest::Url;

use super::source_form::{self, framed, Does, Listed};
use super::Shared;
use crate::clock::ago;
use crate::config::{IntelSource, LogIn};
use crate::eve_data::universe;
use crate::intel::positions::now;
use crate::intel::watched::FRESH;
use crate::intel::website::{Kind, Local, Told};
use crate::panel::intel_sources::{Draft, IntelSources, Tried, Trouble, FORMATS};
use crate::panel::kit::{
    column, icons, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, FormRow,
    HelpIcon, InputEvent, InputState, Note, Radios, Section, TextInput, Tone,
};
use crate::panel::theme::{color, size, text, tokens};

/// Where the key or the cookie is, and what it's for.
const KEPT: &str = "Kept in your system's keyring, not in a file, and sent only to this \
                    website.";
/// The ways to log in, as Log In With offers them.
const LOG_IN: [(LogIn, &str); 2] = [(LogIn::Key, "Key"), (LogIn::Cookie, "Cookie")];
/// How often one may be asked, in seconds, and what that's called.
const EVERY: [(u32, &str); 7] = [
    (2, "2 Seconds"),
    (4, "4 Seconds"),
    (5, "5 Seconds"),
    (10, "10 Seconds"),
    (15, "15 Seconds"),
    (30, "30 Seconds"),
    (60, "1 Minute"),
];

/// Systems shown of a source that's being set up.
const SHOWN: usize = 5;

/// The list of them, or the form for one while there's a draft.
pub struct SourcesView {
    shared: Shared,
    name: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    cookie: Entity<InputState>,
    /// What of its systems to show, to choose which alert.
    search: Entity<InputState>,
    every: Choices<Choice<Option<u32>>>,
    /// The draft the fields are filled from.
    draft: Option<String>,
    /// The last form there was, and how far it is.
    form: Option<String>,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
    _ages: Task<()>,
}

/// How long it's been is said in minutes.
const MINUTE: Duration = Duration::from_secs(60);

impl SourcesView {
    pub fn new(shared: &Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let address = cx.new(|cx| InputState::new(window, cx));
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let cookie = cx.new(|cx| InputState::new(window, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        type Typed = fn(&mut IntelSources, String, &mut Context<IntelSources>);
        let fields: [(&Entity<InputState>, Typed); 4] = [
            (&name, IntelSources::draft_name),
            (&address, IntelSources::draft_address),
            (&key, IntelSources::draft_key),
            (&cookie, IntelSources::draft_cookie),
        ];
        let (every, pick_every) = Choices::new(window, cx, |this: &mut Self, every, _, cx| {
            (this.shared.sources).update(cx, |s, cx| s.draft_every(every, cx))
        });
        let mut subs: Vec<Subscription> = vec![pick_every];
        subs.push(cx.subscribe(&search, |_, _, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        }));
        for (field, typed) in fields {
            subs.push(cx.subscribe(field, move |this: &mut Self, field, ev, cx| {
                if matches!(ev, InputEvent::Change) {
                    let value = field.read(cx).value().to_string();
                    let sources = &this.shared.sources;
                    sources.update(cx, |s, cx| typed(s, value, cx));
                }
            }));
        }
        subs.push(
            cx.observe_in(&shared.sources, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
        );
        let ages = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(MINUTE).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        let mut view = SourcesView {
            shared: shared.clone(),
            name,
            address,
            key,
            cookie,
            search,
            every,
            draft: None,
            form: None,
            scroll: ScrollHandle::new(),
            _subs: subs,
            _ages: ages,
        };
        view.sync_widgets(window, cx);
        view
    }

    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.shared.sources.read(cx).draft.as_ref();
        let id = draft.map(|d| d.source.id.clone());
        if self.draft != id {
            let source = draft.map(|d| d.source.clone()).unwrap_or_default();
            let key = draft.map(|d| d.setup.typed().to_string());
            // Back to the same form, it's as it was left.
            if id.is_some() && self.form != id {
                self.form.clone_from(&id);
                self.scroll = ScrollHandle::new();
                set_text(&self.search, "", window, cx);
            }
            self.draft = id;
            set_text(&self.name, &source.name, window, cx);
            set_text(&self.address, &source.address, window, cx);
            set_text(&self.key, &key.unwrap_or_default(), window, cx);
            set_text(&self.cookie, &source.cookie, window, cx);
        }
        let draft = self.shared.sources.read(cx).draft.as_ref();
        let picked = draft.map(|d| (d.source.every, d.paste));
        if let Some((every_now, paste)) = picked {
            let mut every = vec![Choice::new(None, "Default")];
            every.extend(EVERY.map(|(secs, label)| Choice::new(Some(secs), label)));
            let other = every_now.filter(|e| !EVERY.iter().any(|(s, _)| s == e));
            every.extend(other.map(|secs| Choice::new(Some(secs), format!("{secs} Seconds"))));
            (self.every).set(every, Some(&every_now), window, cx);
            if paste {
                set_text(&self.key, "", window, cx);
                self.key.update(cx, |key, cx| key.focus(window, cx));
                (self.shared.sources).update(cx, |s, _| s.pasting());
            }
        }
        cx.notify();
    }

    /// Do `act` when it's clicked.
    fn on(
        &self,
        act: impl Fn(&mut IntelSources, &mut Context<IntelSources>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let sources = self.shared.sources.clone();
        move |_, _, cx| sources.update(cx, |s, cx| act(s, cx))
    }

    fn list(&self, window: &Window, cx: &App) -> Section {
        let t = tokens(window, cx);
        let left = self.shared.sources.read(cx).keeper.left.clone();
        let listed = &self.shared.config(cx).intel.sources;
        let mut rows = framed(t.border_field, t.surface_sunken);
        if listed.is_empty() {
            rows = rows.child(Note::new("No intel watchers yet.", Tone::Secondary));
        }
        for source in listed {
            rows = rows.child(self.source(source, window, cx));
        }
        Section::new("Intel Watchers")
            .subtitle("Websites that tell who is in Local in the systems they watch.")
            .help(
                "Some corporations and alliances keep a character in the systems that matter to \
                 them. If their website offers it, the map has a tower on each of these systems: \
                 empty while nobody hostile is there, full while somebody is, and crossed out \
                 if Local wasn't read for a minute. A watcher is asked every few seconds, and \
                 only while EVE runs. Intel lists the systems with somebody in Local, Messages \
                 has a line for each change, and an Intel Watchers See alert can tell you.",
            )
            .children(left.into_values().map(|why| Note::new(why, Tone::Negative)))
            .child(rows)
            .action(
                Button::new("new-source", "New Watcher")
                    .on_click(self.on(|s, cx| s.set_up(None, cx))),
            )
    }

    fn source(&self, source: &IntelSource, window: &Window, cx: &App) -> Div {
        let sources = self.shared.sources.read(cx);
        let doing = sources.doing(&source.id);
        let trouble = doing.and_then(|d| d.trouble.as_ref());
        let locked = trouble.is_some_and(|(t, _)| matches!(t, Trouble::Key(_)));
        let out = sources.is_logged_out(&source.id).then_some(source.log_in);
        let paused = source.paused;
        let id = || source.id.clone();
        let (edit, pause, remove, again) = (id(), id(), id(), id());
        // Not without saying why.
        let shown = sources.playing && !paused;
        let unlock = (locked && shown).then(|| {
            let unlock = Box::new(self.on(IntelSources::unlock_keys)) as _;
            ("Unlock Keyring".into(), unlock)
        });
        // As the card and Messages call it.
        let paste = out.filter(|_| !paused).map(|_| {
            let paste = Box::new(self.on(move |s, cx| s.log_in_again(&again, cx))) as _;
            ("Log In Again".into(), paste)
        });
        let does = Does {
            pause: Box::new(self.on(move |s, cx| s.pause(&pause, !paused, cx))),
            edit: Box::new(self.on(move |s, cx| s.set_up(Some(&edit), cx))),
            remove: Box::new(self.on(move |s, cx| s.remove(&remove, cx))),
            fix: paste.or(unlock),
        };
        let now = now();
        let state = State {
            paused,
            playing: sources.playing,
            heard: doing.is_some_and(|d| d.heard),
            trouble: trouble.map(|(why, since)| (why.to_string(), now - since)),
            logged_out: out,
            count: sources.count(&source.id),
        };
        let listed = Listed {
            id: &source.id,
            name: &source.name,
            icon: Some(icons::website()),
            paused,
            says: how_it_does(state),
        };
        source_form::listed(listed, does, window, cx)
    }

    fn setting_up(&self, draft: &Draft, window: &Window, cx: &App) -> Div {
        let title = match draft.is_new {
            true => "New Watcher".to_string(),
            false => format!("Edit {}", draft.was_named()),
        };
        let address = draft.address();
        let url = address.as_ref().ok().cloned();
        let typed = &draft.source.address;
        let bad = source_form::wrong(&self.address, typed, address.map(|_| ()), window, cx);
        // Of a draft that was given up: not for long, or its keyring's prompt
        // is open.
        let changing = self.shared.sources.read(cx).keeper.is_changing();
        let waits = draft.setup.busy_shown || (draft.setup.busy.is_none() && changing);
        let cookie = draft.source.log_in == LogIn::Cookie;
        let sources = self.shared.sources.clone();
        let bad_cookie = cookie.then(|| draft.bad_cookie()).flatten();
        let worked = matches!(draft.tried, Tried::Told(..));
        let how_to = (cookie && !draft.keeps_secret() && !worked).then(|| {
            Note::new(
                "In your browser, logged in there: F12, Storage or Application, Cookies.",
                Tone::Secondary,
            )
        });
        let section = Section::new(title)
            .subtitle("Ask whoever runs the website for its address and how to log in.")
            .help(
                "A key is given to you by whoever runs the website. A cookie is what your \
                 browser keeps once you've logged in there, and Dopamisk sends it as your \
                 browser would. Don't put either in the address: that's kept in config.toml, \
                 as plain text.",
            )
            // The room of Ask Every's `?`, so the fields end on one edge.
            .child(source_form::address_row(&self.address).child(room()))
            .children(bad)
            .child(source_form::name_row(&self.name, draft.default_name()).child(room()))
            .child(
                FormRow::new("Log In With").child(
                    Radios::new("log-in", LOG_IN.map(|(_, label)| label))
                        .selected(
                            LOG_IN
                                .iter()
                                .position(|(how, _)| *how == draft.source.log_in),
                        )
                        .on_select(move |i, _, cx| {
                            sources.update(cx, |s, cx| s.draft_log_in(LOG_IN[i].0, cx))
                        }),
                ),
            )
            .when(cookie, |s| {
                s.child(
                    FormRow::new("Cookie Name")
                        .child(
                            source_form::field_box().child(
                                TextInput::new(&self.cookie)
                                    .accessibility_label("Cookie Name")
                                    .placeholder("session"),
                            ),
                        )
                        .child(room()),
                )
            })
            .child(self.secret_row(draft, url.as_ref(), window, cx))
            .children(bad_cookie.map(|bad| Note::new(bad, Tone::Negative)))
            .children(how_to)
            .children(source_form::waits(&draft.setup, changing))
            .children(match &draft.tried {
                Tried::Nothing => None,
                Tried::Trouble(why) => {
                    let help = why
                        .is_format()
                        .then(|| HelpIcon::new("formats-help", FORMATS));
                    let why = refused(why, draft.source.log_in);
                    let note = div()
                        .flex_initial()
                        .min_w_0()
                        .child(Note::new(why, Tone::Negative));
                    // Centred on its first line.
                    let help = help.map(|help| {
                        let line = div().flex_none().mt(size::S4).h(size::MESSAGE_LINE);
                        line.flex().items_center().child(help)
                    });
                    Some(
                        div()
                            .flex()
                            .items_start()
                            .gap(size::S8)
                            .child(note)
                            .children(help),
                    )
                }
                Tried::Told(told, at) => Some(self.preview(told, *at, window, cx)),
            })
            .child(
                FormRow::new("Ask Every")
                    .child(
                        div()
                            .flex_1()
                            .min_w(size::FIELD_MIN)
                            .child(Dropdown::new(&self.every).accessibility_label("Ask Every")),
                    )
                    .child(HelpIcon::new(
                        "every-help",
                        "How often Dopamisk asks the website while EVE runs. Default is as \
                         often as the website says, or every 4 or 5 seconds, by its format. \
                         Never more often than it allows, and less often after an error, up to \
                         every 2 minutes.",
                    )),
            );
        let save = if draft.is_new { "Add Watcher" } else { "Save" };
        let save = Button::new("save-source", save)
            .primary()
            .tall()
            .disabled(!draft.can_be_saved() || waits)
            .on_click(self.on(IntelSources::save_draft));
        let cancel = Button::new("cancel-source", "Cancel")
            .tall()
            // The old key may be gone already.
            .disabled(draft.setup.busy.is_some() && changing)
            .on_click(self.on(IntelSources::drop_draft));
        let form = column(size::SECTION_GAP)
            .px(size::S16)
            .py(size::S16)
            .child(section)
            .child(self.alerting(draft, window, cx));
        let form = source_form::scrolling("source", &self.scroll, form);
        let buttons = ButtonRow::new().button(cancel).button(save);
        source_form::over_buttons(form, buttons, window, cx)
    }

    /// Which of its systems alert: all of those it reports, by region, and
    /// those it doesn't alert for.
    fn alerting(&self, draft: &Draft, window: &Window, cx: &App) -> Section {
        let t = tokens(window, cx);
        let sources = self.shared.sources.read(cx);
        let all = sources.draft_systems();
        let section = Section::new("Systems").help(
            "What it sees in a ticked system can set off an Intel Watchers See alert. A \
             system it starts to watch later is ticked. The map, Intel and Messages show \
             all of them, ticked or not.",
        );
        if all.is_empty() {
            let says = "Its systems are listed here once it has answered: press Check.";
            return section.subtitle(says);
        }
        let on = |&s: &usize| draft.source.alerts_in(s);
        let ticked = all.iter().filter(|s| on(s)).count();
        let section = section.subtitle(format!("Alerts for {ticked} of {}.", systems(all.len())));
        let term = self.search.read(cx).value().trim().to_lowercase();
        let universe = universe();
        let region = |s: usize| {
            let region = universe.region(universe.systems[s].region);
            region.map_or("", |r| r.name.as_str())
        };
        let shown = |&s: &usize| {
            let name = universe.systems[s].name.to_lowercase();
            term.is_empty() || name.contains(&term) || region(s).to_lowercase().contains(&term)
        };
        let mut regions: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for s in all.iter().copied().filter(shown) {
            regions.entry(region(s)).or_default().push(s);
        }
        for systems in regions.values_mut() {
            systems.sort_by(|a, b| universe.systems[*a].name.cmp(&universe.systems[*b].name));
        }
        let every: Vec<usize> = regions.values().flatten().copied().collect();
        let what = if term.is_empty() {
            "All Systems"
        } else {
            "Those Shown"
        };
        let top = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .child(
                div().flex_1().min_w(size::FIELD_MIN).child(
                    TextInput::new(&self.search)
                        .accessibility_label("Search the systems")
                        .placeholder("Search")
                        .search(),
                ),
            )
            .child(
                ButtonRow::new()
                    .button(set_in(
                        self,
                        ("all", 0),
                        "All",
                        format!("Turn On Alerts for {what}"),
                        &every,
                        true,
                        &on,
                    ))
                    .button(set_in(
                        self,
                        ("none", 0),
                        "None",
                        format!("Turn Off Alerts for {what}"),
                        &every,
                        false,
                        &on,
                    )),
            );
        let mut list = column(size::S2);
        if regions.is_empty() {
            list = list.child(Note::new("No system matches.", Tone::Secondary));
        }
        for (i, (name, systems)) in regions.into_iter().enumerate() {
            let ticked = systems.iter().filter(|s| on(s)).count();
            let all_of = format!("Turn On Alerts for All of {name}");
            let none_of = format!("Turn Off Alerts for All of {name}");
            let head = div()
                .flex()
                .items_center()
                .justify_between()
                .pt(size::S12)
                .pb(size::S4)
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(format!("{name} · {ticked} of {}", systems.len()))
                .child(
                    ButtonRow::new()
                        .button(set_in(
                            self,
                            ("region-all", i),
                            "All",
                            all_of,
                            &systems,
                            true,
                            &on,
                        ))
                        .button(set_in(
                            self,
                            ("region-none", i),
                            "None",
                            none_of,
                            &systems,
                            false,
                            &on,
                        )),
                );
            let boxes = systems.iter().map(|&s| {
                let name = universe.systems[s].name.clone();
                let sources = self.shared.sources.clone();
                div().w(size::LABEL_COLUMN).child(
                    Checkbox::new(("alerts-in", s))
                        .label(name)
                        .checked(on(&s))
                        .on_change(move |to, _, cx| {
                            sources.update(cx, |x, cx| x.draft_alerts(&[s], to, cx))
                        }),
                )
            });
            list = list.child(head).child(
                div()
                    .flex()
                    .flex_wrap()
                    .pl(size::NESTED_INDENT)
                    .children(boxes),
            );
        }
        section.child(top).child(list)
    }

    /// The key or the cookie: the one in the keyring, or a field for another.
    fn secret_row(&self, draft: &Draft, url: Option<&Url>, window: &Window, cx: &App) -> FormRow {
        let t = tokens(window, cx);
        let cookie = draft.source.log_in == LogIn::Cookie;
        let label = if cookie { "Cookie Value" } else { "Key" };
        let check = Button::new("check-address", "Check")
            .disabled(url.is_none() || draft.setup.busy_shown)
            .on_click(self.on(IntelSources::check_address));
        let help = HelpIcon::new("kept-help", KEPT);
        if draft.keeps_secret() {
            let saved = div()
                .flex_1()
                .min_w_0()
                .text_size(text::BODY)
                .text_color(color(t.text_secondary))
                .whitespace_nowrap()
                .text_ellipsis()
                .child("Saved");
            let replace = Button::new("replace-secret", "Replace")
                .accessibility_label(format!("Replace {label}"))
                .on_click(self.on(IntelSources::replace));
            return FormRow::new(label)
                .child(saved)
                .child(help)
                .child(ButtonRow::new().button(replace).button(check));
        }
        let placeholder = match (cookie, draft.is_new) {
            (true, _) => "Paste the cookie's value",
            (false, true) => "If it needs one",
            (false, false) => "Paste the new key",
        };
        FormRow::new(label)
            .child(
                div().flex_1().min_w(size::FIELD_MIN).child(
                    TextInput::new(&self.key)
                        .accessibility_label(label)
                        .placeholder(placeholder),
                ),
            )
            .child(help)
            .child(check)
    }

    /// What the address told when it was checked, at `now`.
    fn preview(&self, told: &Told, now: i64, window: &Window, cx: &App) -> Div {
        let t = tokens(window, cx);
        let line = |(&system, local): (&usize, &Local)| {
            let name = &universe().systems[system].name;
            Note::new(
                format!("{name}: {}", who_is_there(local, now)),
                Tone::Normal,
            )
            .dense()
        };
        let mut lines = framed(t.border_field, t.surface_sunken);
        lines = lines.children(told.watched.iter().take(SHOWN).map(line));
        let more = told.watched.len().saturating_sub(SHOWN);
        if more > 0 {
            lines = lines.child(Note::new(format!("+{more} more"), Tone::Secondary).dense());
        }
        let says = match told.watched.len() {
            0 => "It works, but no system is watched now.".into(),
            n => format!("It works: {} watched.", systems(n)),
        };
        let unread = (told.unread > 0).then(|| {
            // A stream may not be read now: that's no fault.
            let says = match (told.kind, told.unread) {
                (Kind::Streams, 1) => {
                    "1 stream in the answer is left out: it isn't read now, or isn't a system."
                        .to_string()
                }
                (Kind::Streams, n) => format!(
                    "{n} streams in the answer are left out: they aren't read now, or aren't \
                     systems."
                ),
                (Kind::Dopamisk, n) => format!("{} in the answer can't be used.", systems(n)),
            };
            Note::new(says, Tone::Secondary)
        });
        column(size::S2)
            .child(Note::new(says, Tone::Positive))
            .when(!told.watched.is_empty(), |c| c.child(lines))
            .children(unread)
    }
}

impl Render for SourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.shared.sources.read(cx).draft {
            Some(draft) => self.setting_up(draft, window, cx).into_any_element(),
            None => self.list(window, cx).into_any_element(),
        }
    }
}

/// "All" or "None" of `systems`, of a region: not if they all are already.
fn set_in(
    view: &SourcesView,
    id: (&'static str, usize),
    label: &'static str,
    about: String,
    systems: &[usize],
    to: bool,
    on: &dyn Fn(&usize) -> bool,
) -> Button {
    let none = systems.iter().all(|s| on(s) == to);
    let systems = systems.to_vec();
    Button::new(id, label)
        .tip(about.clone())
        .accessibility_label(about)
        .disabled(none)
        .on_click(view.on(move |s, cx| s.draft_alerts(&systems, to, cx)))
}

/// Why checking didn't work. A website that sends elsewhere doesn't take
/// the cookie: that's where one logs in.
fn refused(why: &Trouble, how: LogIn) -> String {
    match (how, why.is_logged_out(how)) {
        (LogIn::Cookie, true) => "The website doesn't take this cookie. Copy it again while \
                                   you're logged in there."
            .into(),
        (LogIn::Key, true) => "The website doesn't take this key. Ask for a new one.".into(),
        _ => why.to_string(),
    }
}

/// The room of a `?` beside a field, for a row without one.
fn room() -> Div {
    div().flex_none().w(size::ICON)
}

fn systems(n: usize) -> String {
    match n {
        1 => "1 system".into(),
        n => format!("{n} systems"),
    }
}

/// "3 hostiles, read 4s ago".
fn who_is_there(local: &Local, now: i64) -> String {
    let age = now - local.read;
    if age >= FRESH {
        return format!("unknown, last read {} ago", ago(age));
    }
    let who = match local.pilots.len() as u32 + local.others {
        0 => "no hostiles".into(),
        1 => "1 hostile".into(),
        n => format!("{n} hostiles"),
    };
    format!("{who}, read {} ago", ago(age))
}

/// What there is to say of how a source is doing.
struct State {
    paused: bool,
    /// Whether an EVE client runs.
    playing: bool,
    heard: bool,
    /// What's wrong, and for how long.
    trouble: Option<(String, i64)>,
    /// It was logged out, and how it logs in.
    logged_out: Option<LogIn>,
    /// How many systems it watches, and how many of those are unknown.
    count: (usize, usize),
}

fn how_it_does(state: State) -> Vec<(String, Tone)> {
    let one = |says: &str| vec![(says.to_string(), Tone::Secondary)];
    if state.paused {
        return one("Paused.");
    }
    if !state.playing {
        return one("Asked again once an EVE client runs.");
    }
    if let Some((why, since)) = state.trouble {
        let since = match since {
            ..60 => "just now".to_string(),
            since => format!("{} ago", ago(since)),
        };
        let says = match state.logged_out {
            Some(LogIn::Cookie) => format!("Logged out {since}: the cookie expired."),
            Some(LogIn::Key) => format!("Logged out {since}: the key no longer works."),
            None => format!("Stopped {since}. {why}"),
        };
        return vec![(says, Tone::Negative)];
    }
    if !state.heard {
        return one("Nothing yet.");
    }
    let (all, dark) = state.count;
    let mut says = match all {
        0 => "No system is watched now.".to_string(),
        n => format!("{} watched.", systems(n)),
    };
    if dark > 0 {
        says += &format!(" {dark} unknown.");
    }
    one(&says)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_a_source_does() {
        let state = |count, trouble: Option<(&str, i64)>| State {
            paused: false,
            playing: true,
            heard: true,
            trouble: trouble.map(|(why, since)| (why.to_string(), since)),
            logged_out: None,
            count,
        };
        let says = |state| how_it_does(state).remove(0).0;
        assert_eq!(says(state((1, 0), None)), "1 system watched.");
        assert_eq!(says(state((12, 2), None)), "12 systems watched. 2 unknown.");
        assert_eq!(says(state((0, 0), None)), "No system is watched now.");
        let stopped = state((3, 0), Some(("It's gone.", 125)));
        assert_eq!(says(stopped), "Stopped 2m ago. It's gone.");
        let quiet = State {
            playing: false,
            ..state((3, 3), Some(("It's gone.", 125)))
        };
        assert_eq!(says(quiet), "Asked again once an EVE client runs.");
        let out = State {
            logged_out: Some(LogIn::Cookie),
            ..state((3, 3), Some(("Refused.", 30)))
        };
        assert_eq!(says(out), "Logged out just now: the cookie expired.");
    }

    #[test]
    fn says_who_is_there() {
        let local = |read, others| Local {
            read,
            pilots: vec![],
            others,
        };
        assert_eq!(who_is_there(&local(96, 0), 100), "no hostiles, read 4s ago");
        assert_eq!(who_is_there(&local(96, 3), 100), "3 hostiles, read 4s ago");
        assert_eq!(
            who_is_there(&local(40, 3), 100),
            "unknown, last read 1m ago"
        );
    }
}
