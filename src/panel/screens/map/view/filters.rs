//! What the card says of a system that's also a map filter: a click shows it
//! on the map, and a second one goes back. Who holds it, what's counted there
//! in the last hour, and how far it is.

use gpui::{
    div, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, KeyDownEvent, Role,
    SharedString, Stateful, Window,
};
use gpui_component::Icon;

use super::MapView;
use crate::map::colors::{said_of, short_count, Mode};
use crate::panel::kit::{frame, icons, Legend, Tip as _, Truncated};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::intel_card::ROW;
use crate::panel::screens::map::canvas::{logo_of, number_ink, quiet_fill, quiet_ink};
use crate::panel::screens::map::{Away, Tab};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots::pictures::Picture;

/// The counts, by names short enough for one line.
const COUNTS: [(Mode, &str); 4] = [
    (Mode::Jumps, "Jumps"),
    (Mode::Kills, "Ships"),
    (Mode::Pods, "Pods"),
    (Mode::NpcKills, "NPC"),
];

/// What a part of the card says, for its tooltip and for a screen reader,
/// which has to hear as well what the tooltip's reader sees.
pub(super) struct Said {
    pub tip: String,
    pub spoken: String,
}

impl From<String> for Said {
    fn from(tip: String) -> Self {
        let spoken = tip.replace('\n', ", ");
        Said { tip, spoken }
    }
}

/// How many digits the narrow card has room for, beside the names.
const NARROW_ROOM: usize = 12;

fn icon_of(mode: Mode) -> Icon {
    match mode {
        Mode::Kills => icons::ship(),
        Mode::Pods => icons::pod(),
        Mode::NpcKills => Icon::new(icons::NPC),
        _ => icons::stargate(),
    }
}

/// A number on its colour on the map: grey with no `fill`.
fn pill(said: String, fill: Option<Rgb>, t: &Tokens) -> Div {
    let ink = fill.map_or_else(|| quiet_ink(t), number_ink);
    div()
        .flex()
        .flex_none()
        .justify_center()
        .h(size::S16)
        .min_w(size::MAP_COUNT)
        .px(size::S4)
        .rounded_full()
        .line_height(size::S16)
        .bg(color(fill.unwrap_or_else(|| quiet_fill(t))))
        .text_color(color(ink))
        .child(said)
}

/// The numbers as on the map, where a `narrow` line has room for so much:
/// shorter all together, as one alone would look like another kind.
fn said_in_line(counts: [u32; 4], narrow: bool) -> [String; 4] {
    let whole = counts.map(|n| short_count(n, |_| true));
    let long = whole.iter().map(String::len).sum::<usize>() > NARROW_ROOM;
    match narrow && long {
        true => counts.map(|n| short_count(n, |said| said.len() < 4)),
        false => whole,
    }
}

/// Says that it's the map's filter now, besides the frame.
pub(super) fn funnel(t: &Tokens) -> Icon {
    let icon = Icon::new(icons::FILTER).size(size::S12).flex_none();
    icon.text_color(color(t.text_strong))
}

impl MapView {
    /// What a filter of the map is set with, framed while it's that.
    /// `said` is what it is, for its tooltip and screen readers; what it
    /// does is added.
    pub(super) fn filters(
        &self,
        element: Div,
        mode: Mode,
        system: usize,
        said: impl Into<Said>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let map = self.state.read(cx);
        let lit = map.is_lit(mode, system);
        let does = match (lit, mode) {
            (true, _) => format!("Back to {}", map.before.mode().name()),
            (_, Mode::JumpRange) => "Show the jump range from here".to_string(),
            _ => "Show on the map".to_string(),
        };
        let Said { tip, spoken } = said.into();
        let and = |said: String, with: &str| match said.is_empty() {
            true => does.clone(),
            false => format!("{said}{with}{does}"),
        };
        let said = Said {
            tip: and(tip, "\n"),
            spoken: and(spoken, ", "),
        };
        let t = tokens(window, cx);
        let edge = if lit { t.text_strong } else { t.surface_popup };
        let element = element.border_1().border_color(color(edge));
        self.acts(mode.key(), element, said, window, cx, move |view, cx| {
            let in_way = view.timers_in_way(cx);
            view.state
                .update(cx, |map, cx| map.filter_by(mode, system, in_way, cx));
        })
        .aria_selected(lit)
    }

