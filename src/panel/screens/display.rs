//! The Display screen, in three pages. Previews: how Dopamisk shows the running
//! clients (preview windows or the client list, on which monitor), where each
//! preview is and the cycle order (`canvas`), and the previews' options, size,
//! opacity and frame rate. Dock, Tray, Startup: what opens Dopamisk's
//! windows, and what it does when it starts.
//! Theme (`theme`): their colours.
//!
//! Each change goes to the running previews at once, through the shared
//! `LiveSettings`, and to config.toml through the store.
//! [`Display`] (the state) holds what the preview manager publishes (the monitors, the most frames per second) and looks for
//! changes to it while the screen is seen. [`DisplayView`] holds the
//! sliders, their number inputs and the monitor dropdown.

use std::ops::RangeInclusive;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, Focusable, IntoElement, Render,
    SharedString, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_kit_assets::IconName;

mod canvas;
mod layout;
mod theme;

use super::logins::lacks;
use super::source_form::scrolling;
use super::{Screen, Shared};
use crate::config::{Config, DisplayMode, DockSide, OutputChoice, MIN_PREVIEW_FPS};
use crate::eve_login::{Reach, Use};
use crate::theme::{hex, parse_hex, Rgb, COMMANDER, COMMANDERS};
use canvas::Canvas;
use layout::Layout;
use theme::ThemePage;

use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{
    column, columns, icons, row, set_text, Button, Checkbox, Choices, Colors, Dropdown, FormRow,
    HelpIcon, InputEvent, InputState, Note, Radios, Section, SelectItem, Slider, SliderEvent,
    SliderState, StepAction, Tabs, TextInput, Tip as _, Tone,
};
use crate::panel::layer;
use crate::panel::theme::{color, size, text, tokens};

/// How often the screen looks at what the preview manager publishes,
/// while it's seen: the monitors and the frame rate's maximum come once
/// the previews are up.
const POLL: Duration = Duration::from_secs(1);

/// The display modes, in the order of their radio buttons.
const MODES: [DisplayMode; 2] = [DisplayMode::Previews, DisplayMode::List];

/// Where the dock can be, in the order of its radio buttons.
const SIDES: [DockSide; 3] = [DockSide::Off, DockSide::Left, DockSide::Right];

/// Its pages, and what links call them.
const PAGES: [&str; 3] = ["Previews", "Dock, Tray, Startup", "Theme"];

/// What the preview manager publishes in the live settings for the
/// panel: empty or `None` where it doesn't apply (the panel then hides
/// the monitor dropdown or the Rate row).
#[derive(Clone, Default, PartialEq)]
struct Published {
    outputs: Vec<OutputChoice>,
    fps_max: Option<u32>,
    fps_override: Option<u32>,
}

pub struct Display {
    shared: Shared,
    /// The one shown, an index in [`PAGES`].
    page: usize,
    layout: Entity<Layout>,
    /// Width over height, kept while "Constrain aspect ratio" is on: the
    /// Size slider sets the width and the height follows.
    aspect: f64,
    published: Published,
    visible: bool,
    polling: bool,
    /// Why the last Restack EVE Windows failed, if it did.
    restack_error: Option<String>,
}

impl Display {
    fn show(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page;
        self.show_layout(cx);
        cx.notify();
    }

    /// Tell the layout whether it's seen.
    fn show_layout(&self, cx: &mut Context<Self>) {
        let seen = self.visible && self.page == 0;
        self.layout.update(cx, |l, cx| l.shown(seen, cx));
    }

    fn set_mode(&mut self, mode: DisplayMode, cx: &mut Context<Self>) {
        self.shared.live(|l| l.display_mode = mode);
        self.shared.edit(cx, move |c| c.display_mode = mode);
    }

    fn set_output(&mut self, output: Option<String>, cx: &mut Context<Self>) {
        let live = output.clone();
        self.shared.live(|l| l.preview_output = live);
        self.shared
            .edit(cx, move |c| c.preview_output = output.clone());
    }

