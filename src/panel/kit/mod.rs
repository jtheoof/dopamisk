//! The panel's widget kit: the components of docs/design.md, drawn with
//! the theme's tokens. Screens build their views from these and from
//! plain `div`s; no screen styles a control itself.
//!
//! - [`Button`]: ours (gpui-base behaviour, our look: outlined, cut
//!   corner, hand cursor, focus ring).
//! - [`Checkbox`], [`Radios`], [`Slider`]: ours, over gpui-base's
//!   unstyled widgets (focus, keys, accessibility).
//! - [`Colors`]: squares of colour to pick from.
//! - [`Dropdown`] (with [`Choices`]) and [`TextInput`] (with a number
//!   variant): GPUI Kit's `Select` and `Input` inside our field frame.
//! - [`search`]: what a search field over a list finds.
//! - [`CheckList`]: a field that opens a list of checkboxes with counts.
//! - [`Section`], [`FormRow`], [`GroupHeader`], [`HelpIcon`], [`Tip`],
//!   [`Note`], [`ButtonRow`]:
//!   layout and text.
//! - [`Act`]: what a button that copies or makes something says of it.
//! - [`Badge`]: what zKillboard tags a pilot with, in its colours.
//! - [`Beta`]: marks a feature that doesn't work everywhere yet.
//! - [`Link`]: a web address in text.
//! - [`NamedLine`]: a line of text with links in it, [`NameStop`]: the
//!   keyboard's way to them, [`MenuOn`]: a link with a menu.
//! - [`Tabs`]: a strip of tabs, closable or not; also the steps of a form.
//! - [`WideChoice`]: one of a few to pick from, with a line on what it is.
//! - [`side_buttons`]: hears the mouse's side buttons, for `history`.
//! - [`Table`] (with [`TableColumn`], and [`TableScroll`] kept by the
//!   view): sortable columns over rows drawn only where they're seen.
//! - [`ContextMenu`] of [`MenuItem`]s: what a right click on a row opens.
//! - [`KeyRecorder`] (with [`modifier_items`] for its modifier
//!   dropdown): records a hotkey as the config stores it.
//!
//! Widgets that keep their own state (`TextInput`, `Dropdown`, `Slider`)
//! hold it in an entity the screen's *view* creates; see the screen
//! pattern in `super` (mod.rs) for how to keep it in step.

// A kit: not every option of every widget is used by a screen.
#![allow(dead_code, unused_imports)]

mod act;
mod badge;
mod beta;
mod button;
mod check_list;
mod checkbox;
mod chevrons;
pub mod colors;
mod dropdown;
mod flag;
mod fold;
pub mod frame;
pub mod glyphs;
mod input;
mod key_recorder;
mod layout;
mod link;
mod menu;
mod names;
pub mod opportunity_art;
mod picture;
mod radio;
pub mod search;
mod share;
mod side_buttons;
mod slider;
mod spinner;
mod table;
mod tabs;
mod text_area;
mod wide_choice;

pub use act::{Act, ActLine};
pub use badge::Badge;
pub use beta::Beta;
pub use button::{Button, ButtonRow};
pub use check_list::{Bell, CheckLine, CheckList, Checked, Foot, Item as CheckItem};
pub use checkbox::{mark as check_mark, Checkbox};
pub use chevrons::chevrons;
pub use colors::Colors;
pub use dropdown::{Choice, Choices, Dropdown, Group};
pub use flag::flag;
pub use fold::FoldTitle;
pub use frame::Cut;
pub use input::{commit_typing, set_text, StepAction, TextInput};
pub use key_recorder::{keystroke_code, modifier_items, KeyRecorder};
pub use layout::{
    column, columns, cut_after, glow, has_two_columns, middle, page_room, row, scroll_by_key,
    section_room, swatch, tip_at, tooltip_beside, unsaved_line, FormRow, GroupHeader, HelpIcon,
    Legend, Note, Section, Sign, Tip, Tone, Truncated,
};
pub use link::{Link, NameLink};
pub use menu::{content_size, ContextMenu, Face, Groups, MenuItem, Switch};
pub use names::{MenuOn, NameStop, NamedLine};
pub use picture::{picture, ringed_face, square};
pub use radio::Radios;
pub use share::{meter, paint_ring, ring, small_ring, split_bar, thin_meter, Part};
pub use side_buttons::{side_buttons, takes_input};
pub use slider::Slider;
pub use spinner::Spinner;
pub use table::{always_there, fit_column, Page, Table, TableCell, TableColumn, TableScroll, ROW};
pub use tabs::{TabName, Tabs};
pub use text_area::TextArea;
pub use wide_choice::WideChoice;

