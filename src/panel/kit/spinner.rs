//! Spinner: a small turning icon beside what a job is doing. Ours, not
//! GPUI Kit's: the panel runs with animations off (see `app::run`), which
//! stop that one, and a spinner that stands still says the job is stuck.

use std::time::{Duration, Instant};

use gpui::{percentage, prelude::*, App, IntoElement, RenderOnce, Transformation, Window};
use gpui_component::{Icon, IconName};

use crate::panel::theme::{color, size, tokens};

/// One turn.
const TURN: Duration = Duration::from_millis(800);

#[derive(IntoElement, Default)]
pub struct Spinner;

impl Spinner {
    pub fn new() -> Self {
        Spinner
    }
}

/// `icon` as it's turned after `past`.
pub(super) fn turned(icon: Icon, past: Duration) -> Icon {
    let turns = past.as_secs_f32() / TURN.as_secs_f32();
    icon.transform(Transformation::rotate(percentage(turns.fract())))
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let start = window.use_keyed_state("spinner-start", cx, |_, _| Instant::now());
        let past = start.read(cx).elapsed();
        // Draw the next angle in the next frame, for as long as it shows.
        window.request_animation_frame();
        let icon = Icon::new(IconName::Loader)
            .size(size::ICON)
            .text_color(color(t.text_secondary));
        turned(icon, past)
    }
}