    fn set_dock_side(&mut self, side: DockSide, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.dock.side = side);
    }

    fn set_dock_monitor(&mut self, monitor: Option<String>, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| c.dock.monitor = monitor.clone());
    }

    fn set_dock_reserve(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.dock.reserve = on);
    }

    fn set_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.live(|l| l.positions_locked = on);
        self.shared.edit(cx, move |c| c.positions_locked = on);
    }

    /// Ask the daemon to stack the EVE windows, off the UI thread, and
    /// say why if it couldn't.
    fn restack(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async {
            crate::daemon::send_command("stack").map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let error = task.await.err();
            let _ = this.update(cx, |s, cx| {
                s.restack_error = error;
                cx.notify();
            });
        })
        .detach();
    }

    fn set_show_previews(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.live(|l| l.show_previews = on);
        crate::tray::refresh();
        self.shared.edit(cx, move |c| c.show_previews = on);
    }

    fn set_hide_active(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.live(|l| l.hide_active_preview = on);
        self.shared.edit(cx, move |c| c.hide_active_preview = on);
    }

    fn set_mark_commanders(&mut self, on: bool, cx: &mut Context<Self>) {
        let ink = self.shared.config(cx).commander_color();
        self.shared.live(|l| l.commander_color = on.then_some(ink));
        self.shared.edit(cx, move |c| c.mark_fleet_commanders = on);
    }

    fn set_commander_color(&mut self, ink: Rgb, cx: &mut Context<Self>) {
        let on = self.shared.config(cx).mark_fleet_commanders;
        self.shared.live(|l| l.commander_color = on.then_some(ink));
        self.shared.edit(cx, move |c| c.set_commander_color(ink));
    }

    fn set_hide_unfocused(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared
            .live(|l| l.hide_previews_unless_eve_focused = on);
        self.shared
            .edit(cx, move |c| c.hide_previews_unless_eve_focused = on);
    }

    fn set_constrain(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            // Lock onto the shape the previews have now.
            let c = self.shared.config(cx);
            self.aspect = aspect_ratio_of(c.preview_width, c.preview_height);
        }
        self.shared.edit(cx, move |c| c.constrain_aspect = on);
    }

    fn set_close_to_tray(&mut self, on: bool, cx: &mut Context<Self>) {
        // The panel shows or removes the tray icon when the config changes.
        self.shared.edit(cx, move |c| c.close_to_tray = on);
    }

    fn set_reopen_windows(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.reopen_windows = on);
    }

    fn set_start_in_tray(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.start_in_tray = on);
    }

    fn set_check_for_new_versions(&mut self, on: bool, cx: &mut Context<Self>) {
        // The panel's tick starts a check, or forgets what was found.
        self.shared.edit(cx, move |c| c.check_for_new_versions = on);
    }

    /// The values `field` can take now.
    fn range(&self, field: Field, cx: &App) -> RangeInclusive<u32> {
        let fps_max = self
            .published
            .fps_max
            .unwrap_or(self.shared.config(cx).preview_fps);
        field.range(fps_max)
    }

    /// Set `field` to `value` (clamped to its range), on the previews now
    /// and in the config. With the aspect ratio constrained, the width is
    /// the Size slider: the height follows.
    fn set_field(&mut self, field: Field, value: u32, cx: &mut Context<Self>) {
        let c = self.shared.config(cx);
        let from = (c.preview_width, c.preview_height);
        let range = self.range(field, cx);
        let v = value.clamp(*range.start(), *range.end());
        match field {
            Field::Width if self.shared.config(cx).constrain_aspect => {
                let (w, h) = constrain_dimensions(v, self.aspect);
                self.shared.live(|l| {
                    l.preview_width = w;
                    l.preview_height = h;
                });
                self.shared.edit(cx, move |c| {
                    c.preview_width = w;
                    c.preview_height = h;
                });
            }
            Field::Width => {
                self.shared.live(|l| l.preview_width = v);
                self.shared.edit(cx, move |c| c.preview_width = v);
            }
            Field::Height => {
                self.shared.live(|l| l.preview_height = v);
                self.shared.edit(cx, move |c| c.preview_height = v);
            }
            Field::Opacity => {
                self.shared.live(|l| l.preview_opacity = v);
                self.shared.edit(cx, move |c| c.preview_opacity = v);
            }
            Field::Fps => {
                self.shared.live(|l| l.preview_fps = v);
                self.shared.edit(cx, move |c| c.preview_fps = v);
            }
        }
        if matches!(field, Field::Width | Field::Height) {
            // Those side by side stay so.
            self.layout.update(cx, |l, cx| l.resized(from, cx));
        }
    }

    /// One step up or down, from a number input's spinner or arrow keys.
    fn step(&mut self, field: Field, action: StepAction, cx: &mut Context<Self>) {
        let current = field.value(self.shared.config(cx));
        let next = match action {
            StepAction::Increment => current.saturating_add(1),
            StepAction::Decrement => current.saturating_sub(1),
        };
        self.set_field(field, next, cx);
    }

    /// Take in what the preview manager publishes, if it changed.
    fn read_published(&mut self, cx: &mut Context<Self>) {
        let Ok(now) = self.shared.live.lock().map(|l| Published {
            outputs: l.outputs.clone(),
            fps_max: l.preview_fps_max,
            fps_override: l.preview_fps_override,
        }) else {
            return;
        };
        if now != self.published {
            self.published = now;
            cx.notify();
        }
    }

    /// Look at the live settings every second while the screen is seen.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling || !self.visible {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let go_on = this.update(cx, |s, cx| {
                if !s.visible {
                    s.polling = false;
                    return false;
                }
                s.read_published(cx);
                s.shared.logins.update(cx, |l, cx| l.sync(cx));
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        })
        .detach();
    }
}

