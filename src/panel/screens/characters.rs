//! The Characters screen. The cycle order, the main character, and a hotkey per character. To port from the iced panel
//! (`crate::config_panel`), following the screen pattern (see
//! docs/gpui-panel.md).

use gpui::{Context, Entity, IntoElement, Render, Window};
use gpui_kit_assets::IconName;

use super::{coming_soon, Screen, Shared};
use crate::panel::kit::icons;

pub struct Characters;

impl Screen for Characters {
    const TITLE: &'static str = "Characters";
    const ICON: IconName = icons::CHARACTERS;
    type View = CharactersView;

    fn new(_shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Characters
    }

    fn view(
        _state: Entity<Self>,
        _shared: &Shared,
        _window: &mut Window,
        _cx: &mut Context<CharactersView>,
    ) -> CharactersView {
        CharactersView
    }
}

pub struct CharactersView;

impl Render for CharactersView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        coming_soon("The cycle order, the main character, and a hotkey per character.")
    }
}
