//! Pilots and ships with their pictures in the rows of the windows showing
//! intel (`intel_rows`): a ship as EVE draws it after its class's symbol, a
//! pilot's portrait, who they fly for, and which of it to look up. Without
//! pictures a ship still has the symbol, and a pilot an icon.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, ElementId, Hsla, Pixels, Stateful, Svg, Task,
};
use gpui_component::Icon;

use super::intel_rows::{on_zkillboard, part, pilot_link, pilot_name, so_many, Row, Rows};
use super::{ship_symbols, Shared};
use crate::eve_data;
use crate::map::ships::Class;
use crate::panel::kit::{self, flag, icons, NameLink, Tip as _};
use crate::panel::pilots::{logo, Known, Viewer};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::pilots::groups::GroupId;
use crate::pilots::pictures::Picture;
use crate::pilots::Page;
use crate::standings::Standings;

/// How often it looks where the list is while it scrolls. Pictures are
/// asked for where half of the rows stayed since: not for what flies by.
const SETTLES: Duration = Duration::from_millis(100);
/// Rows beyond those in sight, on either side, that get their pictures.
const AHEAD: usize = 10;

/// How big a picture is, if they're `on`.
pub fn side(on: bool, compact: bool) -> Option<Pixels> {
    on.then_some(match compact {
        true => size::MESSAGE_PICTURE_SMALL,
        false => size::MESSAGE_PICTURE,
    })
}

/// How high a line with pictures so big is.
pub fn line(picture: Option<Pixels>) -> Pixels {
    picture.unwrap_or_default().max(size::MESSAGE_LINE)
}

/// A view with a list of [`Rows`] whose pictures are looked up.
pub trait Pictured: Sized + 'static {
    /// While it looks which rows are in sight.
    fn looking(&mut self) -> &mut Option<Task<()>>;
    /// [`Rows::drawn`]
    fn drawn(&self) -> Vec<usize>;
    /// See [`want`].
    fn want_pictures(&self, cx: &mut Context<Self>);
}

/// Have the pictures of what's in sight looked up, when `view` is drawn: at
/// once, then each time the list settles, until it rests.
pub fn look<V: Pictured>(view: &mut V, cx: &mut Context<V>) {
    if view.looking().is_some() {
        return;
    }
    *view.looking() = Some(cx.spawn(async move |this, cx| {
        // This runs once the rows are drawn.
        let mut before: Option<Vec<usize>> = None;
        loop {
            let rests = this.update(cx, |view, cx| {
                let now = view.drawn();
                if before.as_ref().is_none_or(|b| stayed(b, &now)) {
                    view.want_pictures(cx);
                }
                let rests = before.as_ref() == Some(&now);
                before = Some(now);
                if rests {
                    *view.looking() = None;
                }
                rests
            });
            if rests.unwrap_or(true) {
                break;
            }
            cx.background_executor().timer(SETTLES).await;
        }
    }));
}

/// Whether at least half of the rows drawn now, by their places, were before.
fn stayed(before: &[usize], now: &[usize]) -> bool {
    let both = now.iter().filter(|i| before.contains(i)).count();
    both * 2 >= now.len()
}

/// Ask for the pictures of the rows in sight, then of some around them, as
/// `named` lists those of one. `scale` is how many pixels a logical one has.
/// Without a `side` there are none.
pub fn want<T: Row, P: IntoIterator<Item = Picture>>(
    viewer: Viewer,
    rows: &Rows<T>,
    named: impl Fn(&T) -> P,
    side: Option<Pixels>,
    scale: f32,
    shared: &Shared,
    cx: &mut App,
) {
    shared.pilots.update(cx, |known, cx| {
        let Some(side) = side else {
            return known.close(viewer);
        };
        let side = (f32::from(side) * scale).round() as u32;
        let pictures = rows.around(AHEAD).flat_map(|row| named(row));
        if let Some(missing) = known.missing_with_logos(viewer, pictures, side) {
            known.open(viewer, cx);
            known.want(viewer, missing, cx);
        }
    });
}

/// The class of a ship, if it has one that players know.
pub fn class_of(ship: u32) -> Option<Class> {
    let class = Class::of(ship, eve_data::types());
    // That one's symbol is for a ship nobody named.
    (class != Class::Unknown).then_some(class)
}

pub fn symbol(class: Class, ink: Hsla) -> Svg {
    ship_symbols::drawn(ship_symbols::of(class), ink)
}

/// "3 × Sabre", after its class's symbol, if it has one, and its picture, if
/// there are any. The class is its tooltip.
pub fn ship(
    id: impl Into<ElementId>,
    ship: u32,
    name: &str,
    count: u32,
    ink: Hsla,
    pictures: Option<&Pictures>,
) -> Stateful<Div> {
    let label = class_of(ship).map(ship_symbols::label);
    named(
        unmarked(id, ship, ink, pictures),
        name,
        count,
        ink,
        pictures.is_some(),
    )
    .when_some(label, |d, label| d.tip(label))
}

/// The same, with its own tooltip rather than its class.
pub fn ship_with_tip(
    id: impl Into<ElementId>,
    ship: u32,
    name: &str,
    ink: Hsla,
    pictures: Option<&Pictures>,
    tip: String,
) -> Stateful<Div> {
    named(
        unmarked(id, ship, ink, pictures),
        name,
        1,
        ink,
        pictures.is_some(),
    )
    .tip(tip)
}

fn named(mark: Stateful<Div>, name: &str, count: u32, ink: Hsla, pictured: bool) -> Stateful<Div> {
    // Farther from what's next than its parts are from each other.
    let mark = mark.when(pictured, |d| d.mr(size::S4));
    mark.child(part(ink, so_many(name, count)))
}

