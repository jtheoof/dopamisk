//! The panel's theme in gpui: the main character's EVE theme as a gpui
//! global, the tokens for a window (tinted or neutral, see "Active window
//! tint" in docs/design.md), the type scale and spacing, and the GPUI Kit
//! theme restyled to match. Every size and colour a screen or widget uses
//! comes from here or from `tokens`.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui::{px, App, AppContext as _, Entity, Global, Hsla, SharedString, Window};
use gpui_component::Theme as KitTheme;

use super::eve_flags::Flags;
use super::eve_theme::{self, EveTheme, Source};
use super::store::Store;
use super::tokens::{Rgb, Tokens};

/// How often the EVE settings files are checked for a theme change.
const POLL: Duration = Duration::from_secs(2);

/// Type scale (docs/design.md, Typography), logical px, set so the
/// capitals stand as tall as the client's in EVE Sans Neue.
pub mod text {
    use gpui::{px, Pixels};
    /// Form labels, dense rows, menu items.
    pub const DETAIL: Pixels = px(14.);
    /// Values, list rows, tabs, tooltips.
    pub const BODY: Pixels = px(15.);
    /// One-line section help.
    pub const SUBTITLE: Pixels = px(15.);
    /// Section headers, the Main Window's entries.
    pub const HEADER: Pixels = px(20.);
    /// The window title.
    pub const TITLE: Pixels = px(24.);
}

