//! The form for one rule: a new one is made in steps, and all of one that's
//! changed is on a page, from the same parts. What's chosen goes to the
//! draft in the state at once, and the sentence above the buttons says what
//! it means: there it moves nothing when it takes another line.

mod eve;
mod threat;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable as _,
    IntoElement, KeystrokeEvent, MouseButton, Pixels, Point, Render, ScrollHandle, SharedString,
    Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;
use std::collections::HashSet;

use super::draft::{split, typed, Draft, Kind, Step};
use super::popup::Popups;
use super::{is_narrow, room, Alerts, Page};
use crate::alerts::rules::{
    duration, Area, Cause, Happening, MiningEvent, Near, Reported, Sees, TimerEvent,
};
use crate::alerts::sound;
use crate::eve_data;
use crate::eve_data::universe::Space;
use crate::eve_login::{Known, Reach, Use};
use crate::eve_notifications::kinds::{Group, Pick};
use crate::local_scan;
use crate::notify::Urgency;
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, icons, row, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, FormRow,
    GroupHeader, HelpIcon, InputEvent, InputState, Link, Note, Radios, Section, StepAction, Tabs,
    TextInput, Tone, WideChoice,
};
use crate::panel::screens::display::parse_number;
use crate::panel::screens::logins::{lacks, without};
use crate::panel::screens::sound_picker::{Kept, Picked, SoundPicker};
use crate::panel::screens::threats::{model, Focuses};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::tackled::Tackled;

/// Jumps to choose from.
const JUMPS: [u32; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 30, 50];
/// Pauses between two alerts, in seconds.
const PAUSES: [u32; 9] = [0, 10, 30, 60, 120, 300, 600, 1800, 3600];
/// How long without combat until it's over, in seconds.
const OVER: [u32; 6] = [10, 20, 30, 60, 120, 300];
/// How many hostiles at least, to choose from.
const HOSTILES: [u32; 9] = [2, 3, 5, 10, 15, 20, 30, 50, 100];

const LOGS_HELP: &str = "Dopamisk reads them from EVE's game logs, so \"Log Game Info to File\" \
                         has to be on in the game's settings, and the game in English.";

const NEARLY_HELP: &str =
    "Known once they compress, their hold is full, or you clear it in the Mining window.";
const EVERY_HELP: &str = "Only the time your characters mine counts, for all of them together. It \
                          starts over when one of them compresses, also for others.";

const URGENCY_HELP: &str = "How the desktop shows it. Critical usually stays until dismissed and \
                            gets through Do Not Disturb; Low and Normal usually close after a \
                            few seconds and are held back by Do Not Disturb.";

/// How long before the start of a fight, in seconds.
const BEFORE: [u32; 6] = [600, 900, 1800, 3600, 7200, 21600];

const SOVEREIGNTY_HELP: &str = "EVE lists the timers of all Sovereignty Hubs, and no login is \
                                needed. It doesn't tell who attacks or who won.";

/// Over the kinds there are.
pub const PICK: &str = "Pick what should set off the new alert.";

/// `Near`, with any system for the one being typed.
#[derive(Debug, Clone, PartialEq)]
enum Place {
    AnyCharacter,
    System,
    Character(String),
}

/// The numbers for who mines.
#[derive(Clone, Copy)]
enum Amount {
    Percent,
    Every,
}

impl Amount {
    fn of(self, d: &mut Draft) -> &mut u32 {
        match self {
            Amount::Percent => &mut d.mining.percent,
            Amount::Every => &mut d.mining.every,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Amount::Percent => "How full, in percent",
            Amount::Every => "Every how many minutes",
        }
    }
}

pub struct Editor {
    /// Its draft's.
    pub id: usize,
    state: Entity<Alerts>,
    shared: Shared,
    near: Choices<Choice<Place>>,
    from: Choices<Choice<u32>>,
    to: Choices<Choice<u32>>,
    class: Choices<Choice<String>>,
    area: Choices<Choice<Area>>,
    /// How long before the start, in seconds.
    before: Choices<Choice<u32>>,
    region: Choices<Choice<String>>,
    alliances: Entity<InputState>,
    hostiles: Choices<Choice<u32>>,
    channel: Choices<Choice<Option<String>>>,
    over: Choices<Choice<u32>>,
    pause: Choices<Choice<u32>>,
    /// For each that sets it off, once it was ticked.
    sounds: Vec<(Cause, Entity<SoundPicker>)>,
    pilots: Entity<InputState>,
    system: Entity<InputState>,
    opponent: Entity<InputState>,
    decloaked: Entity<InputState>,
    sender: Entity<InputState>,
    words: Entity<InputState>,
    group: Entity<InputState>,
    percent: Entity<InputState>,
    every: Entity<InputState>,
    /// All of the form.
    root: FocusHandle,
    /// Where what's between the steps and the buttons starts.
    top: FocusHandle,
    /// Where a step's rows start, past what's in its header.
    rows: FocusHandle,
    /// What the region's box is opened and applied with.
    focuses: Focuses,
    /// The kinds to pick from, in their order.
    kinds: [FocusHandle; Kind::ALL.len()],
    /// The step that's shown.
    step: Step,
    /// What's between the steps and the buttons, scrolled.
    scroll: ScrollHandle,
    /// The groups of what EVE notifies of whose kinds are listed.
    eve_open: HashSet<Group>,
    /// It was just gone to: the keyboard has yet to follow.
    entered: bool,
    /// The mouse hasn't been pressed on it yet, but for the second press of
    /// a double-click on what led to it.
    fresh: bool,
    /// Ctrl+Enter is held down, and did what it does.
    held: bool,
    _subs: Vec<Subscription>,
}

