//! What zKillboard tags a pilot with, as it draws them.

use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{Rgb, WHITE};
use crate::pilots::tags::Mark;
use gpui::prelude::*;
use gpui::{div, App, SharedString, Window};

/// White on the tag's own colour, the same in every theme, with a lighter
/// edge: the darkest of them would be lost on our surfaces.
#[derive(IntoElement)]
pub struct Badge {
    mark: Mark,
    said: SharedString,
}

impl Badge {
    pub fn new(mark: Mark, said: impl Into<SharedString>) -> Self {
        Badge {
            mark,
            said: said.into(),
        }
    }
}

impl RenderOnce for Badge {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let fill = Rgb(self.mark.color());
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::POPUP_TAG)
            .px(size::S4)
            .border_1()
            .border_color(color(edge(fill)))
            .bg(color(fill))
            .whitespace_nowrap()
            .text_size(text::DETAIL)
            .text_color(color(WHITE))
            .child(self.said)
    }
}

/// The same colour, lighter by no more than it takes to be seen on our
/// surfaces, about 3:1 on the lightest of them.
pub(super) fn edge(fill: Rgb) -> Rgb {
    const SEEN: f32 = 0.16;
    let channels = fill.channels().map(u32::from);
    let most = channels.into_iter().max().unwrap_or(0).max(1);
    let [r, g, b] = channels.map(|c| c * 0xd0 / most);
    let bright = Rgb(r << 16 | g << 8 | b);
    let steps = || (0..=10u8).map(|i| f32::from(i) / 10.);
    let lighter = steps().map(|by| fill.mix(bright, by));
    let mut paler = lighter.chain(steps().map(|by| bright.mix(WHITE, by)));
    paler.find(|c| c.luminance() >= SEEN).unwrap_or(WHITE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::tokens::{Tokens, BLACK, PRESETS};
    use crate::pilots::tags::{Level, Tag};

    #[test]
    fn badges_are_read_and_seen_in_every_theme() {
        let levels = [
            None,
            Some(Level::Low),
            Some(Level::Medium),
            Some(Level::High),
        ];
        let fills = Tag::ALL.into_iter().flat_map(|tag| {
            levels.map(|level| {
                Rgb(Mark {
                    tag,
                    count: 1,
                    level,
                }
                .color())
            })
        });
        for fill in fills {
            assert!(fill.contrast(WHITE) >= 4.5, "{fill:?}");
            for preset in &PRESETS {
                for t in [
                    Tokens::tinted(&preset.seeds),
                    Tokens::neutral(&preset.seeds),
                ] {
                    let still = [t.surface, t.surface_popup, t.surface_raised, BLACK];
                    let lit = [t.hover, t.selected];
                    let on = still
                        .map(|s| (s, 2.5))
                        .into_iter()
                        .chain(lit.map(|s| (s, 1.5)));
                    for (on, least) in on {
                        let seen = edge(fill).contrast(on);
                        assert!(seen >= least, "{fill:?} on {}: {seen:.2}", preset.name);
                    }
                }
            }
        }
    }
}
