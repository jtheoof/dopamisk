//! The Mining screen, "Mining Sources": the websites sites to mine come from, setting
//! one up, and what was copied.
//!
//! What it shows and does is [`Mining`]'s (`panel::mining`), which goes on
//! without a window. [`MiningSourcesView`] holds the fields.

use std::time::Duration;

use gpui::{
    div, prelude::*, App, Context, Entity, Focusable as _, IntoElement, Render, ScrollHandle,
    Subscription, Task, WeakEntity, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::eve_data::universe;
use crate::intel::positions::now;
use crate::mining::book::{count, Back, Report, Source, State};
use crate::mining::columns::{Picks, Reading, Role};
use crate::mining::settings::{SourceSettings, Way};
use crate::mining::time::span;
use crate::panel::history::{Arrival, Form, Place};
use crate::panel::kit::{
    column, icons, row, set_text, unsaved_line, Button, ButtonRow, Checkbox, Choice, Choices,
    Dropdown, FormRow, GroupHeader, InputEvent, InputState, Link, Note, Radios, Section, Spinner,
    TextInput, Tone,
};
use crate::panel::mining::sources::{Draft, Found, Trouble};
use crate::panel::mining::{in_words, Mining};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Rgb;

/// Runs the script in Firefox and in Chromium's family.
const EXTENSION: &str = "https://violentmonkey.github.io/get-it/";
/// Sites shown of a source that's being set up.
const SHOWN: usize = 5;
/// Statuses that can be told what they mean.
const STATUSES: usize = 6;
/// A page that was quiet for so long may not be opened any more.
const QUIET: i64 = 24 * 3600;
const MINUTE: Duration = Duration::from_secs(60);

const WAYS: [(Way, &str); 2] = [(Way::Page, "Web Page"), (Way::Json, "Data Address (JSON)")];

pub struct MiningSources {
    shared: Shared,
    at: At,
}

/// Where one is in the screen: the list of websites, or the form for one.
#[derive(Clone, PartialEq)]
enum At {
    Websites,
    Form(Form<Draft>),
}

impl At {
    fn now(mining: &Mining) -> Self {
        match mining.sources.draft {
            Some(_) => At::Form(mining.sources.forms.open().clone()),
            None => At::Websites,
        }
    }
}

impl Screen for MiningSources {
    const TITLE: &'static str = "Mining";
    const ICON: IconName = icons::MINING;
    const FILLS: bool = true;
    type View = MiningSourcesView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        // It notifies for much more than that.
        cx.observe(&shared.mining, |this, mining, cx| {
            let at = At::now(mining.read(cx));
            if at != this.at {
                this.at = at;
                cx.notify();
            }
        })
        .detach();
        MiningSources {
            shared: shared.clone(),
            at: At::Websites,
        }
    }

    fn place(&self, cx: &App) -> Place {
        Place::new(At::now(self.shared.mining.read(cx)))
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        self.shared.mining.update(cx, |m, cx| match to.get() {
            Some(At::Form(form)) if m.reopen(form, cx) => Arrival::There,
            Some(At::Form(_)) => Arrival::Gone,
            _ if m.leave_draft(cx) => Arrival::There,
            _ => Arrival::NotNow,
        })
    }

    fn view(
        state: Entity<Self>,
        _shared: &Shared,
        window: &mut Window,
        cx: &mut Context<MiningSourcesView>,
    ) -> MiningSourcesView {
        let shared = state.read(cx).shared.clone();
        MiningSourcesView::new(shared, window, cx)
    }
}

type Column = Choice<Option<String>>;
type Meaning = Choice<Option<bool>>;

pub struct MiningSourcesView {
    shared: Shared,
    name: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    /// Itself, for its own buttons.
    view: WeakEntity<Self>,
    /// In the order of [`Role::ALL`].
    columns: Vec<Choices<Column>>,
    meanings: Vec<Choices<Meaning>>,
    /// The user opened or closed the columns. Until then they're open if
    /// some weren't found.
    columns_open: Option<bool>,
    /// Of a scan.
    system: Entity<InputState>,
    /// The draft the fields are filled from.
    draft: Option<String>,
    /// The last form there was, and how far it and the list are.
    form: Option<String>,
    form_scroll: ScrollHandle,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
    _ages: Task<()>,
}