impl Editor {
    pub fn new(
        id: usize,
        state: Entity<Alerts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = vec![
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            // Characters and channels come and go.
            cx.observe_in(&shared.intel, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.lineup, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe(&shared.eve, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.regions, window, |this, _, window, cx| {
                this.regions_changed(window, cx)
            }),
        ];
        // For who can be told to be docked.
        shared.logins.update(cx, |l, cx| l.look(cx));
        // Before the fields and the dropdowns, which have it for themselves.
        let (form, here) = (cx.weak_entity(), window.window_handle());
        subs.push(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle() == here {
                let taken = form.update(cx, |form, cx| form.key(ev, window, cx));
                if matches!(taken, Ok(true)) {
                    cx.stop_propagation();
                }
            }
        }));
        // A dropdown that sets a value of the draft.
        macro_rules! choices {
            ($set:expr) => {
                choices!(new, $set)
            };
            ($kind:ident, $set:expr) => {{
                let (choices, sub) = Choices::$kind(window, cx, |this: &mut Self, v, _, cx| {
                    this.change(cx, |draft| $set(draft, v));
                });
                subs.push(sub);
                choices
            }};
        }
        let (near, sub) = Choices::searched(window, cx, |this: &mut Self, place, window, cx| {
            let near = match place {
                Place::AnyCharacter => Near::AnyCharacter,
                Place::Character(name) => Near::Character(name),
                // Its field keeps what was typed while it isn't shown.
                Place::System => {
                    let field = this.system.read(cx);
                    let (typed, focus) = (field.value(), field.focus_handle(cx));
                    // After the dropdown, which takes it back as it closes.
                    window.defer(cx, move |window, cx| focus.focus(window, cx));
                    Near::System(typed.trim().to_string())
                }
            };
            this.change(cx, |d| d.place_mut().near = near);
        });
        subs.push(sub);
        let from = choices!(|d: &mut Draft, n: u32| {
            let place = d.place_mut();
            place.from = n;
            place.to = place.to.max(n);
        });
        let to = choices!(|d: &mut Draft, n: u32| {
            let place = d.place_mut();
            place.to = n;
            place.from = place.from.min(n);
        });
        let class = choices!(searched, |d: &mut Draft, class: String| d
            .intel
            .ship_classes
            .push(class));
        let area = choices!(|d: &mut Draft, area| d.sovereignty.area = area);
        let before = choices!(|d: &mut Draft, secs: u32| d.sovereignty.minutes = secs / 60);
        let (region, sub) = Choices::searched(window, cx, |this: &mut Self, region, _, cx| {
            this.change(cx, |d| d.sovereignty.regions.push(region));
        });
        subs.push(sub);
        let hostiles = choices!(|d: &mut Draft, n: u32| d.watchers.hostiles = n);
        let channel = choices!(searched, |d: &mut Draft, channel| d.chat.channel = channel);
        let over = choices!(|d: &mut Draft, secs| d.game.over_secs = secs);
        let pause = choices!(|d: &mut Draft, secs| d.set_pause(secs));
        // A field whose text goes to the draft as it's typed.
        macro_rules! input {
            ($set:expr) => {{
                let input = cx.new(|cx| InputState::new(window, cx));
                subs.push(cx.subscribe(
                    &input,
                    move |this: &mut Self, input, ev: &InputEvent, cx| {
                        if let InputEvent::Change = ev {
                            let text = input.read(cx).value().to_string();
                            this.change(cx, |draft| $set(draft, text.as_str()));
                        }
                    },
                ));
                input
            }};
        }
        let pilots = input!(|d: &mut Draft, text| d.intel.pilots = split(text));
        let alliances = input!(|d: &mut Draft, text| d.sovereignty.alliances = split(text));
        let system = input!(|d: &mut Draft, text: &str| {
            if let Near::System(name) = &mut d.place_mut().near {
                *name = text.trim().to_string();
            }
        });
        let opponent = input!(|d: &mut Draft, text| d.both(|g| g.name = typed(text)));
        let decloaked = input!(|d: &mut Draft, text| d.both(|g| g.decloaked_not_by = split(text)));
        let sender = input!(|d: &mut Draft, text| d.chat.sender = typed(text));
        let words = input!(|d: &mut Draft, text| d.chat.text = split(text));
        let group = input!(|d: &mut Draft, text| d.does_mut().group = typed(text));
        let [percent, every] = [Amount::Percent, Amount::Every].map(|amount| {
            let input = input!(|d: &mut Draft, text: &str| {
                if let Some(typed) = parse_number(text) {
                    *amount.of(d) = typed;
                }
            });
            subs.push(cx.subscribe_in(
                &input,
                window,
                move |this: &mut Self, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                        // As it counts, or the one from before.
                        this.change(cx, |d| d.mining = std::mem::take(&mut d.mining).tidied());
                        if let Some(mut d) = this.draft(cx).cloned() {
                            set_text(input, &amount.of(&mut d).to_string(), window, cx);
                        }
                    }
                },
            ));
            input
        });
        let mut editor = Editor {
            id,
            percent,
            every,
            state,
            shared: shared.clone(),
            near,
            from,
            to,
            class,
            area,
            before,
            region,
            alliances,
            hostiles,
            channel,
            over,
            pause,
            sounds: Vec::new(),
            pilots,
            system,
            opponent,
            decloaked,
            sender,
            words,
            group,
            root: cx.focus_handle(),
            top: cx.focus_handle(),
            rows: cx.focus_handle(),
            focuses: Focuses::new(shared, cx),
            kinds: Kind::ALL.map(|_| cx.focus_handle()),
            step: Step::Kind,
            scroll: ScrollHandle::new(),
            entered: true,
            fresh: true,
            eve_open: HashSet::new(),
            held: false,
            _subs: subs,
        };
        editor.fill(window, cx);
        editor.sync(window, cx);
        editor
    }

    /// Have `cause`'s sound as it was picked, and play it to hear what that is.
    fn pick_sound(&self, cause: Cause, picked: &Picked, cx: &mut Context<Self>) {
        match picked {
            Picked::Chosen(sound) => self.change(cx, |d| d.set_sound(cause, sound.clone())),
            Picked::Typed(sound) => self.change(cx, |d| d.set_sound(cause, Some(sound.clone()))),
            Picked::Volume(volume) => return self.change(cx, |d| d.set_volume(cause, *volume)),
            Picked::Left | Picked::Try => {}
        }
        let cue = self.draft(cx).and_then(|d| d.rule().cue(&[cause]));
        self.state.update(cx, |s, cx| {
            match (picked, &cue) {
                (Picked::Chosen(_) | Picked::Try, Some(cue)) => s.try_sound(cue, cx),
                (Picked::Left, _) => {}
                _ => sound::hush(),
            }
            // A path isn't whole while it's typed.
            if !matches!(picked, Picked::Typed(_)) {
                s.find_gone(cx);
            }
        });
    }

    /// A picker for each that sets it off, with what's kept.
    fn sync_sounds(&mut self, d: &Draft, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.config(cx).alerts.volume;
        let rule = d.rule();
        for cause in rule.when.causes() {
            let kept = Kept {
                sound: rule.sound_of(cause).cloned(),
                volume: rule.volume_of(cause),
                shared,
            };
            if let Some((_, picker)) = self.sounds.iter().find(|(c, _)| *c == cause) {
                picker.update(cx, |p, cx| p.show(kept, window, cx));
                continue;
            }
            let picker = cx.new(|cx| SoundPicker::new(kept, window, cx));
            self._subs.extend([
                cx.observe(&picker, |_, _, cx| cx.notify()),
                cx.subscribe(&picker, move |this: &mut Self, _, picked: &Picked, cx| {
                    this.pick_sound(cause, picked, cx)
                }),
            ]);
            self.sounds.push((cause, picker));
        }
    }

    /// Their rows: under a header, if there's more than one.
    fn sound_rows(&self, d: &Draft, narrow: bool, window: &Window, cx: &App) -> Vec<AnyElement> {
        let rule = d.rule();
        let causes = rule.when.causes();
        let has_many = causes.len() > 1;
        let head = has_many.then(|| GroupHeader::new("Sounds").into_any_element());
        let rows = causes.into_iter().flat_map(|cause| {
            let gone = self.state.read(cx).gone(rule.sound_of(cause));
            let picker = self.sounds.iter().find(|(c, _)| *c == cause);
            let label = match has_many {
                true => cause.label(),
                false => Cause::Any.label(),
            };
            picker.map_or_else(Vec::new, |(_, picker)| {
                SoundPicker::rows(picker, label, narrow, gone, window, cx)
            })
        });
        head.into_iter().chain(rows).collect()
    }

    fn draft<'a>(&self, cx: &'a App) -> Option<&'a Draft> {
        match &self.state.read(cx).page {
            Page::Form(draft) if draft.id == self.id => Some(draft),
            _ => None,
        }
    }

    fn change(&self, cx: &mut App, change: impl FnOnce(&mut Draft)) {
        self.state.update(cx, |s, cx| s.change(change, cx));
    }

    /// The fields' text, once: after that it goes the other way.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft(cx).cloned() else {
            return;
        };
        // Those that only have some of theirs ticked, to see which.
        let some = d.eve.groups();
        let some = some.filter(|g| d.eve.how_much(Pick::Group(*g)).is_none());
        self.eve_open = some.collect();
        let some = |text: &Option<String>| text.clone().unwrap_or_default();
        let system = match &d.place().near {
            Near::System(name) => name.clone(),
            _ => String::new(),
        };
        for (input, text) in [
            (&self.pilots, d.intel.pilots.join(", ")),
            (&self.system, system),
            (&self.alliances, d.sovereignty.alliances.join(", ")),
            (&self.opponent, some(&d.in_game().name)),
            (&self.decloaked, d.in_game().decloaked_not_by.join(", ")),
            (&self.sender, some(&d.chat.sender)),
            (&self.words, d.chat.text.join(", ")),
            (&self.group, some(&d.does().group)),
            (&self.percent, d.mining.percent.to_string()),
            (&self.every, d.mining.every.to_string()),
        ] {
            set_text(input, &text, window, cx);
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft(cx).cloned() else {
            return;
        };
        let before = std::mem::replace(&mut self.step, d.step());
        if before != d.step() {
            self.entered = true;
            // Going back twice in a row is meant.
            self.fresh = d.step() > before;
            self.scroll.set_offset(Point::default());
        }
        // Places: you, a system, then each character.
        let intel = self.shared.intel.read(cx);
        let (places, channels) = (intel.last_places.clone(), intel.channels.clone());
        let mut names: Vec<String> = places.iter().map(|(name, _)| name.clone()).collect();
        let config = self.shared.config(cx);
        names.extend(config.characters.iter().cloned());
        let place = match &d.place().near {
            Near::AnyCharacter => Place::AnyCharacter,
            Near::System(_) => Place::System,
            Near::Character(name) => {
                names.push(name.clone());
                Place::Character(name.clone())
            }
        };
        let order = &self.shared.lineup.read(cx).order;
        order.sort(&mut names, |n| n);
        names.dedup();
        let mut places = vec![
            Choice::new(Place::AnyCharacter, "Any Character of Yours"),
            Choice::new(Place::System, "A System"),
        ];
        let name = |n: String| Choice::new(Place::Character(n.clone()), n);
        places.extend(names.into_iter().map(name));
        self.near.set(places, Some(&place), window, cx);
        self.from
            .set(jumps(d.place().from), Some(&d.place().from), window, cx);
        self.to
            .set(jumps(d.place().to), Some(&d.place().to), window, cx);

        let asks = &d.sovereignty;
        let areas = Area::ALL.map(|a| Choice::new(a, a.label()));
        self.area.set(areas.into(), Some(&asks.area), window, cx);
        let before = asks.minutes() * 60;
        self.before
            .set(durations(&BEFORE, before), Some(&before), window, cx);
        let regions = eve_data::universe().regions.iter();
        let regions = regions.filter(|r| r.space() == Space::Known);
        let regions = regions.filter(|r| !asks.regions.contains(&r.name));
        let mut regions: Vec<String> = regions.map(|r| r.name.clone()).collect();
        regions.sort();
        let regions = regions.into_iter().map(|r| Choice::new(r.clone(), r));
        self.region.set(regions.collect(), None, window, cx);

        let classes = eve_data::types().ship_classes();
        let left = classes
            .into_iter()
            .filter(|c| !d.intel.ship_classes.iter().any(|chosen| chosen == c));
        let left = left.map(|c| Choice::new(c.to_string(), c.to_string()));
        self.class.set(left.collect(), None, window, cx);
        let n = d.watchers.hostiles;
        let hostiles = with(&HOSTILES, n)
            .into_iter()
            .map(|n| Choice::new(n, n.to_string()));
        self.hostiles.set(hostiles.collect(), Some(&n), window, cx);

        let mut found: Vec<String> = channels.iter().cloned().collect();
        if let Some(chosen) = d.chat.channel.clone().filter(|c| !found.contains(c)) {
            found.push(chosen);
        }
        let mut channels = vec![Choice::new(None, "Any Channel")];
        channels.extend(found.into_iter().map(|c| Choice::new(Some(c.clone()), c)));
        self.channel
            .set(channels, Some(&d.chat.channel), window, cx);

        let secs = d.game.over_secs;
        self.over
            .set(durations(&OVER, secs), Some(&secs), window, cx);
        let secs = d.does().repeat_secs;
        self.pause
            .set(durations(&PAUSES, secs), Some(&secs), window, cx);

        self.sync_sounds(&d, window, cx);
        cx.notify();
    }

    /// Ctrl+Enter is the main button, from anywhere in the form. Whether
    /// `ev` was that.
    fn key(&mut self, ev: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = ev.keystroke.modifiers;
        let only_ctrl = m.control && m.number_of_modifiers() == 1;
        if ev.keystroke.key != "enter" || !only_ctrl {
            self.held = false;
            return false;
        }
        // In an open dropdown it picks, as Enter.
        let picks = ev.context_stack.iter().any(|c| c.contains("List"));
        if picks || !self.root.contains_focused(window, cx) {
            return false;
        }
        if !std::mem::replace(&mut self.held, true) {
            self.state.update(cx, |s, cx| s.go_on(cx));
            if self.draft(cx).is_some_and(|d| d.step() != self.step) {
                // What had it goes with the step: for the key's release to
                // be heard here.
                self.root.focus(window, cx);
            }
        }
        true
    }

    /// Put the keyboard on the first thing of the step just gone to, once
    /// it's drawn.
    fn enter(&mut self, d: &Draft, window: &Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.entered) {
            return;
        }
        let picked = Kind::ALL.iter().position(|k| Some(*k) == d.kind());
        let kind = self.kinds[picked.unwrap_or(0)].clone();
        if let (Step::Kind, true, Some(picked)) = (d.step(), d.is_new(), picked) {
            // After the line over them. In a small window it can be out of
            // sight.
            self.scroll.scroll_to_item(picked + 1);
        }
        let (top, rows) = (self.top.clone(), self.rows.clone());
        let step = d.is_new().then(|| d.step());
        window.defer(cx, move |window, cx| match step {
            Some(Step::Kind) => kind.focus(window, cx),
            Some(_) => {
                rows.focus(window, cx);
                window.focus_next(cx);
            }
            None => top.focus(window, cx),
        });
    }

    /// The first row of a step.
    fn rows_start(&self, d: &Draft) -> Option<Div> {
        d.is_new().then(|| div().track_focus(&self.rows))
    }

    /// The fields of its kind.
    fn details(
        &self,
        d: &Draft,
        narrow: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        match d.kind() {
            Some(Kind::Intel) => self.intel(d, narrow, cx),
            Some(Kind::Watchers) => self.watchers(d, narrow, cx),
            Some(Kind::Game) => self.game(d, narrow, cx),
            Some(Kind::Chat) => self.chat(d, narrow),
            Some(Kind::Mining) => self.mining(d, cx),
            Some(Kind::Sovereignty) => self.sovereignty(d, narrow),
            Some(Kind::Threat) => self.threat(d, narrow, cx),
            Some(Kind::Eve) => self.eve(d, window, cx),
            None => Vec::new(),
        }
    }

    /// A checkbox that puts `item` in a list of the draft, or out of it.
    fn check<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        item: T,
        chosen: &[T],
        list: fn(&mut Draft) -> &mut Vec<T>,
    ) -> AnyElement {
        self.ticks(label, item, chosen, list).into_any_element()
    }

    /// The checkbox that puts `item` in a list or takes it out.
    fn ticks<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        item: T,
        chosen: &[T],
        list: fn(&mut Draft) -> &mut Vec<T>,
    ) -> Checkbox {
        let state = self.state.clone();
        Checkbox::new(label)
            .label(label)
            .checked(chosen.contains(&item))
            .on_change(move |on, _, cx| {
                state.update(cx, |s, cx| {
                    s.change(
                        |d| {
                            let list = list(d);
                            list.retain(|i| *i != item);
                            if on {
                                list.push(item);
                            }
                        },
                        cx,
                    )
                })
            })
    }

    /// A checkbox for something that's on or off.
    fn flag(&self, label: &'static str, on: bool, set: fn(&mut Draft, bool)) -> Checkbox {
        let state = self.state.clone();
        Checkbox::new(label)
            .label(label)
            .checked(on)
            .on_change(move |on, _, cx| state.update(cx, |s, cx| s.change(|d| set(d, on), cx)))
    }

    /// The pilots it's about, by name.
    fn pilots(&self, narrow: bool) -> FormRow {
        line("Pilots", narrow).child(filling(
            TextInput::new(&self.pilots).placeholder("Names, with commas between them"),
        ))
    }

    /// The ship classes it's about, each removed by pressing it.
    fn classes(&self, d: &Draft, narrow: bool) -> FormRow {
        let classes = d.intel.ship_classes.iter().map(|class| {
            let (state, gone) = (self.state.clone(), class.clone());
            Button::new(SharedString::from(format!("class-{class}")), class.clone())
                .icon(crate::panel::kit::icons::REMOVE)
                .accessibility_label(format!("Remove {class}"))
                .on_click(move |_, _, cx| {
                    let change = |d: &mut Draft| d.intel.ship_classes.retain(|c| *c != gone);
                    state.update(cx, |s, cx| s.change(change, cx))
                })
        });
        line("Ship Classes", narrow)
            .child(filling(
                Dropdown::new(&self.class).placeholder("Pick a class"),
            ))
            .children(classes)
    }

    /// The two rows for near what, and how near.
    fn near_rows(&self, d: &Draft, narrow: bool) -> [FormRow; 2] {
        let system = matches!(d.place().near, Near::System(_));
        let near = line("Near", narrow)
            .child(filling(Dropdown::new(&self.near)))
            .when(system, |r| {
                r.child(filling(
                    TextInput::new(&self.system)
                        .placeholder("System")
                        .accessibility_label("System"),
                ))
            });
        let distance = line("Distance", narrow)
            .child(words("From"))
            .child(amount(
                Dropdown::new(&self.from).accessibility_label("Nearest, in Jumps"),
            ))
            .child(words("to"))
            .child(amount(
                Dropdown::new(&self.to).accessibility_label("Farthest, in Jumps"),
            ));
        [near, distance]
    }

    /// Near what, and how near.
    fn place(&self, d: &Draft, narrow: bool, cx: &Context<Self>) -> Section {
        let system = matches!(d.intel.near, Near::System(_));
        Section::new("Where")
            .children(self.near_rows(d, narrow))
            // Asked of EVE for reports only, for now.
            .when(!system && d.kind() == Some(Kind::Intel), |s| {
                s.child(
                    self.flag("Only Undocked Characters", d.intel.undocked, |d, on| {
                        d.intel.undocked = on
                    }),
                )
            })
            .when(
                d.kind() == Some(Kind::Intel) && d.intel.asks_docked(),
                |s| s.children(self.unknown(d, cx)),
            )
    }

    fn intel(&self, d: &Draft, narrow: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let boxes =
            Reported::ALL.map(|r| self.check(r.label(), r, &d.intel.of, |d| &mut d.intel.of));
        // Where reports come from, and not one more of them.
        let on = self.shared.config(cx).intel.kills;
        let says = if on {
            "The killers and their ships count as reported where the kill was."
        } else {
            "“Kills from zKillboard” is off in the Intel tab of the settings."
        };
        let kills = self.flag(
            "Also Look at Kills on zKillboard",
            d.intel.kills,
            |d, on| d.intel.kills = on,
        );
        let not_ours = "Kills that your own alliance or corporation made are left out.";
        let kills = row()
            .gap(size::S8)
            .child(kills.disabled(!on))
            .child(HelpIcon::new("kills-help", not_ours));
        let kills = div().pt(size::S12).child(kills).child(
            div()
                .pl(size::S24)
                .child(Note::new(says, Tone::Secondary).dense()),
        );
        let what = Section::new("What Is Reported")
            .subtitle("Any one of these sets it off. Friends don't, unless you name them.")
            .child(several(boxes))
            .child(self.pilots(narrow))
            .child(self.classes(d, narrow))
            .child(kills);
        let place = self.place(d, narrow, cx);
        // First where, which a small window would have out of sight.
        let place = column(size::S24)
            .children(needs_channels(&self.shared, cx))
            .child(place);
        let place = div().children(self.rows_start(d)).child(place);
        vec![place.into_any_element(), what.into_any_element()]
    }

    fn watchers(&self, d: &Draft, narrow: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let w = &d.watchers;
        let of = |s: Sees| self.check(s.label(), s, &w.of, |d| &mut d.watchers.of);
        let at_least = (self.ticks(Sees::AtLeast.label(), Sees::AtLeast, &w.of, |d| {
            &mut d.watchers.of
        }))
        .accessibility_label("At Least So Many Hostiles");
        let count = Dropdown::new(&self.hostiles).accessibility_label("How Many Hostiles");
        let at_least = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .pb(size::S4)
            .child(at_least)
            .child(amount(count))
            .child(words("Hostiles"));
        // Those about who is there together, in the sentence's order.
        let sees = Section::new("When")
            .subtitle("Any one of these sets it off.")
            .child(several([of(Sees::Hostiles), of(Sees::Joins)]))
            .child(at_least)
            .child(several([of(Sees::Clear), of(Sees::Blind)]));
        let who = Section::new("Who")
            .subtitle("Friends never count, nor are they counted.")
            .help(
                "For Hostiles Appear, A Hostile Joins and At Least. Ship classes count only when \
                 the watcher says what each pilot flies.",
            )
            .child(self.flag("Any Pilot", w.any_pilot, |d, on| d.watchers.any_pilot = on))
            .child(self.pilots(narrow))
            .child(self.classes(d, narrow));
        // First where, which a small window would have out of sight.
        let place = column(size::S24)
            .children(needs_watchers(&self.shared, cx))
            .child(self.place(d, narrow, cx));
        let place = div().children(self.rows_start(d)).child(place);
        let mut sections = vec![
            place.into_any_element(),
            sees.into_any_element(),
            who.into_any_element(),
        ];
        sections.extend(self.which(d, cx).map(|w| w.into_any_element()));
        sections
    }

    /// Which watchers, when there's a choice: all of them, or those ticked.
    fn which(&self, d: &Draft, cx: &Context<Self>) -> Option<Section> {
        let w = &d.watchers;
        // Those set up, and any the rule names that aren't any more.
        let sources = self.shared.config(cx).intel.sources.iter();
        let mut names: Vec<String> = sources.map(|s| s.name.clone()).collect();
        for name in &w.watchers {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                names.push(name.clone());
            }
        }
        if names.len() < 2 && w.watchers.is_empty() {
            return None;
        }
        let ticked = names.iter().filter(|n| w.watches(n)).count();
        let all = std::rc::Rc::new(names.clone());
        let boxes = names.iter().enumerate().map(|(i, name)| {
            let (state, all, name) = (self.state.clone(), all.clone(), name.clone());
            let on = w.watches(&name);
            Checkbox::new(("watcher", i))
                .label(name.clone())
                .checked(on)
                // The last one stays: an alert about none would never go off.
                .disabled(on && ticked == 1)
                .on_change(move |on, _, cx| {
                    let pick =
                        |d: &mut Draft| pick_watcher(&mut d.watchers.watchers, &all, &name, on);
                    state.update(cx, |s, cx| s.change(pick, cx))
                })
                .into_any_element()
        });
        let which = Section::new("Which Watchers")
            .subtitle("When all are ticked, those you add later count too.")
            .child(several(boxes));
        Some(which)
    }

    /// Which of the rule's characters EVE doesn't tell about, and what to do.
    fn unknown(&self, d: &Draft, cx: &Context<Self>) -> Option<AnyElement> {
        let (says, tone) = match &self.shared.logins.read(cx).known {
            Known::Unread => return None,
            Known::Trouble(problem) => (
                format!("{problem} Every character counts as undocked meanwhile."),
                Tone::Negative,
            ),
            Known::Read(logins) => {
                let characters = match &d.intel.near {
                    Near::Character(name) => vec![name.clone()],
                    _ => self.shared.config(cx).characters.clone(),
                };
                let able = logins.iter().filter(|l| l.allows(Use::Docked));
                let able: Vec<&str> = able.map(|l| l.name.as_str()).collect();
                let mut without = without(&able, &characters);
                (self.shared.lineup.read(cx).order).sort(&mut without, |n| n);
                let says = match &without[..] {
                    [] if !characters.is_empty() => return None,
                    [] => "A character without an EVE login counts as undocked.".to_string(),
                    [one] => {
                        format!("{one} has no working EVE login, so it always counts as undocked.")
                    }
                    several => format!(
                        "These have no working EVE login, so they always count as undocked: {}.",
                        several.join(", ")
                    ),
                };
                (says, Tone::Secondary)
            }
        };
        let link = Link::to("eve-logins", "Log In on Characters", |cx| {
            show_screen("EVE Logins", cx)
        });
        Some(
            column(size::S2)
                .pb(size::S4)
                .child(Note::new(says, tone))
                .child(div().flex().text_size(text::BODY).child(link))
                .into_any_element(),
        )
    }

    /// A checkbox for what happens to a character, with a line on it, and what
    /// it asks for once it's ticked.
    fn happening(
        &self,
        what: Happening,
        d: &Draft,
        off: bool,
        narrow: bool,
        list: fn(&mut Draft) -> &mut Vec<Happening>,
    ) -> Div {
        let of = &d.in_game().of;
        let check = self.ticks(what.label(), what, of, list).disabled(off);
        let says = match (what, d.kind()) {
            // An alert from before that has both sorts.
            (_, Some(Kind::Game)) if what.is_threat() => {
                Some("Has a place under In-Game Threat now. It still counts here.")
            }
            (Happening::AsteroidDepleted, _) => {
                Some("Has a place under While You Mine now. It still counts here.")
            }
            (Happening::Attacked, _) => {
                Some("Somebody shoots, jams or drains one of your characters.")
            }
            (Happening::Decloaked, _) => Some("Something came too close to a cloaked ship."),
            (Happening::InCombat, _) => Some("They shoot, or are shot at."),
            _ => None,
        };
        let ticked = of.contains(&what) && !off;
        let except = (ticked && what == Happening::Decloaked).then(|| {
            line("Except Decloaked By", narrow).child(filling(
                TextInput::new(&self.decloaked).placeholder("Stargate, Wreck"),
            ))
        });
        let over = (ticked && what == Happening::CombatOver)
            .then(|| line("Over After", narrow).child(filling(Dropdown::new(&self.over))));
        let has_more = says.is_some() || except.is_some() || over.is_some();
        let under = column(size::S4)
            .pl(size::S24)
            .pb(size::S8)
            .children(says.map(|says| Note::new(says, Tone::Secondary).dense()))
            .children(except)
            .children(over);
        let row = div().flex().flex_col().items_stretch();
        row.child(div().flex().child(check))
            .when(has_more, |row| row.child(under))
    }

    /// Whom one fights, where that's what it's about.
    fn by_whom(&self, d: &Draft, narrow: bool) -> Option<[AnyElement; 2]> {
        let game = d.in_game();
        if !game.of.iter().any(|h| h.is_combat()) {
            return None;
        }
        let rats = Note::new("Rats don't set it off.", Tone::Secondary).dense();
        let players = self
            .flag("Only by Players", game.only_players, |d, on| {
                d.both(|g| g.only_players = on)
            })
            .into_any_element();
        let players = column(Pixels::ZERO)
            .child(div().flex().child(players))
            .child(div().pl(size::S24).pb(size::S8).child(rats));
        let name = line("Only If Their Name Has", narrow).child(filling(
            TextInput::new(&self.opponent).placeholder("A part of a name, ship or ticker"),
        ));
        Some([players.into_any_element(), name.into_any_element()])
    }

    /// What an alert from before has that isn't to be picked there any more.
    fn had(d: &Draft, is_it: fn(Happening) -> bool) -> Vec<Happening> {
        let had = d.original.as_ref().and_then(|o| o.when.happens());
        let had = had.into_iter().flat_map(|game| game.of.iter().copied());
        had.filter(|h| is_it(*h)).collect()
    }

    /// Tackled has its notification in the place of this one's.
    fn beside_tackled(&self, had: &[Happening], cx: &App) -> Option<Note> {
        let on = self.shared.config(cx).alerts.is_tackled_on();
        (on && had.contains(&Happening::Scrambled)).then(|| {
            let says = "While Tackled shows a notification of the same, this alert shows none of \
                        its own. All else it does stays, and its sound plays instead of \
                        Tackled's.";
            Note::new(says, Tone::Secondary)
        })
    }

    fn game(&self, d: &Draft, narrow: bool, cx: &App) -> Vec<AnyElement> {
        let had = Self::had(d, |h| !Happening::WHILE_PLAYING.contains(&h));
        let all = Happening::WHILE_PLAYING.iter().chain(&had);
        let rows = all.map(|h| self.happening(*h, d, false, narrow, |d| &mut d.game.of));
        let what = Section::new("What Happens")
            .subtitle("Any one of these sets it off, for any of your characters.")
            .help(LOGS_HELP)
            .children(self.rows_start(d))
            .children(rows)
            .children(self.beside_tackled(&had, cx));
        let whom = self.by_whom(d, narrow);
        let whom = whom.map(|rows| Section::new("With Whom").children(rows).into_any_element());
        [what.into_any_element()].into_iter().chain(whom).collect()
    }

    /// A number of the draft, to type or to step.
    fn amount(&self, amount: Amount, on: bool) -> Div {
        let input = match amount {
            Amount::Percent => &self.percent,
            Amount::Every => &self.every,
        };
        let (state, typed) = (self.state.clone(), input.clone());
        let field = TextInput::new(input).accessibility_label(amount.label());
        let field = field.disabled(!on);
        let field = field.number(move |action, window, cx| {
            let mut now = 0;
            state.update(cx, |s, cx| {
                s.change(
                    |d| {
                        d.mining = std::mem::take(&mut d.mining).tidied();
                        let value = amount.of(d);
                        *value = match action {
                            StepAction::Increment => *value + 1,
                            StepAction::Decrement => value.saturating_sub(1),
                        };
                        d.mining = std::mem::take(&mut d.mining).tidied();
                        now = *amount.of(d);
                    },
                    cx,
                )
            });
            set_text(&typed, &now.to_string(), window, cx);
        });
        div().flex_none().w(size::NUMBER_FIELD).child(field)
    }

    fn mining(&self, d: &Draft, cx: &App) -> Vec<AnyElement> {
        let of = &d.mining.of;
        let tick = |label, what| self.ticks(label, what, of, |d| &mut d.mining.of);
        let beside = |check: Checkbox, amount, on, unit| {
            let row = div().flex().items_center().gap(size::S8).pb(size::S4);
            (row.child(check))
                .child(self.amount(amount, on))
                .child(words(unit))
        };
        let full = beside(
            tick("Hold Full to", MiningEvent::NearlyFull).accessibility_label("Hold Nearly Full"),
            Amount::Percent,
            of.contains(&MiningEvent::NearlyFull),
            "%",
        );
        let every = beside(
            tick("Every", MiningEvent::Every)
                .accessibility_label("Every So Many Minutes of Mining"),
            Amount::Every,
            of.contains(&MiningEvent::Every),
            "Minutes of Mining",
        );
        let reach = Reach::of(&self.shared.logins.read(cx).known, Use::Ship);
        let asks = of.contains(&MiningEvent::NearlyFull);
        let why = asks.then(|| lacks("hold", &reach)).flatten();
        let what = Section::new("What Happens")
            .subtitle("Any one of these sets it off, for any of your characters.")
            .help(LOGS_HELP)
            .children(self.rows_start(d))
            .child(full.child(HelpIcon::new("nearly-full-help", NEARLY_HELP)))
            .children(why.map(|why| div().pl(size::S24).pb(size::S8).child(why)))
            .child(every.child(HelpIcon::new("every-help", EVERY_HELP)))
            .child(tick(
                "Mining Crystal Destroyed",
                MiningEvent::CrystalDestroyed,
            ))
            .child(tick("Asteroid Depleted", MiningEvent::AsteroidDepleted));
        vec![what.into_any_element()]
    }

    fn sovereignty(&self, d: &Draft, narrow: bool) -> Vec<AnyElement> {
        let asks = &d.sovereignty;
        let tick =
            |what: TimerEvent| self.ticks(what.label(), what, &asks.of, |d| &mut d.sovereignty.of);
        let before = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .pb(size::S4)
            .child(tick(TimerEvent::BeforeStart))
            .child(amount(
                Dropdown::new(&self.before)
                    .accessibility_label("How Long Before the Start")
                    .disabled(!asks.of.contains(&TimerEvent::BeforeStart)),
            ));
        let few = Note::new("One side needs 2 command nodes or fewer.", Tone::Secondary).dense();
        let what = Section::new("What Happens")
            .subtitle("Any one of these sets it off.")
            .help(SOVEREIGNTY_HELP)
            .children(self.rows_start(d))
            .child(tick(TimerEvent::New))
            .child(before)
            .child(tick(TimerEvent::NearlyDecided))
            .child(div().pl(size::S24).pb(size::S4).child(few))
            .child(tick(TimerEvent::Over));
        let regions = asks.regions.iter().map(|region| {
            let (state, gone) = (self.state.clone(), region.clone());
            Button::new(
                SharedString::from(format!("region-{region}")),
                region.clone(),
            )
            .icon(crate::panel::kit::icons::REMOVE)
            .accessibility_label(format!("Remove {region}"))
            .on_click(move |_, _, cx| {
                let change = |d: &mut Draft| d.sovereignty.regions.retain(|r| *r != gone);
                state.update(cx, |s, cx| s.change(change, cx))
            })
        });
        let place = Section::new("Where")
            .child(line("Where", narrow).child(filling(Dropdown::new(&self.area))))
            .map(|s| match asks.area {
                Area::Near => s.children(self.near_rows(d, narrow)),
                Area::Regions => s.child(
                    line("Regions", narrow)
                        .child(filling(
                            Dropdown::new(&self.region).placeholder("Pick a region"),
                        ))
                        .children(regions),
                ),
                Area::OnTheMap | Area::Anywhere => s,
            });
        let who = Section::new("Who Defends").child(line("Alliances", narrow).child(filling(
            TextInput::new(&self.alliances).placeholder("Any, or names with commas between them"),
        )));
        vec![
            what.into_any_element(),
            place.into_any_element(),
            who.into_any_element(),
        ]
    }

    fn chat(&self, d: &Draft, narrow: bool) -> Vec<AnyElement> {
        let section = Section::new("Which Messages")
            .subtitle("All that you fill in has to fit.")
            .children(self.rows_start(d))
            .child(line("Channel", narrow).child(filling(Dropdown::new(&self.channel))))
            .child(
                line("Sender", narrow).child(filling(
                    TextInput::new(&self.sender)
                        .placeholder("A pilot's whole name, or empty for anyone"),
                )),
            )
            .child(line("Has One of", narrow).child(filling(
                TextInput::new(&self.words).placeholder("Words, with commas between them"),
            )));
        vec![section.into_any_element()]
    }

    /// What an alert for threats still needs, where it isn't in sight.
    fn cant_go_off(&self, d: &Draft, cx: &Context<Self>) -> Option<AnyElement> {
        if !d.is_new() {
            return None;
        }
        let blocked = local_scan::blocked();
        let why = model::cant_go_off(self.shared.config(cx), d.watches(), blocked)?;
        let can = blocked.is_none() && local_scan::can_pick();
        let state = self.state.clone();
        let set = Link::to("set-it", "Set It in Details", move |cx| {
            state.update(cx, |s, cx| s.change(Draft::back, cx));
        });
        let says = column(size::S4)
            .pb(size::S8)
            .child(Note::new(why, Tone::Negative))
            .when(can, |d| {
                d.child(div().flex().text_size(text::BODY).child(set))
            });
        Some(says.into_any_element())
    }

    fn does(&self, d: &Draft, narrow: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let sounds = self.sound_rows(d, narrow, window, cx);
        let groups = self.shared.config(cx).alerts.groups();
        let groups: Vec<String> = groups.into_iter().map(str::to_string).collect();
        let chosen = d.does().group.clone();
        let others = groups.into_iter().filter(|g| Some(g) != chosen.as_ref());
        let others = others.map(|name| {
            let label = SharedString::from(name.clone());
            let says = format!("Use Group {name}");
            Button::new(SharedString::from(format!("group-{name}")), label)
                .tip(says.clone())
                .accessibility_label(says)
                .on_click(cx.listener(move |this, _, window, cx| {
                    set_text(&this.group, &name, window, cx);
                    this.change(cx, |d| d.does_mut().group = Some(name.clone()));
                }))
        });
        let (state, trying) = (self.state.clone(), d.rule());
        // Where ours can't be shown, the desktop's is sent in its place.
        let on_desktop = trying.desktop || (trying.popup && Popups::supported(cx) == Some(false));
        // The others are about what's said, not who is still there.
        let silences = !d.watches().is_empty() && trying.repeat_secs > 0;
        let state_of = self.state.clone();
        let urgency = Radios::new("urgency", Urgency::ALL.map(|u| u.to_string()))
            .selected(Urgency::ALL.iter().position(|u| *u == trying.urgency))
            .on_select(move |i, _, cx| {
                state_of.update(cx, |s, cx| s.change(|d| d.set_urgency(Urgency::ALL[i]), cx))
            });
        let nothing = !trying.does_something();
        let try_it = Button::new("try", "Try It")
            .disabled(nothing)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.try_rule(&trying, cx)));
        Section::new("What to Do")
            .action(try_it)
            .children(self.cant_go_off(d, cx))
            .children(self.eve_cant_go_off(d, cx))
            .children(self.rows_start(d))
            .child(self.flag("Show a Notification", d.does().popup, |d, on| {
                d.does_mut().popup = on
            }))
            .children(self.names(d, cx))
            .child(
                self.flag("Send a Desktop Notification", d.does().desktop, |d, on| {
                    d.does_mut().desktop = on
                }),
            )
            .when(on_desktop, |s| {
                s.child(
                    line("Desktop Urgency", narrow)
                        .child(urgency)
                        .child(HelpIcon::new("urgency-help", URGENCY_HELP)),
                )
            })
            .children(sounds)
            .child(line("Don't Repeat For", narrow).child(filling(Dropdown::new(&self.pause))))
            .when(
                d.kind() == Some(Kind::Eve) && d.does().repeat_secs > 0,
                |s| {
                    let says = "For more of the same about the same thing, such as a structure. \
                         Anything else is told at once.";
                    s.child(Note::new(says, Tone::Secondary))
                },
            )
            .when(silences, |s| {
                let says = "Those who come meanwhile are only in the Intel window.";
                s.child(Note::new(says, Tone::Secondary))
            })
            .child(
                line("Group", narrow)
                    .child(filling(
                        TextInput::new(&self.group).placeholder("None, or a name"),
                    ))
                    .children(others),
            )
            .child(Note::new(
                "The alerts of a group are switched on and off together.",
                Tone::Secondary,
            ))
            .into_any_element()
    }
}