impl Screen for Display {
    const TITLE: &'static str = "Display";
    const ICON: IconName = icons::DISPLAY;
    const FILLS: bool = true;
    type View = DisplayView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let layout = cx.new(|cx| Layout::new(shared, cx));
        let c = shared.config(cx);
        let mut display = Display {
            page: 0,
            layout,
            shared: shared.clone(),
            aspect: aspect_ratio_of(c.preview_width, c.preview_height),
            published: Published::default(),
            visible: false,
            polling: false,
            restack_error: None,
        };
        display.read_published(cx);
        display
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<DisplayView>,
    ) -> DisplayView {
        DisplayView::new(state, shared, window, cx)
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.read_published(cx);
            self.poll(cx);
            // Who can be marked.
            self.shared.logins.update(cx, |l, cx| l.look(cx));
        }
        self.show_layout(cx);
    }

    fn has_page(title: &str) -> bool {
        PAGES.contains(&title)
    }

    fn show_page(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(page) = PAGES.iter().position(|p| *p == title) {
            self.show(page, cx);
        }
    }

    fn place(&self, _: &App) -> Place {
        Place::new(self.page)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(&page) = to.get::<usize>() else {
            return Arrival::Gone;
        };
        self.show(page, cx);
        Arrival::There
    }
}

/// What follows a field's unit.
#[derive(Clone, Copy)]
enum Help {
    /// A `?` with this explanation.
    Text(&'static str),
    /// The room of one, so the inputs line up with a row that has it.
    Room,
}

/// A value with a slider and a number input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    /// The Size slider too, while the aspect ratio is constrained.
    Width,
    Height,
    Opacity,
    /// Only where the preview manager publishes a maximum.
    Fps,
}

const FIELDS: [Field; 4] = [Field::Width, Field::Height, Field::Opacity, Field::Fps];

impl Field {
    /// `fps_max` is the most the frame rate can be: the fastest
    /// monitor's refresh rate, or the setting while that isn't known.
    fn range(self, fps_max: u32) -> RangeInclusive<u32> {
        match self {
            Field::Width => 120..=800,
            Field::Height => 80..=600,
            Field::Opacity => 10..=100,
            Field::Fps => MIN_PREVIEW_FPS..=fps_max.max(MIN_PREVIEW_FPS),
        }
    }

    fn value(self, c: &Config) -> u32 {
        match self {
            Field::Width => c.preview_width,
            Field::Height => c.preview_height,
            Field::Opacity => c.preview_opacity,
            Field::Fps => c.preview_fps,
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Field::Width | Field::Height => "px",
            Field::Opacity => "%",
            Field::Fps => "fps",
        }
    }
}

/// A number typed in a field: digits only, surrounding spaces aside.
pub(super) fn parse_number(text: &str) -> Option<u32> {
    let t = text.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// Width over height, the default preview's shape for a zero side
/// (only a hand-edited config has one), never NaN or infinite.
fn aspect_ratio_of(width: u32, height: u32) -> f64 {
    if width == 0 || height == 0 {
        return 320.0 / 180.0;
    }
    width as f64 / height as f64
}

/// The width and height for `target_width` at `ratio`, both within
/// their ranges. When the height would fall outside its range, it sets
/// the size and the width follows, so the shape holds at the ends.
fn constrain_dimensions(target_width: u32, ratio: f64) -> (u32, u32) {
    let (w_range, h_range) = (Field::Width.range(0), Field::Height.range(0));
    let (w_min, w_max) = (*w_range.start(), *w_range.end());
    let (h_min, h_max) = (*h_range.start(), *h_range.end());
    let width = target_width.clamp(w_min, w_max);
    let height = (width as f64 / ratio).round() as u32;
    let from_height = |h: u32| (((h as f64) * ratio).round() as u32).clamp(w_min, w_max);
    if height < h_min {
        (from_height(h_min), h_min)
    } else if height > h_max {
        (from_height(h_max), h_max)
    } else {
        (width, height)
    }
}

/// A choice in a monitor dropdown: a monitor by its connector name, or
/// Auto (`None`) for the previews.
#[derive(Clone, PartialEq)]
struct Monitor {
    name: Option<String>,
    label: String,
}

impl SelectItem for Monitor {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.label.clone().into()
    }

    fn value(&self) -> &Option<String> {
        &self.name
    }
}

/// The previews' choices: Auto, and the monitors.
fn preview_monitors(outputs: &[OutputChoice], configured: Option<&str>) -> Vec<Monitor> {
    let mut list = vec![Monitor {
        name: None,
        label: "Auto (EVE Client's Monitor)".into(),
    }];
    list.extend(monitors(outputs, configured));
    list
}

/// The monitors connected, and the one in the config if it isn't: kept as
/// a choice so the setting isn't changed behind the user's back.
fn monitors(outputs: &[OutputChoice], configured: Option<&str>) -> Vec<Monitor> {
    let monitor = |o: &OutputChoice| Monitor {
        name: Some(o.name.clone()),
        label: o.label.clone(),
    };
    let mut list: Vec<_> = outputs.iter().map(monitor).collect();
    if let Some(name) = configured {
        if !outputs.iter().any(|o| o.name == name) {
            list.push(Monitor {
                name: Some(name.to_string()),
                label: format!("{name} (Not Connected)"),
            });
        }
    }
    list
}