impl MiningSourcesView {
    fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let address = cx.new(|cx| InputState::new(window, cx));
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let system = cx.new(|cx| InputState::new(window, cx));
        type Typed = fn(&mut Mining, String, &mut Context<Mining>);
        let fields: [(&Entity<InputState>, Typed); 3] = [
            (&name, Mining::draft_name),
            (&address, Mining::draft_address),
            (&key, Mining::draft_key),
        ];
        let mut subs: Vec<Subscription> = Vec::new();
        for (field, typed) in fields {
            subs.push(cx.subscribe(field, move |this: &mut Self, field, ev, cx| {
                if matches!(ev, InputEvent::Change) {
                    let value = field.read(cx).value().to_string();
                    this.shared.mining.update(cx, |m, cx| typed(m, value, cx));
                }
            }));
        }
        subs.push(
            cx.subscribe_in(&system, window, |this, _, ev, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.use_system(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
        );
        let mut columns = Vec::new();
        for role in Role::ALL {
            let (choices, sub) = Choices::new(window, cx, move |this: &mut Self, title, _, cx| {
                let mining = &this.shared.mining;
                mining.update(cx, |m, cx| m.draft_column(role, title, cx));
            });
            columns.push(choices);
            subs.push(sub);
        }
        let mut meanings = Vec::new();
        for i in 0..STATUSES {
            let (choices, sub) = Choices::new(window, cx, move |this: &mut Self, means, _, cx| {
                this.shared.mining.update(cx, |m, cx| {
                    let reading = m.sources.draft.as_ref().and_then(reading);
                    let status = reading.and_then(|r| Some(r.statuses.get(i)?.0.clone()));
                    if let Some(status) = status {
                        m.draft_status(status, means, cx);
                    }
                });
            });
            meanings.push(choices);
            subs.push(sub);
        }
        subs.push(
            cx.observe_in(&shared.mining, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
        );
        // How long ago is said in minutes.
        let ages = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(MINUTE).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        let mut view = MiningSourcesView {
            shared,
            name,
            address,
            key,
            view: cx.weak_entity(),
            columns,
            meanings,
            columns_open: None,
            system,
            draft: None,
            form: None,
            form_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            _subs: subs,
            _ages: ages,
        };
        view.sync_widgets(window, cx);
        view
    }

    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mining = self.shared.mining.read(cx);
        let draft = mining.sources.draft.as_ref();
        let source = draft.map(|d| d.source.clone()).unwrap_or_default();
        let key = draft.map(|d| d.typed_key().to_string());
        let reading = draft.and_then(reading).cloned();
        let id = draft.map(|d| d.source.id.clone());
        if self.draft != id {
            if id.is_some() && self.form != id {
                self.form.clone_from(&id);
                self.form_scroll = ScrollHandle::new();
                self.columns_open = None;
            }
            self.draft = id;
            set_text(&self.name, &source.name, window, cx);
            set_text(&self.address, &source.address, window, cx);
            set_text(&self.key, &key.unwrap_or_default(), window, cx);
        }
        if let Some(reading) = &reading {
            for (role, choices) in Role::ALL.into_iter().zip(&mut self.columns) {
                let picked = source.columns.of(role).cloned();
                choices.set(titles(reading, role, &picked), Some(&picked), window, cx);
            }
            for ((_, means), choices) in reading.statuses.iter().zip(&mut self.meanings) {
                choices.set(meanings(), Some(means), window, cx);
            }
        }
        cx.notify();
    }

    /// The scan is of the system that was typed.
    fn use_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.system.read(cx).value();
        let Some(system) = universe().find(&typed) else {
            return;
        };
        self.shared.mining.update(cx, |m, cx| {
            if let Some(scan) = m.asking.take() {
                m.scanned(scan, system, cx);
            }
        });
        set_text(&self.system, "", window, cx);
    }

    /// Do `act` when it's clicked.
    fn on(
        &self,
        act: impl Fn(&mut Mining, &mut Context<Mining>) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let mining = self.shared.mining.clone();
        move |_, _, cx| mining.update(cx, |m, cx| act(m, cx))
    }