pub fn icon(kind: Kind) -> Icon {
    Icon::from(match kind {
        Kind::Watchers => return icons::website(),
        Kind::Intel => icons::INTEL,
        Kind::Game => icons::PILOT,
        Kind::Chat => icons::REPORTS,
        Kind::Threat => icons::THREATS,
        Kind::Eve => icons::EVE,
        Kind::Mining => icons::MINING,
        Kind::Sovereignty => icons::CONTESTED,
    })
}

/// The kinds of alerts, to pick what the new one is.
pub fn kinds(
    state: &Entity<Alerts>,
    picked: Option<Kind>,
    focus: Option<&[FocusHandle; Kind::ALL.len()]>,
) -> [AnyElement; Kind::ALL.len()] {
    let mut i = 0;
    Kind::ALL.map(|kind| {
        let state = state.clone();
        let choice = WideChoice::new(("kind", i), icon(kind), kind.label(), kind.says())
            .picked(picked == Some(kind))
            .when_some(focus, |choice, focus| choice.focus(&focus[i]))
            .on_pick(move |_, cx| state.update(cx, |s, cx| s.pick(kind, cx)));
        i += 1;
        // 8 px apart, and room for the focus ring of one that's scrolled to.
        let apart = div().flex_none().py(size::S4).child(choice);
        apart.into_any_element()
    })
}

