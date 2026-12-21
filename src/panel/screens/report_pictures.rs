//! Pilots and ships with their pictures in Intel Reports' messages: a ship
//! as EVE draws it after its class's symbol, a pilot's portrait, who they
//! fly for, and which of it to look up. Without pictures a ship still has
//! the symbol, and a pilot is as in the Feed (`intel_rows`).

use gpui::{div, prelude::*, AnyElement, Div, Pixels, Svg};
use gpui_kit_assets::IconName;

use super::intel_rows::{part, pilot_name, so_many};
use super::ship_symbols;
use crate::config::IntelReports;
use crate::eve_data;
use crate::intel::follow::Heard;
use crate::intel::read::Kind;
use crate::map::ships::Class;
use crate::panel::kit::{self, flag, icons, Tip as _};
use crate::panel::pilots::{logo, Known, Viewer};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::pilots::groups::GroupId;
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

/// How big a picture is, if there are any.
pub fn side(options: &IntelReports) -> Option<Pixels> {
    options.pictures.then_some(match options.compact {
        true => size::MESSAGE_PICTURE_SMALL,
        false => size::MESSAGE_PICTURE,
    })
}

/// The pilots and ships a message names.
pub fn named(heard: &Heard) -> impl Iterator<Item = Picture> + '_ {
    let kinds = heard.report.tokens.iter().filter_map(|t| t.kind.as_ref());
    kinds.filter_map(|kind| match kind {
        Kind::Pilot(id) => Some(Picture::Pilot(*id)),
        Kind::Ship { ship, .. } => Some(Picture::Item(*ship)),
        _ => None,
    })
}

/// The class of a ship, if it has one that players know.
pub fn class_of(ship: u32) -> Option<Class> {
    let class = Class::of(ship, eve_data::types());
    // That one's symbol is for a ship nobody named.
    (class != Class::Unknown).then_some(class)
}

fn symbol(class: Class, t: &Tokens) -> Svg {
    ship_symbols::drawn(ship_symbols::of(class), color(t.text_strong))
}

/// A ship after its class's symbol, if it has one, without a picture.
pub fn classed(class: Option<Class>, name: &str, count: u32, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .children(class.map(|class| symbol(class, t)))
        .child(part(color(t.text_strong), so_many(name, count)))
        .into_any_element()
}

/// What the pictures are drawn from.
pub struct Pictures<'a> {
    pub known: &'a Known,
    pub who: &'a Standings,
    pub side: Pixels,
    pub t: &'a Tokens,
}

impl Pictures<'_> {
    pub fn ship(&self, id: u32, name: &str, count: u32, class: Option<Class>) -> AnyElement {
        let name = part(color(self.t.text_strong), so_many(name, count));
        self.line()
            .children(class.map(|class| symbol(class, self.t)))
            .child(self.picture(Picture::Item(id), icons::SHIP))
            .child(name)
            .into_any_element()
    }

    /// Portrait, logos, flag, name and tickers. There's room for both logos
    /// until all is known of who they fly for: then the tickers come and
    /// what they don't have goes, in one step.
    pub fn pilot(&self, id: u64, name: &str) -> AnyElement {
        let settled = self.known.is_settled(id);
        let (corporation, alliance) = match self.known.flies_for(id) {
            Some((corporation, alliance)) => (Some(corporation), alliance),
            None => (None, None),
        };
        let logos = [("corporation", corporation), ("alliance", alliance)];
        let logos = (logos.into_iter())
            .filter(|(_, group)| group.is_some() || !settled)
            .map(|(of, group)| self.logo(of, id, group));
        let pictures = div()
            .flex()
            .flex_none()
            .gap(size::S2)
            .child(self.picture(Picture::Pilot(id), icons::PILOT))
            .children(logos);
        let tickers = [corporation, alliance].into_iter().flatten();
        let tickers = tickers.filter_map(|group| self.known.group(group));
        let tickers: Vec<&str> = tickers.map(|g| g.ticker.as_str()).collect();
        let standing = self.who.of(id);
        let has_flag = standing.is_some() || !self.who.is_looked_up(id);
        self.line()
            // In a narrow window the name goes below, in one piece.
            .flex_wrap()
            .child(pictures)
            .when(has_flag, |d| d.child(flag(standing.map(|s| s.flag))))
            .child(pilot_name(id, name.to_string(), true, self.who, self.t))
            .when(settled && !tickers.is_empty(), |d| {
                let tickers = part(color(self.t.text_secondary), tickers.join(" "));
                d.child(tickers.flex_none().text_size(text::DETAIL))
            })
            .into_any_element()
    }

    /// Farther from what's next than its parts are from each other.
    fn line(&self) -> Div {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(size::S4)
            .mr(size::S4)
    }

    fn picture(&self, what: Picture, instead: IconName) -> Div {
        let there = self.known.picture(Viewer::Reports, what);
        kit::picture(there, self.side, instead, color(self.t.text_secondary))
    }

    /// Who `pilot` flies for, with the name as its tooltip, or an icon where
    /// it goes until that's known.
    fn logo(&self, of: &'static str, pilot: u64, group: Option<GroupId>) -> AnyElement {
        let Some(group) = group else {
            let ink = color(self.t.text_secondary);
            return kit::picture(None, self.side, icons::CHARACTERS, ink).into_any_element();
        };
        let picture = self.picture(logo(group), icons::CHARACTERS);
        match self.known.group(group) {
            Some(known) => (picture.id((of, pilot)))
                .tip(known.name.clone())
                .into_any_element(),
            None => picture.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