/// What's before a ship's name, for `ship` or a name that's a link.
pub fn marked(
    id: impl Into<ElementId>,
    ship: u32,
    ink: Hsla,
    pictures: Option<&Pictures>,
) -> Stateful<Div> {
    let class = class_of(ship);
    unmarked(id, ship, ink, pictures).when_some(class, |d, class| d.tip(ship_symbols::label(class)))
}

/// Its class's symbol and its picture, without a tooltip.
fn unmarked(
    id: impl Into<ElementId>,
    ship: u32,
    ink: Hsla,
    pictures: Option<&Pictures>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .children(class_of(ship).map(|class| symbol(class, ink)))
        .children(pictures.map(|p| p.picture(Picture::Item(ship), icons::ship())))
}

/// What the pictures are drawn from.
pub struct Pictures<'a> {
    pub known: &'a Known,
    pub who: &'a Standings,
    pub viewer: Viewer,
    pub side: Pixels,
    pub t: &'a Tokens,
}

impl Pictures<'_> {
    /// Portrait, logos, flag, name and tickers. There's room for both logos
    /// until all is known of who they fly for: then the tickers come and
    /// what they don't have goes, in one step. Who isn't `there` any more is
    /// no brighter than the rest. With a `link`, its place in the row, all but
    /// the flag leads to the page of what it's of.
    pub fn pilot(&self, id: u64, name: &str, there: bool, link: Option<usize>) -> AnyElement {
        let settled = self.known.is_settled(id);
        let (corporation, alliance) = match self.known.flies_for(id) {
            Some((corporation, alliance)) => (Some(corporation), alliance),
            None => (None, None),
        };
        let logos = [("corporation", corporation), ("alliance", alliance)];
        let logos = (logos.into_iter())
            .filter(|(_, group)| group.is_some() || !settled)
            .map(|(of, group)| self.logo(of, id, group, link));
        let portrait = self.picture(Picture::Pilot(id), icons::portrait());
        let portrait = match link {
            Some(place) => {
                pilot_link(("portrait", place), id, name, self.who, portrait).into_any_element()
            }
            None => portrait.into_any_element(),
        };
        let pictures = div()
            .flex()
            .flex_none()
            .gap(size::S2)
            .child(portrait)
            .children(logos);
        let tickers = [corporation, alliance].into_iter().flatten();
        let tickers = tickers.filter_map(|group| Some((group, self.known.group(group)?)));
        let tickers: Vec<AnyElement> = tickers
            .map(|(group, known)| {
                let ticker = known.ticker.clone();
                let of = match group {
                    GroupId::Corporation(_) => "corporation-ticker",
                    GroupId::Alliance(_) => "alliance-ticker",
                };
                match link {
                    Some(place) => {
                        let (url, said) = (Page::from(group).url(), on_zkillboard(&known.name));
                        NameLink::new((of, place), url, said, ticker).into_any_element()
                    }
                    None => ticker.into_any_element(),
                }
            })
            .collect();
        let standing = self.who.of(id);
        let has_flag = standing.is_some() || !self.who.is_looked_up(id);
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(size::S4)
            // Farther from what's next than its parts are from each other.
            .mr(size::S4)
            // In a narrow window the name goes below, in one piece.
            .flex_wrap()
            .child(pictures)
            .when(has_flag, |d| d.child(flag(standing.map(|s| s.flag))))
            .child(pilot_name(
                id,
                name.to_string(),
                there,
                link,
                self.who,
                self.t,
            ))
            .when(settled && !tickers.is_empty(), |d| {
                let all = div().flex().flex_none().gap(size::S4);
                let all = all.text_color(color(self.t.text_secondary));
                d.child(all.text_size(text::DETAIL).children(tickers))
            })
            .into_any_element()
    }

    fn picture(&self, what: Picture, instead: impl Into<Icon>) -> Div {
        let there = self.known.picture(self.viewer, what);
        kit::picture(there, self.side, instead, color(self.t.text_secondary))
    }

    /// Who `pilot` flies for, with the name as its tooltip, or an icon where
    /// it goes until that's known.
    fn logo(
        &self,
        of: &'static str,
        pilot: u64,
        group: Option<GroupId>,
        link: Option<usize>,
    ) -> AnyElement {
        let Some(group) = group else {
            let ink = color(self.t.text_secondary);
            return kit::picture(None, self.side, icons::CHARACTERS, ink).into_any_element();
        };
        let picture = self.picture(logo(group), icons::CHARACTERS);
        match (self.known.group(group), link) {
            (Some(known), Some(place)) => {
                let (url, said) = (Page::from(group).url(), on_zkillboard(&known.name));
                NameLink::new((of, place), url, said, picture).into_any_element()
            }
            (Some(known), None) => (picture.id((of, pilot)))
                .tip(known.name.clone())
                .into_any_element(),
            (None, _) => picture.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_wait_for_the_list_to_settle() {
        assert!(stayed(&[1, 2, 3, 4], &[3, 4, 5, 6]));
        assert!(!stayed(&[1, 2, 3, 4], &[4, 5, 6, 7]));
    }

    #[test]
    fn a_ship_nobody_can_place_has_no_class() {
        let types = eve_data::types();
        let label = |ship| class_of(ship).map(ship_symbols::label);
        let ship = |name| types.ship(name).unwrap().id;
        assert_eq!(label(ship("Sabre")), Some("Destroyer"));
        assert_eq!(label(ship("Iteron Mark V")), Some("Hauler"));
        let yacht = types.any_ship_of("Special Edition Yachts").unwrap();
        assert_eq!(label(yacht), None);
    }
}