/// Tick or untick the watcher `name` among `all`; none ticked is all of
/// them. The last one stays: an alert about none would never go off.
fn pick_watcher(chosen: &mut Vec<String>, all: &[String], name: &str, on: bool) {
    let mut picked: Vec<String> = match chosen.is_empty() {
        true => all.to_vec(),
        false => chosen.clone(),
    };
    picked.retain(|n| !n.eq_ignore_ascii_case(name));
    if on {
        picked.push(name.to_string());
    }
    if picked.is_empty() {
        return;
    }
    let every = all
        .iter()
        .all(|a| picked.iter().any(|p| p.eq_ignore_ascii_case(a)));
    *chosen = match every {
        true => Vec::new(),
        false => all.iter().filter(|a| picked.contains(a)).cloned().collect(),
    };
}

/// What alerts about intel watchers lack, if they do.
pub fn needs_watchers(shared: &Shared, cx: &App) -> Option<AnyElement> {
    if !shared.config(cx).intel.sources.is_empty() {
        return None;
    }
    let set_up = Button::new("set-up-watchers", "Set Up Intel Watchers")
        .on_click(|_, _, cx| show_screen("Intel Sources", cx));
    let note = "No intel watcher is set up yet.";
    let says = column(size::S8)
        .items_start()
        .child(Note::new(note, Tone::Negative))
        .child(set_up);
    Some(says.into_any_element())
}