/// A field's slider and number input.
struct FieldWidgets {
    field: Field,
    slider: Entity<SliderState>,
    input: Entity<InputState>,
}

pub struct DisplayView {
    state: Entity<Display>,
    shared: Shared,
    monitor: Choices<Monitor>,
    dock_monitor: Choices<Monitor>,
    fields: Vec<FieldWidgets>,
    /// The commanders' colour, as text.
    ink: Entity<InputState>,
    canvas: Entity<Canvas>,
    theme: Entity<ThemePage>,
    _subs: Vec<Subscription>,
}

impl DisplayView {
    fn new(
        state: Entity<Display>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (monitor, pick) = Choices::new(window, cx, |this: &mut Self, name, _, cx| {
            this.state.update(cx, |s, cx| s.set_output(name, cx))
        });
        let (dock_monitor, pick_dock) = Choices::new(window, cx, |this: &mut Self, name, _, cx| {
            this.state.update(cx, |s, cx| s.set_dock_monitor(name, cx))
        });
        let mut subs = vec![
            pick,
            pick_dock,
            // The monitors the dock can be on.
            cx.observe_in(&layer::screens(cx), window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            // Config → widgets: this screen's edits, another screen's,
            // the daemon's, a hand edit of config.toml.
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            // The monitors and the frame rate's maximum, once published.
            cx.observe_in(&state, window, |this, _, window, cx| this.show(window, cx)),
            // The tray icon's error.
            cx.observe(&shared.status, |_, _, cx| cx.notify()),
        ];
        let mut fields = Vec::new();
        for field in FIELDS {
            let range = state.read(cx).range(field, cx);
            let value = field.value(shared.config(cx));
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(*range.start() as f32)
                    .max(*range.end() as f32)
                    .step(1.)
                    .default_value(value as f32)
            });
            let input = cx.new(|cx| InputState::new(window, cx));
            // Widgets → state: a drag goes to the previews as it moves.
            subs.push(
                cx.subscribe_in(&slider, window, move |this, _, ev: &SliderEvent, _, cx| {
                    if let SliderEvent::Change(v) = ev {
                        let v = v.end().round().max(0.) as u32;
                        this.state.update(cx, |s, cx| s.set_field(field, v, cx));
                    }
                }),
            );
            subs.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                        if let Some(v) = parse_number(&input.read(cx).value()) {
                            this.state.update(cx, |s, cx| s.set_field(field, v, cx));
                        }
                        // The value kept (clamped), or the old one.
                        this.show_number(field, input, window, cx);
                    }
                },
            ));
            fields.push(FieldWidgets {
                field,
                slider,
                input,
            });
        }
        let ink = cx.new(|cx| InputState::new(window, cx));
        subs.push(
            cx.subscribe_in(&ink, window, |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    if let Some(ink) = parse_hex(&input.read(cx).value()) {
                        this.state
                            .update(cx, |s, cx| s.set_commander_color(ink, cx));
                    }
                    // The one kept, or the old one.
                    let ink = hex(this.shared.config(cx).commander_color());
                    set_text(input, &ink, window, cx);
                }
            }),
        );
        // Who has to log in again.
        subs.push(cx.observe(&shared.logins, |_, _, cx| cx.notify()));
        let layout = state.read(cx).layout.clone();
        let canvas = cx.new(|cx| Canvas::new(&layout, shared, window, cx));
        let theme = cx.new(|cx| ThemePage::new(shared, window, cx));
        let mut view = DisplayView {
            canvas,
            theme,
            state,
            shared: shared.clone(),
            monitor,
            dock_monitor,
            fields,
            ink,
            _subs: subs,
        };
        view.show(window, cx);
        view
    }

    fn show_number(
        &self,
        field: Field,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let v = field.value(self.shared.config(cx)).to_string();
        set_text(input, &v, window, cx);
    }

    /// Bring the widgets in line with the config and with what the
    /// preview manager published, touching each only where it differs.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let config = self.shared.config(cx).clone();
        for f in &self.fields {
            let range = state.read(cx).range(f.field, cx);
            let (lo, hi) = (*range.start() as f32, *range.end() as f32);
            let value = f.field.value(&config);
            f.slider.update(cx, |s, cx| {
                if s.min_value() != lo {
                    s.set_min(lo, window, cx);
                }
                if s.max_value() != hi {
                    s.set_max(hi, window, cx);
                }
                if s.value().end().round() as u32 != value {
                    s.set_value(value as f32, window, cx);
                }
            });
            // Not while it's being typed in: it's read on Enter or blur.
            if !f.input.read(cx).focus_handle(cx).is_focused(window) {
                self.show_number(f.field, &f.input, window, cx);
            }
        }
        if !self.ink.read(cx).focus_handle(cx).is_focused(window) {
            set_text(&self.ink, &hex(config.commander_color()), window, cx);
        }
        let outputs = state.read(cx).published.outputs.clone();
        let configured = config.preview_output.clone();
        self.monitor.set(
            preview_monitors(&outputs, configured.as_deref()),
            Some(&configured),
            window,
            cx,
        );
        let screens = layer::screens(cx).read(cx);
        let choices = monitors(screens.choices(), config.dock.monitor.as_deref());
        // None chosen: the one it's on.
        let chosen =
            (config.dock.monitor.clone()).or_else(|| screens.pick(None).map(|s| s.name.clone()));
        self.dock_monitor.set(choices, Some(&chosen), window, cx);
        cx.notify();
    }

    fn widgets(&self, field: Field) -> &FieldWidgets {
        self.fields
            .iter()
            .find(|f| f.field == field)
            .expect("a widget for every field")
    }
}

