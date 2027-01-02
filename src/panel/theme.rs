//! The panel's theme in gpui: the one chosen in Settings, or the EVE theme of
//! the main or another character, as a gpui global, the tokens for a window (tinted or neutral, see "Active window
//! tint" in docs/design.md), the type scale and spacing, and the GPUI Kit
//! theme restyled to match. Every size and colour a screen or widget uses
//! comes from here or from `tokens`.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use futures::StreamExt as _;
use gpui::{px, App, AppContext as _, Entity, Global, Hsla, SharedString, Window};
use gpui_component::Theme as KitTheme;

use super::eve_flags::Flags;
use super::eve_theme::{self, EveTheme, Source, Trouble};
use super::store::Store;
use super::tokens::{Rgb, Seeds, Tokens};
use crate::config::Config;

/// How often the EVE settings files are checked for a theme change.
const POLL: Duration = Duration::from_secs(2);

/// How much there is of the picture of a site that's mined out or gone.
pub const GONE: f32 = 0.55;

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
    /// The one number a window is about.
    pub const FIGURE: Pixels = px(30.);
    /// An opportunity's name, on its card.
    pub const CARD_TITLE: Pixels = px(17.5);
    /// A title over a part of the Opportunities window, as in the game.
    pub const PART: Pixels = px(18.);
    /// How many of something, on the map's plates.
    pub const COUNT: Pixels = px(12.);
    /// A grade in a picture's corner.
    pub const BADGE: Pixels = px(10.);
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
    /// From this width on, the time that's left of a timer has words in the
    /// Notifications window: they'd leave too little for what happened.
    pub const TIMER_WORDS: Pixels = px(680.);
    /// A line of a list of messages: a compact one's whole row.
    pub const MESSAGE_LINE: Pixels = px(24.);
    /// A line of a text area.
    pub const TEXT_LINE: Pixels = px(20.);
    /// A picture in a message, and in a compact row's, which stays as high.
    pub const MESSAGE_PICTURE: Pixels = px(28.);
    pub const MESSAGE_PICTURE_SMALL: Pixels = px(20.);
    /// How long ago, before what's known of a system: fits "23h 59m".
    pub const AGE: Pixels = px(60.);
    /// The words before a line of options.
    pub const OPTIONS_LABEL: Pixels = px(48.);
    /// The same of the map's, for "Map Filter".
    pub const MAP_OPTIONS_LABEL: Pixels = px(68.);
    /// How high a list with a search field is at most.
    pub const SEARCHED_LIST: Pixels = px(480.);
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
    /// The same, of lines that have long names and a bell.
    pub const CHECK_LIST_WIDE: Pixels = px(340.);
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
    pub const MAIN_H: u32 = 560;
    /// What it needed before Mining, then Notifications, then Opportunities,
    /// then Contracts, was in the list. Many configs have it, as nobody had to choose it.
    pub const MAIN_H_BEFORE: [u32; 4] = [384, 428, 472, 516];
    pub const MAIN_MIN_W: Pixels = px(200.);
    /// The About window, and the app icon in it.
    pub const ABOUT_W: u32 = 440;
    pub const ABOUT_H: u32 = 516;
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
    /// "100%", beside a slider.
    pub const PERCENT: Pixels = px(40.);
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
    /// The longest name of a ship.
    pub const SHIP_FIELD: Pixels = px(220.);
    /// The previews' settings beside it, and the least its toolbar needs:
    /// they get narrower first.
    pub const LAYOUT_SIDE: Pixels = px(340.);
    pub const LAYOUT_MAIN: Pixels = px(570.);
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
    /// Who knows of a mining site, on its row.
    pub const SITE_SOURCE: Pixels = px(14.);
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
    /// A tab no wider than this isn't cut. What stays at least of a longer
    /// name, and where one is typed.
    pub const TAB_WHOLE: Pixels = px(140.);
    pub const TAB_CUT: Pixels = px(40.);
    pub const TAB_FIELD: Pixels = px(300.);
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
    /// A row of characters to tick: a portrait with its ring, one that isn't
    /// ticked, how much of that is seen, from one to the next, and how many
    /// there are on a line.
    pub const MENU_FACE: Pixels = px(26.);
    pub const MENU_FACE_OFF: Pixels = px(20.);
    pub const MENU_FACE_DIM: f32 = 0.5;
    pub const MENU_FACE_STEP: Pixels = px(30.);
    pub const MENU_FACES: usize = 8;
    /// Whom an item is for, at its right: a portrait, from one to the next, and
    /// how many are drawn.
    pub const MENU_SMALL_FACE: Pixels = px(16.);
    pub const MENU_SMALL_STEP: Pixels = px(12.);
    pub const MENU_PEOPLE: usize = 5;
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
    /// The holder's logo on it: as high as the three lines beside it.
    pub const MAP_CARD_LOGO: Pixels = px(64.);
    /// What's counted there is on its colour, no narrower than that.
    pub const MAP_COUNT: Pixels = px(20.);
    /// What an ore of a site is worth, in line with the others.
    pub const SITE_ISK: Pixels = px(48.);
    /// The two buttons over it.
    pub const MAP_BUTTONS: Pixels = px(72.);
    /// One of what EVE told last, in the form for an alert: two lines.
    pub const LATEST_ROW: Pixels = px(44.);
    /// The same over the map. With the map at its narrowest
    /// useful, 720, a popup still fits beside it: one with a pilot's ship
    /// (`MAP_POPUP_WIDE`) is no wider than that then.
    pub const MAP_HISTORY: Pixels = px(320.);
    /// The sovereignty timers, with room: the longest region's name between
    /// a system and "Defender 74%", and a long alliance name beside a date.
    /// On a narrow map they're as wide as the intel.
    pub const MAP_TIMERS: Pixels = px(448.);
    /// "100 jumps" at the end of a row, and "12 j" in a narrow one.
    pub const MAP_JUMPS: Pixels = px(64.);
    pub const MAP_JUMPS_SHORT: Pixels = px(32.);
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
    /// "+4" at the end of a row of systems.
    pub const MAP_REST_WIDE: Pixels = px(36.);
    pub const MAP_REST_HIGH: Pixels = px(22.);
    /// Around a system's dot that's hollow.
    pub const MAP_RING: Pixels = px(1.5);
    /// A colour in a legend.
    pub const SWATCH: Pixels = px(10.);
    /// A ship in it, as big as on the map.
    pub const SHIP: Pixels = px(16.);
    /// The scanner's table: the flag's column, a bar and how high it is, and
    /// the picture of a ship.
    pub const FLAG_COLUMN: Pixels = px(28.);
    pub const SPLIT_BAR: Pixels = px(112.);
    pub const SPLIT_BAR_H: Pixels = px(8.);
    pub const CELL_PICTURE: Pixels = px(22.);
    /// A ticker of five letters.
    pub const TICKER_COLUMN: Pixels = px(60.);
    /// The scanner's totals, beside the pilots, and above them in a
    /// window narrower than `NARROW`.
    pub const TOTALS_W: Pixels = px(220.);
    pub const TOTALS_H: Pixels = px(180.);
    pub const NARROW: Pixels = px(720.);
    /// Buttons beside tabs, the scanner's and the Mining window's, are icons
    /// alone in a narrower window: the tabs
    /// need room beside them.
    pub const TAB_LABELS: Pixels = px(900.);
    /// The Mining window: a row with a picture and what's in it, how much of
    /// something there is, and the ring of what's left.
    pub const PICTURE_ROW: Pixels = px(32.);
    pub const ROW_PICTURE: Pixels = px(24.);
    pub const FACE_RING: Pixels = px(2.);
    pub const METER: Pixels = px(6.);
    pub const RING: Pixels = px(66.);
    pub const RING_WIDE: Pixels = px(5.);
    pub const FIGURE_LINE: Pixels = px(34.);
    pub const BADGE_LINE: Pixels = px(11.);
    /// The columns of the Mining window's Sites tab.
    pub const SITES_NAME: Pixels = px(190.);
    pub const SITES_ID: Pixels = px(80.);
    pub const SITES_FULL: Pixels = px(110.);
    pub const SITES_EACH: Pixels = px(84.);
    pub const SITES_NOW: Pixels = px(124.);
    pub const SITES_SOURCE: Pixels = px(60.);
    pub const SITES_REMOVE: Pixels = px(36.);
    pub const SITES_KIND: Pixels = px(120.);
    pub const SITES_WITHIN: Pixels = px(164.);
    /// Without titles in a lower window.
    pub const SITES_LOW: Pixels = px(320.);
    /// Its tables' columns: a name at its narrowest, an amount, an amount an hour, a
    /// share, a ship and a hold.
    pub const MINING_NAME: Pixels = px(130.);
    pub const MINING_AMOUNT: Pixels = px(80.);
    pub const MINING_PACE: Pixels = px(76.);
    pub const MINING_EACH: Pixels = px(100.);
    pub const MINING_SHARE: Pixels = px(60.);
    pub const MINING_SHIP: Pixels = px(110.);
    pub const MINING_HOLD: Pixels = px(164.);
    /// "Clear All" beside the title of the holds is its sign alone in a
    /// narrower table, and they take less.
    pub const MINING_CLEARS: Pixels = px(580.);
    pub const MINING_HOLD_NARROW: Pixels = px(144.);
    /// The marks where a row's bar ends, over and under its numbers.
    pub const ROW_BAR_MARK: Pixels = px(6.);
    pub const MINING_ROOM: Pixels = px(116.);
    /// Where what's in a hold begins, under its miner's name.
    pub const MINING_INDENT: Pixels = px(28.);
    pub const MINING_SIZE: Pixels = px(90.);
    pub const MINING_HOLD_SAYS: Pixels = px(72.);
    /// How high its numbers are: beside each other, on two lines, and in a
    /// low window. And about what's over them.
    pub const MINING_NUMBERS: Pixels = px(120.);
    pub const MINING_NUMBERS_UNDER: Pixels = px(240.);
    pub const MINING_NUMBERS_LOW: Pixels = px(48.);
    pub const MINING_OVER: Pixels = px(100.);
    pub const MINING_SCAN: Pixels = px(22.);
    pub const SMALL_RING: Pixels = px(36.);
    pub const SMALL_RING_WIDE: Pixels = px(3.);
    /// Its tables are beside each other from this width on.
    pub const MINING_WIDE: Pixels = px(1040.);
    /// The numbers over them are on two lines in a narrower one.
    pub const MINING_NARROW: Pixels = px(600.);
    /// Narrower than this, a full site's amount is written smaller.
    pub const MINING_TIGHT: Pixels = px(450.);
    /// A question over its answers in a narrower one.
    pub const MINING_ASKS: Pixels = px(1000.);
    /// The red edge of the ship that holds one of mine, in the scanner.
    pub const HELD_EDGE: Pixels = px(2.);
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
    /// How full a hold is, by one of many in a notification.
    pub const HOLD_METER: Pixels = px(72.);
    pub const HOLD_SHARE: Pixels = px(40.);
    /// The red edge of the screen when one of mine is held, and how far it
    /// shines inwards.
    pub const SCREEN_EDGE: Pixels = px(3.);
    pub const SCREEN_EDGE_SHINE: Pixels = px(34.);
    /// The words before each of a notification's details.
    pub const NOTE_LABEL: Pixels = px(76.);
    /// The Opportunities window, measured in the game: the rail with the
    /// shelves, closed and open, and a row in it.
    pub const RAIL: Pixels = px(58.);
    pub const RAIL_OPEN: Pixels = px(240.);
    pub const RAIL_ROW: Pixels = px(32.);
    /// Where a row of the rail begins, its icon, and its name after that.
    pub const RAIL_INSET: Pixels = px(8.);
    pub const RAIL_NAME: Pixels = px(40.);
    /// Between the rail's parts, their titles included.
    pub const RAIL_PART: Pixels = px(48.);
    /// The line over a page, with the way back.
    pub const CRUMB: Pixels = px(32.);
    /// A card: as high as in the game, how narrow it gets before there's a
    /// column less, its cut corner, and its last line.
    pub const CARD_H: Pixels = px(176.);
    pub const CARD_MIN: Pixels = px(300.);
    pub const CARD_CUT: Pixels = px(15.);
    pub const CARD_LAST: Pixels = px(40.);
    /// How far the light at a card's left edge shines.
    pub const CARD_SHINE: Pixels = px(12.);
    /// Its name's lines, and where they begin.
    pub const CARD_NAME: Pixels = px(83.);
    pub const CARD_NAME_LINE: Pixels = px(21.);
    /// The shape behind it, and behind the head of a page.
    pub const BEHIND_W: Pixels = px(328.);
    pub const BEHIND_H: Pixels = px(176.);
    /// The round marks on it, the place, the ring of its progress, and the
    /// faces of who contributed.
    pub const CARD_MARK: Pixels = px(20.);
    pub const CARD_MARK_ICON: Pixels = px(12.);
    pub const CARD_PLACE: Pixels = px(44.);
    pub const CARD_CHIP: Pixels = px(20.);
    pub const CARD_RING: Pixels = px(40.);
    pub const CARD_RING_WIDE: Pixels = px(4.);
    pub const CARD_FACE: Pixels = px(22.);
    /// A corporation's logo over its cards, and on a project's page.
    pub const CORPORATION_LOGO: Pixels = px(36.);
    pub const CORPORATION_LOGO_SMALL: Pixels = px(28.);
    /// A project in the list, where it is and what it pays.
    pub const PROJECT_ROW: Pixels = px(36.);
    pub const PROJECT_PLACE: Pixels = px(210.);
    pub const PROJECT_PAYS: Pixels = px(130.);
    pub const PROJECT_FACES: Pixels = px(60.);
    /// The large ring of a project's page, and how much of a limit is given.
    pub const PROJECT_RING: Pixels = px(72.);
    pub const PROJECT_METER: Pixels = px(76.);
    pub const PROJECT_EDGE: Pixels = px(1.);
    /// Under this width the window has one column of everything.
    pub const OPPORTUNITIES_NARROW: Pixels = px(560.);
    /// From these on, a line of the list has room for its place, and for who
    /// contributed.
    pub const OPPORTUNITIES_PLACES: Pixels = px(700.);
    pub const OPPORTUNITIES_FACES: Pixels = px(860.);
    /// The least its search field gives way to.
    pub const OPPORTUNITIES_SEARCH: Pixels = px(80.);
    /// How wide the words of an empty page get.
    pub const OPPORTUNITIES_WORDS: Pixels = px(340.);
    /// Under this width the Contracts window has the time of a contract under
    /// its ISK.
    pub const CONTRACTS_NARROW: Pixels = px(560.);
    /// From here on, when each was issued is there too.
    pub const CONTRACTS_DATED: Pixels = px(680.);
    pub const CONTRACT_DATE: Pixels = px(86.);
    /// From here on, a contract's page has what's known in two columns.
    pub const CONTRACT_COLUMNS: Pixels = px(880.);
    /// How much time is left of one, and the same with its words beside it.
    pub const CONTRACT_TIME: Pixels = px(86.);
    pub const CONTRACT_TIME_COMPACT: Pixels = px(136.);
    /// The time alone, in a compact row of a narrow window.
    pub const CONTRACT_TIME_NARROW: Pixels = px(56.);
    /// The labels on its page.
    pub const CONTRACT_LABEL: Pixels = px(120.);
    /// The columns of what's in it: how many, what they are, and which of the
    /// two a blueprint is. The name takes the rest, and at least this.
    pub const CONTRACT_NAME: Pixels = px(130.);
    pub const CONTRACT_COUNT: Pixels = px(96.);
    pub const CONTRACT_GROUP: Pixels = px(150.);
    pub const CONTRACT_GROUP_NARROW: Pixels = px(110.);
    pub const CONTRACT_PRINT: Pixels = px(80.);
    /// Each of two portraits that share a compact row.
    pub const CONTRACT_FACE: Pixels = px(14.);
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
    /// What EVE's files say, whatever is shown.
    found: Found,
    tinted: Tokens,
    neutral: Tokens,
    /// EVE Sans Neue's family, or the system font's.
    pub font: SharedString,
}