/// What alerts about intel lack, if they do.
pub fn needs_channels(shared: &Shared, cx: &App) -> Option<AnyElement> {
    if !shared.config(cx).intel.channels.is_empty() {
        return None;
    }
    let choose = Button::new("choose", "Choose Intel Channels")
        .on_click(|_, _, cx| show_screen("Intel Sources", cx));
    let note = "Alerts about intel need the chat channels where it's reported.";
    let says = column(size::S8)
        .items_start()
        .child(Note::new(note, Tone::Negative))
        .child(choose);
    Some(says.into_any_element())
}

/// What the alert is, as it's written now. The steps of a new one say it
/// as far as it goes. In `lines` at most: it can name any number of pilots.
fn sentence(d: &Draft, t: &Tokens, lines: Option<usize>) -> Div {
    let rule = d.rule();
    let when = match d.is_tackled() {
        true => Tackled::default().sentence().to_string(),
        false => rule.when.sentence(),
    };
    let does = !d.is_new() || d.step() == Step::Does;
    column(size::S2)
        .child(
            div()
                .text_size(text::BODY)
                .text_color(color(t.text_strong))
                .when_some(lines, |says, lines| says.line_clamp(lines).text_ellipsis())
                .child(when),
        )
        .when(does, |says| {
            says.child(
                div()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(rule.then()),
            )
        })
}