/// Drawing: reads the state and the config, builds kit widgets. Nothing
/// here changes state; widgets call `Display`'s methods.
impl DisplayView {
    /// A checkbox calling `set` on the state with its new value.
    fn checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        set: fn(&mut Display, bool, &mut Context<Display>),
    ) -> Checkbox {
        let state = self.state.clone();
        Checkbox::new(id)
            .label(label)
            .checked(on)
            .on_change(move |v, _, cx| state.update(cx, |s, cx| set(s, v, cx)))
    }

    /// A checkbox with a `?` after it.
    fn with_help(checkbox: Checkbox, id: &'static str, help: &'static str) -> AnyElement {
        row()
            .child(checkbox)
            .child(HelpIcon::new(id, help))
            .into_any_element()
    }

    /// A form row with a field's slider, its number input and its unit.
    fn field_row(
        &self,
        label: &'static str,
        field: Field,
        help: Option<Help>,
        beside: bool,
        window: &Window,
        cx: &App,
    ) -> FormRow {
        let t = tokens(window, cx);
        let w = self.widgets(field);
        let state = self.state.clone();
        let input = w.input.clone();
        let number = TextInput::new(&w.input).number(move |action, window, cx| {
            state.update(cx, |s, cx| s.step(field, action, cx));
            let v = field.value(state.read(cx).shared.config(cx)).to_string();
            set_text(&input, &v, window, cx);
        });
        let form = FormRow::new(label);
        // Too narrow for the labels too, beside the layout.
        let form = if beside { form.stacked() } else { form };
        form.child(
            div()
                .flex_1()
                .min_w(size::NUMBER_FIELD)
                .flex()
                .child(Slider::new(&w.slider, label)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(div().w(size::NUMBER_FIELD).child(number))
                // A column of its own, so the inputs line up.
                .child(
                    div()
                        .w(size::S24)
                        .text_size(text::BODY)
                        .text_color(color(t.text_secondary))
                        .child(field.unit()),
                )
                // A `?`, or its room when another row has one, so the
                // inputs line up.
                .map(|d| match help {
                    Some(Help::Text(h)) => {
                        d.child(HelpIcon::new(("display-field-help", field as usize), h))
                    }
                    Some(Help::Room) => d.child(div().flex_none().w(size::ICON)),
                    None => d,
                }),
        )
    }

    fn mode_section(&self, config: &Config, cx: &App) -> Section {
        let state = self.state.clone();
        let mode = MODES.iter().position(|m| *m == config.display_mode);
        let mut sec = Section::new("Display Mode")
            .subtitle("How Dopamisk shows your running clients on screen.")
            .help(
                "Previews mirror each client live; the client list is a compact \
                 always-on-top window of names.",
            )
            .child(
                FormRow::new("Mode")
                    .child(
                        Radios::new("display-mode", ["Previews", "Client List"])
                            .selected(mode)
                            .on_select(move |i, _, cx| {
                                state.update(cx, |s, cx| s.set_mode(MODES[i], cx))
                            }),
                    )
                    .children(self.restack(cx)),
            );
        // Only where the preview manager publishes the monitors (the
        // Wayland previews).
        if !self.state.read(cx).published.outputs.is_empty() {
            sec = sec.child(FormRow::new("Preview Monitor").child(Dropdown::new(&self.monitor)));
        }
        if let Some(e) = &self.state.read(cx).restack_error {
            sec = sec.child(Note::new(
                format!("Couldn't restack the EVE windows: {e}"),
                Tone::Negative,
            ));
        }
        sec
    }

    /// Not on GNOME Wayland: the compositor doesn't let Dopamisk place
    /// windows, so restacking can't do anything.
    fn restack(&self, cx: &App) -> Option<AnyElement> {
        let supported = self.shared.status.read(cx).restack_supported;
        let state = self.state.clone();
        supported.then(|| {
            row()
                // At the end of the line, or on one of its own.
                .flex_1()
                .justify_end()
                .child(
                    Button::new("restack", "Restack EVE Windows")
                        .on_click(move |_, _, cx| state.update(cx, |s, cx| s.restack(cx))),
                )
                .child(HelpIcon::new(
                    "restack-help",
                    "Stack every EVE client window on top of each other, centred.",
                ))
                .into_any_element()
        })
    }

    /// The mark of who commands a fleet, and its colour: on the previews and
    /// in the client list. While no login allows it, it's disabled and looks
    /// off, but what the player chose is kept: it comes back with a login.
    fn commanders(&self, config: &Config, cx: &App) -> AnyElement {
        let reach = Reach::of(&self.shared.logins.read(cx).known, Use::Fleet);
        let can = reach.anybody();
        let on = config.mark_fleet_commanders && can;
        let ink = config.commander_color();
        let pick = {
            let state = self.state.clone();
            move |ink, cx: &mut App| state.update(cx, |s, cx| s.set_commander_color(ink, cx))
        };
        let reset = pick.clone();
        let colors = COMMANDERS.map(|(name, ink)| (name, ink.into()));
        let choice = Colors::new("commander-color", colors)
            .selected(COMMANDERS.iter().position(|c| c.1 == ink))
            .disabled(!on)
            .on_select(move |i, _, cx| pick(COMMANDERS[i].1, cx));
        let own = row()
            .flex_nowrap()
            .child(
                div().w(size::COLOR_FIELD).child(
                    TextInput::new(&self.ink)
                        .accessibility_label("Commander colour, as #RRGGBB")
                        .disabled(!on),
                ),
            )
            .child(
                Button::new("reset-commander-color", "Reset")
                    .disabled(!on || ink == COMMANDER)
                    .on_click(move |_, _, cx| reset(COMMANDER, cx)),
            );
        let lacks = (on || !can).then(|| lacks("commander", &reach)).flatten();
        let color = can.then(|| {
            column(size::S4)
                .child(Note::new("Commander Colour", Tone::Secondary))
                .child(choice)
                .child(own)
        });
        let under = column(size::S4)
            .pl(size::NESTED_INDENT)
            .pb(size::S4)
            .children(lacks)
            .children(color);
        let mark = self
            .checkbox(
                "mark-commanders",
                "Mark Fleet Commanders",
                on,
                Display::set_mark_commanders,
            )
            .disabled(!can);
        let mark = div().id("mark-commanders-why").child(mark);
        let mark = match why_not(&reach, config.mark_fleet_commanders) {
            Some(why) => mark.tip(why),
            None => mark,
        };
        let help = HelpIcon::new(
            "mark-commanders-help",
            "On the previews and in the client list: one chevron for a squad commander, two for \
             a wing commander, three for the fleet commander. EVE says it of characters logged \
             in with it, up to a minute late, and up to three after they join a fleet.",
        );
        div()
            .child(row().child(mark).child(help))
            .child(under)
            .into_any_element()
    }

    fn previews_section(
        &self,
        config: &Config,
        beside: bool,
        window: &Window,
        cx: &App,
    ) -> Section {
        let published = &self.state.read(cx).published;
        let mut sec = Section::new("Previews")
            .subtitle("A live thumbnail of each EVE client.")
            .child(self.checkbox(
                "show-previews",
                "Show Previews",
                config.show_previews,
                Display::set_show_previews,
            ))
            .child(self.checkbox(
                "hide-active",
                "Hide the Active Client's Preview",
                config.hide_active_preview,
                Display::set_hide_active,
            ))
            .child(self.checkbox(
                "hide-unfocused",
                "Hide Previews If No EVE Client Is Focused",
                config.hide_previews_unless_eve_focused,
                Display::set_hide_unfocused,
            ))
            .child(self.commanders(config, cx))
            .child(Self::with_help(
                self.checkbox(
                    "lock-positions",
                    "Lock Positions",
                    config.positions_locked,
                    Display::set_locked,
                ),
                "lock-positions-help",
                "Previews and the client list can't be dragged in the game while this is on. The \
                 layout here still moves them.",
            ))
            .child(self.checkbox(
                "constrain-aspect",
                "Constrain Aspect Ratio",
                config.constrain_aspect,
                Display::set_constrain,
            ));
        // The Size and Frame Rate rows' `?`: the other rows keep its room.
        let rate = published.fps_max.is_some();
        let room = (rate || config.constrain_aspect).then_some(Help::Room);
        // One Size slider while the shape is locked, else width and height.
        if config.constrain_aspect {
            sec = sec.child(self.field_row(
                "Size",
                Field::Width,
                Some(Help::Text(
                    "Sets the previews' width; their height follows, keeping their shape.",
                )),
                beside,
                window,
                cx,
            ));
        } else {
            sec = sec
                .child(self.field_row("Width", Field::Width, room, beside, window, cx))
                .child(self.field_row("Height", Field::Height, room, beside, window, cx));
        }
        sec = sec.child(self.field_row("Opacity", Field::Opacity, room, beside, window, cx));
        // Wayland previews only: elsewhere no maximum is published.
        if rate {
            sec = sec.child(self.field_row(
                "Frame Rate",
                Field::Fps,
                Some(Help::Text(
                    "How often previews refresh, up to your fastest monitor's rate. Higher \
                     is smoother, but costs GPU time and can make background clients draw \
                     more.",
                )),
                beside,
                window,
                cx,
            ));
            if let Some(fps) = published.fps_override {
                sec = sec.child(Note::new(
                    format!(
                        "\"DOPAMISK_PREVIEW_FPS={fps}\" is set and wins over this until \
                         Dopamisk restarts without it."
                    ),
                    Tone::Negative,
                ));
            }
        }
        sec
    }

    fn dock_section(&self, config: &Config, cx: &App) -> Section {
        let supported = layer::screens(cx).read(cx).supported() != Some(false);
        let state = self.state.clone();
        let mut sec = Section::new("Dock")
            .subtitle("A bar along an edge of a monitor that opens Dopamisk's windows.")
            .help(
                "It lies over the game, as the previews do. While its monitor isn't \
                 connected, it's on the first one from the left. While it's there, closing \
                 the last window doesn't quit. Drag its icons to change their order, or \
                 right-click it to lock them, stop the EVE clients or quit; in the Main \
                 Window, Alt+Up and Alt+Down move them. On Sway, windows don't show over a full screen game.",
            );
        if supported {
            sec = sec.child(FormRow::new("Dock Monitor").child(Dropdown::new(&self.dock_monitor)));
        }
        sec = sec.child(
            FormRow::new("Side").disabled(!supported).child(
                Radios::new("dock-side", ["Off", "Left", "Right"])
                    .selected(SIDES.iter().position(|s| *s == config.dock.side))
                    .disabled(!supported)
                    .on_select(move |i, _, cx| {
                        state.update(cx, |s, cx| s.set_dock_side(SIDES[i], cx))
                    }),
            ),
        );
        if !supported {
            return sec.child(Note::new(
                "The dock needs Hyprland, Sway or KDE Plasma, on Wayland.",
                Tone::Secondary,
            ));
        }
        if config.dock.side != DockSide::Off {
            sec = sec.child(Self::with_help(
                self.checkbox(
                    "dock-reserve",
                    "Keep Other Windows Clear of It",
                    config.dock.reserve,
                    Display::set_dock_reserve,
                ),
                "dock-reserve-help",
                "Tiled and maximized windows make room for the dock, EVE clients too. Full \
                 screen ones stay as they are, and so do the previews.",
            ));
        }
        sec
    }

    fn startup_section(&self, config: &Config) -> Section {
        // Under its checkbox: what it does.
        let under = |checkbox: AnyElement, says: &'static str| {
            // The row of the checkbox is as high as its `?`: no gap below it.
            div().pb(size::S8).child(checkbox).child(
                div()
                    .pl(size::NESTED_INDENT)
                    .child(Note::new(says, Tone::Secondary)),
            )
        };
        let hidden = config.close_to_tray && config.start_in_tray;
        let reopens = if hidden && config.reopen_windows {
            "Start Hidden in the Tray is on: only \"dopamisk restart\" opens them again."
        } else {
            "Open the windows that were open when Dopamisk stopped."
        };
        Section::new("Startup")
            .child(under(
                Self::with_help(
                    self.checkbox(
                        "reopen-windows",
                        "Reopen Windows",
                        config.reopen_windows,
                        Display::set_reopen_windows,
                    ),
                    "reopen-windows-help",
                    "They don't take the focus on Hyprland and Sway. On Hyprland they're also on \
                     the workspace and monitor they were on, and floating ones at their place and \
                     size.",
                ),
                reopens,
            ))
            .child(under(
                Self::with_help(
                    self.checkbox(
                        "check-for-new-versions",
                        "Check for New Versions",
                        config.check_for_new_versions,
                        Display::set_check_for_new_versions,
                    ),
                    "check-for-new-versions-help",
                    "GitHub is also asked when this is ticked. While it's off, it's never asked.",
                ),
                "Ask GitHub for a newer version when Dopamisk starts.",
            ))
    }

    fn tray_section(&self, config: &Config, cx: &App) -> Section {
        let status = self.shared.status.read(cx);
        let mut sec = Section::new("System Tray")
            .subtitle("Keep Dopamisk running behind a tray icon when its last window is closed.");
        if cfg!(unix) {
            sec = sec.help(
                "Needs a desktop tray: KDE Plasma, the tray module of waybar (Hyprland, \
                 Sway), or GNOME with the AppIndicator extension. Without one, closing the \
                 last window quits, unless the dock is on.",
            );
        }
        sec = sec
            .child(self.checkbox(
                "close-to-tray",
                "Keep Running in the Tray",
                config.close_to_tray,
                Display::set_close_to_tray,
            ))
            .child(
                // Under the setting it depends on.
                div().pl(size::NESTED_INDENT).child(
                    self.checkbox(
                        "start-in-tray",
                        "Start Hidden in the Tray",
                        config.start_in_tray,
                        Display::set_start_in_tray,
                    )
                    .disabled(!config.close_to_tray),
                ),
            );
        if let Some(err) = &status.tray_error {
            let docked = config.dock.side != DockSide::Off
                && layer::screens(cx).read(cx).supported() == Some(true);
            let quits = if docked {
                ""
            } else {
                ", so closing the last window still quits Dopamisk"
            };
            sec = sec.child(Note::new(
                format!("Tray icon unavailable ({err}){quits}."),
                Tone::Negative,
            ));
        }
        if !status.with_daemon {
            sec = sec.child(Note::new(
                "No tray without the daemon: these apply with \"dopamisk start\".",
                Tone::Secondary,
            ));
        }
        sec
    }
}