    fn websites(&self, window: &Window, cx: &App) -> impl IntoElement {
        let t = tokens(window, cx);
        let mining = self.shared.mining.read(cx);
        let sources = &self.shared.config(cx).mining.sources;
        let deaf = mining.sources.deaf.clone();
        let left = mining.sources.left.clone();
        let mut rows = framed(t.border_field, t.surface_sunken);
        if sources.is_empty() {
            rows = rows.child(Note::new("No websites yet.", Tone::Secondary));
        }
        for source in sources {
            rows = rows.child(self.website(source, window, cx));
        }
        let section = Section::new("Websites")
            .subtitle("Pages that list ore and ice sites, and when they're back.")
            .help(
                "Many alliances have a page with the timers of their mining sites. Dopamisk puts \
                 them on its map. A page is read by a small script in your browser, where you're \
                 logged in: it sends the text of the page's tables to Dopamisk, on this computer \
                 only, and nothing else. Those who run a website can also offer an address with \
                 the sites as JSON.",
            )
            .children(deaf.map(|why| Note::new(why, Tone::Negative)))
            .children(left.into_values().map(|why| Note::new(why, Tone::Negative)))
            .child(rows);
        section.action(
            Button::new("new-website", "New Website").on_click(self.on(|m, cx| m.set_up(None, cx))),
        )
    }