    /// A part of the card to click, or to press by the keyboard.
    pub(super) fn acts(
        &self,
        id: &'static str,
        element: Div,
        said: impl Into<Said>,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + Clone + 'static,
    ) -> Stateful<Div> {
        let focus = window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        let ring = frame::shows_ring(&focus, window);
        let (t, by_key) = (tokens(window, cx), act.clone());
        let Said { tip, spoken } = said.into();
        element
            .id(id)
            // What's quiet in it isn't while it's pointed at.
            .group(ROW)
            .role(Role::Button)
            .aria_label(SharedString::from(spoken))
            .track_focus(&focus)
            .relative()
            .cursor_pointer()
            .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .on_click(cx.listener(move |view, ev: &ClickEvent, _, cx| {
                if frame::is_follow(ev) {
                    act(view, cx);
                }
            }))
            .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, _, cx| {
                if frame::follows(ev) {
                    cx.stop_propagation();
                    by_key(view, cx);
                }
            }))
            .legend(Legend::from(SharedString::from(tip)))
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }

    /// The logo of who holds the system picked. None: there's none to wait
    /// for, and no room is kept for it.
    fn card_logo(
        &self,
        system: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let map = self.state.read(cx);
        let pilots = map.shared.pilots.clone();
        let holder = map.status.holders.as_ref()?.get(&system).copied();
        let Some(holder) = holder.filter(|_| map.settings.pictures) else {
            pilots.update(cx, |p, _| p.close(Viewer::MapCard));
            return None;
        };
        let side = f32::from(size::MAP_CARD_LOGO) * window.scale_factor();
        let side = side.round() as u32;
        let wanted = logo_of(holder, side);
        // The large one can't be had: the small one beats none.
        let small = logo_of(holder, side.min(crate::pilots::pictures::SIDE));
        let known = pilots.read(cx);
        let mut pictures: Vec<(Picture, u32)> = vec![wanted];
        let mut drawn = known.drawn(wanted.0, wanted.1);
        if matches!(drawn, Drawn::Nothing) && small != wanted {
            pictures.push(small);
            drawn = known.drawn(small.0, small.1);
        }
        if let Some(missing) = known.missing_pictures(Viewer::MapCard, pictures) {
            let pilots = pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::MapCard, cx);
                    p.want(Viewer::MapCard, missing, cx);
                })
            });
        }
        let room = div().flex_none().size(size::MAP_CARD_LOGO);
        match drawn {
            Drawn::There(logo) => Some(room.child(img(logo).size_full()).into_any_element()),
            Drawn::Waiting => Some(room.into_any_element()),
            Drawn::Nothing => None,
        }
    }

    /// The system's name, which leads to its page, over who holds it, both
    /// beside their logo; and the card's `buttons`.
    pub(super) fn card_header(
        &self,
        system: usize,
        name: Stateful<Div>,
        buttons: Div,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let logo = self.card_logo(system, window, cx);
        let holder = self.state.read(cx).head(system, cx).holder;
        let high = self.header_high(system, cx);
        let holder = holder.map(|(_, name)| {
            let lit = self.state.read(cx).is_lit(Mode::Sovereignty, system);
            let line = Self::quiet_line(t)
                .max_w_full()
                .child(div().min_w_0().truncate().child(name.clone()))
                .children(lit.then(|| funnel(t)));
            // It may be cut off.
            let said = format!("Held by {name}");
            let line = self.filters(line, Mode::Sovereignty, system, said, window, cx);
            // As wide as what it says.
            div().flex().child(line)
        });
        let places = div()
            .flex()
            .child(self.region_of_card(system, t, window, cx))
            .child(self.distance(system, t, window, cx));
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(name.px(size::S4).text_size(text::HEADER))
                    .child(buttons),
            )
            .children(holder)
            .child(places);
        div()
            .id("title")
            .flex()
            .flex_none()
            .h(px(high))
            .pl(size::S4)
            .when(logo.is_some(), |d| d.pl(size::S8))
            .gap(size::S4)
            .children(logo)
            .child(words)
    }

    /// How high that is, with the room under it.
    pub(super) fn header_high(&self, system: usize, cx: &gpui::App) -> f32 {
        let held = self.state.read(cx).head(system, cx).holder.is_some();
        let high = match held {
            true => size::MAP_CARD_LOGO,
            false => size::MAP_CARD_LOGO - size::MAP_FACT,
        };
        f32::from(high + size::S4)
    }

    /// A line under the name.
    fn quiet_line(t: &Tokens) -> Div {
        div()
            .flex()
            .items_center()
            .gap(size::S4)
            .h(size::MAP_FACT)
            .px(size::S4)
            .text_color(color(t.text_secondary))
    }

    /// How high what's counted there is, as [`Self::counts`] draws it.
    pub(super) fn counts_high(&self, cx: &gpui::App) -> f32 {
        match self.state.read(cx).status.activity {
            Some(_) => size::POPUP_ROW.into(),
            None => 0.0,
        }
    }

    /// What's counted in a system, each number on the colour it has on the
    /// map: none before EVE told.
    pub(super) fn counts(
        &self,
        system: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let activity = self.state.read(cx).status.activity.as_ref()?;
        let activity = activity.get(&system).copied().unwrap_or_default();
        // There's no room for the icons as well, nor for parts as wide as
        // each other.
        let narrow = self.card_wide(system, cx) < size::MAP_CARD;
        let mut line = div().flex().flex_none().px(size::S8).gap(match narrow {
            true => size::S2,
            false => size::S4,
        });
        let counted = COUNTS.map(|(mode, _)| mode.counted(&activity).unwrap_or_default());
        let numbers = said_in_line(counted.map(|(n, _)| n), narrow);
        for (((mode, name), (n, fill)), number) in COUNTS.into_iter().zip(counted).zip(numbers) {
            let part = div()
                .flex()
                .items_center()
                .justify_center()
                .h(size::POPUP_ROW)
                .bg(color(t.control_fill_neutral))
                .text_size(text::COUNT)
                .text_color(color(t.text))
                .whitespace_nowrap()
                .map(|d| match narrow {
                    true => d.flex_auto().gap(size::S2),
                    false => {
                        let icon = icon_of(mode).size(size::S12).flex_none();
                        d.flex_1().gap(size::S4).child(icon)
                    }
                })
                .child(name)
                .child(pill(number, fill.map(Rgb), t));
            let said = said_of(mode, n);
            line = line.child(self.filters(part, mode, system, said, window, cx));
        }
        Some(line)
    }

    /// Its region, which opens; only its name if that's what is open.
    fn region_of_card(
        &self,
        system: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let map = self.state.read(cx);
        let region = map.region_of(system);
        let name = map.data.region(region).map_or("", |r| r.name.as_str());
        let place = Self::quiet_line(t).min_w_0().border_1();
        let place = place.border_color(gpui::transparent_black());
        if map.tab == Tab::Region(region) {
            let name = Truncated::new("region", name);
            return place.child(div().min_w_0().child(name)).into_any_element();
        }
        let said = format!("Open the map of {name}");
        let place = place.child(div().min_w_0().truncate().child(name));
        let open = move |view: &mut Self, cx: &mut Context<Self>| {
            view.state.update(cx, |map, cx| {
                map.open(Tab::Region(region), cx);
                map.show(system, cx);
            });
        };
        let place = self.acts("region", place, said, window, cx, open);
        place.into_any_element()
    }

    /// How far it is from the character the jumps are from: it sets
    /// the jump range.
    fn distance(
        &self,
        system: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let map = self.state.read(cx);
        let systems = &map.data.systems;
        let away = map.away(system, cx);
        let away = away.filter(|away| away.at != system && map.is_on_map(away.at));
        let (shown, said) = match away {
            Some(Away { who, at, .. }) => {
                let far = systems[at].light_years(&systems[system]);
                let said = format!("{far:.2} light-years from {who} in {}", systems[at].name);
                (format!("{far:.2} ly"), said)
            }
            None => ("Jump Range".into(), String::new()),
        };
        let lit = map.is_lit(Mode::JumpRange, system);
        let place = Self::quiet_line(t)
            .flex_none()
            .child(shown)
            .children(lit.then(|| funnel(t)));
        self.filters(place, Mode::JumpRange, system, said, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::said_in_line;

    #[test]
    fn large_numbers_are_shorter_where_the_card_is_narrow() {
        let busy = [12_841, 128, 96, 1130];
        assert_eq!(said_in_line(busy, true), ["13k", "128", "96", "1130"]);
        let most = [128_410, 1284, 1284, 9999];
        assert_eq!(said_in_line(most, true), ["128k", "1k", "1k", "10k"]);
        assert_eq!(said_in_line(most, false), ["128k", "1284", "1284", "9999"]);
    }
}