pub use gpui_base::slider::{SliderEvent, SliderState, SliderValue};
pub use gpui_component::input::{InputEvent, InputState};
pub use gpui_component::select::{SelectEvent, SelectItem, SelectState};

/// The icons the panel uses beyond GPUI Kit's default set, served with
/// it (see `assets`).
pub mod icons {
    use gpui_kit_assets::IconName;

    pub const DISPLAY: IconName = IconName::Monitor;
    pub const CHARACTERS: IconName = IconName::Users;
    pub const SHORTCUTS: IconName = IconName::Keyboard;
    pub const THREATS: IconName = IconName::ShieldAlert;
    pub const MAP: IconName = IconName::Map;
    pub const HELP: IconName = IconName::CircleQuestionMark;
    pub const GITHUB: IconName = IconName::Github;
    pub const MINIMIZE: IconName = IconName::WindowMinimize;
    pub const CLOSE: IconName = IconName::WindowClose;
    /// Remove (a character from an account).
    pub const REMOVE: IconName = IconName::Close;
    /// Move a row up or down a list.
    pub const MOVE_UP: IconName = IconName::ChevronUp;
    pub const MOVE_DOWN: IconName = IconName::ChevronDown;
    pub const ZOOM_IN: IconName = IconName::Plus;
    pub const ZOOM_OUT: IconName = IconName::Minus;
    /// The same, along a row.
    pub const MOVE_LEFT: IconName = IconName::ChevronLeft;
    pub const MOVE_RIGHT: IconName = IconName::ChevronRight;
    pub const INTEL: IconName = IconName::Radio;
    pub const REPORTS: IconName = IconName::MessageSquareText;
    /// What came from EVE, if nothing says more of it.
    pub const EVE: IconName = IconName::Inbox;
    /// The Notifications window.
    pub const NOTIFICATIONS: IconName = IconName::Bell;
    pub const MAIL: IconName = IconName::Mail;
    /// A contract, as EVE draws one.
    pub const CONTRACT: IconName = IconName::ScrollText;
    /// Show it in a window of its own.
    pub const WINDOW: IconName = IconName::AppWindow;
    /// A window's options.
    pub const SETTINGS: IconName = IconName::SlidersHorizontal;
    /// Dopamisk's own settings.
    pub const GEAR: IconName = IconName::Settings;
    pub const ABOUT: IconName = IconName::Info;
    pub const QUIT: IconName = IconName::Power;
    /// Before words that ask for attention.
    pub const ALERT: IconName = IconName::TriangleAlert;
    /// A system reported clear.
    pub const CLEAR: IconName = IconName::Check;
    /// What intel is about, next to its name.
    pub const SYSTEM: IconName = IconName::Orbit;
    pub const PILOT: IconName = IconName::User;
    /// An NPC, as what's killed.
    pub const NPC: IconName = IconName::Bot;
    pub const MINING: IconName = IconName::Pickaxe;
    /// A Sovereignty Hub that's fought over, or will be.
    pub const CONTESTED: IconName = IconName::Flag;
    pub const PASTE: IconName = IconName::ClipboardPaste;
    /// A website that tells of mining sites.
    pub const GLOBE: IconName = IconName::Globe;
    pub const HOME: IconName = IconName::House;
    pub const COPY: IconName = IconName::Copy;
    /// Brings a client to the front.
    pub const TO_CLIENT: IconName = IconName::MonitorUp;
    /// Opens a website's page.
    pub const PAGE: IconName = IconName::ExternalLink;
    pub const COPY_IMAGE: IconName = IconName::Image;
    pub const ALERTS: IconName = IconName::Bell;
    /// Count from zero.
    pub const NEW_SESSION: IconName = IconName::ListRestart;
    /// Alerts turned off, for something.
    pub const NO_ALERTS: IconName = IconName::BellOff;
    /// Try what an alert does.
    pub const TRY: IconName = IconName::Play;
    /// Back to what it was at first.
    pub const RESET: IconName = IconName::RotateCcw;
    pub const EDIT: IconName = IconName::Pencil;
    /// A row's drag handle.
    pub const GRIP: IconName = IconName::GripVertical;
    pub const ASSETS: IconName = IconName::Boxes;
    /// Instead of an item's picture.
    pub const ITEM: IconName = IconName::Box;
    pub const DESTINATION: IconName = IconName::MapPin;
    pub const PIN: IconName = IconName::Pin;
    pub const HIDE: IconName = IconName::EyeOff;
    /// The player's filters.
    pub const FILTER: IconName = IconName::Funnel;
    /// Nearby as on the game's map, and as a row per jump.
    pub const GAME_MAP: IconName = IconName::Waypoints;
    pub const ROWS: IconName = IconName::Rows3;
    pub const RELOAD: IconName = IconName::RotateCw;
    /// Close all that's open in a list.
    pub const CLOSE_ALL: IconName = IconName::FoldVertical;
    /// Opens a row's menu, or a window's.
    pub const MENU: IconName = IconName::EllipsisVertical;
    /// A window's compact mode, to switch it on and off.
    pub const COMPACT: IconName = IconName::Shrink;
    pub const NOT_COMPACT: IconName = IconName::Expand;
    /// Of an item that opens a submenu.
    pub const SUBMENU: IconName = IconName::ChevronRight;