/// Spacing and sizes (docs/design.md, Spacing and density), logical px.
/// Screens and widgets take every size from here: a unit test fails on a
/// `px(<number>)` anywhere else in the panel.
#[allow(dead_code)] // The whole scale, not only the steps in use.
pub mod size {
    use gpui::{px, Pixels};
    /// A hairline: borders, the selected nav item's bar.
    pub const LINE: Pixels = px(1.);
    /// Dropdown, input, button.
    pub const CONTROL: Pixels = px(32.);
    pub const FOOTER_BUTTON: Pixels = px(40.);
    /// Label plus control: the pitch of form rows.
    pub const FORM_ROW: Pixels = px(40.);
    /// Under this width an Intel window leaves out the sources' names, and has
    /// each system over what's said of it.
    pub const INTEL_NARROW: Pixels = px(480.);
    /// A line of a list of messages: a compact one's whole row.
    pub const MESSAGE_LINE: Pixels = px(24.);
    /// A picture in a message, and in a compact row's, which stays as high.
    pub const MESSAGE_PICTURE: Pixels = px(28.);
    pub const MESSAGE_PICTURE_SMALL: Pixels = px(20.);
    /// How long ago, before what's known of a system: fits "23h 59m".
    pub const AGE: Pixels = px(60.);
    /// The words before a line of options.
    pub const OPTIONS_LABEL: Pixels = px(48.);
    /// The pitch of checkbox and radio rows.
    pub const CHECK_ROW: Pixels = px(28.);
    pub const CHECKBOX: Pixels = px(16.);
    /// Who gets which channel, in Sync: a channel's name at its narrowest,
    /// and a character with its name, or its portrait alone.
    pub const CHANNEL_MIN: Pixels = px(136.);
    pub const CHANNEL_MAX: Pixels = px(240.);
    pub const CHANNEL_NAMED: Pixels = px(60.);
    pub const CHANNEL_FACE: Pixels = px(40.);
    /// The list of checkboxes a field opens: fits a name and "Only This" in
    /// the smallest window.
    pub const CHECK_LIST: Pixels = px(280.);
    /// The list of how near intel is to be, over the map: fits "My
    /// Characters' Regions" and its check.
    pub const NEAR_LIST: Pixels = px(220.);
    /// The check mark in a checkbox.
    pub const CHECK_MARK: Pixels = px(12.);
    /// The dot of a selected radio button.
    pub const RADIO_DOT: Pixels = px(6.);
    pub const NESTED_INDENT: Pixels = px(8.);
    /// The smallest Settings gets: its tabs fit, and a page beside the
    /// accounts.
    pub const WINDOW_MIN_W: Pixels = px(720.);
    pub const WINDOW_MIN_H: Pixels = px(420.);
    /// Under this height, a form keeps only its steps and its buttons in
    /// place.
    pub const SHORT: Pixels = px(560.);
    /// Narrower than this, it has what's missing over its buttons instead of
    /// beside them.
    pub const NOTE_BESIDE: Pixels = px(512.);
    /// The smallest a feature's window gets.
    pub const FEATURE_MIN_W: Pixels = px(320.);
    pub const FEATURE_MIN_H: Pixels = px(200.);
    /// The Main Window: as wide and high as its list needs, the first time,
    /// and at the least.
    pub const MAIN_W: u32 = 300;
    pub const MAIN_H: u32 = 384;
    pub const MAIN_MIN_W: Pixels = px(200.);
    /// The About window, and the app icon in it.
    pub const ABOUT_W: u32 = 440;
    pub const ABOUT_H: u32 = 356;
    pub const ABOUT_LOGO: Pixels = px(48.);
    /// The title bar.
    pub const WINDOW_HEADER: Pixels = px(44.);
    /// The app icon in the title bar.
    pub const LOGO: Pixels = px(20.);
    /// The title bar's minimize and close buttons.
    pub const TITLE_BUTTON: Pixels = px(36.);
    /// Where the edges of a window with our own decorations resize it.
    pub const RESIZE_EDGE: Pixels = px(5.);
    /// Settings is far smaller than EVE's, so its column of labels is
    /// narrower than the 300 measured there.
    pub const LABEL_COLUMN: Pixels = px(160.);
    /// A channel's name in the list of them: longer than a label.
    pub const CHANNEL_NAME: Pixels = px(184.);
    /// The narrowest a text field or dropdown gets before the buttons
    /// beside it wrap to the next line.
    pub const FIELD_MIN: Pixels = px(160.);
    /// The button beside the field for a channel's name.
    pub const ADD_CHANNEL: Pixels = px(104.);
    /// A key recorder in a form row: fits "Press a key…" and the `×`.
    pub const KEY_FIELD: Pixels = px(160.);
    /// A number input (a few digits and the spinner).
    pub const NUMBER_FIELD: Pixels = px(96.);
    /// An entry of the Main Window: its pitch, its inset from the window's
    /// edges, its icon.
    pub const NAV_ROW: Pixels = px(44.);
    pub const NAV_INSET: Pixels = px(12.);
    pub const NAV_ICON: Pixels = px(24.);
    /// The EVE tab of Settings: the accounts or characters.
    pub const PICKER: Pixels = px(260.);
    /// Its window layouts: the squares a window is resized by, and the width
    /// under which the page's lines are split in two.
    pub const LAYOUT_HANDLE: Pixels = px(8.);
    pub const LAYOUT_NARROW: Pixels = px(680.);
    /// An account's card in it: its left edge, a character's row and
    /// portrait, and the line with the account's name.
    pub const CARD_EDGE: Pixels = px(3.);
    pub const CHARACTER_ROW: Pixels = px(52.);
    pub const CHARACTER_PICTURE: Pixels = px(44.);
    /// The portrait of the character a page is about.
    pub const PORTRAIT: Pixels = px(64.);
    /// The portraits of the cycle order, and in a narrow window.
    pub const PLACE_PICTURE: Pixels = px(40.);
    pub const PLACE_PICTURE_SMALL: Pixels = px(28.);
    pub const CARD_FOOT: Pixels = px(22.);
    /// The preview layout: how high its canvas gets, a face in a stack, how
    /// far the ones behind the first come out, and what's picked, under it.
    pub const LAYOUT_MIN_H: Pixels = px(240.);
    pub const LAYOUT_MAX_H: Pixels = px(440.);
    pub const LAYOUT_FACE: Pixels = px(24.);
    pub const LAYOUT_FACE_MIN: Pixels = px(12.);
    pub const LAYOUT_BEHIND: Pixels = px(3.);
    pub const LAYOUT_STRIP: Pixels = px(66.);
    /// The field of a colour, "#RRGGBB".
    pub const COLOR_FIELD: Pixels = px(96.);
    /// The previews' settings beside it, and how wide the window is then.
    pub const LAYOUT_SIDE: Pixels = px(340.);
    pub const LAYOUT_BESIDE: Pixels = px(1000.);
    /// The grip at the left of a character that can be moved.
    pub const GRIP: Pixels = px(16.);
    /// A question over a window.
    pub const DIALOG: Pixels = px(440.);
    /// Its table of dialogs: a row, its header, an account's column, and the
    /// least the words get.
    pub const DIALOG_ROW: Pixels = px(44.);
    pub const DIALOG_HEADER: Pixels = px(64.);
    pub const DIALOG_ACCOUNT: Pixels = px(68.);
    pub const DIALOG_WORDS: Pixels = px(240.);
    /// On its corner, for news nobody asked for.
    pub const NEWS_DOT: Pixels = px(6.);
    /// The dock, its items as high as it's wide but for the gap between
    /// them, and the room beside it for an icon's name.
    pub const DOCK: Pixels = px(48.);
    pub const DOCK_TIP: Pixels = px(240.);
    pub const SECTION_GAP: Pixels = px(24.);
    /// The narrowest a column of sections gets beside another.
    pub const COLUMN: Pixels = px(440.);
    /// The bar a section's title is in.
    pub const SECTION_BAR: Pixels = px(32.);
    /// Icons in buttons and fields.
    pub const ICON: Pixels = px(14.);
    /// The overview's preview: how far something is, a ticker, and the width
    /// of the window with room for the alliances'.
    pub const SAMPLE_DISTANCE: Pixels = px(64.);
    pub const SAMPLE_TICKER: Pixels = px(88.);
    pub const SAMPLE_WIDE: Pixels = px(900.);
    /// What a window has besides the samples, with some room for the lists
    /// under them.
    pub const SAMPLE_REST: Pixels = px(620.);
    /// The buttons for how a tab's name is written.
    pub const TAB_STYLES: Pixels = px(100.);
    /// The list of filters, and the narrowest one of their types gets.
    pub const FILTER_LIST: Pixels = px(240.);
    /// A list of filters to pick from: a pack's have long names.
    pub const FILTER_MENU: Pixels = px(300.);
    pub const FILTER_PART: Pixels = px(180.);
    /// The flag before a pilot's name: the client's are 10.
    pub const FLAG: Pixels = px(12.);
    /// In a button that's only an icon, as big as the client's over the
    /// map.
    pub const ICON_BARE: Pixels = px(20.);
    /// The dropdown's arrow and the number input's spinner arrows.
    pub const ICON_SMALL: Pixels = px(10.);
    /// The arrow of a field with a list, as GPUI Kit has it.
    pub const CARET: Pixels = px(12.);
    /// One arrow of a number input's spinner.
    pub const SPINNER_W: Pixels = px(16.);
    pub const SPINNER_H: Pixels = px(12.);
    /// The cut bottom corner of buttons, fields and dropdowns.
    pub const CUT: Pixels = px(6.);
    /// How far outside a control its keyboard focus ring is drawn.
    pub const RING_OFFSET: Pixels = px(3.);
    pub const TOOLTIP_MAX: Pixels = px(420.);
    /// How far a tooltip's triangle comes out of it: twice that at its base.
    pub const TIP_ARROW: Pixels = px(6.);
    /// The slider: its track, the area taking clicks, its handle.
    pub const SLIDER_TRACK: Pixels = px(6.);
    pub const SLIDER_HIT: Pixels = px(16.);
    pub const SLIDER_THUMB_W: Pixels = px(4.);
    pub const SLIDER_THUMB_H: Pixels = px(8.);
    /// A line of a monospaced-like list (the graphics diff), and the most
    /// of them shown before it scrolls.
    pub const LIST_ROW: Pixels = px(18.);
    pub const LIST_ROWS: usize = 16;
    /// The tallest a preview box grows before it scrolls.
    pub const PREVIEW_MAX: Pixels = px(280.);
    /// A tab, and the `×` in it.
    pub const TAB: Pixels = px(32.);
    pub const TAB_CLOSE: Pixels = px(16.);
    /// A row of a table, its header included.
    pub const TABLE_ROW: Pixels = px(24.);
    /// The narrowest and widest a table's column gets to fit its text.
    pub const COLUMN_MIN: Pixels = px(40.);
    pub const COLUMN_MAX: Pixels = px(240.);
    /// A context menu: an item, the column of the icons before them, the
    /// room around them all, and above and below the line between groups.
    pub const MENU_ITEM: Pixels = px(22.);
    /// One with a checkbox.
    pub const MENU_CHECK: Pixels = px(24.);
    pub const MENU_ICONS: Pixels = px(34.);
    pub const MENU_PAD: Pixels = px(7.);
    pub const MENU_LINE: Pixels = px(6.);
    /// The widest it gets, the widest what's at the right of an item does, and
    /// a character's portrait before one.
    pub const MENU_MAX: Pixels = px(400.);
    pub const MENU_RIGHT: Pixels = px(180.);
    /// The field over a submenu's items.
    pub const MENU_FIELD: Pixels = px(28.);
    /// What's left of it when the item's name needs the room.
    pub const MENU_RIGHT_MIN: Pixels = px(60.);
    pub const MENU_PORTRAIT: Pixels = px(18.);
    /// Before each of the icons after an item's name.
    pub const MENU_MARK: Pixels = px(6.);
    /// Where a window's menu begins: from the middle of its `⋮`.
    pub const WINDOW_MENU_LEFT: Pixels = px(10.);
    pub const WINDOW_MENU_DOWN: Pixels = px(12.);
    /// The Assets window: a row with a picture, and the picture.
    pub const ASSET_ROW: Pixels = px(42.);
    pub const ASSET_PICTURE: Pixels = px(32.);
    /// Its columns, the name's at its narrowest, and the button for a row's
    /// menu.
    pub const ASSET_NAME: Pixels = px(240.);
    pub const ASSET_QUANTITY: Pixels = px(100.);
    pub const ASSET_GROUP: Pixels = px(150.);
    pub const ASSET_SLOT: Pixels = px(120.);
    pub const ASSET_OWNER: Pixels = px(130.);
    pub const ASSET_VOLUME: Pixels = px(130.);
    pub const ASSET_VALUE: Pixels = px(160.);
    /// The form of a filter: what's compared, how, a whole condition, and how
    /// wide it has to be for its name and its buttons on one line.
    pub const FILTER_WHAT: Pixels = px(200.);
    pub const FILTER_HOW: Pixels = px(160.);
    pub const FILTER_FORM: Pixels = px(960.);
    pub const FILTER_WIDE: Pixels = px(900.);
    /// What drones are called, beside their pictures.
    pub const DRONE_NAME: Pixels = px(200.);
    /// The window with room to say what a group's star means.
    pub const DRONES_WIDE: Pixels = px(900.);
    /// A number as it was understood, beside its field.
    pub const FILTER_AMOUNT: Pixels = px(160.);
    /// With less, the filters have New Filter under them.
    pub const FILTER_STRIP: Pixels = px(240.);
    pub const ROW_MENU: Pixels = px(24.);
    /// How far Left and Right scroll a table sideways.
    pub const COLUMN_STEP: Pixels = px(80.);
    /// A scrollbar along a table's edge.
    pub const SCROLLBAR: Pixels = px(12.);
    /// The map: its search field, the list under it, and the card of the
    /// system picked.
    pub const MAP_SEARCH: Pixels = px(180.);
    pub const MAP_RESULTS: Pixels = px(260.);
    /// As wide as a popup; a line of what's known of its system.
    pub const MAP_CARD: Pixels = MAP_POPUP;
    pub const MAP_FACT: Pixels = px(20.);
    /// The two buttons over it.
    pub const MAP_BUTTONS: Pixels = px(72.);
    /// One of what EVE told last, in the form for an alert: two lines.
    pub const LATEST_ROW: Pixels = px(44.);
    /// The same over the map. With the map at its narrowest
    /// useful, 720, a popup still fits beside it: one with a pilot's ship
    /// (`MAP_POPUP_WIDE`) is no wider than that then.
    pub const MAP_HISTORY: Pixels = px(320.);
    /// The popup over a system with intel: a row, the pictures, tags, how
    /// long ago, how dangerous and the ticker in it.
    pub const MAP_POPUP: Pixels = px(380.);
    /// Without any pilot named.
    pub const MAP_POPUP_NARROW: Pixels = px(264.);
    /// With a pilot in a ship, on their row: "Ana Prime · Endurance". A
    /// longer name, as a navy issue's, is cut off.
    pub const MAP_POPUP_WIDE: Pixels = px(440.);
    pub const POPUP_ROW: Pixels = px(24.);
    pub const POPUP_PICTURE: Pixels = px(20.);
    pub const POPUP_TAG: Pixels = px(18.);
    pub const POPUP_AGE: Pixels = px(28.);
    /// A logo and its ticker, five letters at most.
    pub const POPUP_FLAG: Pixels = px(80.);
    pub const DANGER: Pixels = px(36.);
    /// What it's coloured by; a ship; a number of jumps or a level.
    pub const MAP_COLORS: Pixels = px(230.);
    pub const MAP_SHIP: Pixels = px(250.);
    pub const MAP_NUMBER: Pixels = px(110.);
    /// Around a system's dot that's hollow.
    pub const MAP_RING: Pixels = px(1.5);
    /// A colour in a legend.
    pub const SWATCH: Pixels = px(10.);
    /// A ship in it, as big as on the map.
    pub const SHIP: Pixels = px(16.);
    /// The scanner's totals, beside the pilots, and above them in a
    /// window narrower than `NARROW`.
    pub const TOTALS_W: Pixels = px(220.);
    pub const TOTALS_H: Pixels = px(180.);
    pub const NARROW: Pixels = px(720.);
    /// The scanner's buttons are icons alone in a narrower window: the tabs
    /// need room beside them.
    pub const SCANNER_LABELS: Pixels = px(900.);
    /// The narrowest a column of the d-scan's parts gets.
    pub const PART_MIN: Pixels = px(280.);
    /// Its lines' amounts ("3", "12.1 AU") and "2 on grid" before them,
    /// as wide on each so that they line up.
    pub const AMOUNT: Pixels = px(60.);
    pub const ON_GRID: Pixels = px(68.);
    /// The alerts' notifications over the game: the cards' width, and the
    /// room there is for them.
    pub const POPUP_W: Pixels = px(360.);
    pub const POPUP_H: Pixels = px(752.);
    pub const POPUP_H_MIN: Pixels = px(240.);
    /// The cross that dismisses one.
    pub const POPUP_CLOSE: Pixels = px(24.);
    /// The words before each of a notification's details.
    pub const NOTE_LABEL: Pixels = px(76.);
    /// Rift's spacing steps.
    pub const S2: Pixels = px(2.);
    pub const S4: Pixels = px(4.);
    pub const S8: Pixels = px(8.);
    pub const S12: Pixels = px(12.);
    pub const S16: Pixels = px(16.);
    pub const S24: Pixels = px(24.);
}