    fn website(&self, source: &SourceSettings, window: &Window, cx: &App) -> impl IntoElement {
        let t = tokens(window, cx);
        let mining = self.shared.mining.read(cx);
        let says = self.says(source, cx).into_iter();
        let says = says.map(|(says, tone)| Note::new(says, tone).dense());
        let (id, name) = (source.id.clone(), source.name.clone());
        let doing = mining.sources.doing(&id);
        let locked = doing.and_then(|d| d.trouble.as_ref());
        let locked = locked.is_some_and(|(t, _)| matches!(t, Trouble::Key(_)));
        let paused = source.paused;
        let button = |what: &str| (gpui::ElementId::Name(format!("{what}-{id}").into()), &name);
        let (edit, pause, remove) = (id.clone(), id.clone(), id.clone());
        let label = if paused { "Resume" } else { "Pause" };
        let buttons = ButtonRow::new()
            .button(
                Button::new(button("pause").0, label)
                    .accessibility_label(format!("{label} {name}"))
                    .on_click(self.on(move |m, cx| m.pause(&pause, !paused, cx))),
            )
            .button(
                Button::icon_only(button("edit").0, icons::EDIT, format!("Edit {name}"))
                    .on_click(self.on(move |m, cx| m.set_up(Some(&edit), cx))),
            )
            .button(
                Button::icon_only(button("remove").0, icons::REMOVE, format!("Remove {name}"))
                    .on_click(self.on(move |m, cx| m.remove_source(&remove, cx))),
            );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S8)
            .py(size::S4)
            .min_h(size::FORM_ROW)
            .child(
                column(size::S2)
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_strong))
                            .child(name.clone()),
                    )
                    .children(says)
                    .when(locked, |c| {
                        let unlock = Button::new(button("unlock").0, "Unlock Keyring")
                            .on_click(self.on(Mining::unlock_keys));
                        c.child(row().child(unlock))
                    }),
            )
            .child(buttons)
    }

    /// How a source is doing.
    fn says(&self, source: &SourceSettings, cx: &App) -> Vec<(String, Tone)> {
        let mining = self.shared.mining.read(cx);
        let doing = mining.sources.doing(&source.id);
        let of = Source::Set(source.id.clone());
        let heard = doing.and_then(|d| d.heard).or(mining.heard(&of));
        let trouble = doing.and_then(|d| d.trouble.as_ref());
        let trouble = trouble.map(|(why, at)| (why.to_string(), *at));
        let waits = mining.sources.left_for(&source.id).is_some();
        how_it_does(source, mining.count(&of), heard, trouble, waits, now())
    }

    fn setting_up(&self, draft: &Draft, window: &Window, cx: &App) -> gpui::Div {
        let t = tokens(window, cx);
        let title = match draft.is_new {
            true => "New Website".to_string(),
            false => format!("Edit {}", draft.source.name),
        };
        let mining = self.shared.mining.clone();
        let way = draft.source.way;
        let address = draft.address();
        let typed = !draft.source.address.trim().is_empty();
        // Not while it's still being typed.
        let typing = self.address.read(cx).focus_handle(cx).is_focused(window);
        let host = draft.source.address.rsplit_once('.');
        let typing = typing && host.is_none_or(|(_, end)| end.trim().len() < 2);
        let bad = address.as_ref().err().filter(|_| typed && !typing);
        let json = way == Way::Json;
        let deaf = self.shared.mining.read(cx).sources.deaf.clone();
        let section = Section::new(title)
            .children(deaf.map(|why| Note::new(why, Tone::Negative)))
            .child(
                FormRow::new("Comes From").child(
                    Radios::new("way", WAYS.map(|(_, label)| label))
                        .vertical()
                        .selected(WAYS.iter().position(|(w, _)| *w == way))
                        .on_select(move |i, _, cx| {
                            mining.update(cx, |m, cx| m.draft_way(WAYS[i].0, cx))
                        }),
                ),
            )
            .when(json, |s| {
                let says = "For a website that offers one: ask whoever runs it.";
                s.child(Note::new(says, Tone::Secondary))
            })
            .child(
                FormRow::new("Address").child(
                    TextInput::new(&self.address)
                        .accessibility_label("Address")
                        .placeholder("https://"),
                ),
            )
            .children(bad.map(|bad| Note::new(bad.to_string(), Tone::Negative)))
            .child(
                FormRow::new("Name").child(
                    TextInput::new(&self.name)
                        .accessibility_label("Name")
                        .placeholder(match draft.default_name() {
                            name if name.is_empty() => "As you call it".to_string(),
                            name => name,
                        }),
                ),
            );
        let section = if json {
            section.children(self.json_steps(draft))
        } else {
            // Done, once the page answered: that makes room for what it said.
            let done = draft.copied && draft.found.reports().is_some();
            section.children(
                (!done)
                    .then(|| self.page_steps(draft))
                    .into_iter()
                    .flatten(),
            )
        };
        // Of a draft that was given up: not for long, or its keyring's prompt
        // is open.
        let changing =
            draft.busy.is_none() && self.shared.mining.read(cx).sources.is_changing_keys();
        let save = if draft.is_new { "Add Website" } else { "Save" };
        let save = Button::new("save-website", save)
            .primary()
            .tall()
            .disabled(!draft.can_be_saved() || draft.busy_shown || changing)
            .on_click(self.on(Mining::save_draft));
        let cancel = Button::new("cancel-website", "Cancel")
            .tall()
            .on_click(self.on(Mining::drop_draft));
        let form = column(size::SECTION_GAP)
            .px(size::S24)
            .py(size::S16)
            .children(self.asking(cx))
            .child(section.child(self.found(draft, window, cx)));
        // The buttons stay in sight, however long the form.
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("website")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.form_scroll)
                            .child(form),
                    )
                    .vertical_scrollbar(&self.form_scroll),
            )
            .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            .child(
                row()
                    .flex_none()
                    .justify_end()
                    .px(size::S12)
                    .py(size::S8)
                    .bg(color(t.surface_header))
                    .child(ButtonRow::new().button(cancel).button(save)),
            )
    }

    fn page_steps(&self, draft: &Draft) -> Vec<gpui::AnyElement> {
        let url = draft.address().ok();
        let none = url.is_none();
        let copy = Button::new("copy-script", "Copy Script")
            .disabled(none)
            .on_click(self.on(Mining::copy_script));
        let open = Button::new("open-page", "Open Page")
            .disabled(none)
            .on_click(move |_, _, cx| {
                if let Some(url) = &url {
                    cx.open_url(url.as_str());
                }
            });
        let step = |n: usize, says: &str| {
            let says = Note::new(format!("{n}. {says}"), Tone::Normal).dense();
            row()
                .min_h(size::FORM_ROW)
                .child(div().flex_1().min_w(size::FIELD_MIN).child(says))
        };
        let get = Link::new("get-extension", EXTENSION)
            .label("Violentmonkey")
            .tip("violentmonkey.github.io");
        vec![
            GroupHeader::new("In Your Browser").into_any_element(),
            step(
                1,
                "Add an extension that runs userscripts, if you have none.",
            )
            .child(div().flex().text_size(text::BODY).child(get))
            .into_any_element(),
            step(2, "Copy the script. It's made for this page only.")
                .child(copy)
                .into_any_element(),
            step(
                3,
                "Make a new script in the extension, replace all that's in it with what you \
                     copied, and save it.",
            )
            .into_any_element(),
            step(4, "Open the page, or reload it.")
                .child(open)
                .into_any_element(),
        ]
    }

    fn json_steps(&self, draft: &Draft) -> Vec<gpui::AnyElement> {
        let placeholder = match draft.may_have_key() {
            true => "The one in the keyring",
            false => "If it needs one",
        };
        let check = Button::new("check-address", "Check")
            .disabled(draft.address().is_err() || draft.busy_shown)
            .on_click(self.on(Mining::check_address));
        vec![FormRow::new("Key")
            .child(
                div().flex_1().min_w(size::FIELD_MIN).child(
                    TextInput::new(&self.key)
                        .accessibility_label("Key")
                        .placeholder(placeholder),
                ),
            )
            .child(check)
            .into_any_element()]
    }

    /// What the page or the address told so far.
    fn found(&self, draft: &Draft, window: &Window, cx: &App) -> gpui::AnyElement {
        let spinning = |says: &'static str| {
            let spinner = row().flex_nowrap().child(Spinner::new());
            let says = Note::new(says, Tone::Normal);
            spinner.child(says).into_any_element()
        };
        let reports = draft.found.reports().unwrap_or_default();
        let changing = self.shared.mining.read(cx).sources.is_changing_keys();
        let busy = match draft.busy {
            None if changing => Some(spinning("Waiting for the keyring…")),
            busy => busy.filter(|_| draft.busy_shown).map(spinning),
        };
        let found = match &draft.found {
            Found::Nothing if draft.source.way == Way::Page && draft.copied => {
                spinning("Waiting for the page…")
            }
            Found::Nothing if draft.source.way == Way::Page && !draft.is_new => Note::new(
                "Reload the page to see what it says. The script you have goes on working, \
                 unless you copy it again.",
                Tone::Secondary,
            )
            .into_any_element(),
            Found::Nothing => div().into_any_element(),
            Found::Trouble(why) => Note::new(why.to_string(), Tone::Negative).into_any_element(),
            Found::Table(_, reading) => column(size::S4)
                .child(self.preview(
                    reports,
                    reading.unread,
                    reading.missing.map(|m| m.to_string()),
                    window,
                    cx,
                ))
                .child(self.picks(reading, &draft.source.columns))
                .into_any_element(),
            Found::Feed(told) => self
                .preview(reports, told.unread, None, window, cx)
                .into_any_element(),
        };
        column(size::S8)
            .children(busy)
            .child(found)
            .into_any_element()
    }

    fn preview(
        &self,
        reports: &[Report],
        unread: usize,
        missing: Option<String>,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let says = match missing {
            Some(missing) => Note::new(missing, Tone::Negative),
            None => Note::new(sites_in(count(reports)), Tone::Positive),
        };
        let now = now();
        let line = |r: &Report| Note::new(line_of(r, now), Tone::Normal).dense();
        let more = reports.len().saturating_sub(SHOWN);
        let mut lines = framed(t.border_field, t.surface_sunken);
        lines = lines.children(reports.iter().take(SHOWN).map(line));
        if more > 0 {
            lines = lines.child(Note::new(format!("+{more} more"), Tone::Secondary).dense());
        }
        let unread = (unread > 0).then(|| {
            let says = format!("{} couldn't be read.", in_words(unread));
            Note::new(says, Tone::Secondary)
        });
        column(size::S2)
            .child(says)
            .when(!reports.is_empty(), |c| c.child(lines))
            .children(unread)
    }

    fn picks(&self, reading: &Reading, picks: &Picks) -> impl IntoElement {
        let open = self.columns_open.unwrap_or(!all_found(reading, picks));
        let view = self.view.clone();
        let change = Button::new("change-columns", "Change Columns")
            .selected(open)
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |v, cx| {
                    v.columns_open = Some(!open);
                    cx.notify();
                });
            });
        let change = div().flex().py(size::S4).child(change);
        if !open {
            return div().child(change);
        }
        let columns = Role::ALL
            .into_iter()
            .zip(&self.columns)
            .map(|(role, choices)| {
                let label = label_of(role);
                FormRow::new(label).child(Dropdown::new(choices).accessibility_label(label))
            });
        let statuses = reading.statuses.iter().zip(&self.meanings);
        let statuses = statuses.map(|((status, _), choices)| {
            let label = format!("“{status}” Means");
            FormRow::new(label.clone()).child(Dropdown::new(choices).accessibility_label(label))
        });
        div()
            .flex()
            .flex_col()
            .child(change)
            .children(columns)
            .children(statuses)
    }

    fn copied(&self, window: &Window, cx: &App) -> impl IntoElement {
        let t = tokens(window, cx);
        let mining = self.shared.mining.read(cx);
        let on = self.shared.config(cx).mining.watch_copies;
        let shared = self.shared.clone();
        let now = now();
        let all = [
            (Source::Scan, "Probe Scanner Results"),
            (Source::Hub, "Sovereignty Hub Upgrades"),
            (Source::Copied, "Copied Tables"),
        ];
        let mut rows = framed(t.border_field, t.surface_sunken);
        let mut any = false;
        for (i, (source, title)) in all.into_iter().enumerate() {
            let told = mining.count(&source);
            if told.0 == 0 {
                continue;
            }
            any = true;
            let heard = mining
                .heard(&source)
                .map_or(String::new(), |h| ago(now - h));
            let what = match source {
                Source::Hub => upgrades_in(told),
                _ => sites_in(told),
            };
            let says = Note::new(format!("{what}{heard}."), Tone::Secondary).dense();
            let remove = Button::icon_only(("forget", i), icons::REMOVE, format!("Remove {title}"))
                .on_click(self.on(move |m, cx| m.forget(&source, cx)));
            rows = rows.child(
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
                                    .child(title),
                            )
                            .child(says),
                    )
                    .child(remove),
            );
        }
        let last = mining.taken.as_ref().map(|taken| {
            let says = format!("Copied last: {}{}.", taken.what, ago(now - taken.at));
            let undo = Button::new("undo-copy", "Undo").on_click(self.on(Mining::undo));
            row()
                .min_h(size::FORM_ROW)
                .child(
                    div()
                        .flex_1()
                        .min_w(size::FIELD_MIN)
                        .child(Note::new(says, Tone::Normal)),
                )
                .child(undo)
        });
        Section::new("Copied")
            .subtitle("What you copy in the game or on a page goes on the map.")
            .help(
                "Copy the results in the Probe Scanner window (Ctrl+A, then Ctrl+C) to have the \
                 system's ore and ice sites, or the upgrades in a sovereignty hub's window to \
                 have the mining sites they make. A table copied from a page works as well, for \
                 a website you don't want to set up.",
            )
            .child(
                Checkbox::new("watch-copies")
                    .label("Take Sites from What I Copy")
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        shared.edit(cx, move |c| c.mining.watch_copies = on)
                    }),
            )
            .children(last)
            .when(any, |s| s.child(rows))
    }

    /// A scan nobody knows the system of.
    fn asking(&self, cx: &App) -> Option<impl IntoElement> {
        let scan = self.shared.mining.read(cx).asking.as_ref()?;
        let typed = self.system.read(cx).value();
        let known = universe().find(&typed).is_some();
        let view = self.system.clone();
        let mining = self.shared.mining.clone();
        let wrong = !known && typed.trim().len() > 2;
        let use_it =
            Button::new("use-system", "Use")
                .disabled(!known)
                .on_click(move |_, window, cx| {
                    let typed = view.read(cx).value();
                    if let Some(system) = universe().find(&typed) {
                        mining.update(cx, |m, cx| {
                            if let Some(scan) = m.asking.take() {
                                m.scanned(scan, system, cx);
                            }
                        });
                        set_text(&view, "", window, cx);
                    }
                });
        let drop = Button::new("drop-scan", "Don't Use").on_click(self.on(Mining::drop_scan));
        let sites = in_words(scan.sites.len());
        Some(
            Section::new("Which System Is This Scan Of?")
                .subtitle("Dopamisk doesn't know where that character is.")
                .child(Note::new(
                    format!("Copied from the Probe Scanner: {sites}."),
                    Tone::Normal,
                ))
                .child(
                    FormRow::new("System")
                        .child(
                            div().flex_1().min_w(size::FIELD_MIN).child(
                                TextInput::new(&self.system)
                                    .accessibility_label("System")
                                    .placeholder("The system's whole name"),
                            ),
                        )
                        .child(ButtonRow::new().button(use_it).button(drop)),
                )
                .when(wrong, |s| {
                    s.child(Note::new("No system has this name.", Tone::Negative))
                }),
        )
    }
}

