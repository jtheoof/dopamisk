//! The Threats screen. The Local and grid scanners and their alerts. To port from the iced panel
//! (`crate::config_panel`), following the screen pattern (see
//! docs/gpui-panel.md).

use gpui::{Context, Entity, IntoElement, Render, Window};
use gpui_kit_assets::IconName;

use super::{coming_soon, Screen, Shared};
use crate::panel::kit::icons;

pub struct Threats;

impl Screen for Threats {
    const TITLE: &'static str = "Threats";
    const ICON: IconName = icons::THREATS;
    type View = ThreatsView;

    fn new(_shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Threats
    }

    fn view(
        _state: Entity<Self>,
        _shared: &Shared,
        _window: &mut Window,
        _cx: &mut Context<ThreatsView>,
    ) -> ThreatsView {
        ThreatsView
    }
}

pub struct ThreatsView;

impl Render for ThreatsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        coming_soon("The Local and grid scanners and their alerts.")
    }
}