/// A row of the form, its label above where there's no room beside.
pub fn line(label: &'static str, narrow: bool) -> FormRow {
    let row = FormRow::new(label);
    if narrow {
        row.stacked()
    } else {
        row
    }
}

pub fn filling(control: impl IntoElement) -> Div {
    div().flex_1().min_w(size::FIELD_MIN).child(control)
}

fn amount(control: impl IntoElement) -> Div {
    div().flex_none().w(size::FIELD_MIN).child(control)
}

fn words(words: &'static str) -> Div {
    div().text_size(text::DETAIL).child(words)
}

/// Checkboxes next to each other, as many as fit.
fn several(boxes: impl IntoIterator<Item = AnyElement>) -> Div {
    let boxes = boxes
        .into_iter()
        .map(|b| div().w(size::LABEL_COLUMN).child(b));
    div().flex().flex_wrap().pb(size::S4).children(boxes)
}

/// `choices` with the one that's set, even if it isn't among them.
fn with(choices: &[u32], set: u32) -> Vec<u32> {
    let mut all = choices.to_vec();
    if !all.contains(&set) {
        all.push(set);
        all.sort_unstable();
    }
    all
}

fn jumps(set: u32) -> Vec<Choice<u32>> {
    let label = |n: u32| {
        if n == 1 {
            "1 Jump".into()
        } else {
            format!("{n} Jumps")
        }
    };
    with(&JUMPS, set)
        .into_iter()
        .map(|n| Choice::new(n, label(n)))
        .collect()
}