/// The size to give GPUI Kit's inputs and dropdowns so their text, and
/// their lists' rows, come out at [`text::BODY`] (the kit draws text at
/// 7/8 of the size it's given).
pub fn kit_size() -> gpui_component::Size {
    gpui_component::Size::Size(text::BODY / 0.875)
}

/// A token as a gpui colour.
pub fn color(c: Rgb) -> Hsla {
    gpui::rgb(c.0).into()
}

/// The theme every Dopamisk window follows.
pub struct Theme {
    pub eve: EveTheme,
    tinted: Tokens,
    neutral: Tokens,
    /// EVE Sans Neue's family, or the system font's.
    pub font: SharedString,
}

impl Global for Theme {}

impl Theme {
    fn new(eve: EveTheme, font: SharedString) -> Theme {
        Theme {
            tinted: Tokens::tinted(&eve.seeds),
            neutral: Tokens::neutral(&eve.seeds),
            eve,
            font,
        }
    }
}

/// The tokens for `window`: tinted, unless EVE's "Only tint active
/// window's background" is on and the window isn't focused.
pub fn tokens(window: &Window, cx: &App) -> Tokens {
    let theme = cx.global::<Theme>();
    if theme.eve.only_tint_active && !window.is_window_active() {
        theme.neutral
    } else {
        theme.tinted
    }
}