impl Global for Theme {}

/// The themes read from EVE's files.
#[derive(Clone, Default, PartialEq)]
struct Found {
    main: Read,
    /// The other character's that's followed, if there's one.
    other: Read,
}

/// Whose theme was looked for, and what came of it: None if the character's
/// settings aren't found.
#[derive(Clone, Default, PartialEq)]
struct Read {
    who: Option<String>,
    theme: Option<EveTheme>,
}

/// What there is to say of the character's theme that's used, or would be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InGame {
    /// It's still looked for.
    Looking,
    Known,
    /// The character's settings aren't found, or can't be read.
    NotFound,
    /// It's one that Dopamisk doesn't know.
    Unknown,
}

impl Found {
    fn read(&self, config: &Config) -> &Read {
        match other_followed(config) {
            Some(_) => &self.other,
            None => &self.main,
        }
    }

    /// The one that's followed.
    fn followed(&self, config: &Config) -> Option<&EveTheme> {
        self.read(config).theme.as_ref()
    }

    fn in_game(&self, config: &Config) -> InGame {
        let read = self.read(config);
        let who = other_followed(config).or(config.main_character.as_deref());
        if read.who.as_deref() != who {
            return InGame::Looking;
        }
        match read.theme.as_ref().map(|t| t.trouble) {
            Some(None) => InGame::Known,
            Some(Some(Trouble::Unknown)) => InGame::Unknown,
            Some(Some(Trouble::Unread)) | None => InGame::NotFound,
        }
    }