impl Render for DisplayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = self.shared.config(cx).clone();
        let t = tokens(window, cx);
        let page = self.state.read(cx).page;
        let body = if page == 0 {
            let beside = window.viewport_size().width >= size::LAYOUT_BESIDE;
            let main = column(size::SECTION_GAP)
                .child(self.mode_section(&config, cx))
                .child(self.canvas.clone());
            let settings = self.previews_section(&config, beside, window, cx);
            match beside {
                true => div()
                    .flex()
                    .items_start()
                    .gap(size::S16)
                    .child(main.flex_1().min_w_0())
                    .child(div().flex_none().w(size::LAYOUT_SIDE).child(settings)),
                false => main.child(settings),
            }
        } else if page == 1 {
            columns([
                column(size::SECTION_GAP).child(self.dock_section(&config, cx)),
                column(size::SECTION_GAP)
                    .child(self.tray_section(&config, cx))
                    .child(self.startup_section(&config)),
            ])
        } else {
            div().child(self.theme.clone())
        };
        let state = self.state.clone();
        let tabs = Tabs::new("display-pages", PAGES)
            .selected(page)
            .on_select(move |i, _, cx| state.update(cx, |s, cx| s.show(i, cx)));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex_none()
                    .px(size::S8)
                    .border_b(size::LINE)
                    .border_color(color(t.divider))
                    .child(tabs),
            )
            .child(if page == 2 {
                // It scrolls to its form by itself.
                let scroll = self.theme.read(cx).scroll.clone();
                scrolling(PAGES[page], &scroll, div().p(size::S16).child(body))
            } else {
                div().flex_1().min_h_0().child(
                    div()
                        .id(PAGES[page])
                        .size_full()
                        .p(size::S16)
                        .child(body)
                        .overflow_y_scrollbar(),
                )
            })
    }
}