    pub fn search() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::opportunity_art::SEARCH)
    }

    /// The dropdown's arrow: a small filled `▾`, as in the client (not
    /// Lucide's outline chevron).
    pub fn caret_down() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::CARET_DOWN)
    }

    /// Empty a hold: its level goes down.
    pub fn empty_hold() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::EMPTY_HOLD)
    }

    /// What happened lately: waves from a dot, as on EVE's button for
    /// its notifications.
    pub fn history() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::HISTORY)
    }

    /// The Intel Scanner: waves that go up from a dot, as on EVE's button
    /// for its Directional Scanner.
    pub fn scanner() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::SCANNER)
    }

    /// A link to a scan on dscan.info: a radar, open at a corner.
    pub fn dscan_link() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::DSCAN_LINK)
    }

    /// Where my character is: a dot in a ring with four ticks, as on the
    /// client's map.
    pub fn focus() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FOCUS)
    }

    /// All of it in the window: four corners.
    pub fn fit() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FIT)
    }

    /// The caret of what's closed in a list: `caret_down` when it's open.
    pub fn caret_right() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::CARET_RIGHT)
    }

    /// The signs in the flags of who's a friend, as in the client.
    pub fn flag_star() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_STAR)
    }

    pub fn flag_plus() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_PLUS)
    }

    pub fn flag_equal() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_EQUAL)
    }

    pub fn flag_minus() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_MINUS)
    }

    /// Two more of the overview's: of one's fleet, and of who may be shot.
    pub fn flag_dot() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_DOT)
    }

    pub fn flag_triangle() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::FLAG_TRIANGLE)
    }

    /// zKillboard, and a kill it told of: after its mark.
    pub fn zkillboard() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::ZKILLBOARD)
    }

    /// A pilot whose portrait isn't there: [`PILOT`] is one of my own.
    pub fn portrait() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::PORTRAIT)
    }

    /// Who the main is: a crown, as a star is the flag of one's own.
    pub fn main() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::CROWN)
    }

    /// A website that watches systems: a tower with an eye on top.
    pub fn website() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::TOWER_EYE)
    }

    /// The player's own Probe Scanner results.
    pub fn probe() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::PROBE)
    }

    /// A ship, whatever its class.
    pub fn ship() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::SHIP)
    }

    /// Who went through a system.
    pub fn stargate() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::STARGATE)
    }

    /// A capsule: an egg with a window.
    pub fn pod() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::POD)
    }

    pub fn wormhole() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::WORMHOLE)
    }

    pub fn wormhole_closed() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::WORMHOLE_CLOSED)
    }

    /// Dopamisk itself, where it says something: the pill, in one colour.
    pub fn dopamisk() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::DOPAMISK)
    }

    /// The caret pointing up: a table's column sorted smallest first.
    pub fn caret_up() -> gpui_component::Icon {
        gpui_component::Icon::empty().path(super::assets::CARET_UP)
    }
}

/// GPUI Kit's default icons plus the panel's own (see `icons`).
pub mod assets {
    use std::borrow::Cow;

    use gpui::{AssetSource, Result, SharedString};