    /// The one to show. The flags are the main's in any case: they're of its
    /// overview.
    fn shown(&self, config: &Config) -> EveTheme {
        let main = self.main.theme.clone().unwrap_or_default();
        match config.window_theme.chosen() {
            Some((name, seeds)) => EveTheme {
                name: name.to_string(),
                seeds,
                only_tint_active: config.window_theme.only_tint_active,
                flags: main.flags,
                ..EveTheme::default()
            },
            None => EveTheme {
                flags: main.flags,
                ..self.followed(config).cloned().unwrap_or_default()
            },
        }
    }
}

/// Who's followed instead of the main, if somebody is.
pub fn other_followed(config: &Config) -> Option<&str> {
    let main = config.main_character.as_deref().unwrap_or_default();
    let other = config.window_theme.follow.as_deref();
    other.filter(|name| !name.eq_ignore_ascii_case(main))
}

/// The theme that's shown, with its colours as they were picked.
pub fn shown(cx: &App) -> &EveTheme {
    &cx.global::<Theme>().eve
}

/// What's known of the theme of the character that's followed, or would be.
pub fn in_game(config: &Config, cx: &App) -> InGame {
    cx.global::<Theme>().found.in_game(config)
}

impl Theme {
    fn new(found: Found, config: &Config, font: SharedString) -> Theme {
        let eve = found.shown(config);
        let seeds = eve.seeds.readable();
        Theme {
            tinted: Tokens::tinted(&seeds),
            neutral: Tokens::neutral(&seeds),
            eve,
            found,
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

/// Read the theme (synchronously: it reads the game logs once, before the
/// window opens, so it doesn't flash Photon first), install it, and follow
/// the settings and EVE's files from then on.
pub fn init(font: SharedString, store: &Entity<Store>, cx: &mut App) {
    let config = store.read(cx).config().clone();
    let sources = Sources::locate(&config);
    let theme = Theme::new(sources.read(), &config, font);
    log(&theme.eve);
    log_ids(&Found::default(), &theme.found);
    cx.set_global(theme);
    restyle_kit(cx);
    watch(store, sources, cx);
}

/// The colours of the windows, for whoever has none to show: slow, as
/// [`eve_theme::locate`] is.
pub fn read_seeds(config: &Config) -> Seeds {
    Sources::locate(config).read().shown(config).seeds
}

/// The files the themes are read from.
#[derive(Clone, Default)]
struct Sources {
    main: Of,
    other: Of,
}

/// A character's files, if they're found.
#[derive(Clone, Default)]
struct Of {
    who: Option<String>,
    source: Option<Source>,
}

impl Of {
    fn read(&self) -> Read {
        Read {
            who: self.who.clone(),
            theme: self.source.as_ref().map(eve_theme::read),
        }
    }
}

impl Sources {
    /// Slow, as [`eve_theme::locate`] is.
    fn locate(config: &Config) -> Sources {
        let of = |who: Option<&str>| Of {
            who: who.map(String::from),
            source: who.and_then(|name| {
                eve_theme::locate(config, name)
                    .inspect_err(|e| eprintln!("Panel: EVE theme not found: {e}"))
                    .ok()
            }),
        };
        Sources {
            main: of(config.main_character.as_deref()),
            other: of(other_followed(config)),
        }
    }

    fn read(&self) -> Found {
        Found {
            main: self.main.read(),
            other: self.other.read(),
        }
    }

    fn stamp(&self) -> Vec<Option<SystemTime>> {
        let all = [&self.main.source, &self.other.source].into_iter();
        all.flatten().flat_map(Source::stamp).collect()
    }
}

/// Take in a change of the settings at once. Look for a change of who's
/// followed, the accounts or the settings folder (find the files again) and
/// for a change of the files (read them again).
fn watch(store: &Entity<Store>, mut sources: Sources, cx: &mut App) {
    type Key = (
        Option<String>,
        Option<String>,
        Option<PathBuf>,
        Option<SystemTime>,
    );
    let accounts = store.read(cx).accounts_path();
    // Which account a character is on may be found out later.
    let key_of = move |config: &Config| -> Key {
        (
            config.main_character.clone(),
            config.window_theme.follow.clone(),
            config.eve_settings_dir.clone(),
            std::fs::metadata(&accounts).and_then(|m| m.modified()).ok(),
        )
    };
    let config = store.read(cx).config();
    let mut key = key_of(config);
    let mut stamp = sources.stamp();
    let (wake, mut woken) = futures::channel::mpsc::unbounded();
    let mut before = config.window_theme.clone();
    cx.observe(store, move |store, cx| {
        let config = store.read(cx).config();
        if config.window_theme == before {
            return;
        }
        let follow = std::mem::replace(&mut before, config.window_theme.clone()).follow;
        if follow != before.follow {
            let _ = wake.unbounded_send(());
        }
        let config = config.clone();
        let found = cx.global::<Theme>().found.clone();
        set(found, &config, cx);
    })
    .detach();
    let store = store.clone();
    cx.spawn(async move |cx| loop {
        let timer = cx.background_executor().timer(POLL);
        futures::future::select(timer, woken.next()).await;
        let config = cx.update(|cx| store.read(cx).config().clone());
        let now = key_of(&config);
        if now != key {
            key = now;
            sources = cx
                .background_spawn(async move { Sources::locate(&config) })
                .await;
            stamp.clear();
        }
        let new_stamp = sources.stamp();
        if new_stamp == stamp && !stamp.is_empty() {
            continue;
        }
        stamp = new_stamp;
        let from = sources.clone();
        let found = cx.background_spawn(async move { from.read() }).await;
        cx.update(|cx| {
            let config = store.read(cx).config().clone();
            set(found, &config, cx)
        });
    })
    .detach();
}

/// Switch to what's to be shown now, and redraw every window. Another
/// character's is shown once it's read.
fn set(found: Found, config: &Config, cx: &mut App) {
    if config.window_theme.chosen().is_none() && found.in_game(config) == InGame::Looking {
        return;
    }
    let before = cx.global::<Theme>();
    let theme = Theme::new(found, config, before.font.clone());
    if theme.eve == before.eve && theme.found == before.found {
        return;
    }
    // One chosen in Settings is in config.toml, and may be being typed.
    if theme.eve.name != before.eve.name && config.window_theme.chosen().is_none() {
        log(&theme.eve);
    }
    log_ids(&before.found, &theme.found);
    cx.set_global(theme);
    restyle_kit(cx);
    cx.refresh_windows();
}

fn log(eve: &EveTheme) {
    let tint = if eve.only_tint_active {
        ", tinted only when focused"
    } else {
        ""
    };
    eprintln!("Panel: theme {}{tint}", quoted(&eve.name));
}

/// Most presets' IDs aren't confirmed: the log has those that are met.
fn log_ids(before: &Found, now: &Found) {
    for (before, now) in [(&before.main, &now.main), (&before.other, &now.other)] {
        let id = |read: &Read| read.theme.as_ref().and_then(|t| t.id.clone());
        match id(now) {
            Some(new) if id(before).as_ref() != Some(&new) => {
                eprintln!("Panel: EVE theme ID {}", quoted(&new))
            }
            _ => {}
        }
    }
}

/// What a file says, for the log: on one line, and not all of a long one.
fn quoted(text: &str) -> String {
    const MOST: usize = 80;
    let cut: String = text.chars().take(MOST).collect();
    let more = if cut.len() < text.len() { "…" } else { "" };
    format!("{cut:?}{more}")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_nothing_of_a_theme_that_is_still_looked_for() {
        let read = |who: &str, trouble: Option<Option<Trouble>>| Read {
            who: Some(who.into()),
            theme: trouble.map(|trouble| EveTheme {
                trouble,
                ..EveTheme::default()
            }),
        };
        let mut config = Config::build_default(1920, 1080);
        config.main_character = Some("Mira Testpilot".into());
        let mut found = Found::default();
        assert!(found.in_game(&config) == InGame::Looking);
        found.main = read("Mira Testpilot", None);
        assert!(found.in_game(&config) == InGame::NotFound);
        // Another is picked: the one before it doesn't count.
        config.window_theme.follow = Some("Tam Testpilot".into());
        assert!(found.in_game(&config) == InGame::Looking);
        found.other = read("Ana Prime", Some(None));
        assert!(found.in_game(&config) == InGame::Looking);
        found.other = read("Tam Testpilot", Some(Some(Trouble::Unknown)));
        assert!(found.in_game(&config) == InGame::Unknown);
        found.other = read("Tam Testpilot", Some(None));
        assert!(found.in_game(&config) == InGame::Known);
    }

    #[test]
    fn the_log_has_one_line_of_what_a_file_says() {
        assert_eq!(quoted("a\nb"), r#""a\nb""#);
        assert_eq!(quoted(&"é".repeat(90)), format!("\"{}\"…", "é".repeat(80)));
    }
}