pub fn durations(choices: &[u32], set: u32) -> Vec<Choice<u32>> {
    let label = |secs: u32| match secs {
        0 => "Alert Each Time".to_string(),
        secs => {
            let words = duration(secs);
            // "5 minutes" in Title Case.
            let (n, unit) = words.split_once(' ').unwrap_or((&words, ""));
            let (first, rest) = unit.split_at(unit.len().min(1));
            format!("{n} {}{rest}", first.to_uppercase())
        }
    };
    let all = with(choices, set).into_iter();
    all.map(|secs| Choice::new(secs, label(secs))).collect()
}

/// Over an alert's page: all of its kind are off.
pub fn kind_off(kind: Kind, shared: &Shared, cx: &App) -> Option<AnyElement> {
    let says = format!("{} is off: this alert does nothing for now.", kind.label());
    // In line with what's under the bars.
    let note = div().px(size::S8).child(Note::new(says, Tone::Negative));
    let is_on = shared.config(cx).alerts.is_kind_on(kind);
    (!is_on).then(|| note.into_any_element())
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let Some(d) = self.draft(cx).cloned() else {
            return div();
        };
        self.enter(&d, window, cx);
        let narrow = is_narrow(window);
        let (new, step) = (d.is_new(), d.step());
        // Then the sentence goes with the rest, for some of it to be in sight.
        let short = window.viewport_size().height < size::SHORT;
        let says = (!new || step > Step::Kind) && !d.is_open();
        let parts = match step {
            _ if !new => {
                let mut parts = self.details(&d, narrow, window, cx);
                parts.push(self.does(&d, narrow, window, cx));
                parts
            }
            Step::Kind => {
                let pick = div().pb(size::S8).child(Note::new(PICK, Tone::Secondary));
                let kinds = kinds(&self.state, d.kind(), Some(&self.kinds));
                std::iter::once(pick.into_any_element())
                    .chain(kinds)
                    .collect()
            }
            Step::Details => self.details(&d, narrow, window, cx),
            Step::Does => vec![self.does(&d, narrow, window, cx)],
        };
        let kind = d.kind().filter(|_| step > Step::Kind || !new);
        let quiet = kind.and_then(|kind| kind_off(kind, &self.shared, cx));
        let is_quiet = quiet.is_some();
        let parts = quiet.into_iter().chain(parts);
        let parts = parts.map(|part| div().flex_none().child(part));
        let form = div()
            .id("form")
            .size_full()
            .flex()
            .flex_col()
            .when(says || is_quiet, |form| form.gap(size::SECTION_GAP))
            .p(size::S16)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(parts)
            .when(short && says, |form| {
                form.child(sentence(&d, &t, None).flex_none())
            });
        let rule_off = || div().flex_none().h(size::LINE).bg(color(t.divider));
        div()
            .track_focus(&self.root)
            .flex()
            .flex_col()
            .size_full()
            .capture_any_mouse_down(cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                if this.fresh && ev.button == MouseButton::Left && ev.click_count > 1 {
                    cx.stop_propagation();
                } else {
                    this.fresh = false;
                }
            }))
            .capture_key_up(cx.listener(|this, _, _, _| this.held = false))
            .child(self.head(&d, &t))
            .child(rule_off())
            .child(
                div()
                    .track_focus(&self.top)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(form)
                    .vertical_scrollbar(&self.scroll),
            )
            .child(rule_off())
            .when(!short && says, |form| {
                let says = sentence(&d, &t, Some(3))
                    .flex_none()
                    .px(size::S24)
                    .pt(size::S12);
                form.child(says.bg(color(t.surface_header)))
            })
            .child(self.foot(&d, room(window) < size::NOTE_BESIDE, &t, cx))
    }
}