    gpui_kit_assets::icon_assets!(
        Extra,
        [
            Monitor,
            MonitorUp,
            Users,
            Keyboard,
            Map,
            ShieldAlert,
            CircleQuestionMark,
            GripVertical,
            Radio,
            Mail,
            MessageSquareText,
            AppWindow,
            SlidersHorizontal,
            Settings,
            Orbit,
            Bot,
            Pickaxe,
            Flag,
            Power,
            Info,
            ClipboardPaste,
            Copy,
            House,
            ExternalLink,
            Image,
            Bell,
            BellOff,
            Play,
            Pause,
            Pencil,
            EllipsisVertical,
            ChevronRight,
            Shrink,
            Expand,
            Boxes,
            ScrollText,
            Box,
            MapPin,
            Pin,
            EyeOff,
            RotateCcw,
            RotateCw,
            ListRestart,
            FoldVertical,
            Globe,
            Funnel,
            Waypoints,
            Rows3,
            // The pages of the EVE tab.
            Drone,
            Star,
            StarFill,
        ]
    );

    /// Our own icons, drawn for the panel.
    pub const CARET_DOWN: &str = "icons/dopamisk/caret-down.svg";
    const CARET_DOWN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 3h8L5 7.5z" fill="currentColor"/></svg>"#;

    pub const CARET_UP: &str = "icons/dopamisk/caret-up.svg";
    const CARET_UP_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 7.5h8L5 3z" fill="currentColor"/></svg>"#;

    pub const CARET_RIGHT: &str = "icons/dopamisk/caret-right.svg";
    const CARET_RIGHT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M3 1v8L7.5 5z" fill="currentColor"/></svg>"#;

    pub const EMPTY_HOLD: &str = "icons/dopamisk/empty-hold.svg";
    const EMPTY_HOLD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"><path d="M1.700 1.700v12.600h12.600V1.700"/><path d="M4 12.300h8" stroke-width="2.200"/><path d="M8 1.500v6.800M5.300 5.700 8 8.400l2.700-2.700"/></svg>"#;

    pub const HISTORY: &str = "icons/dopamisk/history.svg";
    const HISTORY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="3.500" cy="12.500" r="1.900" fill="currentColor"/><path d="M2 7.300a6.700 6.700 0 0 1 6.700 6.700M2 2.500a11.500 11.500 0 0 1 11.500 11.500" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#;

    pub const SCANNER: &str = "icons/dopamisk/scanner.svg";
    const SCANNER_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="13.400" r="1.700" fill="currentColor"/><path d="M4.300 9.700a5.600 5.600 0 0 1 7.400 0M1.200 5.900a10.400 10.400 0 0 1 13.600 0" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#;

    pub const DSCAN_LINK: &str = "icons/dopamisk/dscan-link.svg";
    const DSCAN_LINK_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="1.700" fill="currentColor"/><path d="M8 14.600A6.600 6.600 0 1 1 14.600 8M8 11.300A3.300 3.300 0 1 1 11.300 8M8 8l4.800 4.800" fill="none" stroke="currentColor" stroke-width="1.500"/></svg>"#;

    pub const FOCUS: &str = "icons/dopamisk/focus.svg";
    const FOCUS_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle cx="10" cy="10" r="2.500" fill="currentColor"/><path d="M10 4.500a5.500 5.500 0 1 1 0 11a5.500 5.500 0 1 1 0-11zM10 0v5M10 15v5M0 10h5M15 10h5" fill="none" stroke="currentColor" stroke-width="1.500"/></svg>"#;
    pub const FIT: &str = "icons/dopamisk/fit.svg";
    const FIT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M2 7V2h5M13 2h5v5M18 13v5h-5M7 18H2v-5" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#;

    pub const FLAG_STAR: &str = "icons/dopamisk/flag-star.svg";
    const FLAG_STAR_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M5 .8l1.300 2.800 3 .4-2.200 2.100.5 3L5 7.700 2.400 9.100l.5-3L.7 4l3-.4z" fill="currentColor"/></svg>"#;

    pub const FLAG_PLUS: &str = "icons/dopamisk/flag-plus.svg";
    const FLAG_PLUS_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M4 1h2v3h3v2H6v3H4V6H1V4h3z" fill="currentColor"/></svg>"#;

    pub const FLAG_EQUAL: &str = "icons/dopamisk/flag-equal.svg";
    const FLAG_EQUAL_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 2h8v2H1zM1 6h8v2H1z" fill="currentColor"/></svg>"#;

    pub const FLAG_DOT: &str = "icons/dopamisk/flag-dot.svg";
    const FLAG_DOT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="2.500" fill="currentColor"/></svg>"#;

