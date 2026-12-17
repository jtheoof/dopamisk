//! The Hotkeys screen. Cycling with the keyboard and mouse, and the toggle hotkeys. To port from the iced panel
//! (`crate::config_panel`), following the screen pattern (see
//! docs/gpui-panel.md).

use gpui::{Context, Entity, IntoElement, Render, Window};
use gpui_kit_assets::IconName;

use super::{coming_soon, Screen, Shared};
use crate::panel::kit::icons;

pub struct Hotkeys;

impl Screen for Hotkeys {
    const TITLE: &'static str = "Hotkeys";
    const ICON: IconName = icons::HOTKEYS;
    type View = HotkeysView;

    fn new(_shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Hotkeys
    }

    fn view(
        _state: Entity<Self>,
        _shared: &Shared,
        _window: &mut Window,
        _cx: &mut Context<HotkeysView>,
    ) -> HotkeysView {
        HotkeysView
    }
}

pub struct HotkeysView;

impl Render for HotkeysView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        coming_soon("Cycling with the keyboard and mouse, and the toggle hotkeys.")
    }
}