impl Editor {
    /// Over the form: the steps of a new one, or what kind one is that's
    /// changed.
    fn head(&self, d: &Draft, t: &Tokens) -> Div {
        let head = row().flex_none().px(size::S16).py(size::S4);
        if let Some(kind) = d.kind().filter(|_| !d.is_new()) {
            return head
                .gap(size::S8)
                .px(size::S24)
                .h(size::WINDOW_HEADER)
                .text_size(text::HEADER)
                .text_color(color(t.text_strong))
                .child(Icon::new(icon(kind)).size(size::ICON_BARE))
                .child(kind.label());
        }
        let state = self.state.clone();
        let labels = Step::ALL.iter().enumerate();
        let labels = labels.map(|(i, step)| format!("{} {}", i + 1, step.label()));
        let shown = Step::ALL.iter().position(|s| *s == d.step());
        let reached = Step::ALL.iter().filter(|s| d.reaches(**s)).count();
        head.child(
            Tabs::new("steps", labels)
                .selected(shown.unwrap_or(0))
                .disabled_from(reached)
                .on_select(move |i, _, cx| {
                    state.update(cx, |s, cx| s.change(|d| d.go_to(Step::ALL[i]), cx))
                }),
        )
    }

    /// Under it: what's missing, and the buttons.
    fn foot(&self, d: &Draft, note_over: bool, t: &Tokens, cx: &Context<Self>) -> Div {
        let (new, step) = (d.is_new(), d.step());
        let act = |act: fn(&mut Alerts, &mut Context<Alerts>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, act)
        };
        let missing = match (new, step) {
            (true, Step::Details) => d.lacks(step),
            _ => d.problem(),
        };
        let go_on = match (new, step) {
            (false, _) => Some("Save"),
            // Picking one goes on.
            (true, Step::Kind) => None,
            (true, Step::Details) => Some("Continue"),
            (true, Step::Does) => Some("Add Alert"),
        };
        let mut buttons = ButtonRow::new().button(
            Button::new("cancel", "Cancel")
                .tall()
                .on_click(act(Alerts::close)),
        );
        if new && step > Step::Kind {
            let back = Button::new("back", "Back").tall();
            buttons = buttons.button(back.on_click(act(|s, cx| s.change(Draft::back, cx))));
        }
        if let Some(label) = go_on {
            let go_on = Button::new("go-on", label).tall().primary();
            buttons = buttons.button(
                go_on
                    .tip("Ctrl+Enter")
                    .disabled(missing.is_some())
                    .on_click(act(|s, cx| s.go_on(cx))),
            );
        }
        let trouble = self.state.read(cx).trouble.clone();
        let note = match (trouble, missing.filter(|_| go_on.is_some())) {
            (Some(trouble), _) => Some(Note::new(trouble, Tone::Negative)),
            (None, Some(missing)) => Some(Note::new(missing, Tone::Secondary)),
            (None, None) => None,
        };
        let foot = div()
            .flex()
            .flex_none()
            .pl(size::S24)
            .pr(size::S12)
            .py(size::S8)
            .bg(color(t.surface_header));
        let buttons = div().flex_none().child(buttons);
        if !note_over {
            let note = div().flex_1().min_w_0().children(note);
            return foot
                .items_center()
                .gap(size::S12)
                .child(note)
                .child(buttons);
        }
        // Over the buttons, its line kept when there's none: it comes and
        // goes while one types.
        let line = div().min_h(size::S24).children(note);
        foot.flex_col()
            .gap(size::S4)
            .when(go_on.is_some(), |foot| foot.child(line))
            .child(buttons.self_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticking_watchers() {
        let all: Vec<String> = ["Tower", "Eye", "Spire"].map(String::from).into();
        let mut chosen = Vec::new();
        let mut tick = |name: &str, on: bool| {
            pick_watcher(&mut chosen, &all, name, on);
            chosen.clone()
        };
        // None is all of them.
        assert_eq!(tick("eye", false), ["Tower", "Spire"]);
        assert_eq!(tick("Tower", false), ["Spire"]);
        // The last one stays.
        assert_eq!(tick("Spire", false), ["Spire"]);
        assert_eq!(tick("Eye", true), ["Eye", "Spire"]);
        assert!(tick("Tower", true).is_empty());
    }
}