/// Why fleet commanders can't be marked, for the tooltip. `chosen`: they are
/// to be, once they can.
fn why_not(reach: &Reach, chosen: bool) -> Option<String> {
    let (why, once) = match reach {
        Reach::All | Reach::Without(..) => return None,
        Reach::OldLogins => (
            "Your logins are from before EVE was asked who commands a fleet.",
            "you log in again",
        ),
        Reach::NoLogin => (
            "EVE tells who commands a fleet only to a character that's logged in.",
            "you log in",
        ),
        Reach::Trouble(_) => (
            "EVE tells who commands a fleet only with a login, and yours can't be read.",
            "they can",
        ),
    };
    Some(match chosen {
        true => format!("{why} This turns on by itself once {once}."),
        false => why.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_ratio_never_divides_by_zero() {
        assert!((aspect_ratio_of(320, 180) - 16.0 / 9.0).abs() < 1e-9);
        assert!(aspect_ratio_of(320, 0).is_finite());
        assert!(aspect_ratio_of(0, 180) > 0.0);
    }

    #[test]
    fn constrained_size_keeps_the_shape_inside_both_ranges() {
        let ratio = 16.0 / 9.0;
        assert_eq!(constrain_dimensions(320, ratio), (320, 180));
        // The width's own range.
        assert_eq!(constrain_dimensions(10_000, ratio), (800, 450));
        // The height would be under 80: it binds and the width follows.
        assert_eq!(constrain_dimensions(120, ratio), (142, 80));
        // A tall shape: the height would pass 600.
        assert_eq!(constrain_dimensions(800, 0.5), (300, 600));
    }

    #[test]
    fn frame_rate_range_follows_the_fastest_monitor() {
        assert_eq!(Field::Fps.range(144), MIN_PREVIEW_FPS..=144);
        // Never below the minimum, even unknown.
        assert_eq!(Field::Fps.range(0), MIN_PREVIEW_FPS..=MIN_PREVIEW_FPS);
        assert_eq!(Field::Opacity.range(0), 10..=100);
    }

    #[test]
    fn typed_numbers_are_digits_only() {
        assert_eq!(parse_number(" 240 "), Some(240));
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("-5"), None);
        assert_eq!(parse_number("12px"), None);
        assert_eq!(parse_number("99999999999"), None);
    }

    #[test]
    fn a_monitor_not_connected_stays_a_choice() {
        let outputs = vec![OutputChoice {
            name: "DP-1".into(),
            label: "DP-1 · LG".into(),
        }];
        let names = |list: Vec<Monitor>| list.into_iter().map(|m| m.name).collect::<Vec<_>>();
        assert_eq!(
            names(preview_monitors(&outputs, None)),
            vec![None, Some("DP-1".to_string())]
        );
        assert_eq!(
            names(monitors(&outputs, Some("DP-1"))),
            vec![Some("DP-1".to_string())]
        );
        let missing = monitors(&outputs, Some("HDMI-A-1"));
        assert_eq!(missing.len(), 2);
        assert_eq!(missing[1].label, "HDMI-A-1 (Not Connected)");
    }
}
