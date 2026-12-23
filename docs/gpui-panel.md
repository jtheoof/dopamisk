# The config panel on gpui

The config panel is drawn with gpui, with GPUI Kit's widgets
(gpui-component) and our own, styled after the EVE client
([design.md](design.md)). It replaced a panel on iced in December 2026:
gpui already drew the map, and brought keyboard focus, accessibility and
the widgets a form needs.

`dopamisk start` runs it on the main thread, next to the daemon's worker
thread. `dopamisk panel` opens the windows alone, with no daemon and no
tray, to work on it.

## Layout

```
src/panel/
  mod.rs        the module docs: the screen pattern, in full
  app.rs        the window's lifecycle, the tray, requests, timers
  main_window.rs  the list of the features, Settings, About and Quit
  chrome.rs     the settings' window with its tabs, and what every window
                has: the title bar (our own decorations), the action bar
  about.rs      the version, the licence, and whose work it builds on
  windows.rs    opening, closing and bringing to the front all of them
  dock.rs       the Main Window's list as a bar along a screen's edge
  logins.rs     who is logged in with EVE, for the screens
  pilots.rs     what was found out about the pilots shown, for them too
  layer.rs      small windows over the game (layer-shell), and the screens
  store.rs      config.toml and eve_accounts.toml, shared by every screen
  theme.rs      tokens for a window, type scale, spacing, the Kit's theme
  tokens.rs     colours derived from the theme's four seeds
  eve_theme.rs  the main character's EVE colour theme, read from its files
  kit/          the widgets: Button, ButtonRow, Checkbox, Radios, Slider,
                Dropdown, TextInput (and its number variant), Section,
                FormRow (and its stacked variant), GroupHeader, HelpIcon,
                Note; frame.rs draws the cut corners and focus rings
  literals.rs   the test that keeps colour and size literals out
  screens/
    mod.rs      the Screen trait, Shared, and the list of tabs
    group.rs    a tab made of several screens, in columns
    display.rs  characters.rs  hotkeys.rs  sync.rs  threats.rs
    intel.rs    alerts/
    logins.rs   the "EVE Logins" section of the Characters tab
    intel_card.rs  rows of pilots and ships, for the map and the alerts
```

## Writing a screen

A screen lives in its own file, or folder, under `src/panel/screens/`
and needs no change anywhere else: its line in `screens::all` is already
there.

It is two types:

- the **state** (`impl Screen`), built once when Dopamisk starts. It
  lives as long as the app, window open or not, and holds what the
  screen knows, its background jobs and its timers;
- the **view** (`Screen::View`), built each time the window opens. It
  holds the widgets that keep state of their own (text inputs,
  dropdowns, sliders) and draws the screen with the kit.

The view never changes the state while drawing: a widget's event or a
click calls a method of the state. When the state or the config
changes, the view writes the new values back into its widgets, with
setters that leave a widget alone when it already shows the value.

A minimal screen, a checkbox and a number field saved to the config:

```rust
use gpui::{Context, Entity, IntoElement, Render, Subscription, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::panel::kit::{icons, set_text, Checkbox, FormRow, InputEvent,
                        InputState, Section, TextInput};

pub struct Display {
    shared: Shared,
}

impl Display {
    fn set_previews(&mut self, on: bool, cx: &mut Context<Self>) {
        // What the previews show now...
        self.shared.live(|l| l.show_previews = on);
        // ...and what's kept: only this field, onto the file as it is.
        self.shared.edit(cx, move |c| c.show_previews = on);
    }

    fn set_width(&mut self, w: u32, cx: &mut Context<Self>) {
        self.shared.live(|l| l.preview_width = w);
        self.shared.edit(cx, move |c| c.preview_width = w);
    }
}

impl Screen for Display {
    const TITLE: &'static str = "Display";
    const ICON: IconName = icons::DISPLAY;
    type View = DisplayView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Display { shared: shared.clone() }
    }

    fn view(state: Entity<Self>, shared: &Shared, window: &mut Window,
            cx: &mut Context<DisplayView>) -> DisplayView {
        let width = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            // Widget → state.
            cx.subscribe_in(&width, window, |this, input, ev: &InputEvent, _, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    if let Ok(w) = input.read(cx).value().parse() {
                        this.state.update(cx, |s, cx| s.set_width(w, cx));
                    }
                }
            }),
            // Config → widget (another screen, the daemon, an editor).
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
        ];
        let mut view = DisplayView { state, shared: shared.clone(), width, _subs: subs };
        view.show(window, cx);
        view
    }
}

pub struct DisplayView {
    state: Entity<Display>,
    shared: Shared,
    width: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl DisplayView {
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let w = self.shared.config(cx).preview_width.to_string();
        set_text(&self.width, &w, window, cx);
    }
}

impl Render for DisplayView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.shared.config(cx).show_previews;
        let state = self.state.clone();
        Section::new("Previews")
            .subtitle("A live thumbnail of each EVE client.")
            .child(
                Checkbox::new("show").label("Show Previews").checked(on)
                    .on_change(move |on, _, cx| {
                        state.update(cx, |s, cx| s.set_previews(on, cx))
                    }),
            )
            .child(FormRow::new("Width").child(TextInput::new(&self.width)))
    }
}
```