impl Render for MiningSourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(draft) = &self.shared.mining.read(cx).sources.draft {
            return self.setting_up(draft, window, cx);
        }
        let unsaved = self.shared.mining.read(cx).unsaved(cx).map(|form| {
            let mining = self.shared.mining.clone();
            let is_new = form.left(|d| d.is_new) == Some(true);
            unsaved_line("a website", is_new, move |cx| {
                mining.update(cx, |m, cx| m.reopen(&form, cx));
            })
        });
        let screen = column(size::SECTION_GAP)
            .px(size::S24)
            .py(size::S16)
            .children(self.asking(cx))
            .child(self.websites(window, cx))
            .child(self.copied(window, cx));
        let list = div()
            .id("websites")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(screen);
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.scroll);
        div()
            .flex()
            .flex_col()
            .size_full()
            .children(unsaved)
            .child(list)
    }
}

fn framed(border: Rgb, fill: Rgb) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .px(size::S8)
        .py(size::S4)
        .border_1()
        .border_color(color(border))
        .bg(color(fill))
}

fn reading(draft: &Draft) -> Option<&Reading> {
    match &draft.found {
        Found::Table(_, reading) => Some(reading),
        _ => None,
    }
}

/// Whether there's nothing to choose: each column was found, or the user said
/// there's none, and so was what each status means.
fn all_found(reading: &Reading, picks: &Picks) -> bool {
    let columns = Role::ALL
        .iter()
        .all(|&r| reading.column(r).is_some() || picks.of(r).is_some());
    columns && reading.statuses.iter().all(|(_, means)| means.is_some())
}