/// The colours of the flags before pilots' names.
pub fn flags(cx: &App) -> &Flags {
    &cx.global::<Theme>().eve.flags
}

/// The font family to draw with.
pub fn font(cx: &App) -> SharedString {
    cx.global::<Theme>().font.clone()
}

/// Read the main's theme (synchronously: it reads the game logs once,
/// before the window opens, so it doesn't flash Photon first), install it,
/// and follow it from then on.
pub fn init(font: SharedString, store: &Entity<Store>, cx: &mut App) {
    let config = store.read(cx).config().clone();
    let source = eve_theme::locate(&config)
        .inspect_err(|e| eprintln!("Panel: EVE theme not found, using Photon: {e}"))
        .ok();
    let eve = source.as_ref().map(eve_theme::read).unwrap_or_default();
    log(&eve);
    cx.set_global(Theme::new(eve, font));
    restyle_kit(cx);
    watch(store.clone(), source, &config, cx);
}

/// Look for a change of main character, accounts or settings folder (find the
/// files again) and for a change of the files (read them again).
fn watch(
    store: Entity<Store>,
    source: Option<Source>,
    config: &crate::config::Config,
    cx: &mut App,
) {
    type Key = (Option<String>, Option<PathBuf>, Option<SystemTime>);
    let accounts = store.read(cx).accounts_path();
    // Which account the main is on may be found out later.
    let key_of = move |config: &crate::config::Config| -> Key {
        (
            config.main_character.clone(),
            config.eve_settings_dir.clone(),
            std::fs::metadata(&accounts).and_then(|m| m.modified()).ok(),
        )
    };
    let mut key = key_of(config);
    let mut stamp: Vec<Option<SystemTime>> = source.as_ref().map(Source::stamp).unwrap_or_default();
    let mut source = source;
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(POLL).await;
        let config = cx.update(|cx| store.read(cx).config().clone());
        let now = key_of(&config);
        if now != key {
            key = now;
            let found = cx
                .background_spawn(async move { eve_theme::locate(&config).ok() })
                .await;
            source = found;
            stamp.clear();
        }
        let Some(src) = source.clone() else {
            // No main, or its files can't be found: Photon.
            cx.update(|cx| set(EveTheme::default(), cx));
            continue;
        };
        let new_stamp = src.stamp();
        if new_stamp == stamp {
            continue;
        }
        stamp = new_stamp;
        let eve = cx
            .background_spawn(async move { eve_theme::read(&src) })
            .await;
        cx.update(|cx| set(eve, cx));
    })
    .detach();
}