The rest, in `src/panel/mod.rs`'s docs:

- **config**: `shared.config(cx)` reads; `shared.edit(cx, move |c| ..)`
  sets only what changed. The edit shows at once to every screen that
  observes `shared.store`, and is written 300 ms after the last one,
  onto the file as it is then, atomically, so the daemon's and anyone
  else's changes survive. Accounts: `shared.accounts(cx)` and
  `Store::edit_accounts`.
- **live settings**: `shared.live(|l| ..)` for what the running
  previews must pick up now.
- **background jobs**: `cx.background_spawn` the work in the state, then
  `cx.spawn` to await it and update the state. While a job writes,
  `Screen::busy` says what it does: the window won't close and Dopamisk
  won't quit meanwhile. `sync.rs` does it all.
- **requests** from the tray meant for a screen arrive in
  `Screen::request`; `Screen::shown` says when the screen is seen.
- **back and forward**: a screen with more than one place to be, such as
  tabs or a form that takes its whole room, says which one is shown in
  `Screen::place`, from its state, and goes to one in `Screen::go`. The
  window sees by itself when that changed (`src/panel/history.rs`).
  Forms that keep what was typed use `history::Forms`.
- **looks**: colours only from `theme::tokens(window, cx)`, sizes only
  from `theme::text` and `theme::size`. `src/panel/literals.rs` fails
  the tests on `rgb(`, `rgba(`, `hsla(`, a `0x` or `#` hex colour, or
  `px(<number>)` anywhere under `src/panel/` but `tokens.rs` and
  `theme.rs` (comments and `#[cfg(test)]` code aside): a size a screen
  needs goes in `theme::size`. Widths come from flex (`flex_1`, a
  `min_w` from `size`), never fixed in a screen: nothing may overflow
  the settings at 640 px, nor a column of 440 px. Title Case labels and buttons, sentence
  case for help text and placeholders ("Pick a backup").
- **layout**: rows go in a `Section`, one `FormRow` per labelled
  control (`.stacked()` puts the label above when the controls need
  the whole width), buttons side by side in a `ButtonRow` (it cuts
  the outer corners), a `GroupHeader` over a group of rows. Don't
  add gaps between rows: their heights are the pitch. `columns` puts
  sections beside each other where the window is wide enough, and
  `section_room` says how wide a section is then.

A screen scrolls as a whole, in the panel's margins. One that keeps
something in place while the rest scrolls, such as Alerts with its
toolbar and the buttons of its form, sets `Screen::FILLS` and brings its
own margins and scrolling. `Screen::opens_for` says which requests open
the panel at it, as "Edit Alert" on a notification does.

## A tab of several screens

Characters (with the hotkeys) and Intel (with the threats) are a `Group`
in `screens::all`: each part is a screen as above, in its own file, that
draws its sections and doesn't scroll. The group scrolls, puts the parts
in columns, and marks the part a link leads to. What a part has to say
about the whole tab goes in `Screen::above`, over the columns. A form of
one can have the whole tab while it's open: `Screen::has_the_tab` says so,
and `Screen::unsaved` gives the line that leads back to it.

## Writing a feature with its own window

Features such as Intel open in a window of their own from the
Main Window or the dock, as in EVE. One is a `Screen` as above, in its own folder under
`src/panel/screens/`, listed in `screens::windows` instead of
`screens::all`, and:

- its view fills the window under the title bar: it sets its own margins
  and scrolls what needs it, rather than the whole window;
- `Screen::DEFAULT_SIZE` is the window's size the first time. The size
  it's left at is kept in config.toml, under `[windows]`;
- `Screen::shown` says when its window opened or closed. The state
  lives on with the window closed, so an alert can still work;
- a size literal it needs goes in `theme::size`, like a screen's.

`src/panel/windows.rs` opens and closes them.

## Which files a screen may touch

Touch: its own file in `src/panel/screens/`, and its model if it
has one (as `src/sync_model.rs` for Sync).

Don't touch without agreeing on it first, since every screen depends
on them: `src/panel/{app,chrome,store,theme,tokens,eve_theme}.rs`,
`src/panel/kit/`, `src/panel/screens/mod.rs`. A widget missing from the
kit goes in `kit/`, as its own change.