    pub const FLAG_TRIANGLE: &str = "icons/dopamisk/flag-triangle.svg";
    const FLAG_TRIANGLE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M5 1.500l4 7H1z" fill="currentColor"/></svg>"#;

    pub const FLAG_MINUS: &str = "icons/dopamisk/flag-minus.svg";
    const FLAG_MINUS_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M1 4h8v2H1z" fill="currentColor"/></svg>"#;

    pub const ZKILLBOARD: &str = "icons/dopamisk/zkillboard.svg";
    const ZKILLBOARD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1.500 2.500h13M2.700 6h10.600L8 13.300z" fill="none" stroke="currentColor" stroke-width="1.600"/></svg>"#;

    pub const PORTRAIT: &str = "icons/dopamisk/portrait.svg";
    const PORTRAIT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1.700 1.700h12.600v12.600H1.700z" fill="none" stroke="currentColor" stroke-width="1.400"/><circle cx="8" cy="6.300" r="2.400" fill="currentColor"/><path d="M3.500 14c0-2.700 1.800-4 4.500-4s4.500 1.300 4.500 4z" fill="currentColor"/></svg>"#;

    pub const CROWN: &str = "icons/dopamisk/crown.svg";
    const CROWN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M1 3l3 2.500L7 1l3 4.500L13 3l-1 6H2zM2 10h10v2H2z" fill="currentColor"/></svg>"#;

    pub const TOWER_EYE: &str = "icons/dopamisk/tower-eye.svg";
    const TOWER_EYE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"><path d="M2 4Q8 -.6 14 4Q8 8.600 2 4z"/><path d="M8 2.600v2.800" stroke-width="1.600"/><path d="M6.700 8.200 5.600 14.500M9.300 8.200l1.100 6.300M4 14.500h8"/></svg>"#;

    /// Probes in formation: what they scan overlaps.
    pub const PROBE: &str = "icons/dopamisk/probe.svg";
    const PROBE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.300"><circle cx="8" cy="5.750" r="4.600"/><circle cx="5.400" cy="10.250" r="4.600"/><circle cx="10.600" cy="10.250" r="4.600"/></svg>"#;

