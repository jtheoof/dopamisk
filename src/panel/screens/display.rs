//! The Display screen. Previews (size, opacity, frame rate, monitor), the client list, and keeping Dopamisk in the tray. To port from the iced panel
//! (`crate::config_panel`), following the screen pattern (see
//! docs/gpui-panel.md).

use gpui::{Context, Entity, IntoElement, Render, Window};
use gpui_kit_assets::IconName;

use super::{coming_soon, Screen, Shared};
use crate::panel::kit::icons;

pub struct Display;

impl Screen for Display {
    const TITLE: &'static str = "Display";
    const ICON: IconName = icons::DISPLAY;
    type View = DisplayView;

    fn new(_shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Display
    }

    fn view(
        _state: Entity<Self>,
        _shared: &Shared,
        _window: &mut Window,
        _cx: &mut Context<DisplayView>,
    ) -> DisplayView {
        DisplayView
    }
}

pub struct DisplayView;

impl Render for DisplayView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        coming_soon("Previews (size, opacity, frame rate, monitor), the client list, and keeping Dopamisk in the tray.")
    }
}