fn label_of(role: Role) -> &'static str {
    match role {
        Role::System => "System",
        Role::Site => "Site",
        Role::Status => "Status",
        Role::Left => "Time Until It's Back",
        Role::Respawn => "Time to Come Back",
    }
}

/// The columns `role` can be, the one found by itself first.
fn titles(reading: &Reading, role: Role, picked: &Option<String>) -> Vec<Column> {
    let found = reading.column(role).and_then(|c| reading.titles.get(c));
    let found = found.filter(|_| picked.is_none());
    let by_itself = match found {
        Some(title) => format!("{title} (found)"),
        None => "Found automatically".into(),
    };
    let mut all = vec![Choice::new(None, by_itself)];
    let titles = reading.titles.iter();
    all.extend(titles.map(|t| Choice::new(Some(t.clone()), t.clone())));
    if let Some(gone) = picked
        .as_ref()
        .filter(|p| !p.is_empty() && !reading.titles.contains(p))
    {
        all.push(Choice::new(
            Some(gone.clone()),
            format!("{gone} (not there)"),
        ));
    }
    if !matches!(role, Role::System | Role::Site) {
        all.push(Choice::new(Some(String::new()), "None"));
    }
    all
}

fn meanings() -> Vec<Meaning> {
    vec![
        Choice::new(Some(true), "Available"),
        Choice::new(Some(false), "Mined Out"),
        Choice::new(None, "Not Known"),
    ]
}