/// Switch to `eve` if it's another theme, and redraw every window.
fn set(eve: EveTheme, cx: &mut App) {
    if cx.global::<Theme>().eve == eve {
        return;
    }
    log(&eve);
    let font = font(cx);
    cx.set_global(Theme::new(eve, font));
    restyle_kit(cx);
    cx.refresh_windows();
}

fn log(eve: &EveTheme) {
    let tint = if eve.only_tint_active {
        ", tinted only when focused"
    } else {
        ""
    };
    eprintln!("Panel: EVE theme {}{tint}", eve.name);
}

/// GPUI Kit's widgets (text inputs, dropdown lists, the spinner, the
/// scrollbar) draw with its own theme: map our tokens onto it. Our frames
/// draw the fields' borders and fills, so theirs are turned off where
/// they're used.
fn restyle_kit(cx: &mut App) {
    let theme = cx.global::<Theme>();
    let t = theme.tinted;
    let family = theme.font.clone();
    KitTheme::change(gpui_component::ThemeMode::Dark, None, cx);
    KitTheme::update(cx, |kit| {
        kit.font_family = family;
        kit.font_size = text::BODY;
        kit.radius = px(0.);
        kit.radius_lg = px(0.);
        kit.shadow = false;
        let c = &mut kit.colors;
        c.background = color(t.surface);
        c.foreground = color(t.text);
        c.muted_foreground = color(t.text_secondary);
        c.border = color(t.border_field);
        c.input = color(t.border_field);
        c.ring = color(t.border_primary);
        c.caret = color(t.text_strong);
        c.selection = color(t.selected);
        c.primary = color(t.primary);
        c.primary_foreground = color(t.text_strong);
        c.accent = color(t.selected_item);
        c.accent_foreground = color(t.text_strong);
        c.popover = color(t.surface_popup);
        c.popover_foreground = color(t.text);
        c.list = color(t.surface_popup);
        c.list_active = color(t.selected_item);
        c.list_active_border = color(t.selected_item);
        c.list_hover = color(t.hover);
        c.scrollbar = color(t.surface);
        c.scrollbar_thumb = color(t.border_field);
        c.scrollbar_thumb_hover = color(t.border_control);
        c.button = color(t.control_fill);
        c.button_hover = color(t.hover);
        c.button_foreground = color(t.text);
    });
}