    /// The same drawing for a symbol, with the room around it that its family
    /// has, and for an icon, without: as large as the others then.
    macro_rules! drawing {
        ($view:literal, $shape:ident) => {
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox=""#,
                $view,
                r#"" stroke="black" stroke-width="1.3">"#,
                $shape!(),
                "</svg>"
            )
            .as_bytes()
        };
    }

    /// The map's, for a ship nobody knows the class of.
    macro_rules! unknown_ship {
        () => {
            r#"<path d="M8 2l1.5 4.500L13.5 10v1.500l-4-.8V13h-3v-2.300l-4 .8V10l4-3.500z" fill="none"/>"#
        };
    }
    pub const UNKNOWN_SHIP_SVG: &[u8] = drawing!("0 0 16 16", unknown_ship);
    pub const SHIP: &str = "icons/dopamisk/ship.svg";
    const SHIP_SVG: &[u8] = drawing!("1.1 .6 13.8 13.8", unknown_ship);

    /// As in EVE's overview, drawn by us.
    macro_rules! stargate {
        () => {
            r#"<path d="M4.200 3.300A6 6 0 1 1 4.200 12.700" fill-opacity=".3" stroke-linecap="round"/><path d="M1.600 4.800 7.400 8l-5.800 3.200z" stroke="none"/>"#
        };
    }
    pub const STARGATE_SVG: &[u8] = drawing!("0 0 16 16", stargate);
    pub const STARGATE: &str = "icons/dopamisk/stargate.svg";
    const STARGATE_ICON_SVG: &[u8] = drawing!("1.3 1.2 13.6 13.6", stargate);

    pub const POD: &str = "icons/dopamisk/pod.svg";
    const POD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 1.400c2.900 0 4.500 3.100 4.500 6.700s-1.700 6.500-4.500 6.500-4.500-2.900-4.500-6.500S5.100 1.400 8 1.400z" fill="none" stroke="currentColor" stroke-width="1.400"/><circle cx="8" cy="6.300" r="1.700" fill="currentColor"/></svg>"#;

    /// Like the one EVE's overview has for a wormhole, but our own drawing.
    pub const WORMHOLE: &str = "icons/dopamisk/wormhole.svg";
    pub const WORMHOLE_SVG: &[u8] = include_bytes!("../../../assets/wormhole.svg");
    pub const WORMHOLE_CLOSED: &str = "icons/dopamisk/wormhole-closed.svg";
    const WORMHOLE_CLOSED_SVG: &[u8] = include_bytes!("../../../assets/wormhole-closed.svg");

    pub const DOPAMISK: &str = "icons/dopamisk/dopamisk.svg";
    const DOPAMISK_SVG: &[u8] = include_bytes!("../../../assets/icon-tray.svg");

    pub struct Assets;

    impl AssetSource for Assets {
        fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
            if let Some(svg) = super::glyphs::at(path) {
                return Ok(Some(Cow::Borrowed(svg)));
            }
            if let Some(svg) = super::opportunity_art::at(path) {
                return Ok(Some(Cow::Borrowed(svg)));
            }
            if path == CARET_DOWN {
                return Ok(Some(Cow::Borrowed(CARET_DOWN_SVG)));
            }
            if path == CARET_UP {
                return Ok(Some(Cow::Borrowed(CARET_UP_SVG)));
            }
            if path == CARET_RIGHT {
                return Ok(Some(Cow::Borrowed(CARET_RIGHT_SVG)));
            }
            if path == FOCUS {
                return Ok(Some(Cow::Borrowed(FOCUS_SVG)));
            }
            if path == FIT {
                return Ok(Some(Cow::Borrowed(FIT_SVG)));
            }
            if path == FLAG_STAR {
                return Ok(Some(Cow::Borrowed(FLAG_STAR_SVG)));
            }
            if path == FLAG_PLUS {
                return Ok(Some(Cow::Borrowed(FLAG_PLUS_SVG)));
            }
            if path == FLAG_EQUAL {
                return Ok(Some(Cow::Borrowed(FLAG_EQUAL_SVG)));
            }
            if path == FLAG_DOT {
                return Ok(Some(Cow::Borrowed(FLAG_DOT_SVG)));
            }
            if path == FLAG_TRIANGLE {
                return Ok(Some(Cow::Borrowed(FLAG_TRIANGLE_SVG)));
            }
            if path == FLAG_MINUS {
                return Ok(Some(Cow::Borrowed(FLAG_MINUS_SVG)));
            }
            if path == ZKILLBOARD {
                return Ok(Some(Cow::Borrowed(ZKILLBOARD_SVG)));
            }
            if path == PORTRAIT {
                return Ok(Some(Cow::Borrowed(PORTRAIT_SVG)));
            }
            if path == CROWN {
                return Ok(Some(Cow::Borrowed(CROWN_SVG)));
            }
            if path == TOWER_EYE {
                return Ok(Some(Cow::Borrowed(TOWER_EYE_SVG)));
            }
            if path == PROBE {
                return Ok(Some(Cow::Borrowed(PROBE_SVG)));
            }
            if path == SHIP {
                return Ok(Some(Cow::Borrowed(SHIP_SVG)));
            }
            if path == STARGATE {
                return Ok(Some(Cow::Borrowed(STARGATE_ICON_SVG)));
            }
            if path == POD {
                return Ok(Some(Cow::Borrowed(POD_SVG)));
            }
            if path == WORMHOLE {
                return Ok(Some(Cow::Borrowed(WORMHOLE_SVG)));
            }
            if path == WORMHOLE_CLOSED {
                return Ok(Some(Cow::Borrowed(WORMHOLE_CLOSED_SVG)));
            }
            if path == DOPAMISK {
                return Ok(Some(Cow::Borrowed(DOPAMISK_SVG)));
            }
            if path == SCANNER {
                return Ok(Some(Cow::Borrowed(SCANNER_SVG)));
            }
            if path == DSCAN_LINK {
                return Ok(Some(Cow::Borrowed(DSCAN_LINK_SVG)));
            }
            if path == EMPTY_HOLD {
                return Ok(Some(Cow::Borrowed(EMPTY_HOLD_SVG)));
            }
            if path == HISTORY {
                return Ok(Some(Cow::Borrowed(HISTORY_SVG)));
            }
            // Ours first: the Kit's set errs on a path it doesn't have.
            match Extra.load(path)? {
                Some(found) => Ok(Some(found)),
                None => gpui_kit_assets::Assets.load(path),
            }
        }

        fn list(&self, path: &str) -> Result<Vec<SharedString>> {
            let mut all = gpui_kit_assets::Assets.list(path)?;
            all.extend(Extra.list(path)?);
            Ok(all)
        }
    }
}