/// "17 sites in 9 systems".
fn sites_in((sites, systems): (usize, usize)) -> String {
    format!("{} in {}", in_words(sites), systems_in_words(systems))
}

fn upgrades_in((upgrades, systems): (usize, usize)) -> String {
    let upgrades = match upgrades {
        1 => "1 upgrade".to_string(),
        n => format!("{n} upgrades"),
    };
    format!("{upgrades} in {}", systems_in_words(systems))
}

fn systems_in_words(systems: usize) -> String {
    match systems {
        1 => "1 system".into(),
        n => format!("{n} systems"),
    }
}

/// ", 3m ago"
fn ago(secs: i64) -> String {
    format!(", {}", since(secs))
}

fn since(secs: i64) -> String {
    match secs {
        ..60 => "just now".into(),
        secs => format!("{} ago", span(secs)),
    }
}

/// "Jita: Large Veldspar Deposit, back in 4h 21m".
fn line_of(report: &Report, now: i64) -> String {
    let systems = &universe().systems;
    let at = systems.binary_search_by_key(&report.system, |s| s.id);
    let system = at.map_or("", |i| systems[i].name.as_str());
    let state = match report.state {
        State::Available => "available".to_string(),
        State::There => "in the list".to_string(),
        State::Mined(Back::Unknown) => "mined out".to_string(),
        State::Mined(Back::At(t) | Back::By(t)) if t <= now => "back by now".to_string(),
        State::Mined(Back::At(t)) => format!("back in {}", span(t - now)),
        State::Mined(Back::By(t)) => format!("back in {} at most", span(t - now)),
    };
    format!("{system}: {}, {state}", report.name)
}

/// The lines under a source's name. `trouble`: why it told nothing since, and
/// when. `waits`: its page is only heard by a form that isn't saved.
fn how_it_does(
    source: &SourceSettings,
    told: (usize, usize),
    heard: Option<i64>,
    trouble: Option<(String, i64)>,
    waits: bool,
    now: i64,
) -> Vec<(String, Tone)> {
    let has = match heard {
        Some(heard) => format!("{}{}.", sites_in(told), ago(now - heard)),
        None => String::new(),
    };
    let join = |a: &str, b: &str| format!("{a} {b}").trim().to_string();
    if source.paused {
        return vec![(join("Paused.", &has), Tone::Secondary)];
    }
    if waits {
        return vec![(join(&has, "Its new script isn't saved."), Tone::Normal)];
    }
    if let Some((why, at)) = trouble {
        let stopped = format!("Stopped {}. {why}", since(now - at));
        let mut lines = vec![(stopped, Tone::Negative)];
        if !has.is_empty() {
            lines.push((format!("On the map: {has}"), Tone::Secondary));
        }
        return lines;
    }
    let Some(heard) = heard else {
        let waits = match source.way {
            Way::Page => "Nothing yet: open the page in your browser.",
            Way::Json => "Nothing yet.",
        };
        return vec![(waits.into(), Tone::Secondary)];
    };
    if source.way == Way::Page && now - heard > QUIET {
        let tip = "Open the page to update it. If that changes nothing, press Edit and follow its steps again.";
        return vec![(join(&has, tip), Tone::Normal)];
    }
    vec![(has, Tone::Secondary)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_source_does() {
        let mut page = SourceSettings::default();
        let says = |s: &SourceSettings, heard, trouble: Option<&str>| {
            let trouble = trouble.map(|t| (t.to_string(), 9_940));
            let lines = how_it_does(s, (17, 9), heard, trouble, false, 10_000).into_iter();
            lines.map(|l| l.0).collect::<Vec<_>>().join("|")
        };
        assert_eq!(
            says(&page, Some(9_820), None),
            "17 sites in 9 systems, 3m ago."
        );
        assert!(says(&page, None, None).starts_with("Nothing yet: open"));
        assert!(says(&page, Some(-90_000), None).contains("press Edit"));
        let stopped = "Stopped 1m ago. No table.|On the map: 17 sites in 9 systems, 3m ago.";
        assert_eq!(says(&page, Some(9_820), Some("No table.")), stopped);
        let lines = how_it_does(&page, (17, 9), Some(9_820), None, true, 10_000);
        assert!(lines[0].0.ends_with("3m ago. Its new script isn't saved."));
        page.paused = true;
        let paused = "Paused. 17 sites in 9 systems, 3m ago.";
        assert_eq!(says(&page, Some(9_820), Some("No table.")), paused);
    }

    #[test]
    fn a_site_in_a_line() {
        let report = |state| Report {
            system: 30000142,
            name: "Veldspar Deposit".into(),
            kind: crate::eve_data::sites::Kind::Ore,
            state,
            respawn: None,
            heard: 0,
        };
        let line = |state| line_of(&report(state), 0);
        let start = "Jita: Veldspar Deposit, ";
        let back = State::Mined(Back::At(15_660));
        assert_eq!(line(back), format!("{start}back in 4h 21m"));
        assert_eq!(line(State::Available), format!("{start}available"));
    }
}
